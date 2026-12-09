// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IInputMethodClient trace-state callback wire, shared by the real
//! IMM member and IMMS callers. The original state remains in ImeTracing.
#[cfg(native_framework_libcore)]
use crate::{native_binder_failure_sdk, native_binder_death};
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::{Binder, BorrowedParcel, FIRST_CALL_TRANSACTION, FLAG_ONEWAY,
    Proxy, TransactionCode};
use binder::{declare_binder_interface, Interface, SpIBinder, StatusCode, Strong};
use native_handler_runtime::CallbackFailure;
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use crate::native_input_bind_result::InputBindResult;
use std::sync::Arc;

/// Original IInputMethodClient descriptor.
pub const DESCRIPTOR: &str = "com.android.internal.inputmethod.IInputMethodClient";
const SET_IME_TRACE_ENABLED: TransactionCode = FIRST_CALL_TRANSACTION + 9;
const SET_ACTIVE: TransactionCode = FIRST_CALL_TRANSACTION + 4;
const SET_INTERACTIVE: TransactionCode = FIRST_CALL_TRANSACTION + 5;
const ON_UNBIND_METHOD: TransactionCode = FIRST_CALL_TRANSACTION + 2;
const ON_BIND_METHOD: TransactionCode = FIRST_CALL_TRANSACTION;
const REPORT_FULLSCREEN_MODE: TransactionCode = FIRST_CALL_TRANSACTION + 7;

/// Only methods with their actual consumer are exposed, never default callbacks.
pub trait IInputMethodClient: Interface {
    /// Original reportFullscreenMode posts the Boolean to the same asynchronous IMM H.
    fn report_fullscreen_mode(&self, fullscreen: bool) -> Result<(), CallbackFailure>;
    /// Original onBindMethod typed nullable value, synchronously local or oneway remote.
    fn on_bind_method(&self, result: Option<Arc<InputBindResult>>) -> Result<(), CallbackFailure>;
    /// Original Binder.isProxy(IInterface), independent of Binder.isRemote().
    fn is_proxy(&self) -> bool;
    /// Original onUnbindMethod posts sequence/reason to the same asynchronous H.
    fn on_unbind_method(&self, sequence: i32, reason: i32) -> Result<(), CallbackFailure>;
    /// Same original mClient posts MSG_SET_ACTIVE to its asynchronous H.
    fn set_active(&self, active: bool, fullscreen: bool) -> Result<(), CallbackFailure>;
    /// Same original mClient posts MSG_SET_INTERACTIVE to its asynchronous H.
    fn set_interactive(&self, interactive: bool, fullscreen: bool) -> Result<(), CallbackFailure>;
    /// Original setImeTraceEnabled is synchronous locally and oneway remotely.
    fn set_ime_trace_enabled(&self, enabled: bool) -> Result<(), CallbackFailure>;
}
declare_binder_interface! {
    IInputMethodClient[DESCRIPTOR] {
        native: BnInputMethodClient(on_transact), proxy: BpInputMethodClient {},
        stability: binder::binder_impl::Stability::default(),
        framework_binder_dispatch: configure,
    }
}
impl IInputMethodClient for Binder<BnInputMethodClient> {
    fn report_fullscreen_mode(&self, fullscreen: bool) -> Result<(), CallbackFailure> {
        self.0.report_fullscreen_mode(fullscreen)
    }
    fn on_bind_method(&self, result: Option<Arc<InputBindResult>>) -> Result<(), CallbackFailure> {
        self.0.on_bind_method(result)
    }
    fn is_proxy(&self) -> bool { false }
    fn on_unbind_method(&self, sequence: i32, reason: i32) -> Result<(), CallbackFailure> {
        self.0.on_unbind_method(sequence, reason)
    }
    fn set_active(&self, active: bool, fullscreen: bool) -> Result<(), CallbackFailure> {
        self.0.set_active(active, fullscreen)
    }
    fn set_interactive(&self, interactive: bool, fullscreen: bool) -> Result<(), CallbackFailure> {
        self.0.set_interactive(interactive, fullscreen)
    }
    fn set_ime_trace_enabled(&self, enabled: bool) -> Result<(), CallbackFailure> {
        self.0.set_ime_trace_enabled(enabled)
    }
}
impl IInputMethodClient for BpInputMethodClient {
    fn report_fullscreen_mode(&self, fullscreen: bool) -> Result<(), CallbackFailure> {
        let result = native_binder_death::proxy::transact_with_descriptor_typed(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), REPORT_FULLSCREEN_MODE, FLAG_ONEWAY, false,
            |mut request| native_binder_death::proxy::write_int(&mut request, i32::from(fullscreen)))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        drop(result);
        Ok(())
    }
    fn on_bind_method(&self, result: Option<Arc<InputBindResult>>) -> Result<(), CallbackFailure> {
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), ON_BIND_METHOD, FLAG_ONEWAY, false,
            |mut request| {
                native_binder_death::proxy::write_int(&mut request, i32::from(result.is_some()))
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                if let Some(result) = result { result.write_to_parcel(&mut request, 0)?; }
                Ok(())
            }).map_err(|failure| failure.failure)?;
        drop(reply);
        Ok(())
    }
    fn is_proxy(&self) -> bool { true }
    fn on_unbind_method(&self, sequence: i32, reason: i32) -> Result<(), CallbackFailure> {
        let result = native_binder_death::proxy::transact_with_descriptor_typed(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), ON_UNBIND_METHOD, FLAG_ONEWAY, false,
            |mut request| {
                native_binder_death::proxy::write_int(&mut request, sequence)?;
                native_binder_death::proxy::write_int(&mut request, reason)
            }).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        drop(result);
        Ok(())
    }
    fn set_active(&self, active: bool, fullscreen: bool) -> Result<(), CallbackFailure> {
        self.send_client_state(SET_ACTIVE, active, fullscreen)
    }
    fn set_interactive(&self, interactive: bool, fullscreen: bool) -> Result<(), CallbackFailure> {
        self.send_client_state(SET_INTERACTIVE, interactive, fullscreen)
    }
    fn set_ime_trace_enabled(&self, enabled: bool) -> Result<(), CallbackFailure> {
        let reply = native_binder_death::proxy::transact_with_descriptor_typed(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), SET_IME_TRACE_ENABLED,
            FLAG_ONEWAY, false, |mut request|
                native_binder_death::proxy::write_int(&mut request, i32::from(enabled)))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        drop(reply);
        Ok(())
    }
}

