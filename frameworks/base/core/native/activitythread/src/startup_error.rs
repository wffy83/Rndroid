// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Owned errors of the original Application/ContentProvider startup and catch boundaries.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use std::{error::Error, fmt};

/// Startup protocol diagnostics are distinct from an original escaping Android Throwable.
#[derive(Debug)]
pub enum ActivityThreadStartupError {
    /// An unchanged owner-produced exception lease.
    Original(CallbackFailure),
    /// A Native protocol/implementation boundary, not an inferred Android exception class.
    NativeBoundary(String),
    /// Native teardown itself failed; keep the primary exception alive and separately visible.
    Cleanup { primary: Box<Self>, detail: String },
}
impl From<String> for ActivityThreadStartupError {
    fn from(detail: String) -> Self { Self::NativeBoundary(detail) }
}
impl From<&str> for ActivityThreadStartupError {
    fn from(detail: &str) -> Self { Self::NativeBoundary(detail.to_owned()) }
}
impl From<CallbackFailure> for ActivityThreadStartupError {
    fn from(original: CallbackFailure) -> Self { Self::Original(original) }
}
impl fmt::Display for ActivityThreadStartupError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Original(error) => fmt::Display::fmt(error, out),
            Self::NativeBoundary(detail) => write!(out, "NativeBoundary: {detail}"),
            Self::Cleanup { primary, detail } => write!(out, "{primary}; Native teardown failed: {detail}"),
        }
    }
}
impl Error for ActivityThreadStartupError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self { Self::Original(error) => Some(error), Self::Cleanup { primary, .. } =>
            Some(primary.as_ref()), Self::NativeBoundary(_) => None }
    }
}
impl ActivityThreadStartupError {
    /// The original failure is never turned into a diagnostic string at the Runtime boundary.
    pub fn into_callback_failure(self) -> CallbackFailure {
        match self { Self::Original(original) => original, boundary => CallbackFailure::new(boundary) }
    }
    pub(super) fn after_cleanup(self, cleanup: Result<(), String>) -> Self {
        match cleanup { Ok(()) => self, Err(detail) => Self::Cleanup { primary: Box::new(self), detail } }
    }
    pub(super) fn at_exception_catch(self, prefix: String) -> Self {
        match self {
            Self::Original(original) => Self::Original(wrap_exception(prefix, original)),
            // An unclassified Native diagnostic is not evidence of a caught Java Exception.
            other => other,
        }
    }
}

struct UncaughtLease(Option<native_thread_client::UncaughtFailure>);
impl Drop for UncaughtLease {
    fn drop(&mut self) {
        if let Some(original) = self.0.take() { unsafe {
            original.error.destroy.expect("original exception lease release")(original.error.payload);
        } }
    }
}

// These are positive facts supplied by the original concrete producer. Other excludes
// only selected catch classes; neither Other nor !java_error establishes Exception.
pub(super) fn is_exception(original: &CallbackFailure) -> bool {
    native_throwable_sdk::is_exception(original)
}

/// Default Instrumentation.onException returns false. Only a known original Exception enters
/// its RuntimeException(message,cause) wrapper; Error and unknown Native failures do not.
pub(super) fn wrap_exception(prefix: String, original: CallbackFailure) -> CallbackFailure {
    wrap_exception_utf16(prefix.to_utf16_vec(), original)
}

// RuntimeException's message is a Java String. APP object/Intent virtual text
// can contain isolated UTF-16 units, so this catch must not round-trip via UTF-8.
pub(super) fn wrap_exception_utf16(prefix: Vec<u16>, original: CallbackFailure) -> CallbackFailure {
    use native_throwable_print_abi::Cause;
    if !is_exception(&original) { return original; }
    let Some(lease) = original.uncaught() else { return original; };
    let mut lease = UncaughtLease(Some(lease));
    // The original catch evaluates this SAME exception's virtual toString.
    // Existing SDK handles both actual formatters and inherited Throwable's
    // UTF-16 root fields; absence of a UTF-8 describe callback is not failure.
    // A formatter failure/OOM escapes from the catch body, before constructing
    // RuntimeException, while the original cause remains held until return.
    let text = match native_throwable_sdk::callback_failure_to_string(&original) {
        Ok(text) => text,
        Err(failure) => return failure,
    };
    let mut message = prefix;
    message.extend_from_slice(&text);
    // Use the existing real RuntimeException(String,Throwable) constructor. This client
    // does not duplicate Throwable fields, recapture the cause or guess a catch class.
    let source = lease.0.take().expect("transfer original cause lease");
    let cause = Cause { context: source.error.payload, release: source.error.destroy,
        describe: source.error.describe, print_stack: source.print_stack, readout: source.readout };
    native_throwable_sdk::runtime_exception_message_cause(Some(&message), cause)
}
