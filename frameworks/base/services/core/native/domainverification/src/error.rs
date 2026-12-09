// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Domain-local propagation of existing native diagnostics and original Core matching failures.
use native_framework::native_handler_runtime::CallbackFailure;

#[derive(Debug)]
pub enum DomainVerificationError {
    Existing(String),
    Original(CallbackFailure),
}
impl From<String> for DomainVerificationError {
    fn from(value: String) -> Self { Self::Existing(value) }
}
impl From<CallbackFailure> for DomainVerificationError {
    fn from(value: CallbackFailure) -> Self { Self::Original(value) }
}
impl std::fmt::Display for DomainVerificationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::Existing(value) => value.fmt(f), Self::Original(value) => value.fmt(f) }
    }
}
impl std::error::Error for DomainVerificationError {}
