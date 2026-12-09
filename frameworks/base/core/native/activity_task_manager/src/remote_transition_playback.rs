// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! IRemoteTransition and IRemoteTransitionFinishedCallback on the resident Binder owner.

use super::TransitionInfo;
use binder::binder_impl::{BorrowedParcel, FLAG_ONEWAY};
use binder::{BinderFeatures, SpIBinder, StatusCode};
use native_application_abi::Reference;
use native_binder_constructor_sdk::{new_attached_rooted, BinderImplementation,
    TransactionMetadata};
use native_binder_failure_sdk::{self as wire, BinderTransactionFailure};
use crate::native_display_change_sdk::WindowContainerTransaction;
use native_handler_runtime::CallbackFailure;
use native_surface_control_sdk::Transaction;

const REMOTE: &str = "android.window.IRemoteTransition";
const CALLBACK: &str = "android.window.IRemoteTransitionFinishedCallback";
const START: u32 = 1;
const MERGE: u32 = 2;
const FINISHED: u32 = 1;

type Result<T> = std::result::Result<T, CallbackFailure>;
type TransactionResult = Result<std::result::Result<(), StatusCode>>;

/// One original playback request, retaining its own remote Parcel's surfaces.
#[derive(Clone)]
pub struct AnimationRequest {
    /// Original opaque token identifying the transition to Shell.
    pub token: SpIBinder,
    /// TransitionInfo from WMS, including the real root and child leashes.
    pub info: TransitionInfo,
    /// Transaction delivered by Shell after preparing the animation hierarchy.
    pub start: Transaction,
    /// Only set for mergeAnimation, identifying the currently playing transition.
    pub merge_target: Option<SpIBinder>,
    /// Receives the remote's actual finish result.
    pub finished: SpIBinder,
}

struct AnimationReceiver<F>(F);

impl<F> BinderImplementation for AnimationReceiver<F>
where F: Fn(AnimationRequest) -> Result<()> + Send + Sync + 'static {
    fn on_transact(&self, code: u32, data: &BorrowedParcel<'_>, _reply: &mut BorrowedParcel<'_>) -> TransactionResult {
        if !matches!(code, START | MERGE) { return Ok(Err(StatusCode::UNKNOWN_TRANSACTION)); }
        let token = required(read_binder(data)?)?;
        let info = required(read_typed(data, TransitionInfo::read_from_parcel)?)?;
        let start = required(read_typed(data, Transaction::read_from_parcel)?)?;
        let merge_target = if code == MERGE { Some(required(read_binder(data)?)?) } else { None };
        let finished = required(read_binder(data)?)?;
        wire::enforce_no_data_avail(data)?;
        (self.0)(AnimationRequest { token, info, start, merge_target, finished })?;
        Ok(Ok(()))
    }
}

/// Creates the caller's actual IRemoteTransition Stub with its original code and source lifetime.
pub fn animation_receiver(source: &Reference, class: &'static str,
    receive: impl Fn(AnimationRequest) -> Result<()> + Send + Sync + 'static) -> Result<SpIBinder> {
    new_attached_rooted(AnimationReceiver(receive), BinderFeatures::default(), source, REMOTE, class, &[
        TransactionMetadata { code: START, method_name: "startAnimation",
            trace_name: "AIDL::java::IRemoteTransition::startAnimation::server" },
        TransactionMetadata { code: MERGE, method_name: "mergeAnimation",
            trace_name: "AIDL::java::IRemoteTransition::mergeAnimation::server" },
    ])
}

struct CompletionReceiver<F>(F);

impl<F> BinderImplementation for CompletionReceiver<F>
where F: Fn(Option<WindowContainerTransaction>, Option<Transaction>) -> Result<()> + Send + Sync + 'static {
    fn on_transact(&self, code: u32, data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> TransactionResult {
        if code != FINISHED { return Ok(Err(StatusCode::UNKNOWN_TRANSACTION)); }
        let wct = read_typed(data, WindowContainerTransaction::read_from_parcel)?;
        let surface = read_typed(data, Transaction::read_from_parcel)?;
        wire::enforce_no_data_avail(data)?;
        (self.0)(wct, surface)?;
        wire::write_int(reply, 0)?; // Parcel.writeNoException.
        Ok(Ok(()))
    }
}

