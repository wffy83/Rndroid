// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IInputMethodSession cleanup wire used by IMMS's same SessionState.
//! This interface owns no IME, window or session state.
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::{Binder, BorrowedParcel, FIRST_CALL_TRANSACTION, FLAG_ONEWAY,
    TransactionCode};
use binder::{declare_binder_interface, Interface, SpIBinder, StatusCode, Strong};
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_handler_runtime::CallbackFailure;
use crate::native_editor_info::extracted_text::ExtractedText;
use std::sync::Arc;

/// Original generated interface descriptor.
pub const DESCRIPTOR: &str = "com.android.internal.inputmethod.IInputMethodSession";
const UPDATE_EXTRACTED_TEXT: TransactionCode = FIRST_CALL_TRANSACTION;
const UPDATE_SELECTION: TransactionCode = FIRST_CALL_TRANSACTION + 1;
const VIEW_CLICKED: TransactionCode = FIRST_CALL_TRANSACTION + 2;
const FINISH_SESSION: TransactionCode = FIRST_CALL_TRANSACTION + 6;
const REMOVE_IME_SURFACE: TransactionCode = FIRST_CALL_TRANSACTION + 8;
const FINISH_INPUT: TransactionCode = FIRST_CALL_TRANSACTION + 9;

/// Original typed interface. The native receiver must be the actual original
/// IInputMethodSessionWrapper, not an empty successful session implementation.
pub trait IInputMethodSession: Interface {
    /// Delivers the editor's extracted text to this original session.
    fn update_extracted_text(&self, token: i32, text: Option<Arc<ExtractedText>>) -> Result<(), CallbackFailure>;
    /// Reports the old/new editor selection and current composing bounds.
    fn update_selection(&self, old: [i32; 2], new: [i32; 2], candidates: [i32; 2])
        -> Result<(), CallbackFailure>;
    /// Notifies the active IME session of an editor click and its focus transition.
    fn view_clicked(&self, focus_changed: bool) -> Result<(), CallbackFailure>;
    /// Constructor-issued local implementation facet for the original wrapper
    /// class cast. A proxy is its own actual proxy, never a looked-up session row.
    fn as_any(&self) -> &dyn std::any::Any;
    /// Original Object.toString over this actual local wrapper or generated proxy.
    fn to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure>;
    /// Native concrete type of this same interface object, not Java class loading.
    fn native_class_name(&self) -> &'static str;
    /// Original Binder.isProxy(IInterface), not the underlying Binder's isRemote.
    fn is_proxy(&self) -> bool;
    /// Original wrapper call: local execute-or-send remains the actual receiver's
    /// responsibility, while the generated remote call has no reply.
    fn finish_session(&self) -> Result<(), CallbackFailure>;
    /// Original client-driven input end. The IME session itself remains bound.
    fn finish_input(&self) -> Result<(), CallbackFailure>;
    /// Direct local call is synchronous; remote transport is original oneway.
    fn remove_ime_surface(&self) -> Result<(), CallbackFailure>;
}
declare_binder_interface! {
    IInputMethodSession[DESCRIPTOR] {
        native: BnInputMethodSession(on_transact), proxy: BpInputMethodSession {},
        stability: binder::binder_impl::Stability::default(),
        as_interface: java, framework_binder_dispatch: configure,
    }
}
impl IInputMethodSession for Binder<BnInputMethodSession> {
    fn update_extracted_text(&self, token: i32, text: Option<Arc<ExtractedText>>) -> Result<(), CallbackFailure> {
        self.0.update_extracted_text(token, text)
    }
    fn update_selection(&self, old: [i32; 2], new: [i32; 2], candidates: [i32; 2])
        -> Result<(), CallbackFailure> { self.0.update_selection(old, new, candidates) }
    fn view_clicked(&self, focus_changed: bool) -> Result<(), CallbackFailure> {
        self.0.view_clicked(focus_changed)
    }
    fn as_any(&self) -> &dyn std::any::Any { self.0.as_any() }
    fn to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure> { self.0.to_string_utf16() }
    fn native_class_name(&self) -> &'static str { self.0.native_class_name() }
    fn is_proxy(&self) -> bool { false }
    fn finish_session(&self) -> Result<(), CallbackFailure> {
        self.0.finish_session()
    }
    fn finish_input(&self) -> Result<(), CallbackFailure> { self.0.finish_input() }
    fn remove_ime_surface(&self) -> Result<(), CallbackFailure> {
        self.0.remove_ime_surface()
    }
}
impl IInputMethodSession for BpInputMethodSession {
    fn update_extracted_text(&self, token: i32, text: Option<Arc<ExtractedText>>) -> Result<(), CallbackFailure> {
        use native_binder_failure_sdk::{status_to_callback_failure, transact_with_descriptor};
        transact_with_descriptor(&self.binder, &DESCRIPTOR.to_utf16_vec(), UPDATE_EXTRACTED_TEXT,
            FLAG_ONEWAY, false, |mut parcel| {
                native_binder_death::proxy::write_int(&mut parcel, token).map_err(status_to_callback_failure)?;
                native_binder_death::proxy::write_int(&mut parcel, i32::from(text.is_some())).map_err(status_to_callback_failure)?;
                if let Some(text) = text { text.write_to_parcel(&mut parcel)?; }
                Ok(())
            }).map(|_| ()).map_err(|error| error.failure)
    }
    fn update_selection(&self, old: [i32; 2], new: [i32; 2], candidates: [i32; 2])
        -> Result<(), CallbackFailure> {
        native_binder_death::proxy::transact_with_descriptor_typed(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), UPDATE_SELECTION, FLAG_ONEWAY, false, |mut parcel| {
                for value in old.into_iter().chain(new).chain(candidates) {
                    native_binder_death::proxy::write_int(&mut parcel, value)?;
                }
                Ok(())
            }).map(|_| ()).map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    fn view_clicked(&self, focus_changed: bool) -> Result<(), CallbackFailure> {
        native_binder_death::proxy::transact_with_descriptor_typed(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), VIEW_CLICKED, FLAG_ONEWAY, false, |mut parcel| {
                native_binder_death::proxy::write_int(&mut parcel, i32::from(focus_changed))
            }).map(|_| ()).map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    fn as_any(&self) -> &dyn std::any::Any { self }
    fn to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        Ok(format!("{}@{:x}", std::any::type_name::<Self>(), self as *const Self as usize)
            .to_utf16_vec())
    }
    fn native_class_name(&self) -> &'static str { std::any::type_name::<Self>() }
    fn is_proxy(&self) -> bool { true }
    fn finish_session(&self) -> Result<(), CallbackFailure> {
        self.call_without_arguments(FINISH_SESSION)
    }
    fn finish_input(&self) -> Result<(), CallbackFailure> { self.call_without_arguments(FINISH_INPUT) }
    fn remove_ime_surface(&self) -> Result<(), CallbackFailure> {
        self.call_without_arguments(REMOVE_IME_SURFACE)
    }
}
impl BpInputMethodSession {
    fn call_without_arguments(&self, code: TransactionCode) -> Result<(), CallbackFailure> {
        let result = native_binder_death::proxy::transact_with_descriptor_typed(
            &self.binder, &DESCRIPTOR.to_utf16_vec(),
            code, FLAG_ONEWAY, false, |_| Ok(()))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        // Original proxy does not inspect transact's handled result or read a reply.
        drop(result);
        Ok(())
    }
}

