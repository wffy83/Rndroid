// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ShutdownCheckPoints' FileDumperThread persistence, owned by Power.
//!
//! The checkpoint list is snapshotted by the running dumper after AtomicFile.startWrite.
//! File operations use the existing libcore File/AtomicFile owners; timestamp formatting uses
//! the shared ICU engine.

#[cfg(native_services_image)]
use native_framework::native_system_time;
#[cfg(not(native_services_image))]
use native_system_time_client as native_system_time;

#[cfg(native_services_image)]
use native_framework::native_core_oj::native_simple_date_format_numeric;
#[cfg(native_services_image)]
use native_framework::native_long as native_long_client;

#[cfg(native_services_image)]
use native_framework::native_core_oj::native_file_output_stream as file_output;
#[cfg(not(native_services_image))]
use native_file_output_stream_client as file_output;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_power::shutdown::{
    NativeShutdownCheckPoints, ShutdownCheckPoint, ShutdownCheckPointOrigin,
    MAX_SHUTDOWN_CHECKPOINT_DUMP_FILES, SHUTDOWN_CHECKPOINTS_PATH,
};
use native_framework::native_atomic_file::{AtomicFile, ScopedOutput};
use file_output::Error as OutputError;
use native_file_path_client::{FilePath, OperationError};
use native_framework::native_handler_runtime::CallbackFailure;
use native_simple_date_format_numeric::{Error as DateError, NumericDateFormat};
use native_thread_client::{Run, Thread, TimedJoinError, UncaughtFailure};
use once_cell::sync::OnceCell;
use std::ffi::c_void;
use std::io;
use std::sync::{Arc, Mutex, PoisonError};

const TAG: &str = "ShutdownCheckPoints";

// Java's DATE_FORMAT is a class-static SimpleDateFormat. Its original FORMAT locale and
// Calendar-selected default zone are captured once, at the first checkpoint class use.
static DATE_FORMAT: OnceCell<Result<Arc<NumericDateFormat>, Arc<DateError>>> = OnceCell::new();

pub(in crate::native_power) fn prepare_date_format() -> Result<(), CallbackFailure> {
    date_format()
        .map(|_| ())
        .map_err(|error| CallbackFailure::new(DumpError::Date(error)))
}

fn date_format() -> Result<Arc<NumericDateFormat>, Arc<DateError>> {
    DATE_FORMAT
        .get_or_init(|| {
            NumericDateFormat::shutdown_checkpoint()
                .map(Arc::new)
                .map_err(Arc::new)
        })
        .clone()
}

#[derive(Debug)]
pub(in crate::native_power) enum DumpError {
    Date(Arc<DateError>),
    File(OperationError),
    Atomic(io::Error),
    Output(OutputError),
    ThreadStart { code: i32, native_error: i32 },
    ThreadConstruction(i32),
}

impl std::fmt::Display for DumpError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ThreadStart { code, native_error } => write!(out,
                "ShutdownCheckPoints dump thread start failed: code={code}, native_error={native_error}"),
            _ => write!(out, "ShutdownCheckPoints dump failed: {self:?}"),
        }
    }
}
impl std::error::Error for DumpError {}

struct DumpTask(Mutex<Option<Arc<NativeShutdownCheckPoints>>>);

unsafe extern "C" fn release_task(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<DumpTask>()));
}

