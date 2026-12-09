// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original service Binder publication: the Stub owns the canonical IMMS, not a second map.
#[cfg(target_os = "android")]
use native_framework::{native_handler_runtime, native_input_method_manager_interface,
    native_input_method_subtype};
use crate::input_method::service::InputMethodManagerService;
use binder::{BinderFeatures, Interface, SpIBinder};
use native_handler_runtime::CallbackFailure;
use native_input_method_manager_interface::{BnInputMethodManager, IInputMethodManager};
use native_input_method_subtype::InputMethodSubtype;
use std::sync::Arc;

pub(super) fn new(owner: Arc<InputMethodManagerService>) -> SpIBinder {
    BnInputMethodManager::new_binder(InputMethodBinder { owner }, BinderFeatures::default()).as_binder()
}
struct InputMethodBinder { owner: Arc<InputMethodManagerService> }
impl Interface for InputMethodBinder {}
impl IInputMethodManager for InputMethodBinder {
    fn show_soft_input(&self, client: Option<SpIBinder>, window: Option<SpIBinder>,
        token: Option<&Arc<native_framework::native_ime_tracker_token::Token>>, flags: i32,
        tool_type: i32, receiver: Option<Option<SpIBinder>>, reason: i32)
        -> Result<bool, CallbackFailure> {
        self.owner.show_soft_input(client, window, token, flags, tool_type, receiver, reason)
    }
    fn hide_soft_input(&self, client: Option<SpIBinder>, window: Option<SpIBinder>,
        token: Option<&Arc<native_framework::native_ime_tracker_token::Token>>, flags: i32,
        receiver: Option<Option<SpIBinder>>, reason: i32) -> Result<bool, CallbackFailure> {
        self.owner.hide_soft_input(client, window, token, flags, receiver, reason)
    }
    fn input_method_list(&self, user: i32, direct_boot: i32)
        -> Result<Option<Vec<Option<Arc<native_framework::native_input_method_info::InputMethodInfo>>>>, CallbackFailure> {
        self.owner.input_method_list(user, direct_boot)
            .map(|list| Some(list.into_iter().map(Some).collect()))
    }
    fn enabled_input_method_list(&self, user: i32)
        -> Result<Option<Vec<Option<Arc<native_framework::native_input_method_info::InputMethodInfo>>>>, CallbackFailure> {
        self.owner.enabled_input_method_list(user)
            .map(|list| Some(list.into_iter().map(Some).collect()))
    }
    fn current_input_method_subtype(&self, user: i32)
        -> Result<Option<Arc<InputMethodSubtype>>, CallbackFailure> {
        self.owner.current_input_method_subtype(user)
    }
    fn set_additional_input_method_subtypes(&self, id: Option<&[u16]>,
        values: Option<&[Option<Arc<InputMethodSubtype>>]>, user: i32)
        -> Result<(), CallbackFailure> { self.owner.set_additional_input_method_subtypes(id, values, user) }

    fn start_input_or_window_gained_focus(&self,
        request: native_input_method_manager_interface::StartInputRequest)
        -> Result<Option<Arc<native_framework::native_input_bind_result::InputBindResult>>, CallbackFailure> {
        self.owner.start_input_or_window_gained_focus(request).map(Some)
    }
    fn get_ime_tracker_service(&self) -> Result<Option<binder::Strong<dyn
        native_framework::native_ime_tracker_interface::IImeTracker>>, CallbackFailure> {
        // Same constructor's final Tracker Binder, including its local typed
        // receiver and original History. No second registration or ID lookup.
        Ok(Some(self.owner.ime_tracker_service()))
    }
    fn start_proto_dump(&self, bytes: Option<&[u8]>, source: i32, _where_: Option<&[u16]>)
        -> Result<(), CallbackFailure> {
        // Original null-data guard precedes getInstance. Enabling tracing is
        // not implied by the Logger's class initialization or this declaration.
        if bytes.is_none() && source != 2 { return Ok(()); }
        let tracing = native_framework::native_ime_tracing::get_instance()?;
        if !tracing.is_available() || !tracing.is_enabled() { return Ok(()); }
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "IMMS enabled startProtoDump/dumpDebug/addToBuffer receiver is not paired")))
    }
    fn is_ime_trace_enabled(&self) -> Result<bool, CallbackFailure> {
        Ok(native_framework::native_ime_tracing::get_instance()?.is_enabled())
    }
    fn report_perceptible_async(&self, window: Option<SpIBinder>, perceptible: bool)
        -> Result<(), CallbackFailure> {
        self.owner.report_perceptible_async(window, perceptible)
    }
    fn remove_ime_surface_from_window_async(&self, window: Option<SpIBinder>)
        -> Result<(), CallbackFailure> {
        self.owner.remove_ime_surface_from_window_async(window)
    }
    fn remove_ime_surface(&self) -> Result<(), CallbackFailure> { self.owner.remove_ime_surface() }
    fn on_transact_exception(&self, failure: &CallbackFailure) -> Result<(), CallbackFailure> {
        // The Stub invokes this original override; local direct calls do not.
        let Some(readout) = native_throwable_sdk::borrowed_readout(failure) else { return Ok(()); };
        if !readout.operations.runtime_exception || readout.operations.java_error { return Ok(()); }
        if matches!(native_throwable_sdk::catch_membership(failure),
            Some(native_throwable_sdk::CatchMembership::Security)) { return Ok(()); }
        let Some(original) = failure.uncaught() else { return Err(failure.clone()); };
        // Cause adopts that acquired lease, retaining the same original Throwable
        // through Slog.wtf and its possible failure. The Stub still rethrows the
        // original failure when this logging call completes ordinarily.
        let cause = native_throwable_print_abi::Cause {
            context: original.error.payload, release: original.error.destroy,
            describe: original.error.describe, print_stack: original.print_stack,
            readout: original.readout,
        };
        unsafe { native_framework::native_log_wtf::wtf_exception(
            native_framework::native_log_wtf::SYSTEM, "InputMethodManagerService",
            "Input Method Manager Crash", cause) }
            .map(|_| ())
            .map_err(|error| error.into_callback_failure())
    }
    fn add_client(&self, client: Option<SpIBinder>, fallback: Option<SpIBinder>, display: i32)
        -> Result<(), CallbackFailure> { self.owner.add_client(client, fallback, display) }
    fn enabled_subtypes(&self, id: Option<&[u16]>, implicit: bool, user: i32)
        -> Result<Option<Vec<Option<Arc<InputMethodSubtype>>>>, CallbackFailure> {
        self.owner.enabled_input_method_subtypes(id, implicit, user)
            .map(|subtypes| Some(subtypes.into_iter().map(Some).collect()))
    }
}
