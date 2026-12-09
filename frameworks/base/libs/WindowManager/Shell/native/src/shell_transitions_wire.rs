// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IShellTransitions generated AIDL transaction layout.
use binder::{binder_impl::{BorrowedParcel, FIRST_CALL_TRANSACTION, FLAG_ONEWAY}, SpIBinder};
use native_binder_failure_sdk::{self as wire, BinderTransactionFailure};
use native_handler_runtime::CallbackFailure;
use native_remote_transition_client::{RemoteTransition, TransitionFilter};

/// Interface token of IShellTransitions.
pub const DESCRIPTOR: &str = "com.android.wm.shell.transition.IShellTransitions";
/// Explicit AIDL ordinal for registerRemote.
pub const REGISTER_REMOTE: u32 = FIRST_CALL_TRANSACTION + 1;
/// Explicit AIDL ordinal for unregisterRemote.
pub const UNREGISTER_REMOTE: u32 = FIRST_CALL_TRANSACTION + 2;
/// Explicit AIDL ordinal for getShellApplyToken.
pub const GET_SHELL_APPLY_TOKEN: u32 = FIRST_CALL_TRANSACTION + 3;

/// Read a nullable typed object with its original Framework CREATOR.
pub fn read_typed<T>(parcel: &BorrowedParcel<'_>,
    read: impl FnOnce(&BorrowedParcel<'_>) -> Result<T, CallbackFailure>)
    -> Result<Option<T>, CallbackFailure> {
    let present = parcel.read::<i32>()
        .map_err(|status| wire::status_to_callback_failure(status.into()))?;
    (present != 0).then(|| read(parcel)).transpose()
}

/// Original one-way registerRemote and unregisterRemote.
pub fn update_remote(shell: &SpIBinder, remote: &RemoteTransition, filter: Option<&TransitionFilter>)
    -> Result<(), BinderTransactionFailure> {
    let descriptor: Vec<_> = DESCRIPTOR.encode_utf16().collect();
    let code = if filter.is_some() { REGISTER_REMOTE } else { UNREGISTER_REMOTE };
    wire::transact_with_descriptor(shell, &descriptor, code, FLAG_ONEWAY, false, |mut parcel| {
        if let Some(filter) = filter {
            wire::write_int(&mut parcel, 1)?;
            filter.write_to_parcel(&mut parcel)?;
        }
        wire::write_int(&mut parcel, 1)?;
        remote.write_to_parcel(&mut parcel)
    }).map(|_| ())
}

/// Synchronous getShellApplyToken returns Shell's actual SurfaceFlinger apply token.
pub fn get_apply_token(shell: &SpIBinder) -> Result<Option<SpIBinder>, BinderTransactionFailure> {
    let descriptor: Vec<_> = DESCRIPTOR.encode_utf16().collect();
    let reply = wire::transact_with_descriptor(shell, &descriptor, GET_SHELL_APPLY_TOKEN,
        0, true, |_| Ok(()))?;
    let parcel = reply.parcel.as_ref().ok_or_else(|| BinderTransactionFailure {
        failure: native_throwable_sdk::null_pointer_failure(), remote_exception: false,
    })?.borrowed_ref();
    wire::read_exception(parcel)?;
    parcel.read::<Option<SpIBinder>>().map_err(|status| BinderTransactionFailure {
        failure: wire::status_to_callback_failure(status.into()), remote_exception: false,
    })
}
