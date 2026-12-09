// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! IInputMethodManagerGlobalInvoker's original shared service field and addClient.
//! No service state, registration table or Framework process singleton is copied here.
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
#[cfg(native_framework_libcore)]
use crate::native_framework_service_manager;
#[cfg(not(native_framework_libcore))]
use native_framework_service_manager_client as native_framework_service_manager;
use binder::{SpIBinder, Strong};
use native_handler_runtime::CallbackFailure;
use crate::native_input_method_manager_interface::IInputMethodManager;
use std::sync::{Arc, Mutex};
/// Original showSoftInput using the same shared IMMS Binder.
pub fn show_soft_input(client: Option<SpIBinder>, window: Option<SpIBinder>,
    token: Option<&Arc<crate::native_ime_tracker_token::Token>>, flags: i32, tool_type: i32,
    receiver: Option<Option<SpIBinder>>, reason: i32) -> Result<bool, CallbackFailure> {
    let Some(service) = get_service()? else { return Ok(false); };
    service.show_soft_input(client, window, token, flags, tool_type, receiver, reason).map_err(
        native_binder_death::remote_exception::rethrow_callback_failure_from_system_server)
}
/// Original hideSoftInput; only real service absence returns false locally.
pub fn hide_soft_input(client: Option<SpIBinder>, window: Option<SpIBinder>,
    token: Option<&Arc<crate::native_ime_tracker_token::Token>>, flags: i32,
    receiver: Option<Option<SpIBinder>>, reason: i32) -> Result<bool, CallbackFailure> {
    let Some(service) = get_service()? else { return Ok(false); };
    service.hide_soft_input(client, window, token, flags, receiver, reason).map_err(
        native_binder_death::remote_exception::rethrow_callback_failure_from_system_server)
}
/// Same shared service lookup and RemoteException-only rethrow as original.
/// A genuine absent service returns its original static NULL object.
pub fn start_input_or_window_gained_focus(request: crate::native_input_method_manager_interface::StartInputRequest)
    -> Result<Option<std::sync::Arc<crate::native_input_bind_result::InputBindResult>>, CallbackFailure> {
    let Some(service) = get_service()? else { return Ok(Some(crate::native_input_bind_result::error_result(5))); };
    service.start_input_or_window_gained_focus(request).map_err(
        native_binder_death::remote_exception::rethrow_callback_failure_from_system_server)
}

// Original volatile sServiceCache. Only a successful nonnull asInterface result
// is published; a missing service is not a permanent cached miss.
static SERVICE: Mutex<Option<Strong<dyn IInputMethodManager>>> = Mutex::new(None);
// Original sTrackerServiceCache, independent of sServiceCache. A nullable
// getter never publishes a permanent miss; no lock spans a remote/direct call.
static TRACKER_SERVICE: Mutex<Option<Strong<dyn crate::native_ime_tracker_interface::IImeTracker>>> = Mutex::new(None);