/// Original Java asInterface: the exact local receiver or a proxy of the same
/// Binder, including a dead remote Binder. Clones use this same projection.
pub fn from_binder(binder: SpIBinder) -> binder::Result<Strong<dyn IInputMethodSession>> {
    binder.into_interface().map_err(binder::Status::from)
}

fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    let (method_name, trace_name) = match code {
        UPDATE_EXTRACTED_TEXT => ("updateExtractedText", "AIDL::java::IInputMethodSession::updateExtractedText::server"),
        FINISH_SESSION => ("finishSession", "AIDL::java::IInputMethodSession::finishSession::server"),
        UPDATE_SELECTION => ("updateSelection", "AIDL::java::IInputMethodSession::updateSelection::server"),
        VIEW_CLICKED => ("viewClicked", "AIDL::java::IInputMethodSession::viewClicked::server"),
        FINISH_INPUT => ("finishInput", "AIDL::java::IInputMethodSession::finishInput::server"),
        REMOVE_IME_SURFACE => ("removeImeSurface", "AIDL::java::IInputMethodSession::removeImeSurface::server"),
        _ => return None,
    };
    Some(Endpoint {
        // This cohort has the original InputMethodService session wrapper; a
        // later distinct Binder producer must pair its real class metadata.
        binder_class: "android.inputmethodservice.IInputMethodSessionWrapper",
        method_name,
        transaction_code: code as i32,
        trace_name: Some(trace_name),
    })
}

