// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original com.android.server.biometrics service package. The real sensor authority
//! remains in services; Framework clients/Parcelable values are shared Frame dependencies.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
pub mod service;
pub mod auth_service;
mod sensor;
mod strength_controller;
mod invalidation_tracker;
mod settings_observer;

use native_framework::native_handler_runtime::CallbackFailure;

pub(in crate::biometric_service) fn log(priority: i32, tag: &str, message: &str) -> Result<(), CallbackFailure> {
    let tag = tag.to_utf16_vec();
    let message = message.to_utf16_vec();
    let write = match priority {
        3 => native_framework::native_log_output::debug_nullable,
        5 => native_framework::native_log_output::warning_nullable,
        6 => native_framework::native_log_output::error_nullable,
        _ => unreachable!("selected original BiometricService log severities"),
    };
    write(3, Some(&tag), Some(&message)).map(|_| ())
}
pub(in crate::biometric_service) fn argument(message: &str) -> CallbackFailure {
    native_framework::native_throwable_sdk::illegal_argument_message(Some(
        &message.to_utf16_vec()))
}
pub(in crate::biometric_service) fn illegal_state(message: &str) -> CallbackFailure {
    native_framework::native_throwable_sdk::illegal_state_message(Some(
        &message.to_utf16_vec()))
}
