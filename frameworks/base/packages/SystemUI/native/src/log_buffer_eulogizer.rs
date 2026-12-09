// Copyright (C) 2020 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! SystemUI's process-local crash buffer eulogy.
use crate::{dump_manager::DumpManager, proto_tracer::file_failure};
use native_application_client::InwardApplicationContext;
use native_file_path_client::FilePath;
use native_handler_runtime::CallbackFailure;
use native_icu_simple_date_format_client::SimpleDateFormat;
use native_thread_client::UncaughtFailure;
use native_throwable_print_abi::{BorrowedException, CallResult, Format, FormatCode, LockedBody, PrintStreamOrWriter};
use once_cell::sync::OnceCell;
use std::fs::OpenOptions;
use std::ffi::c_void;
use std::io::{self, BufWriter, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::UNIX_EPOCH;

// Original Kotlin file's one static DATE_FORMAT; not a formatter per Eulogizer
// or an ICU4C global default. It is initialized at the original first class use.
static DATE_FORMAT: OnceCell<Result<SimpleDateFormat, CallbackFailure>> = OnceCell::new();
/// Original com.android.systemui.util.io.Files constructor has no fields/effects.
pub struct Files;
impl Files {
    pub fn new() -> Arc<Self> { Arc::new(Self) }

    fn last_modified_millis(&self, path: &PathBuf) -> i64 {
        let modified = std::fs::metadata(path).and_then(|stats| stats.modified());
        match modified {
            Ok(time) => match time.duration_since(UNIX_EPOCH) {
                Ok(age) => age.as_millis() as i64,
                Err(age) => -(age.duration().as_millis() as i64),
            },
            Err(_) => 0,
        }
    }

    fn writer(&self, path: &PathBuf) -> io::Result<BufWriter<std::fs::File>> {
        OpenOptions::new().write(true).create(true).truncate(true)
            .open(path).map(BufWriter::new)
    }
}
/// Original SystemClockImpl constructor; methods remain same shared clocks.
pub struct SystemClockImpl;
impl SystemClockImpl {
    pub fn new() -> Arc<Self> { Arc::new(Self) }
    fn uptime(&self) -> i64 { native_system_clock_client::uptime_millis() }
    fn now(&self) -> i64 { native_system_time_client::current_time_millis() }
}

pub struct LogBufferEulogizer {
    dump: Arc<DumpManager>, clock: Arc<SystemClockImpl>, files: Arc<Files>,
    log_path: PathBuf, min_write_gap: i64,
}
impl LogBufferEulogizer {
    pub fn new(context: InwardApplicationContext, dump: Arc<DumpManager>,
        clock: Arc<SystemClockImpl>, files: Arc<Files>) -> Result<Arc<Self>, CallbackFailure> {
        let source = context.rooted()?;
        (|| {
            let path = native_context_sdk::Context::from_borrowed(source.as_abi())
                .files_directory_path().map_err(native_context_sdk::Error::into_callback_failure)?;
            let parent = FilePath::new(Some(&path)).map_err(file_failure)?;
            // The selected original getFilesDir path is absolute. Unix Paths.get
            // and File's child resolution have the same lexical result here;
            // no file is opened, created, checked or read by this constructor.
            let log_path = parent.child(Some(&"log_buffers.txt".encode_utf16().collect::<Vec<_>>()))
                .map_err(file_failure)?;
            // Actual Kotlin delegation first resolves Paths.get(filesDir...),
            // then calls LogBufferEulogizerKt.access$getMIN_WRITE_GAP$p.
            // That first facade access initializes DATE_FORMAT; a path failure
            // must neither capture the default zone nor construct the formatter.
            match DATE_FORMAT.get_or_init(|| SimpleDateFormat::new(
                &"MM-dd HH:mm:ss.SSS".encode_utf16().collect::<Vec<_>>(),
                &native_locale_client::LocaleValue::us())) {
                Ok(_) => (), Err(original) => return Err(original.clone()),
            }
            let log_path = PathBuf::from(
                String::from_utf16(log_path.as_utf16()).map_err(CallbackFailure::new)?);
            Ok(Arc::new(Self { dump, clock, files, log_path, min_write_gap: 5 * 60 * 1000 }))
        })()
    }

    pub(crate) fn record(&self, failure: &UncaughtFailure) -> Result<(), CallbackFailure> {
        let start = self.clock.uptime();
        log(native_log_output::info_nullable, "Performing emergency dump of log buffers")?;
        let age = self.clock.now().wrapping_sub(self.files.last_modified_millis(&self.log_path));
        if age < self.min_write_gap {
            return log(native_log_output::warning_nullable,
                &format!("Cannot dump logs, last write was only {age} ms ago"));
        }

        let mut duration = 0;
        let result: Result<(), CallbackFailure> = (|| {
            let output = self.files.writer(&self.log_path).map_err(CallbackFailure::new)?;
            let mut writer = PrintWriter(output);
            let timestamp = DATE_FORMAT.get().expect("constructor initialized DATE_FORMAT")
                .as_ref().map_err(Clone::clone)?.format(self.clock.now())?;
            writer.println(&timestamp);
            writer.println(&[]);
            writer.println(&"Dump triggered by exception:".encode_utf16().collect::<Vec<_>>());
            writer.print(&stack_trace(failure.readout)?);
            self.dump.dump_buffers(0, |line| {
                writer.println(line);
                Ok(())
            })?;
            duration = self.clock.uptime().wrapping_sub(start);
            writer.println(&[]);
            writer.println(&format!("Buffer eulogy took {duration}ms").encode_utf16().collect::<Vec<_>>());
            Ok(())
        })();
        if let Err(error) = result {
            let message = "Exception while attempting to dump buffers, bailing";
            if let Some(reason) = native_throwable_sdk::failure_throwable(&error) {
                let tag: Vec<_> = "BufferEulogizer".encode_utf16().collect();
                let text: Vec<_> = message.encode_utf16().collect();
                native_log_output::write_failure_throwable(native_log_output::MAIN, 6,
                        &tag, &text, &reason)?;
            } else {
                log(native_log_output::error_nullable, &format!("{message}\n{error}"))?;
            }
        }
        log(native_log_output::info_nullable, &format!("Buffer eulogy took {duration}ms"))
    }
}

// java.io.PrintWriter swallows writes that raise IOException, including the
// final flush at close. Opening the underlying file can still fail.
struct PrintWriter(BufWriter<std::fs::File>);
impl PrintWriter {
    fn print(&mut self, text: &str) {
        let _ = self.0.write_all(text.as_bytes());
    }

    fn println(&mut self, text: &[u16]) {
        let value: String = char::decode_utf16(text.iter().copied())
            .map(|unit| unit.unwrap_or('?')).collect();
        self.print(&value);
        self.print("\n");
    }
}

fn log(
    write: fn(i32, Option<&[u16]>, Option<&[u16]>) -> Result<i32, CallbackFailure>,
    message: &str,
) -> Result<(), CallbackFailure> {
    let tag: Vec<_> = "BufferEulogizer".encode_utf16().collect();
    let text: Vec<_> = message.encode_utf16().collect();
    write(native_log_output::MAIN, Some(&tag), Some(&text)).map(|_| ())
}

pub(crate) fn stack_trace(reason: BorrowedException) -> Result<String, CallbackFailure> {
    let failure = native_throwable_sdk::callback_failure_from_print_completion;
    if reason.context.is_null() {
        return Err(failure(CallResult::FormatCode(FormatCode::UnsupportedReadout)));
    }
    let print = reason.operations.print_stack.ok_or_else(||
        failure(CallResult::FormatCode(FormatCode::UnsupportedReadout)))?;
    let mut units = Vec::<u16>::new();
    // One synchronous stack print owns the destination exclusively. The
    // Throwable's original cause, suppression and frame formatting operations
    // still run in their own owners; this only collects the println output.
    let target = PrintStreamOrWriter {
        receiver: (&mut units as *mut Vec<u16>).cast(),
        with_lock: collect_under_lock,
        object: collect_object,
        text: collect_line,
    };
    let result = unsafe { print(reason.context, &target) };
    if !matches!(result, CallResult::Complete) { return Err(failure(result)); }
    Ok(char::decode_utf16(units)
        .map(|unit| unit.unwrap_or('?')).collect())
}

// API: M:java.lang.Throwable#printStackTrace(java.io.PrintWriter)
unsafe extern "C" fn collect_under_lock(_: *const c_void, body: *mut c_void,
    invoke: LockedBody) -> CallResult {
    unsafe { invoke(body) };
    CallResult::Complete
}

// API: M:java.lang.Throwable#printStackTrace(java.io.PrintWriter)
unsafe extern "C" fn collect_line(output: *const c_void, units: *const u16, length: usize) -> CallResult {
    let output = unsafe { &mut *output.cast_mut().cast::<Vec<u16>>() };
    if output.try_reserve(length.saturating_add(1)).is_err() {
        return CallResult::FormatCode(FormatCode::Allocation);
    }
    if length != 0 {
        output.extend_from_slice(unsafe { std::slice::from_raw_parts(units, length) });
    }
    output.push(b'\n' as u16);
    CallResult::Complete
}

// API: M:java.lang.Throwable#printStackTrace(java.io.PrintWriter)
unsafe extern "C" fn collect_object(output: *const c_void, value: *const c_void,
    format: Format) -> CallResult {
    let result = unsafe { format(value) };
    let text = result.text;
    let completed = if !result.failure.payload.is_null() {
        CallResult::Format(result.failure)
    } else if result.code != FormatCode::Complete {
        CallResult::FormatCode(result.code)
    } else {
        unsafe { collect_line(output, text.units, text.length) }
    };
    if let Some(release) = text.release { unsafe { release(text.context) }; }
    completed
}