/// Original removeImeSurface with optional RemoteException Consumer. The SDK
/// returns that SAME checked failure for its consumer, or the original rethrow
/// when no consumer was supplied. Service absence retains its true no-op branch.
/// # Safety
/// remote_exception is aligned writable storage; a returned nonnull failure is owned.
// API: M:android.view.inputmethod.InputMethodManagerGlobal#removeImeSurface(java.util.function.Consumer)
#[no_mangle]
pub unsafe extern "C" fn native_input_method_manager_sdk_remove_ime_surface(
    has_consumer: bool, remote_exception: *mut bool) -> *mut std::ffi::c_void {
    remote_exception.write(false);
    let result = (|| {
        let Some(service) = get_service()? else { return Ok(()); };
        match service.remove_ime_surface() {
            Err(original) if native_binder_death::is_remote_callback_failure(&original) => {
                if has_consumer { remote_exception.write(true); Err(original) }
                else { Err(native_binder_death::remote_exception::rethrow_callback_failure_from_system_server(original)) }
            }, result => result,
        }
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original query invokes the same shared service and only rethrows RemoteException.
pub fn input_method_list(user: i32, direct_boot: i32)
    -> Result<Option<Vec<Option<std::sync::Arc<crate::native_input_method_info::InputMethodInfo>>>>, CallbackFailure> {
    let Some(service) = get_service()? else { return Ok(Some(Vec::new())); };
    service.input_method_list(user, direct_boot).map_err(
        native_binder_death::remote_exception::rethrow_callback_failure_from_system_server)
}
/// Same enabled-list query, including genuine service absence.
pub fn enabled_input_method_list(user: i32)
    -> Result<Option<Vec<Option<std::sync::Arc<crate::native_input_method_info::InputMethodInfo>>>>, CallbackFailure> {
    let Some(service) = get_service()? else { return Ok(Some(Vec::new())); };
    service.enabled_input_method_list(user).map_err(
        native_binder_death::remote_exception::rethrow_callback_failure_from_system_server)
}
/// Same nullable current-subtype query; it does not select or mutate a subtype.
pub fn current_input_method_subtype(user: i32)
    -> Result<Option<std::sync::Arc<crate::native_input_method_subtype::InputMethodSubtype>>, CallbackFailure> {
    let Some(service) = get_service()? else { return Ok(None); };
    service.current_input_method_subtype(user).map_err(
        native_binder_death::remote_exception::rethrow_callback_failure_from_system_server)
}
/// Original public additional setter, with absent service a genuine no-op.
pub fn set_additional_input_method_subtypes(id: Option<&[u16]>,
    values: Option<&[Option<std::sync::Arc<crate::native_input_method_subtype::InputMethodSubtype>>]>, user: i32)
    -> Result<(), CallbackFailure> {
    let Some(service) = get_service()? else { return Ok(()); };
    service.set_additional_input_method_subtypes(id, values, user).map_err(
        native_binder_death::remote_exception::rethrow_callback_failure_from_system_server)
}

/// Original nullable IME ID and typed subtype list, with the same absent-service return.
pub fn enabled_input_method_subtype_list(id: Option<&[u16]>, implicit: bool, user: i32)
    -> Result<Option<Vec<Option<std::sync::Arc<crate::native_input_method_subtype::InputMethodSubtype>>>>, CallbackFailure> {
    let Some(service) = get_service()? else { return Ok(Some(Vec::new())); };
    service.enabled_subtypes(id, implicit, user).map_err(
        native_binder_death::remote_exception::rethrow_callback_failure_from_system_server)
}

/// Original live getService lookup and volatile cache of the same IMMS Binder.
/// A null ServiceManager result is not installed as a permanent cached miss.
pub fn get_service() -> Result<Option<Strong<dyn IInputMethodManager>>, CallbackFailure> {
    let current = SERVICE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    if current.is_some() { return Ok(current); }
    // isInEditMode's original constant false is a layoutlib/VM mechanism, not
    // an Android service availability decision. Keep the real device lookup.
    let binder = native_framework_service_manager::get_service("input_method")
        .map_err(CallbackFailure::new)?;
    let Some(binder) = binder else { return Ok(None); };
    let service = crate::native_input_method_manager_interface::from_binder(binder)
        .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
    // The Java field is volatile, not a synchronized construction block:
    // concurrent lookups may both complete and the last store wins. Never
    // retain this short field guard across ServiceManager/asInterface calls.
    let previous = SERVICE.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
        .replace(service.clone());
    drop(previous);
    Ok(Some(service))
}

/// Original addClient resolves the shared service for this call, then registers
/// the same client/fallback Binder identities and display with Remote-only rethrow.
pub fn add_client(client: SpIBinder, fallback: SpIBinder, display_id: i32)
    -> Result<(), CallbackFailure> {
    // Original addClient performs its own getService even after the constructor
    // obtained mService. Do not replace this with the constructor's snapshot.
    let Some(service) = get_service()? else { return Ok(()); };
    service.add_client(Some(client), Some(fallback), display_id).map_err(
        native_binder_death::remote_exception::rethrow_callback_failure_from_system_server)
}

fn get_ime_tracker_service()
    -> Result<Option<Strong<dyn crate::native_ime_tracker_interface::IImeTracker>>, CallbackFailure> {
    let current = TRACKER_SERVICE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    if current.is_some() { return Ok(current); }
    let Some(service) = get_service()? else { return Ok(None); };
    let tracker = service.get_ime_tracker_service().map_err(
        native_binder_death::remote_exception::rethrow_callback_failure_from_system_server)?;
    let Some(tracker) = tracker else { return Ok(None); };
    let previous = TRACKER_SERVICE.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
        .replace(tracker.clone());
    drop(previous);
    Ok(Some(tracker))
}
/// Original nullable-token progress report through the shared tracker service.
pub fn on_progress(token: Option<SpIBinder>, phase: i32) -> Result<(), CallbackFailure> {
    let Some(service) = get_ime_tracker_service()? else { return Ok(()); };
    service.on_progress(token, phase).map_err(
        native_binder_death::remote_exception::rethrow_callback_failure_from_system_server)
}

/// Original request issuer. Only a genuinely absent tracker service creates
/// the original local Binder token; a service failure or null reply is not
/// converted into that absence branch.
pub fn on_request_show(tag: &[u16], uid: i32, origin: i32, reason: i32)
    -> Result<Option<std::sync::Arc<crate::native_ime_tracker_token::Token>>, CallbackFailure> {
    let Some(service) = get_ime_tracker_service()? else {
        let binder = native_framework_binder_client::new_binder_token()
            .map_err(|status| native_binder_failure_sdk::status_to_callback_failure(status.into()))?;
        return Ok(Some(crate::native_ime_tracker_token::Token::new(Some(binder), Some(tag.to_vec()))));
    };
    service.on_request_show(Some(tag), uid, origin, reason).map_err(
        native_binder_death::remote_exception::rethrow_callback_failure_from_system_server)
}

/// Original hide request issuer with the same tracker cache and nullable
/// generated reply as on_request_show; it owns no second service or token map.
pub fn on_request_hide(tag: &[u16], uid: i32, origin: i32, reason: i32)
    -> Result<Option<std::sync::Arc<crate::native_ime_tracker_token::Token>>, CallbackFailure> {
    let Some(service) = get_ime_tracker_service()? else {
        let binder = native_framework_binder_client::new_binder_token()
            .map_err(|status| native_binder_failure_sdk::status_to_callback_failure(status.into()))?;
        return Ok(Some(crate::native_ime_tracker_token::Token::new(Some(binder), Some(tag.to_vec()))));
    };
    service.on_request_hide(Some(tag), uid, origin, reason).map_err(
        native_binder_death::remote_exception::rethrow_callback_failure_from_system_server)
}
/// Original failed-phase report, preserving the nullable Token and tracker cache.
pub fn on_failed(token: Option<&crate::native_ime_tracker_token::Token>, phase: i32)
    -> Result<(), CallbackFailure> {
    let Some(service) = get_ime_tracker_service()? else { return Ok(()); };
    service.on_failed(token, phase).map_err(
        native_binder_death::remote_exception::rethrow_callback_failure_from_system_server)
}
/// Original cancelled-phase report through the same nullable tracker service.
pub fn on_cancelled(token: Option<&crate::native_ime_tracker_token::Token>, phase: i32)
    -> Result<(), CallbackFailure> {
    let Some(service) = get_ime_tracker_service()? else { return Ok(()); };
    service.on_cancelled(token, phase).map_err(
        native_binder_death::remote_exception::rethrow_callback_failure_from_system_server)
}
/// Original shown-completion report for the same nullable request Token.
pub fn on_shown(token: Option<&crate::native_ime_tracker_token::Token>) -> Result<(), CallbackFailure> {
    let Some(service) = get_ime_tracker_service()? else { return Ok(()); };
    service.on_shown(token).map_err(
        native_binder_death::remote_exception::rethrow_callback_failure_from_system_server)
}
/// Original hidden-completion report for the same nullable request Token.
pub fn on_hidden(token: Option<&crate::native_ime_tracker_token::Token>) -> Result<(), CallbackFailure> {
    let Some(service) = get_ime_tracker_service()? else { return Ok(()); };
    service.on_hidden(token).map_err(
        native_binder_death::remote_exception::rethrow_callback_failure_from_system_server)
}

/// Original reportPerceptibleAsync call with the same nullable window Binder.
pub fn report_perceptible(window: Option<SpIBinder>, perceptible: bool)
    -> Result<(), CallbackFailure> {
    let Some(service) = get_service()? else { return Ok(()); };
    service.report_perceptible_async(window, perceptible).map_err(
        native_binder_death::remote_exception::rethrow_callback_failure_from_system_server)
}

/// Original removeImeSurfaceFromWindowAsync call, retaining nullable window wire.
pub fn remove_ime_surface_from_window(window: Option<SpIBinder>)
    -> Result<(), CallbackFailure> {
    let Some(service) = get_service()? else { return Ok(()); };
    service.remove_ime_surface_from_window_async(window).map_err(
        native_binder_death::remote_exception::rethrow_callback_failure_from_system_server)
}

/// Original live trace-enabled query; only an absent service returns false locally.
pub fn is_ime_trace_enabled() -> Result<bool, CallbackFailure> {
    let Some(service) = get_service()? else { return Ok(false); };
    service.is_ime_trace_enabled().map_err(
        native_binder_death::remote_exception::rethrow_callback_failure_from_system_server)
}

/// Original isImeTraceAvailable samples the same service cache, not enabled.
pub fn is_ime_trace_available() -> Result<bool, CallbackFailure> {
    Ok(get_service()?.is_some())
}

/// Original startProtoDump leaves getService outside its RemoteException catch.
/// The caller supplies the original catch body; the same owned failure reaches
/// it unchanged, and an error thrown by that logger is not caught a second time.
pub fn start_proto_dump(bytes: Option<&[u8]>, source: i32, where_: Option<&[u16]>,
    on_remote_exception: impl FnOnce(CallbackFailure) -> Result<(), CallbackFailure>)
    -> Result<(), CallbackFailure> {
    let Some(service) = get_service()? else { return Ok(()); };
    match service.start_proto_dump(bytes, source, where_) {
        Err(failure) if native_binder_death::is_remote_callback_failure(&failure) =>
            on_remote_exception(failure),
        result => result,
    }
}
