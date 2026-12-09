// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Ownership and classification of the original exceptions produced by FutureTask.get.
use native_future_task_abi::{GetOutcome, TimedGetOutcome, UncaughtFailure, Value};

enum GetErrorKind { Interrupted, Execution, Cancelled, Timeout, NullUnit, ConstructionFailure }
pub struct GetError { failure: Option<UncaughtFailure>, kind: GetErrorKind }
impl GetError {
    pub fn is_interrupted(&self) -> bool { matches!(self.kind, GetErrorKind::Interrupted) }
    pub fn is_execution(&self) -> bool { matches!(self.kind, GetErrorKind::Execution) }
    pub fn is_cancelled(&self) -> bool { matches!(self.kind, GetErrorKind::Cancelled) }
    pub fn is_timeout(&self) -> bool { matches!(self.kind, GetErrorKind::Timeout) }
    pub fn into_uncaught(mut self) -> UncaughtFailure { self.failure.take().unwrap() }
    pub fn into_callback_failure(self) -> native_handler_runtime::CallbackFailure {
        unsafe { native_handler_runtime::CallbackFailure::from_uncaught(self.into_uncaught()) }
    }
}
impl Drop for GetError {
    fn drop(&mut self) {
        if let Some(failure) = self.failure.take() { unsafe {
            failure.error.destroy.expect("original get exception release")(failure.error.payload);
        } }
    }
}

pub(super) fn get_result(outcome: GetOutcome) -> Result<Value, GetError> {
    match outcome {
        GetOutcome::Completed(value) => Ok(value),
        GetOutcome::Interrupted(failure) => Err(GetError { failure: Some(failure),
            kind: GetErrorKind::Interrupted }),
        GetOutcome::Execution(failure) => Err(GetError { failure: Some(failure),
            kind: GetErrorKind::Execution }),
        GetOutcome::Cancelled(failure) => Err(GetError { failure: Some(failure),
            kind: GetErrorKind::Cancelled }),
        GetOutcome::ConstructionFailure(failure) => Err(GetError { failure: Some(failure),
            kind: GetErrorKind::ConstructionFailure }),
    }
}

pub(super) fn timed_result(outcome: TimedGetOutcome) -> Result<Value, GetError> {
    match outcome {
        TimedGetOutcome::Reported(outcome) => get_result(outcome),
        TimedGetOutcome::Timeout(failure) => Err(GetError { failure: Some(failure),
            kind: GetErrorKind::Timeout }),
        TimedGetOutcome::NullUnit(failure) => Err(GetError { failure: Some(failure),
            kind: GetErrorKind::NullUnit }),
    }
}
