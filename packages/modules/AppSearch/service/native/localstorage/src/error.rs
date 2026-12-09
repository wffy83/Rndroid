// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AppSearchImpl's checked exception remains typed until Service conversion.
//! An original non-AppSearch Throwable/native completion is not relabelled.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_framework::native_app_search_manager::{exception::AppSearchException, model::AppSearchResult};
use native_handler_runtime::CallbackFailure;

/// Original checked AppSearch exception or a failure thrown by another owner.
#[derive(Clone)]
pub enum Error {
    /// Same constructor-issued result code and exception allocation.
    AppSearch(AppSearchException),
    /// Original foreign completion, including an opaque Native boundary failure.
    Other(CallbackFailure),
}
/// The original backend's fallible operation result.
pub type Result<T> = std::result::Result<T, Error>;
impl From<CallbackFailure> for Error { fn from(value: CallbackFailure) -> Self { Self::Other(value) } }
impl Error {
    /// Construct the actual checked exception, preserving failed construction.
    pub fn app_search(code: i32, message: Option<&[u16]>) -> Self {
        match AppSearchException::new(code, message, None) {
            Ok(error) => Self::AppSearch(error), Err(error) => Self::Other(error),
        }
    }
    /// Original class-specific result-code query, without class-name inference.
    pub fn result_code(&self) -> Option<i32> {
        match self { Self::AppSearch(error) => Some(error.result_code()), Self::Other(_) => None }
    }
    /// Original Service throwableToFailedResult, including logging and the
    /// same checked subclass after erasure. Typed and erased producers take
    /// the same Framework class path instead of bypassing NOT_FOUND/WARN.
    pub fn to_result<T>(&self) -> std::result::Result<AppSearchResult<T>, CallbackFailure> {
        native_framework::native_app_search_manager::session::throwable_to_result(&self.failure())
    }
    /// Same exception/readout root for the original logging/uncaught boundary.
    pub fn failure(&self) -> CallbackFailure {
        let error = match self { Self::Other(error) => return error.clone(),
            Self::AppSearch(error) => error.exceptional() };
        let cause = error.retained_cause();
        unsafe { CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
            error: native_thread_abi::Failure { payload: cause.context,
                destroy: cause.release, describe: cause.describe },
            thread_death: cause.readout.operations.thread_death,
            print_stack: cause.print_stack, readout: cause.readout,
        }) }
    }
}
pub(crate) fn invalid_argument(message: &str) -> Error {
    native_throwable_sdk::illegal_argument_message(Some(&message.to_utf16_vec())).into()
}
pub(crate) fn illegal_state(message: &str) -> Error {
    native_throwable_sdk::illegal_state_message(Some(&message.to_utf16_vec())).into()
}