/// Original completion Stub owned by Shell's playback or merge request.
pub fn completion_receiver(source: &Reference,
    receive: impl Fn(Option<WindowContainerTransaction>, Option<Transaction>) -> Result<()> + Send + Sync + 'static,
) -> Result<SpIBinder> {
    new_attached_rooted(CompletionReceiver(receive), BinderFeatures::default(), source, CALLBACK,
        "com.android.wm.shell.transition.RemoteTransitionHandler$1", &[
            TransactionMetadata { code: FINISHED, method_name: "onTransitionFinished",
                trace_name: "AIDL::java::IRemoteTransitionFinishedCallback::onTransitionFinished::server" },
        ])
}

/// Original one-way startAnimation or mergeAnimation request. Passing through the real
/// Parcel also gives a local receiver its own Surface wrappers and native Transaction.
pub fn send_animation(peer: &SpIBinder, token: &SpIBinder, info: &TransitionInfo, start: &Transaction,
    merge_target: Option<&SpIBinder>, finished: &SpIBinder) -> std::result::Result<(), BinderTransactionFailure> {
    let descriptor: Vec<u16> = REMOTE.encode_utf16().collect();
    let code = if merge_target.is_some() { MERGE } else { START };
    wire::transact_with_descriptor(peer, &descriptor, code, FLAG_ONEWAY, false, |mut parcel| {
        wire::write_strong_binder(&mut parcel, Some(token))?;
        write_typed(&mut parcel, Some(info), |parcel, info| info.write_to_parcel(parcel, 0))?;
        write_typed(&mut parcel, Some(start), |parcel, start| start.write_to_parcel(parcel, 0))?;
        if let Some(merge_target) = merge_target { wire::write_strong_binder(&mut parcel, Some(merge_target))?; }
        wire::write_strong_binder(&mut parcel, Some(finished))
    }).map(|_| ())
}

/// Original synchronous onTransitionFinished acknowledgement from Shell.
pub fn send_completion(peer: &SpIBinder, wct: Option<&WindowContainerTransaction>,
    surface: Option<&Transaction>) -> std::result::Result<(), BinderTransactionFailure> {
    let descriptor: Vec<u16> = CALLBACK.encode_utf16().collect();
    let reply = wire::transact_with_descriptor(peer, &descriptor, FINISHED, 0, true, |mut parcel| {
        write_typed(&mut parcel, wct, |parcel, wct| wct.write_to_parcel(parcel))?;
        write_typed(&mut parcel, surface, |parcel, surface| surface.write_to_parcel(parcel, 0))
    })?;
    let parcel = reply.parcel.as_ref().ok_or_else(|| BinderTransactionFailure {
        remote_exception: false,
        failure: wire::status_to_callback_failure(StatusCode::BAD_VALUE.into()),
    })?;
    wire::read_exception(parcel.borrowed_ref())
}

fn read_binder(parcel: &BorrowedParcel<'_>) -> Result<Option<SpIBinder>> {
    parcel.read().map_err(|status| wire::status_to_callback_failure(status.into()))
}

fn required<T>(value: Option<T>) -> Result<T> {
    value.ok_or_else(native_throwable_sdk::null_pointer_failure)
}

fn read_typed<T>(parcel: &BorrowedParcel<'_>, read: impl FnOnce(&BorrowedParcel<'_>) -> Result<T>) -> Result<Option<T>> {
    let present: i32 = parcel.read().map_err(|status| wire::status_to_callback_failure(status.into()))?;
    (present != 0).then(|| read(parcel)).transpose()
}

fn write_typed<T>(parcel: &mut BorrowedParcel<'_>, value: Option<&T>,
    write: impl FnOnce(&mut BorrowedParcel<'_>, &T) -> Result<()>) -> Result<()> {
    wire::write_int(parcel, i32::from(value.is_some()))?;
    if let Some(value) = value { write(parcel, value)?; }
    Ok(())
}
