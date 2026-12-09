// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original HandwritingModeController's same-Looper constructor/nullable members.
//! Non-null spy/channel/event production is not supplied by this constructor prefix.

use crate::input_method::{boundary, service::InputMethodManagerService};
#[cfg(target_os = "android")]
use native_framework::{native_application_abi, native_handler_runtime, native_log_output};
use native_handler_runtime::{CallbackFailure, Handler, MessageQueue};
use std::sync::{Arc, Mutex, Weak};

struct Fields {
    // Original retained member/initial state; its subsequent consumer remains unpaired.
    #[allow(dead_code)]
    current_display: i32,
    current_request: i32,
    handwriting_buffer: Option<Vec<native_application_abi::LocalFieldValue>>,
    event_receiver: Option<native_application_abi::LocalFieldValue>,
    surface: Option<native_application_abi::LocalFieldValue>,
    recording_gesture: bool,
    delegate_package: Option<String>, delegator_package: Option<String>,
    delegation_timeout_handler: Option<Handler>,
    // Original retained member/initial state; its subsequent consumer remains unpaired.
    #[allow(dead_code)]
    delegation_timeout_runnable: Option<native_handler_runtime::ObjectToken>,
}
pub(super) struct HandwritingModeController {
    // Original retained member/initial state; its subsequent consumer remains unpaired.
    #[allow(dead_code)]
    looper: MessageQueue,
    // Original retained member/initial state; its subsequent consumer remains unpaired.
    #[allow(dead_code)]
    input_manager: Option<crate::native_input_configuration::InputManagerInternal>,
    // Original retained member/initial state; its subsequent consumer remains unpaired.
    #[allow(dead_code)]
    window_manager: Option<crate::window_manager::window_manager_local_service::WindowManagerInternalBinding>,
    // Original InkWindowInitializer member. A future queued execution must separately
    // retain its actual service through return, not treat this Weak as an escaping root.
    // Original retained member/initial state; its subsequent consumer remains unpaired.
    #[allow(dead_code)]
    ink_initializer: Weak<InputMethodManagerService>,
    fields: Mutex<Fields>,
}
impl HandwritingModeController {
    pub(super) fn new(looper: MessageQueue, service: &Arc<InputMethodManagerService>) -> Self {
        let input_manager = crate::native_input_configuration::get_input_manager_internal();
        let window_manager = crate::window_manager::window_manager_local_service::WindowManagerInternal::get()
            .map(crate::window_manager::window_manager_local_service::WindowManagerInternal::into_binding);
        Self { looper, input_manager, window_manager, ink_initializer: Arc::downgrade(service),
            fields: Mutex::new(Fields { current_display: -1, current_request: 0,
                handwriting_buffer: None, event_receiver: None, surface: None,
                recording_gesture: false, delegate_package: None, delegator_package: None,
                delegation_timeout_handler: None, delegation_timeout_runnable: None }) }
    }
    pub(super) fn current_request_id(&self) -> Option<i32> {
        let fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
        if fields.surface.is_some() { return Some(fields.current_request); }
        drop(fields);
        native_log_output::error_record(native_log_output::SYSTEM, "HandwritingModeController",
            "Cannot get requestId: Handwriting was not initialized.");
        None
    }
    pub(super) fn reset(&self) -> Result<(), CallbackFailure> {
        let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
        // The original three null guards select no disposal in this constructor state.
        // Actual non-null objects require their original dispose/recycle/remove callee;
        // a root's Drop or a null substitute does not implement that lifecycle.
        if fields.event_receiver.is_some() || fields.handwriting_buffer.is_some()
            || fields.surface.is_some() {
            return Err(boundary("HandwritingModeController non-null spy reset is not yet paired"));
        }
        if fields.delegation_timeout_handler.is_some() {
            return Err(boundary("HandwritingModeController delegation timeout removal is not yet paired"));
        }
        fields.delegate_package = None;
        fields.delegator_package = None;
        fields.recording_gesture = false;
        Ok(())
    }
}
