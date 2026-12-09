// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SyncLogger's property-selected singleton and original IoThread rotating-file path.
//! FileWriter/StreamEncoder, date formatting, properties and clocks stay in shared owners.
#[cfg(native_services_image)]
use native_framework::native_system_time;
#[cfg(not(native_services_image))]
use native_system_time_client as native_system_time;

#[cfg(native_services_image)]
use native_framework::native_core_oj::native_simple_date_format_numeric;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::sync_storage::manager::{SyncLogger, SyncResult};
use native_framework::native_file_writer::{Error as WriterError, FileWriter};
use native_framework::native_handler_runtime::{CallbackFailure, HandlerError, HandlerExecutor};
use native_monitor_client::Monitor;
use native_simple_date_format_numeric::NumericDateFormat;
use once_cell::sync::{Lazy, OnceCell};
use std::{path::PathBuf, sync::{Arc, Mutex}};

/// Original Slog.e(tag,message,IOException) printer. The source error remains borrowed and
/// owned through printing; adapters may not replace it with Display text or a recaptured stack.
pub trait SyncLoggerDiagnostics: Send + Sync {
    /// Called once until the original errorShown field is set, and may itself throw.
    fn io_error(&self, message: &str, error: &WriterError) -> SyncResult<()>;
}

struct Formats { timestamp: NumericDateFormat, filename: NumericDateFormat, logcat: bool }
static FORMATS: OnceCell<Result<Formats, CallbackFailure>> = OnceCell::new();
static SINGLETON: Mutex<Option<Arc<SyncLoggerOwner>>> = Mutex::new(None);
static CLASS_MONITOR: Lazy<Monitor> = Lazy::new(Monitor::new);

struct FileState { writer: Option<Arc<FileWriter>>, day: i64, error_shown: bool }
struct Rotating {
    monitor: Monitor,
    fields: Mutex<FileState>,
    directory: PathBuf,
    executor: HandlerExecutor,
    diagnostics: Arc<dyn SyncLoggerDiagnostics>,
}
/// Actual SyncLogger singleton. Disabled behavior is used only when the original selection
/// expression disables logging, never because a constructor dependency is unavailable.
pub struct SyncLoggerOwner { rotating: Option<Rotating> }