impl BpInputMethodClient {
    fn send_client_state(&self, code: TransactionCode, active: bool, fullscreen: bool)
        -> Result<(), CallbackFailure> {
        let reply = native_binder_death::proxy::transact_with_descriptor_typed(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), code, FLAG_ONEWAY, false,
            |mut request| {
                native_binder_death::proxy::write_int(&mut request, i32::from(active))?;
                native_binder_death::proxy::write_int(&mut request, i32::from(fullscreen))
            }).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        drop(reply);
        Ok(())
    }
}

/// Original Stub.asInterface returns the same local receiver when present.
pub fn from_binder(binder: SpIBinder) -> binder::Result<Strong<dyn IInputMethodClient>> {
    if !binder.is_remote() {
        if let Ok(local) = binder.clone().into_interface::<dyn IInputMethodClient>() {
            return Ok(local);
        }
    }
    Ok(Strong::new(Box::new(BpInputMethodClient::from_binder(binder)?)))
}
fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    let (method_name, trace_name) = match code {
        ON_BIND_METHOD => ("onBindMethod", "AIDL::java::IInputMethodClient::onBindMethod::server"),
        REPORT_FULLSCREEN_MODE => ("reportFullscreenMode", "AIDL::java::IInputMethodClient::reportFullscreenMode::server"),
        ON_UNBIND_METHOD => ("onUnbindMethod", "AIDL::java::IInputMethodClient::onUnbindMethod::server"),
        SET_ACTIVE => ("setActive", "AIDL::java::IInputMethodClient::setActive::server"),
        SET_INTERACTIVE => ("setInteractive", "AIDL::java::IInputMethodClient::setInteractive::server"),
        SET_IME_TRACE_ENABLED => ("setImeTraceEnabled", "AIDL::java::IInputMethodClient::setImeTraceEnabled::server"),
        _ => return None,
    };
    Some(Endpoint {
        // The earlier mImeDispatcher anonymous subclass is $1 in this source;
        // the original mClient Stub is the second anonymous class.
        binder_class: "android.view.inputmethod.InputMethodManager$2",
        method_name, transaction_code: code as i32,
        trace_name: Some(trace_name),
    })
}
fn on_transact(client: &dyn IInputMethodClient, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let Some(endpoint) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut dispatch = Transaction::enter(endpoint)?;
    let result = (|| {
        if code == ON_BIND_METHOD {
            let result = if native_binder_death::proxy::read_int(data) != 0 {
                // The Binder invocation owns the original input Parcel position/FDs.
                Some(Arc::new(unsafe { InputBindResult::read_from_borrowed_parcel(data) }?))
            } else { None };
            crate::native_parcel_owner::enforce_no_data_avail(data)?;
            return client.on_bind_method(result);
        }
        if code == ON_UNBIND_METHOD {
            let sequence = native_binder_death::proxy::read_int(data);
            let reason = native_binder_death::proxy::read_int(data);
            crate::native_parcel_owner::enforce_no_data_avail(data)?;
            return client.on_unbind_method(sequence, reason);
        }
        let first = native_binder_death::proxy::read_int(data) != 0;
        if matches!(code, SET_ACTIVE | SET_INTERACTIVE) {
            let fullscreen = native_binder_death::proxy::read_int(data) != 0;
            crate::native_parcel_owner::enforce_no_data_avail(data)?;
            if code == SET_ACTIVE { client.set_active(first, fullscreen) }
            else { client.set_interactive(first, fullscreen) }
        } else if code == REPORT_FULLSCREEN_MODE {
            crate::native_parcel_owner::enforce_no_data_avail(data)?;
            client.report_fullscreen_mode(first)
        } else {
            crate::native_parcel_owner::enforce_no_data_avail(data)?;
            client.set_ime_trace_enabled(first)
        }
    })();
    if let Err(failure) = result {
        let checked_remote = native_binder_death::is_remote_callback_failure(&failure);
        let original = native_binder_failure_sdk::callback_failure_local_exception(failure.clone());
        match dispatch.report_original_oneway_exception(&original, checked_remote) {
            Some(true) => { dispatch.finish(data, reply); return Ok(()); },
            Some(false) => return Err(StatusCode::UNKNOWN_TRANSACTION),
            None => {},
        }
        return recover_failure(&mut dispatch, failure, data, reply);
    }
    dispatch.finish(data, reply);
    Ok(())
}
#[cfg(target_os = "android")]
fn recover_failure(dispatch: &mut Transaction, failure: CallbackFailure,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    use crate::native_framework_binder_dispatch_owner::OriginalSyncReply;
    let result = unsafe { crate::native_framework_binder_dispatch_owner::recover_original_sync_failure(
        dispatch.platform_session(), failure, reply) };
    let result = match result { Ok(result) => Ok(result), Err(failure) => unsafe {
        crate::native_framework_binder_dispatch_owner::escape_original_sync_failure(
            dispatch.platform_session(), failure)
    } };
    match result {
        Ok(OriginalSyncReply::Written) => { dispatch.finish(data, reply); Ok(()) },
        Ok(OriginalSyncReply::Escaped(status)) => Err(status),
        Err(_) => Err(StatusCode::INVALID_OPERATION),
    }
}
#[cfg(not(target_os = "android"))]
fn recover_failure(dispatch: &mut Transaction, failure: CallbackFailure,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    dispatch.recover_service_failure(
        &native_binder_failure_sdk::callback_failure_to_status(failure), reply)?;
    dispatch.finish(data, reply);
    Ok(())
}
fn configure(class: binder::binder_impl::InterfaceClass) {
    // API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
    extern "C" fn before_header(code: u32, _: *const std::ffi::c_void,
        _: *mut std::ffi::c_void, flags: u32, _: *mut std::ffi::c_void) -> *mut std::ffi::c_void {
        endpoint(code).map_or(std::ptr::null_mut(), |endpoint|
            native_framework_binder_dispatch_client::preopen(endpoint, flags))
    }
    native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
}
