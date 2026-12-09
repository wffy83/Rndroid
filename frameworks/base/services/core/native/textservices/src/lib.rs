// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original TSMS constructor, publication and per-user metadata/settings lifecycle.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod binder_service;
mod data;
pub mod internal;
mod lifecycle;
mod locale_utils;
mod service;
pub use lifecycle::Lifecycle;
use native_framework::native_handler_runtime::CallbackFailure;
use std::sync::{Mutex, MutexGuard};
type Result<T> = std::result::Result<T, CallbackFailure>;
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
fn null() -> CallbackFailure {
    native_framework::native_throwable_sdk::null_pointer_failure()
}
fn warn(message: &str) -> Result<()> {
    native_framework::native_log_output::warning_nullable(
        native_framework::native_log_output::SYSTEM,
        Some(
            &"TextServicesManagerService"
                .to_utf16_vec(),
        ),
        Some(&message.to_utf16_vec()),
    )
    .map(|_| ())
}
fn warn_cause(message: &str, original: &CallbackFailure) -> Result<()> {
    let readout = native_framework::native_throwable_sdk::borrowed_readout(original)
        .ok_or_else(|| original.clone())?;
    let tag = "TextServicesManagerService".to_utf16_vec();
    let message = message.to_utf16_vec();
    let mut written = -1;
    // Original Slog.w formats msg + '\n' + getStackTraceString completely
    // before its single SYSTEM record. No printlns/streaming or partial write.
    let failure = unsafe {
        native_framework::native_log_output::native_slog_sdk_warning_cause(
            tag.as_ptr(),
            tag.len(),
            message.as_ptr(),
            message.len(),
            readout,
            &mut written,
        )
    };
    if failure.is_null() {
        Ok(())
    } else {
        Err(unsafe { CallbackFailure::from_owned_handle(failure) })
    }
}
