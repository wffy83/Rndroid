// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original escaping IInputMethodClient Binder roots the whole same IMM.
//! Known trace-state callbacks execute directly, not on another Handler queue.
use crate::native_input_method_manager::InputMethodManager;
use binder::{BinderFeatures, Interface, StatusCode, Strong};
use native_handler_runtime::CallbackFailure;
use crate::native_input_method_client_interface::{BnInputMethodClient, IInputMethodClient};
use std::sync::Arc;

pub(super) struct ClientBinder {
    // This is the whole same IMM, including its real H, constructor members
    // and fallback. A remotely retained node also preserves a partially
    // registered instance whose constructor ultimately returned an error.
    _owner: Arc<InputMethodManager>,
}

pub(super) fn new_binder(owner: Arc<InputMethodManager>) -> Strong<dyn IInputMethodClient> {
    BnInputMethodClient::new_binder(ClientBinder { _owner: owner }, BinderFeatures::default())
}

impl Interface for ClientBinder {
    fn dump(&self, _: &std::fs::File, _: &[&std::ffi::CStr]) -> Result<(), StatusCode> {
        // Original mClient overrides dump and posts MSG_DUMP to mH. Until that
        // actual caller is paired, do not substitute Binder's empty default.
        Err(StatusCode::UNKNOWN_TRANSACTION)
    }
}
impl IInputMethodClient for ClientBinder {
    fn is_proxy(&self) -> bool { false }
    fn report_fullscreen_mode(&self, fullscreen: bool) -> Result<(), CallbackFailure> {
        let message = native_message_client::Message::obtain();
        message.set_what(10);
        message.set_arg1(i32::from(fullscreen));
        unsafe { crate::native_message::send_to_handler_delayed(message.as_raw(),
            self._owner.outward_handler().into_owned_native_handle(), 0) }
            .map(|_| ()).map_err(|failure| unsafe { CallbackFailure::from_owned_handle(failure) })
    }
    fn on_bind_method(&self, result: Option<Arc<crate::native_input_bind_result::InputBindResult>>)
        -> Result<(), CallbackFailure> {
        let message = native_message_client::Message::obtain();
        message.set_what(2);
        // One actual Message.mObj field retains the received same result through
        // dispatch/cancellation/recycle. No second object state or callback thunk.
        unsafe { crate::native_message::set_rust_object(message.as_raw(), result.map(|result|
            Arc::new(BindResultObject(result)) as Arc<dyn crate::native_message::RustMessageObject>)); }
        unsafe { crate::native_message::send_to_handler_delayed(message.as_raw(),
            self._owner.outward_handler().into_owned_native_handle(), 0) }
            .map(|_| ()).map_err(|failure| unsafe { CallbackFailure::from_owned_handle(failure) })
    }
    fn on_unbind_method(&self, sequence: i32, reason: i32) -> Result<(), CallbackFailure> {
        let message = native_message_client::Message::obtain();
        message.set_what(3);
        message.set_arg1(sequence);
        message.set_arg2(reason);
        unsafe { crate::native_message::send_to_handler_delayed(message.as_raw(),
            self._owner.outward_handler().into_owned_native_handle(), 0) }
            .map(|_| ()).map_err(|failure| unsafe { CallbackFailure::from_owned_handle(failure) })
    }
    fn set_active(&self, active: bool, fullscreen: bool) -> Result<(), CallbackFailure> {
        self.send_client_state(4, active, fullscreen)
    }
    fn set_interactive(&self, interactive: bool, fullscreen: bool) -> Result<(), CallbackFailure> {
        self.send_client_state(13, interactive, fullscreen)
    }
    fn set_ime_trace_enabled(&self, enabled: bool) -> Result<(), CallbackFailure> {
        // Original IMM$1 callback has no mH post or lock and samples getInstance
        // before assigning this same process-class enabled flag.
        crate::native_ime_tracing::get_instance()?.set_enabled(enabled);
        Ok(())
    }
}

impl ClientBinder {
    fn send_client_state(&self, what: i32, active: bool, fullscreen: bool) -> Result<(), CallbackFailure> {
        let message = native_message_client::Message::obtain();
        message.set_what(what);
        message.set_arg1(i32::from(active));
        message.set_arg2(i32::from(fullscreen));
        // Same original sendToTarget ignores false; the actual Handler target
        // roots this complete enclosing IMM through cancellation/recycle.
        unsafe { crate::native_message::send_to_handler_delayed(message.as_raw(),
            self._owner.outward_handler().into_owned_native_handle(), 0) }
            .map(|_| ()).map_err(|failure| unsafe { CallbackFailure::from_owned_handle(failure) })
    }
}

struct BindResultObject(Arc<crate::native_input_bind_result::InputBindResult>);
impl crate::native_message::RustMessageObject for BindResultObject {
    fn as_any(&self) -> &dyn std::any::Any { self.0.as_ref() }
    fn identity(&self) -> native_handler_runtime::ObjectToken { self.0.object_token() }
    unsafe fn to_string_utf16(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        // This private producer obtains a fresh Message before its sole send,
        // so check-in-use never calls result.toString. A later diagnostic
        // consumer must pair the real session/Matrix strings, not return null.
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "InputBindResult.toString actual session/Matrix virtual reads are not yet paired")))
    }
}
