// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Registration results and metadata for the original StatsManager API.
use native_binder_failure_sdk::BinderFailure;
use native_handler_runtime::CallbackFailure;

#[derive(Debug)]
pub struct CallFailure { pub status: BinderFailure, pub request_size: Option<i32>,
    pub(super) original: Option<CallbackFailure> }
impl std::fmt::Display for CallFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.original { Some(original) => original.fmt(f), None => self.status.fmt(f) }
    }
}
impl std::error::Error for CallFailure {}
#[derive(Debug)]
pub enum Error { Call(CallFailure), Registration(CallFailure), Unregistration }
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Call(cause) => cause.fmt(f),
            Self::Registration(_) => f.write_str("Unable to register pull callback"),
            Self::Unregistration => f.write_str("Unable to unregister pull atom callback"),
        }
    }
}
impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self { Self::Call(cause) | Self::Registration(cause) => Some(cause),
            Self::Unregistration => None }
    }
}
pub type Result<T> = std::result::Result<T, Error>;
impl Error {
    /// Adopts the same original registration Throwable/error, including its
    /// fields, cause, printer and code/source lifetime. Opaque legacy failures
    /// remain explicitly opaque; no class is inferred from scalar Status.
    pub fn into_callback_failure(self) -> CallbackFailure {
        match self {
            Self::Call(CallFailure { original: Some(original), .. })
            | Self::Registration(CallFailure { original: Some(original), .. }) => original,
            other => CallbackFailure::new(other),
        }
    }
}

pub struct PullAtomMetadata {
    pub cooldown_ms: i64,
    pub timeout_ms: i64,
    pub additive_fields: Option<Vec<i32>>,
}
impl Default for PullAtomMetadata {
    fn default() -> Self { Self { cooldown_ms: 1000, timeout_ms: 1500, additive_fields: None } }
}