unsafe extern "C" fn run_task(context: *mut c_void, _: *const c_void) -> UncaughtFailure {
    let task = &*context.cast::<DumpTask>();
    let checkpoints = task
        .0
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take()
        .expect("one checkpoint dump per Thread");
    match dump(&checkpoints) {
        Ok(()) => UncaughtFailure::success(),
        Err(DumpError::File(error)) => match error.into_policy_uncaught() {
            Ok(original) => original,
            Err(error) => {
                crate::native_power::shutdown_worker::uncaught(CallbackFailure::new(DumpError::File(error)))
            }
        },
        Err(DumpError::Output(error)) => match error.into_policy_uncaught() {
            Ok(original) => original,
            Err(error) => {
                crate::native_power::shutdown_worker::uncaught(CallbackFailure::new(DumpError::Output(error)))
            }
        },
        Err(DumpError::Atomic(error)) => match native_framework::native_atomic_file::into_policy_uncaught(error) {
            Ok(original) => original,
            Err(error) => {
                crate::native_power::shutdown_worker::uncaught(CallbackFailure::new(DumpError::Atomic(error)))
            }
        },
        Err(error) => crate::native_power::shutdown_worker::uncaught(CallbackFailure::new(error)),
    }
}

/// One original FileDumperThread. The caller retains this Thread through its bounded join.
pub(in crate::native_power) struct ActiveCheckpointDump(Thread);

impl ActiveCheckpointDump {
    pub(in crate::native_power) fn start(
        checkpoints: Arc<NativeShutdownCheckPoints>,
    ) -> Result<Self, CallbackFailure> {
        let run = Run {
            context: Box::into_raw(Box::new(DumpTask(Mutex::new(Some(checkpoints))))).cast(),
            invoke: run_task,
            release: release_task,
        };
        let thread = match unsafe { Thread::create_unnamed(Some(run)) } {
            Ok(thread) => thread,
            Err(error) => {
                unsafe { release_task(run.context) };
                return Err(match error.uncaught() {
                    Some(original) => unsafe { CallbackFailure::from_uncaught(original) },
                    None => CallbackFailure::new(DumpError::ThreadConstruction(error.code())),
                });
            }
        };
        let started = unsafe { thread.start() };
        if started.code == 0 {
            Ok(Self(thread))
        } else {
            Err(
                match native_thread_client::start_failure_uncaught(&started) {
                    Some(original) => unsafe { CallbackFailure::from_uncaught(original) },
                    None => CallbackFailure::new(DumpError::ThreadStart {
                        code: started.code,
                        native_error: started.native_error,
                    }),
                },
            )
        }
    }

    /// `Thread.join(10_000)` interrupts are swallowed by ShutdownThread; the dumper retains
    /// its independent lifetime and can keep writing after the shutdown worker proceeds.
    pub(in crate::native_power) fn wait(self, millis: i64) {
        match self.0.join_millis(millis) {
            Ok(()) | Err(TimedJoinError::Interrupted) => {}
            Err(TimedJoinError::NegativeMillis(_)) => unreachable!("positive checkpoint join"),
        }
    }
}

fn dump(checkpoints: &NativeShutdownCheckPoints) -> Result<(), DumpError> {
    let base = FilePath::new(Some(
        &SHUTDOWN_CHECKPOINTS_PATH.to_utf16_vec(),
    ))
    .map_err(|error| DumpError::File(error.into()))?;
    let parent = base
        .parent_file()
        .map_err(|error| DumpError::File(error.into()))?
        .expect("absolute checkpoint path has parent");
    // FileDumperThread.run ignores mkdirs' boolean but not thrown policy/allocation errors.
    let _ = parent.mkdirs().map_err(DumpError::File)?;
    let prefix: Vec<u16> = "checkpoints-".to_utf16_vec();
    let mut old = parent
        .list_files()
        .map_err(|error| DumpError::File(error.into()))?
        .unwrap_or_default()
        .into_iter()
        .filter(|path| {
            path.name()
                .strip_prefix(prefix.as_slice())
                .and_then(native_long_client::parse_decimal)
                .is_some()
        })
        .collect::<Vec<_>>();
    old.sort_by(|left, right| left.as_utf16().cmp(right.as_utf16()));
    let delete_count = old
        .len()
        .saturating_sub(MAX_SHUTDOWN_CHECKPOINT_DUMP_FILES - 1);
    for path in old.iter().take(delete_count) {
        // File.delete's false result is ignored; thrown filesystem/policy errors are not.
        let _ = path
            .delete()
            .map_err(|error| DumpError::File(error.into()))?;
    }
    let next = FilePath::new(Some(
        &format!(
            "{SHUTDOWN_CHECKPOINTS_PATH}-{}",
            native_system_time::current_time_millis()
        )
        .to_utf16_vec(),
    ))
    .map_err(|error| DumpError::File(error.into()))?;
    write_and_rotate(&base, &next, checkpoints)
}

