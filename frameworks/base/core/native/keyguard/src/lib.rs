// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Framework Keyguard Binder contracts, with same-object local calls.

#[cfg(not(native_framework_libcore))]
extern crate self as native_keyguard_client;

mod service;
mod state_callback;
mod drawn_callback;
mod exit_callback;
mod window_exit_result;
mod locked_state_listener;
pub use service::{from_binder as service_from_binder, BnKeyguardService, IKeyguardService};
pub use state_callback::{from_binder as state_callback_from_binder,
    BnKeyguardStateCallback, IKeyguardStateCallback};
pub use drawn_callback::{from_binder as drawn_callback_from_binder,
    BnKeyguardDrawnCallback, IKeyguardDrawnCallback};
pub use exit_callback::{from_binder as exit_callback_from_binder,
    BnKeyguardExitCallback, IKeyguardExitCallback};
pub use window_exit_result::{from_binder as window_exit_result_from_binder,
    BnOnKeyguardExitResult, IOnKeyguardExitResult};
pub use locked_state_listener::{from_binder as locked_state_listener_from_binder,
    BnKeyguardLockedStateListener, IKeyguardLockedStateListener};

use binder::binder_impl::BorrowedParcel;
use binder::StatusCode;
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::Transaction;
use native_handler_runtime::CallbackFailure;

/// An original failed AIDL call. RemoteException catch membership is supplied
/// by the actual transport; diagnostic text never supplies this fact.
pub struct KeyguardCallFailure {
    /// Same owned original Throwable / Native failure, not a copied Status.
    pub failure: CallbackFailure,
    /// Original checked RemoteException, distinct from a Runtime/Error failure.
    pub remote_exception: bool,
}
impl KeyguardCallFailure {
    /// Local invocation preserves this original object's declared catch category.
    pub fn local(failure: CallbackFailure) -> Self {
        let remote_exception = native_binder_death::is_remote_callback_failure(&failure);
        Self { failure, remote_exception }
    }
}
impl From<native_binder_failure_sdk::BinderTransactionFailure> for KeyguardCallFailure {
    fn from(error: native_binder_failure_sdk::BinderTransactionFailure) -> Self {
        Self { failure: error.failure, remote_exception: error.remote_exception }
    }
}

fn recover_failure(dispatch: &mut Transaction, failure: CallbackFailure,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    // This borrows the existing thread-affine scope; the failure SDK transfers its
    // original owned capsule to the same Frame owner and creates no second session.
    let result = unsafe { native_binder_failure_sdk::recover_callback_failure(
        dispatch.platform_session(), failure, reply) };
    match result {
        Ok(Ok(())) => { dispatch.finish(data, reply); Ok(()) },
        Ok(Err(status)) => Err(status),
        // The ordinary local IInterface call above returns Result directly. A direct,
        // non-ingress invocation of the protected Stub body likewise throws its same
        // original failure rather than turning it into a fabricated wire Status.
        Err(original) => std::panic::panic_any(original),
    }
}
