// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IImeTracker wire. The Binder receiver is the original services.jar
//! ImeTrackerService, not a second manager or a Framework tracking authority.
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::{Binder, BorrowedParcel, FIRST_CALL_TRANSACTION, FLAG_ONEWAY,
    Proxy, TransactionCode};
use binder::{declare_binder_interface, Interface, SpIBinder, Strong, StatusCode};
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_handler_runtime::CallbackFailure;
use crate::native_ime_tracker_token::Token;
use std::sync::Arc;

/// Original IImeTracker Binder interface descriptor.
pub const DESCRIPTOR: &str = "com.android.internal.inputmethod.IImeTracker";
const REQUEST_SHOW: TransactionCode = FIRST_CALL_TRANSACTION;
const REQUEST_HIDE: TransactionCode = FIRST_CALL_TRANSACTION + 1;
const PROGRESS: TransactionCode = FIRST_CALL_TRANSACTION + 2;
const FAILED: TransactionCode = FIRST_CALL_TRANSACTION + 3;
const CANCELLED: TransactionCode = FIRST_CALL_TRANSACTION + 4;
const SHOWN: TransactionCode = FIRST_CALL_TRANSACTION + 5;
const HIDDEN: TransactionCode = FIRST_CALL_TRANSACTION + 6;

/// Methods consumed by the original ImeTracker.LOGGER. Untouched test-only
/// hasPendingImeVisibilityRequests is not substituted with a successful default.
pub trait IImeTracker: Interface {
    /// Registers the original show request and returns its service-created token.
    fn on_request_show(&self, tag: Option<&[u16]>, uid: i32, origin: i32, reason: i32)
        -> Result<Option<Arc<Token>>, CallbackFailure>;
    /// Registers the original hide request and returns its service-created token.
    fn on_request_hide(&self, tag: Option<&[u16]>, uid: i32, origin: i32, reason: i32)
        -> Result<Option<Arc<Token>>, CallbackFailure>;
    /// Reports the reached phase against the same request's Binder token.
    fn on_progress(&self, token: Option<SpIBinder>, phase: i32) -> Result<(), CallbackFailure>;
    /// Reports failure at the supplied phase without replacing the original token.
    fn on_failed(&self, token: Option<&Token>, phase: i32) -> Result<(), CallbackFailure>;
    /// Reports cancellation at the supplied phase for the original request.
    fn on_cancelled(&self, token: Option<&Token>, phase: i32) -> Result<(), CallbackFailure>;
    /// Reports successful completion of the original show request.
    fn on_shown(&self, token: Option<&Token>) -> Result<(), CallbackFailure>;
    /// Reports successful completion of the original hide request.
    fn on_hidden(&self, token: Option<&Token>) -> Result<(), CallbackFailure>;
}
declare_binder_interface! {
    IImeTracker[DESCRIPTOR] {
        native: BnImeTracker(on_transact), proxy: BpImeTracker {},
        stability: binder::binder_impl::Stability::default(),
        framework_binder_dispatch: configure,
    }
}
impl IImeTracker for Binder<BnImeTracker> {
    fn on_request_show(&self, tag: Option<&[u16]>, uid: i32, origin: i32, reason: i32)
        -> Result<Option<Arc<Token>>, CallbackFailure> { self.0.on_request_show(tag, uid, origin, reason) }
    fn on_request_hide(&self, tag: Option<&[u16]>, uid: i32, origin: i32, reason: i32)
        -> Result<Option<Arc<Token>>, CallbackFailure> { self.0.on_request_hide(tag, uid, origin, reason) }
    fn on_progress(&self, token: Option<SpIBinder>, phase: i32) -> Result<(), CallbackFailure> {
        self.0.on_progress(token, phase)
    }
    fn on_failed(&self, token: Option<&Token>, phase: i32) -> Result<(), CallbackFailure> {
        self.0.on_failed(token, phase)
    }
    fn on_cancelled(&self, token: Option<&Token>, phase: i32) -> Result<(), CallbackFailure> {
        self.0.on_cancelled(token, phase)
    }
    fn on_shown(&self, token: Option<&Token>) -> Result<(), CallbackFailure> { self.0.on_shown(token) }
    fn on_hidden(&self, token: Option<&Token>) -> Result<(), CallbackFailure> { self.0.on_hidden(token) }
}
impl BpImeTracker {
    fn request(&self, code: TransactionCode, tag: Option<&[u16]>, uid: i32, origin: i32, reason: i32)
        -> Result<Option<Arc<Token>>, CallbackFailure> {
        let reply = native_binder_death::proxy::transact_with_descriptor_typed(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), code, 0, true, |mut data| {
                native_binder_death::proxy::write_string16(&mut data, tag)?;
                native_binder_death::proxy::write_int(&mut data, uid)?;
                native_binder_death::proxy::write_int(&mut data, origin)?;
                native_binder_death::proxy::write_int(&mut data, reason)
            }).map_err(native_binder_failure_sdk::status_to_callback_failure)?
            .parcel.expect("original synchronous IImeTracker request reply");
        let reply = reply.borrowed_ref();
        crate::native_parcel_owner::read_original_sync_exception(reply)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        crate::native_ime_tracker_token::read_typed(reply)
    }
    fn token_oneway(&self, code: TransactionCode, token: Option<&Token>, phase: Option<i32>)
        -> Result<(), CallbackFailure> {
        let result = native_binder_death::proxy::transact_with_descriptor_typed(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), code, FLAG_ONEWAY, false, |mut data| {
                crate::native_ime_tracker_token::write_typed(&mut data, token)?;
                if let Some(phase) = phase { native_binder_death::proxy::write_int(&mut data, phase)?; }
                Ok(())
            }).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        drop(result);
        Ok(())
    }
}
impl IImeTracker for BpImeTracker {
    fn on_request_show(&self, tag: Option<&[u16]>, uid: i32, origin: i32, reason: i32)
        -> Result<Option<Arc<Token>>, CallbackFailure> { self.request(REQUEST_SHOW, tag, uid, origin, reason) }
    fn on_request_hide(&self, tag: Option<&[u16]>, uid: i32, origin: i32, reason: i32)
        -> Result<Option<Arc<Token>>, CallbackFailure> { self.request(REQUEST_HIDE, tag, uid, origin, reason) }
    fn on_progress(&self, token: Option<SpIBinder>, phase: i32) -> Result<(), CallbackFailure> {
        let result = native_binder_death::proxy::transact_with_descriptor_typed(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), PROGRESS, FLAG_ONEWAY, false, |mut data| {
                native_binder_death::proxy::write_strong_binder(&mut data, token.as_ref())?;
                native_binder_death::proxy::write_int(&mut data, phase)
            }).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        drop(result);
        Ok(())
    }
    fn on_failed(&self, token: Option<&Token>, phase: i32) -> Result<(), CallbackFailure> {
        self.token_oneway(FAILED, token, Some(phase))
    }
    fn on_cancelled(&self, token: Option<&Token>, phase: i32) -> Result<(), CallbackFailure> {
        self.token_oneway(CANCELLED, token, Some(phase))
    }
    fn on_shown(&self, token: Option<&Token>) -> Result<(), CallbackFailure> {
        self.token_oneway(SHOWN, token, None)
    }
    fn on_hidden(&self, token: Option<&Token>) -> Result<(), CallbackFailure> {
        self.token_oneway(HIDDEN, token, None)
    }
}
/// Restores the same local interface, or wraps the supplied remote Binder proxy.
pub fn from_binder(binder: SpIBinder) -> binder::Result<Strong<dyn IImeTracker>> {
    if !binder.is_remote() {
        if let Ok(local) = binder.clone().into_interface::<dyn IImeTracker>() { return Ok(local); }
    }
    Ok(Strong::new(Box::new(BpImeTracker::from_binder(binder)?)))
}
fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    let (method_name, trace_name) = match code {
        REQUEST_SHOW => ("onRequestShow", "AIDL::java::IImeTracker::onRequestShow::server"),
        REQUEST_HIDE => ("onRequestHide", "AIDL::java::IImeTracker::onRequestHide::server"),
        PROGRESS => ("onProgress", "AIDL::java::IImeTracker::onProgress::server"),
        FAILED => ("onFailed", "AIDL::java::IImeTracker::onFailed::server"),
        CANCELLED => ("onCancelled", "AIDL::java::IImeTracker::onCancelled::server"),
        SHOWN => ("onShown", "AIDL::java::IImeTracker::onShown::server"),
        HIDDEN => ("onHidden", "AIDL::java::IImeTracker::onHidden::server"),
        _ => return None,
    };
    Some(Endpoint { binder_class: "com.android.server.inputmethod.ImeTrackerService",
        method_name, transaction_code: code as i32, trace_name: Some(trace_name) })
}
fn on_transact(service: &dyn IImeTracker, code: TransactionCode, data: &BorrowedParcel<'_>,
    reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let Some(endpoint) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut dispatch = Transaction::enter(endpoint)?;
    let result = (|| {
        match code {
            REQUEST_SHOW | REQUEST_HIDE => {
                let tag = native_binder_death::proxy::read_string16(data);
                let uid = native_binder_death::proxy::read_int(data);
                let origin = native_binder_death::proxy::read_int(data);
                let reason = native_binder_death::proxy::read_int(data);
                crate::native_parcel_owner::enforce_no_data_avail(data)?;
                let token = if code == REQUEST_SHOW { service.on_request_show(tag.as_deref(), uid, origin, reason)? }
                    else { service.on_request_hide(tag.as_deref(), uid, origin, reason)? };
                native_binder_death::proxy::write_int(reply, 0)
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                crate::native_ime_tracker_token::write_typed(reply, token.as_deref())
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)
            },
            PROGRESS => {
                let binder = native_binder_death::proxy::read_strong_binder(data);
                let phase = native_binder_death::proxy::read_int(data);
                crate::native_parcel_owner::enforce_no_data_avail(data)?;
                service.on_progress(binder, phase)
            },
            FAILED | CANCELLED => {
                let token = crate::native_ime_tracker_token::read_typed(data)?;
                let phase = native_binder_death::proxy::read_int(data);
                crate::native_parcel_owner::enforce_no_data_avail(data)?;
                if code == FAILED { service.on_failed(token.as_deref(), phase) }
                else { service.on_cancelled(token.as_deref(), phase) }
            },
            SHOWN | HIDDEN => {
                let token = crate::native_ime_tracker_token::read_typed(data)?;
                crate::native_parcel_owner::enforce_no_data_avail(data)?;
                if code == SHOWN { service.on_shown(token.as_deref()) }
                else { service.on_hidden(token.as_deref()) }
            },
            _ => unreachable!("selected original IImeTracker transaction"),
        }
    })();
    match result {
        Ok(()) => { dispatch.finish(data, reply); Ok(()) },
        Err(failure) => {
            let remote = native_binder_death::is_remote_callback_failure(&failure);
            let original = native_binder_failure_sdk::callback_failure_local_exception(failure.clone());
            match dispatch.report_original_oneway_exception(&original, remote) {
                Some(true) => { dispatch.finish(data, reply); return Ok(()); },
                Some(false) => return Err(StatusCode::UNKNOWN_TRANSACTION),
                None => {},
            }
            recover_failure(&mut dispatch, failure, data, reply)
        },
    }
}
#[cfg(target_os = "android")]
fn recover_failure(dispatch: &mut Transaction, failure: CallbackFailure,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    use crate::native_framework_binder_dispatch_owner::{self as recovery, OriginalSyncReply};
    let outcome = unsafe { recovery::recover_original_sync_failure(dispatch.platform_session(), failure, reply) };
    let outcome = match outcome { Ok(outcome) => Ok(outcome), Err(failure) => unsafe {
        recovery::escape_original_sync_failure(dispatch.platform_session(), failure)
    } };
    match outcome {
        Ok(OriginalSyncReply::Written) => { dispatch.finish(data, reply); Ok(()) },
        Ok(OriginalSyncReply::Escaped(status)) => Err(status),
        Err(_) => Err(StatusCode::INVALID_OPERATION),
    }
}
#[cfg(not(target_os = "android"))]
fn recover_failure(dispatch: &mut Transaction, failure: CallbackFailure,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let result = dispatch.recover_service_failure(
        &native_binder_failure_sdk::callback_failure_to_status(failure), reply);
    if result.is_ok() { dispatch.finish(data, reply); }
    result
}
fn configure(class: binder::binder_impl::InterfaceClass) {
    // Invoked by the same original NDK class through the C++ pre-header transaction hook.
    // ABI-INTEROP: AIBinder_Class_define
    extern "C" fn before_header(code: u32, _: *const std::ffi::c_void, _: *mut std::ffi::c_void,
        flags: u32, _: *mut std::ffi::c_void) -> *mut std::ffi::c_void {
        endpoint(code).map_or(std::ptr::null_mut(), |endpoint|
            native_framework_binder_dispatch_client::preopen(endpoint, flags))
    }
    native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
}