fn write_and_rotate(
    base: &FilePath,
    next: &FilePath,
    checkpoints: &NativeShutdownCheckPoints,
) -> Result<(), DumpError> {
    let mut file = AtomicFile::with_logger(base.clone(), None)
        .map_err(DumpError::Atomic)?;
    // Only IOException is caught by FileDumperThread.writeCheckpoints; an uncaught policy or
    // formatter failure must still reach this Thread's original uncaught boundary.
    match file.start_write(0) {
        Ok(mut output) => {
            // FileDumperThread.dumpInternal snapshots the same singleton only after
            // startWrite, so checkpoints added while this thread rotated files remain visible.
            let records = checkpoints.snapshot();
            let write_result = write_records(&mut output, &records);
            match write_result {
                Ok(()) => {
                    if let Err(error) = file.finish_write(Some(&output)) {
                        if !native_framework::native_atomic_file::is_io_error(&error) {
                            return Err(DumpError::Atomic(error));
                        }
                        report(&format!("Failed to write shutdown checkpoints: {error}"));
                        if let Err(error) = file.fail_write(Some(&output)) {
                            return Err(DumpError::Atomic(error));
                        }
                    }
                }
                Err(error) => {
                    return Err(error);
                }
            }
        }
        Err(error) if native_framework::native_atomic_file::is_io_error(&error) => {
            report(&format!("Failed to write shutdown checkpoints: {error}"))
        }
        Err(error) => return Err(DumpError::Atomic(error)),
    }
    // The original attempts this rename even after AtomicFile.startWrite/finishWrite failed.
    let _ = base
        .rename_to(next)
        .map_err(|error| DumpError::File(error.into()))?;
    Ok(())
}

fn write_records(
    output: &mut ScopedOutput,
    records: &[ShutdownCheckPoint],
) -> Result<(), DumpError> {
    let date = date_format().map_err(DumpError::Date)?;
    for record in records {
        let timestamp = date
            .format_one(record.timestamp_millis)
            .map_err(|error| DumpError::Date(Arc::new(error)))?;
        let origin = match &record.origin {
            ShutdownCheckPointOrigin::SystemServer { .. } => "SYSTEM",
            ShutdownCheckPointOrigin::Binder { .. } => "BINDER",
        };
        let mut text = format!("Shutdown request from {origin}");
        if let Some(reason) = &record.reason {
            text.push_str(&format!(" for reason {reason}"));
        }
        text.push_str(&format!(
            " at {timestamp} (epoch={})\n",
            record.timestamp_millis
        ));
        match &record.origin {
            ShutdownCheckPointOrigin::SystemServer { backtrace } => {
                // Native frames replace Java StackTraceElements only at their language boundary.
                // Retain the captured producer trace; no stack is generated during file dumping.
                text.push_str(backtrace);
                text.push('\n');
            }
            ShutdownCheckPointOrigin::Binder { calling_pid } => {
                text.push_str(&format!(
                    "Failed to get method name\nFrom process ? (pid={calling_pid})\n"
                ));
            }
        }
        text.push('\n');
        match output.0.write(text.as_bytes()) {
            Ok(()) => {}
            // PrintWriter captures only IOException as a suppressed trouble bit. A live
            // BlockGuard policy failure is not IOException and retains its original source.
            Err(error) if error.is_io() => {}
            Err(error) => return Err(DumpError::Output(error)),
        }
    }
    Ok(())
}

fn report(message: &str) {
    native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, TAG, message);
}
