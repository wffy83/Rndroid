// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original execution rejection and transferred Thread/Callable failure.
#[cfg(native_framework_libcore)]
use crate::native_thread_pool_executor_abi;
use native_thread_pool_executor_abi as abi;
use abi::UncaughtFailure;

pub struct ExecuteError(pub(super) abi::Outcome);
impl ExecuteError {
    /// Transfers an available original failure without changing the rejection category.
    pub fn into_callback_failure(self) -> Option<native_handler_runtime::CallbackFailure> {
        self.into_uncaught().map(|error| unsafe {
            native_handler_runtime::CallbackFailure::from_uncaught(error)
        })
    }

    pub fn is_rejected(&self) -> bool {
        matches!(self.0, abi::Outcome::Rejected)
    }
    pub fn into_uncaught(mut self) -> Option<UncaughtFailure> {
        match std::mem::replace(&mut self.0, abi::Outcome::Accepted) {
            abi::Outcome::Thrown(error) => Some(error),
            _ => None,
        }
    }
}
impl std::fmt::Debug for ExecuteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.is_rejected() {
            "Rejected"
        } else {
            "OriginalThreadPoolFailure"
        })
    }
}
impl std::fmt::Display for ExecuteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.0 {
            abi::Outcome::Thrown(error) =>
                unsafe { super::write_uncaught_description(error, f) }
                    .unwrap_or_else(|| f.write_str("Original ThreadPoolExecutor failure: description unavailable")),
            // Full AbortPolicy text is not implemented by the current unbounded fixed pool.
            abi::Outcome::Rejected => f.write_str("ThreadPoolExecutor rejected task"),
            abi::Outcome::Accepted => unreachable!("consumed executor error"),
        }
    }
}
impl Drop for ExecuteError {
    fn drop(&mut self) {
        if let abi::Outcome::Thrown(error) = &self.0 {
            if !error.error.payload.is_null() {
                unsafe {
                    error.error.destroy.expect("original error owner")(error.error.payload);
                }
            }
        }
    }
}
