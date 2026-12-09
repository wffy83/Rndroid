// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IInputMethodInvoker: the same typed proxy and checked RemoteException catch.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::{SpIBinder, Strong};
use native_framework::{native_handler_runtime::CallbackFailure,
    native_input_method_interface::{IInputMethod, InitParams, SoftInputRequest}};
use std::sync::Arc;

pub(super) struct InputMethodInvoker {
    target: Strong<dyn IInputMethod>,
}
impl InputMethodInvoker {
    pub(super) fn set_soft_input_visibility(&self, show: bool, request: SoftInputRequest)
        -> Result<bool, CallbackFailure> {
        let result = self.target.set_soft_input_visibility(show, request);
        let accepted = result.is_ok();
        let operation = if show { "showSoftInput" } else { "hideSoftInput" };
        self.finish_call(operation, result)?;
        Ok(accepted)
    }
    pub(super) fn update_editor_tool_type(&self, tool_type: i32) -> Result<(), CallbackFailure> {
        self.finish_call("updateEditorToolType", self.target.update_editor_tool_type(tool_type))
    }
    fn finish_call(&self, operation: &str, result: Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
        match result {
            Err(failure) if native_framework::native_binder_death::is_remote_callback_failure(&failure) => {
                if native_framework::native_binder_death::is_dead_object_callback_failure(&failure) { return Ok(()); }
                let original = native_throwable_sdk::borrowed_readout(&failure)
                    .ok_or_else(|| crate::input_method::boundary("IInputMethodInvoker RemoteException readout"))?;
                unsafe { native_framework::native_log_output::write_exception_utf16(
                    native_framework::native_log_output::SYSTEM, 5,
                    &"InputMethodManagerService".to_utf16_vec(),
                    &format!("IPC failed at IInputMethodInvoker#{operation}").to_utf16_vec(),
                    original) }.map(|_| ()).map_err(|error|
                        native_framework::native_log_wtf::LogPrintFailure::from(error).into_callback_failure())
            },
            result => result,
        }
    }
    pub(super) fn on_nav_button_flags_changed(&self, flags: i32) -> Result<(), CallbackFailure> {
        self.finish_call("onNavButtonFlagsChanged", self.target.on_nav_button_flags_changed(flags))
    }
    pub(super) fn bind_input(&self, binding: Arc<native_framework::native_input_binding::InputBinding>)
        -> Result<(), CallbackFailure> {
        self.finish_call("bindInput", self.target.bind_input(Some(binding)))
    }
    pub(super) fn unbind_input(&self) -> Result<(), CallbackFailure> {
        self.finish_call("unbindInput", self.target.unbind_input())
    }
    pub(super) fn set_session_enabled(&self,
        session: Strong<dyn native_framework::native_input_method_session::IInputMethodSession>,
        enabled: bool) -> Result<(), CallbackFailure> {
        self.finish_call("setSessionEnabled", self.target.set_session_enabled(Some(session), enabled))
    }
    pub(super) fn start_input(&self, token: binder::SpIBinder, connection: Option<binder::SpIBinder>,
        editor: Option<Arc<native_framework::native_editor_info::EditorInfo>>, restarting: bool,
        flags: i32, dispatcher: Option<Arc<native_framework::ImeOnBackInvokedDispatcher>>)
        -> Result<(), CallbackFailure> {
        let params = native_framework::native_input_method_interface::StartInputParams {
            start_input_token: Some(token), remote_input_connection: connection, editor_info: editor,
            restarting, navigation_bar_flags: flags, ime_dispatcher: dispatcher,
        };
        self.finish_call("startInput", self.target.start_input(Some(params)))
    }
    pub(super) fn create(target: Option<Strong<dyn IInputMethod>>)
        -> Result<Option<Arc<Self>>, CallbackFailure> {
        let Some(target) = target else { return Ok(None); };
        // Original Binder.isProxy(IInterface) compares interface and asBinder,
        // not Binder.isRemote: a local Binder with no matching local interface
        // still has the generated proxy allocation and passes this check.
        if !target.is_proxy() {
            let mut message = target.to_string_utf16()?;
            message.extend(" must have been a BinderProxy.".encode_utf16());
            return Err(native_throwable_sdk::unsupported_operation_message(Some(&message)));
        }
        Ok(Some(Arc::new(Self { target })))
    }
    pub(super) fn as_binder(&self) -> SpIBinder { self.target.as_binder() }
    pub(super) fn create_session(&self, channel: Arc<native_framework::native_framework_input_channel::InputChannel>,
        callback: SpIBinder) -> Result<(), CallbackFailure> {
        match self.target.create_session(Some(channel), Some(callback)) {
            Err(failure) if native_framework::native_binder_death::is_remote_callback_failure(&failure) => {
                if native_framework::native_binder_death::is_dead_object_callback_failure(&failure) { return Ok(()); }
                let original = native_throwable_sdk::borrowed_readout(&failure)
                    .ok_or_else(|| crate::input_method::boundary("IInputMethodInvoker RemoteException readout"))?;
                unsafe { native_framework::native_log_output::write_exception_utf16(
                    native_framework::native_log_output::SYSTEM, 5,
                    &"InputMethodManagerService".to_utf16_vec(),
                    &"IPC failed at IInputMethodInvoker#createSession".to_utf16_vec(),
                    original) }.map(|_| ()).map_err(|error|
                        native_framework::native_log_wtf::LogPrintFailure::from(error).into_callback_failure())
            },
            result => result,
        }
    }
    pub(super) fn initialize_internal(&self, token: &SpIBinder,
        privileged_operations: SpIBinder, navigation_bar_flags: i32)
        -> Result<(), CallbackFailure> {
        let mut params = InitParams::default();
        params.token = Some(token.clone());
        params.privileged_operations = Some(privileged_operations);
        params.navigation_bar_flags = navigation_bar_flags;
        match self.target.initialize_internal(Some(params)) {
            Err(failure) if native_framework::native_binder_death::is_remote_callback_failure(&failure) => {
                if native_framework::native_binder_death::is_dead_object_callback_failure(&failure) {
                    return Ok(()); // Original DEBUG=false DeadObjectException suppresses the log.
                }
                let original = native_throwable_sdk::borrowed_readout(&failure)
                    .ok_or_else(|| crate::input_method::boundary("IInputMethodInvoker RemoteException readout"))?;
                // This is the actual selected wrapper caller represented by the
                // original stack[4], not a transport diagnostic substituted for Throwable.
                unsafe { native_framework::native_log_output::write_exception_utf16(
                    native_framework::native_log_output::SYSTEM, 5,
                    &"InputMethodManagerService".to_utf16_vec(),
                    &"IPC failed at IInputMethodInvoker#initializeInternal".to_utf16_vec(),
                    original) }.map(|_| ()).map_err(|error|
                        native_framework::native_log_wtf::LogPrintFailure::from(error).into_callback_failure())
            },
            result => result,
        }
    }
}
