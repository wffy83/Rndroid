// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Task error transport, not an exception classifier. Legacy diagnostics remain explicitly
//! untyped; a migrated producer transfers its original Throwable and lifetime operations.
use native_future_task_abi::Completion;
#[cfg(target_os = "android")]
use native_framework::native_handler_runtime::CallbackFailure;
#[cfg(not(target_os = "android"))]
use native_handler_runtime::CallbackFailure;
use std::fmt;

#[derive(Clone)]
pub struct SystemServerInitTaskError {
    message: String,
    exception: Completion,
}
impl SystemServerInitTaskError {
    pub fn from_exception(message: String, exception: Completion) -> Self {
        assert!(!exception.is_normal(), "producer must transfer an actual exception");
        Self { message, exception }
    }
    pub fn exception(&self) -> &Completion { &self.exception }

    /// Transfers an original callback failure to the existing FutureTask/Thread completion.
    /// The message is only a diagnostic: no class, cause, stack or catch membership is inferred
    /// from it. An opaque producer remains exceptional with unavailable Throwable readout.
    pub fn from_callback_failure(message: String, original: CallbackFailure) -> Self {
        Self::from_exception(message, original.into_future_completion())
    }

    /// Transfers the same shared completion to an outer Throwable boundary.
    /// Legacy text-only producers remain opaque, never a fabricated Java exception.
    pub fn into_callback_failure(self) -> CallbackFailure {
        if self.exception.is_normal() {
            CallbackFailure::new(self)
        } else {
            unsafe { CallbackFailure::from_uncaught(self.exception.clone_failure()) }
        }
    }
}

impl From<String> for SystemServerInitTaskError {
    fn from(message: String) -> Self {
        Self { message, exception: Completion::normal(native_future_task_abi::Value::null()) }
    }
}
impl fmt::Display for SystemServerInitTaskError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { f.write_str(&self.message) }
}
impl fmt::Debug for SystemServerInitTaskError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SystemServerInitTaskError").field("message", &self.message)
            .field("original_exception", &!self.exception.is_normal()).finish()
    }
}
impl std::error::Error for SystemServerInitTaskError {}