extern "C" {
    fn __android_log_is_loggable(priority: i32, tag: *const std::os::raw::c_char, default: i32) -> i32;
    fn gettid() -> i32;
}
fn loggable(priority: i32) -> bool {
    unsafe { __android_log_is_loggable(priority, b"SyncLogger\0".as_ptr().cast(), 4) != 0 }
}
fn formats() -> Result<&'static Formats, CallbackFailure> {
    FORMATS.get_or_init(|| {
        let timestamp = NumericDateFormat::sync_log_timestamp().map_err(CallbackFailure::new)?;
        let filename = NumericDateFormat::sync_log_filename().map_err(CallbackFailure::new)?;
        Ok(Formats { timestamp, filename, logcat: loggable(3) })
    }).as_ref().map_err(Clone::clone)
}
impl SyncLoggerOwner {
    /// is_debuggable is the original already-initialized Build fact. Property lookup, enabled
    /// selection, static formatters and IoThread creation happen inside this getInstance call.
    pub fn process_shared(is_debuggable: bool, data_system_directory: PathBuf,
        diagnostics: Arc<dyn SyncLoggerDiagnostics>) -> SyncResult<Arc<Self>> {
        let _monitor = CLASS_MONITOR.enter();
        if let Some(logger) = SINGLETON.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone() {
            return Ok(logger);
        }
        let flag = native_framework::native_system_properties::get("debug.synclog").map_err(CallbackFailure::new)?;
        let enabled = (is_debuggable || flag == "1" || loggable(2)) && flag != "0";
        let rotating = if enabled {
            let _ = formats()?;
            // new Date() precedes the constructor body, although its first value is replaced
            // before any formatting. Preserve this original clock-read position.
            let _ = native_system_time::current_time_millis();
            let directory = data_system_directory.join("syncmanager-log");
            let io = crate::native_io_thread::IoThread::process_shared().map_err(CallbackFailure::new)?;
            let handler = io.queue().create_handler(false, false);
            Some(Rotating { monitor: Monitor::new(), fields: Mutex::new(FileState {
                writer: None, day: 0, error_shown: false,
            }), directory, executor: HandlerExecutor::new(&handler), diagnostics })
        } else { None };
        let logger = Arc::new(Self { rotating });
        *SINGLETON.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(logger.clone());
        Ok(logger)
    }
    fn handle_exception(&self, message: &str, error: &WriterError) -> SyncResult<()> {
        let rotating = self.rotating.as_ref().unwrap();
        let shown = rotating.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).error_shown;
        if !shown {
            rotating.diagnostics.io_error(message, error)?;
            rotating.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).error_shown = true;
        }
        Ok(())
    }
    fn open_log_locked(&self, now: i64) -> SyncResult<()> {
        let rotating = self.rotating.as_ref().unwrap();
        // Preserve Android 14's modulo expression, not a corrected start-of-day calculation.
        let day = now % 86_400_000;
        let previous = {
            let fields = rotating.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.writer.is_some() && fields.day == day { return Ok(()); }
            fields.writer.clone()
        };
        if let Some(previous) = previous {
            if let Err(error) = previous.close() {
                // IoUtils.closeQuietly rethrows RuntimeException; checked exceptions are ignored.
                if !error.is_io() { return Err(CallbackFailure::new(error)); }
            }
        }
        let removed = rotating.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).writer.take();
        drop(removed);
        rotating.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).day = day;
        let filename = format!("synclog-{}.log", formats()?.filename.format_one(now).map_err(CallbackFailure::new)?);
        let path = rotating.directory.join(filename);
        let parent = native_file_path_client::FilePath::new(Some(
            &rotating.directory.to_string_lossy().to_utf16_vec()))
            .map_err(CallbackFailure::new)?;
        let _ = parent.mkdirs().map_err(CallbackFailure::new)?;
        match FileWriter::open_append(&path.to_string_lossy().to_utf16_vec()) {
            Ok(writer) => {
                rotating.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).writer = Some(Arc::new(writer));
                Ok(())
            }
            Err(error) if error.is_io() => self.handle_exception(&format!("Failed to open log file: {}", path.display()), &error),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
    fn log_inner(&self, now: i64, message: &str) -> SyncResult<()> {
        let rotating = self.rotating.as_ref().unwrap();
        let _monitor = rotating.monitor.enter();
        self.open_log_locked(now)?;
        let writer = rotating.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).writer.clone();
        let Some(writer) = writer else { return Ok(()); };
        let prefix = formats()?.timestamp.format_one(now).map_err(CallbackFailure::new)?;
        let line = format!("{prefix} {} {message}\n", unsafe { gettid() });
        match writer.append(&line).and_then(|_| writer.flush()) {
            Ok(()) => {
                if formats()?.logcat {
                    native_framework::native_log_output::debug_record(native_framework::native_log_output::MAIN, "SyncLogger", &format!("{message}\n"));
                }
                Ok(())
            }
            Err(error) if error.is_io() => self.handle_exception("Failed to write log", &error),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
}
impl SyncLogger for SyncLoggerOwner {
    fn enabled(&self) -> bool { self.rotating.is_some() }
    fn log(&self, message: String) -> SyncResult<()> {
        let Some(rotating) = &self.rotating else { return Ok(()); };
        let now = native_system_time::current_time_millis();
        let logger = SINGLETON.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().expect("SyncLogger published before log is externally callable");
        match rotating.executor.execute_fallible(move || logger.log_inner(now, &message)) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
    fn purge_old_logs(&self) -> SyncResult<()> {
        let Some(rotating) = &self.rotating else { return Ok(()); };
        let _monitor = rotating.monitor.enter();
        let Ok(entries) = std::fs::read_dir(&rotating.directory) else { return Ok(()); };
        let mut files = entries.filter_map(Result::ok)
            .map(|entry| {
                let modified = entry.metadata().ok().and_then(|metadata| metadata.modified().ok())
                    .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0i64, |duration| duration.as_millis() as i64);
                (entry.path(), modified)
            }).collect::<Vec<_>>();
        files.sort_by(|left, right| right.1.cmp(&left.1));
        let now = native_system_time::current_time_millis();
        for (path, modified) in files.into_iter().skip(1) {
            if now.wrapping_sub(modified) > 7 * 24 * 60 * 60 * 1000 {
                // File.delete's false result is intentionally ignored.
                if path.is_dir() { let _ = std::fs::remove_dir(path); }
                else { let _ = std::fs::remove_file(path); }
            }
        }
        Ok(())
    }
}
