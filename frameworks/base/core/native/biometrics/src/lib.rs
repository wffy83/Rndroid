// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Framework biometric Binder contracts and Parcelable value owners.
//! Sensor/service authority remains in the original services packages. These contracts
//! carry the same local Binder objects or the original remote transaction, never a registry.
pub mod properties;
pub mod fingerprint;
pub mod authenticators_callback;
pub mod state_listener;
pub mod fingerprint_service;
pub mod authenticator;
pub mod biometric_service;
pub mod context_listener;
pub mod udfps_refresh_rate_callback;
pub mod invalidation_callback;
pub mod lockout_reset_callback;
pub mod auth_service;

use binder::binder_impl::BorrowedParcel;
use binder::StatusCode;
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::Transaction;
use native_handler_runtime::CallbackFailure;

/// Original checked RemoteException membership supplied by its actual producer.
pub struct CallFailure {
    /// Same owned original failure, including local unchecked failures.
    pub original: CallbackFailure,
    /// Whether the original AIDL call threw its checked RemoteException.
    pub remote_exception: bool,
}
impl CallFailure {
    /// Local interface invocation does not classify an error from its text or wire code.
    pub fn local(original: CallbackFailure) -> Self {
        let remote_exception = native_binder_death::is_remote_callback_failure(&original);
        Self { original, remote_exception }
    }
}
impl From<native_binder_failure_sdk::BinderTransactionFailure> for CallFailure {
    fn from(error: native_binder_failure_sdk::BinderTransactionFailure) -> Self {
        Self { original: error.failure, remote_exception: error.remote_exception }
    }
}

pub(in crate::native_biometric_interfaces) fn recover(dispatch: &mut Transaction, original: CallbackFailure,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let result = unsafe { native_binder_failure_sdk::recover_callback_failure(
        dispatch.platform_session(), original, reply) };
    match result {
        Ok(Ok(())) => { dispatch.finish(data, reply); Ok(()) },
        Ok(Err(status)) => Err(status),
        Err(original) => std::panic::panic_any(original),
    }
}