fn on_transact(service: &dyn IInputMethodSession, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let Some(entry) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut dispatch = Transaction::enter(entry)?;
    let result = match code {
        UPDATE_EXTRACTED_TEXT => (|| {
            let token = native_binder_death::proxy::read_int(data);
            let text = (native_binder_death::proxy::read_int(data) != 0)
                .then(|| ExtractedText::read_from_parcel(data).map(Arc::new)).transpose()?;
            crate::native_parcel_owner::enforce_no_data_avail(data)?;
            service.update_extracted_text(token, text)
        })(),
        UPDATE_SELECTION => {
            let pair = || std::array::from_fn(|_| native_binder_death::proxy::read_int(data));
            let (old, new, candidates) = (pair(), pair(), pair());
            crate::native_parcel_owner::enforce_no_data_avail(data)
                .and_then(|()| service.update_selection(old, new, candidates))
        }
        VIEW_CLICKED => {
            let changed = native_binder_death::proxy::read_int(data) != 0;
            crate::native_parcel_owner::enforce_no_data_avail(data).and_then(|()| service.view_clicked(changed))
        }
        FINISH_SESSION => service.finish_session(),
        FINISH_INPUT => service.finish_input(),
        REMOVE_IME_SURFACE => service.remove_ime_surface(),
        _ => unreachable!("original endpoint selected above"),
    };
    match result {
        Ok(()) => { dispatch.finish(data, reply); Ok(()) },
        Err(failure) => {
            // Retain opaque failures too: a missing readout is not permission
            // to skip the original inbound-oneway exception/finally path.
            let checked_remote = native_binder_death::is_remote_callback_failure(&failure);
            let original = native_binder_failure_sdk::callback_failure_local_exception(failure.clone());
            match dispatch.report_original_oneway_exception(&original, checked_remote) {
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
    let result = unsafe { recovery::recover_original_sync_failure(
        dispatch.platform_session(), failure, reply) };
    let result = match result { Ok(result) => Ok(result), Err(failure) => unsafe {
        recovery::escape_original_sync_failure(dispatch.platform_session(), failure)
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
    let result = dispatch.recover_service_failure(
        &native_binder_failure_sdk::callback_failure_to_status(failure), reply);
    if result.is_ok() { dispatch.finish(data, reply); }
    result
}
fn configure(class: binder::binder_impl::InterfaceClass) {
    // Invoked by the same original NDK class through the C++ pre-header transaction hook.
    // ABI-INTEROP: AIBinder_Class_define
    extern "C" fn before_header(code: u32, _: *const std::ffi::c_void,
        _: *mut std::ffi::c_void, flags: u32, _: *mut std::ffi::c_void) -> *mut std::ffi::c_void {
        endpoint(code).map_or(std::ptr::null_mut(), |entry|
            native_framework_binder_dispatch_client::preopen(entry, flags))
    }
    native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
}
