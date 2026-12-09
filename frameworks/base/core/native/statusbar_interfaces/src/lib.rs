// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original com.android.internal.statusbar Binder contracts.
//! Session membership and StatusBar state remain in StatusBarManagerService, not here.
pub mod session_listener;
pub mod service;
pub mod status_bar;
mod registration;
mod registration_sdk;

/// Same checked-Remote/original-failure carrier already used by the Framework biometric
/// protocol; reexporting its representation introduces no alternate failure or state owner.
pub use crate::native_biometric_interfaces::CallFailure;

use binder::binder_impl::BorrowedParcel;
use binder::StatusCode;
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::Transaction;
use native_handler_runtime::CallbackFailure;

pub(in crate::native_statusbar_interfaces) fn recover(dispatch: &mut Transaction, original: CallbackFailure,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let result = unsafe { native_binder_failure_sdk::recover_callback_failure(
        dispatch.platform_session(), original, reply) };
    match result {
        Ok(Ok(())) => { dispatch.finish(data, reply); Ok(()) },
        Ok(Err(status)) => Err(status),
        Err(original) => std::panic::panic_any(original),
    }
}
