// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The per-instance com.android.net.module.util.SharedLog used by NetlinkMonitor.
#[cfg(target_os = "android")]
use native_framework::native_log_output;
#[cfg(target_os = "android")]
use native_framework::native_log_wtf;
#[cfg(target_os = "android")]
use native_framework::native_util_local_log;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_util_local_log::LocalLog;
use native_handler_runtime::CallbackFailure;
use native_framework::ErrnoException;
use native_framework::native_socket::OsError;
use native_throwable_print_abi::Cause;
use std::{error::Error, sync::Arc};

// Classify the thrown object, not an arbitrary cause: an Exception may itself have an Error
// cause, and the inverse is also possible. Unknown carriers must retain their failure exit.
pub(crate) fn is_caught_exception(error: &(dyn Error + 'static)) -> bool {
    if error.is::<ErrnoException>() { return true; }
    if let Some(error) = error.downcast_ref::<OsError>() { return error.is_exception(); }
    if let Some(original) = error.downcast_ref::<CallbackFailure>()
        .and_then(CallbackFailure::uncaught) {
        let operations = original.readout.operations;
        let caught = !original.thread_death && !operations.thread_death
            && !operations.java_error && operations.runtime_exception;
        if let Some(release) = original.error.destroy {
            unsafe { release(original.error.payload); }
        }
        return caught;
    }
    false
}

fn original_readout(error: &(dyn Error + 'static)) -> Option<Cause> {
    let mut candidate = Some(error);
    while let Some(error) = candidate {
        if let Some(errno) = error.downcast_ref::<ErrnoException>() {
            return Some(errno.retained_cause());
        }
        if let Some(os) = error.downcast_ref::<OsError>() {
            if let Some(cause) = os.with_cause(|cause| cause) { return Some(cause); }
        }
        if let Some(callback) = error.downcast_ref::<CallbackFailure>() {
            if let Some(original) = callback.uncaught() {
                if !original.readout.context.is_null() {
                    return Some(Cause { context: original.error.payload,
                        release: original.error.destroy, describe: original.error.describe,
                        print_stack: original.print_stack, readout: original.readout });
                }
                if let Some(release) = original.error.destroy {
                    unsafe { release(original.error.payload); }
                }
            }
        }
        candidate = error.source();
    }
    None
}

/// Preserve the original producer operations when crossing the MessageQueue callback ABI.
pub(crate) fn callback_failure(error: Box<dyn Error + Send + Sync>) -> CallbackFailure {
    if let Some(original) = error.downcast_ref::<CallbackFailure>() { return original.clone(); }
    let Some(cause) = original_readout(&*error) else {
        return CallbackFailure::from_boxed(error);
    };
    unsafe { CallbackFailure::from_uncaught(native_thread_client::UncaughtFailure {
        error: native_thread_client::Failure { payload: cause.context,
            destroy: cause.release, describe: cause.describe },
        thread_death: cause.readout.operations.thread_death,
        print_stack: cause.print_stack, readout: cause.readout,
    }) }
}

/// Log.wtf(tag, text, e) with the same retained cause from handlePacket's catch.
/// An opaque producer cannot be printed as a fabricated Throwable.
pub(crate) fn wtf_with_original(tag: &str, text: &str,
    error: Box<dyn Error + Send + Sync>) -> Result<(), Box<dyn Error + Send + Sync>> {
    let Some(cause) = original_readout(&*error) else { return Err(error); };
    unsafe { native_log_wtf::wtf_exception(native_log_wtf::MAIN, tag, text, cause) }
        .map(|_| ()).map_err(|failure| Box::new(failure) as Box<dyn Error + Send + Sync>)
}

/// Original SharedLog root/subcomponent view over one 500-line LocalLog.
#[derive(Clone)]
pub struct SharedLog {
    lines: Arc<LocalLog>,
    tag: Arc<str>,
    component: String,
}

impl SharedLog {
    /// Creates the original default-capacity root log.
    pub fn new(tag: &str) -> Self {
        Self { lines: Arc::new(LocalLog::new(500)), tag: Arc::from(tag),
            component: tag.to_owned() }
    }

    /// Shares the same LocalLog and platform tag with the original child component.
    pub fn for_sub_component(&self, component: &str) -> Self {
        let component = if self.component.is_empty() || self.component == self.tag.as_ref() {
            component.to_owned()
        } else { format!("{}.{}", self.component, component) };
        Self { lines: Arc::clone(&self.lines), tag: Arc::clone(&self.tag), component }
    }

    /// Records before emitting Log.e; a failed timestamp or append is not a successful log.
    pub fn error(&self, message: &str, exception: Option<&(dyn Error + 'static)>)
        -> Result<(), Box<dyn Error + Send + Sync>> {
        let message = match exception {
            Some(error) => {
                let mut candidate = Some(error);
                let mut errno = None;
                while let Some(current) = candidate {
                    if let Some(original) = current.downcast_ref::<ErrnoException>() {
                        errno = Some(original);
                        break;
                    }
                    candidate = current.source();
                }
                format!("{message}: {}", errno.map_or_else(|| error.to_string(),
                    ErrnoException::message))
            },
            None => message.to_owned(),
        };
        let line = if self.component.is_empty() || self.component == self.tag.as_ref() {
            format!("ERROR {message}")
        } else { format!("[{}] ERROR {message}", self.component) };
        self.lines.log(&line).map_err(|error| Box::new(error) as Box<dyn Error + Send + Sync>)?;
        // Log.e(msg, Throwable) prints the ORIGINAL exception when its producer retained a
        // Throwable readout. Never manufacture one from an errno or a description string.
        let mut cause = exception;
        while let Some(error) = cause {
            if let Some(errno) = error.downcast_ref::<ErrnoException>() {
                return errno.with_readout(|readout| {
                    let tag: Vec<u16> = self.tag.to_utf16_vec();
                    let line: Vec<u16> = line.to_utf16_vec();
                    unsafe { native_log_output::write_exception_utf16(
                        native_log_output::MAIN, 6, &tag, &line, readout) }
                        .map(|_| ()).map_err(|failure| Box::new(
                            native_log_wtf::LogPrintFailure::from(failure))
                                as Box<dyn Error + Send + Sync>)
                });
            }
            if let Some(os) = error.downcast_ref::<OsError>() {
                if let Some(result) = os.with_readout(|readout| {
                    let tag: Vec<u16> = self.tag.to_utf16_vec();
                    let line: Vec<u16> = line.to_utf16_vec();
                    unsafe { native_log_output::write_exception_utf16(
                        native_log_output::MAIN, 6, &tag, &line, readout) }
                        .map(|_| ()).map_err(|failure| Box::new(
                            native_log_wtf::LogPrintFailure::from(failure))
                                as Box<dyn Error + Send + Sync>)
                }) { return result; }
            }
            if let Some(original) = error.downcast_ref::<CallbackFailure>()
                .and_then(CallbackFailure::uncaught) {
                if !original.readout.context.is_null() {
                    let tag: Vec<u16> = self.tag.to_utf16_vec();
                    let line: Vec<u16> = line.to_utf16_vec();
                    let result = unsafe { native_log_output::write_exception_utf16(
                        native_log_output::MAIN, 6, &tag, &line, original.readout) }
                        .map_err(|failure| Box::new(
                            native_log_wtf::LogPrintFailure::from(failure))
                                as Box<dyn Error + Send + Sync>);
                    if let Some(release) = original.error.destroy {
                        unsafe { release(original.error.payload); }
                    }
                    return result.map(|_| ());
                }
                if let Some(release) = original.error.destroy {
                    unsafe { release(original.error.payload); }
                }
            }
            cause = error.source();
        }
        // Log.e(tag, text) emits one record. An opaque error has no original Throwable
        // readout, so do not invent a class or stack for the separate Throwable overload.
        native_log_output::error_record(native_log_output::MAIN, &self.tag, &line);
        Ok(())
    }

    /// Original LocalLog dump order, retained for the same SharedLog owner.
    pub fn dump(&self, writer: &mut dyn std::io::Write) -> std::io::Result<()> {
        self.lines.dump("", writer)
    }
}
