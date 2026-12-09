// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AsyncTask failure after original executor admission.
use native_handler_runtime::CallbackFailure;
use std::fmt;

pub use native_handler_runtime::{Executor, ExecutorError, ExecutorTask};
pub use super::exception::ExecutorException;

/// Failure returned when the process executor can no longer accept a task.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AsyncTaskExecutorError {
    /// The original pool rejected the submission.
    ShuttingDown,
    /// Original constructor/start/submission exception, not a rejection or diagnostic string.
    Thrown(ExecutorException),
}

impl fmt::Display for AsyncTaskExecutorError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ShuttingDown => formatter.write_str("AsyncTask executor is shutting down"),
            Self::Thrown(error) => std::fmt::Display::fmt(error, formatter),
        }
    }
}

impl std::error::Error for AsyncTaskExecutorError {}

impl From<AsyncTaskExecutorError> for ExecutorError {
    fn from(error: AsyncTaskExecutorError) -> Self {
        match error {
            AsyncTaskExecutorError::Thrown(error) => Self::from_callback_failure(unsafe {
                CallbackFailure::from_uncaught(error.into_uncaught())
            }),
            error => Self::rejected(error.to_string()),
        }
    }
}
