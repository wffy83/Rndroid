// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AutofillSuggestionsController's constructor and original nullable request members.
use crate::input_method::{MethodMap, service::InputMethodManagerService, settings::InputMethodSettings};
#[cfg(target_os = "android")]
use native_framework::native_application_abi;
use std::sync::{Arc, Mutex, Weak};

// Preserve original constructor state/roots; subsequent nonempty consumers remain unpaired.
#[allow(dead_code)]
struct CreateInlineSuggestionsRequest {
    request_info: native_application_abi::SharedReference,
    callback: binder::SpIBinder,
    package_name: String,
}
// Preserve original constructor state/roots; subsequent nonempty consumers remain unpaired.
#[allow(dead_code)]
struct Fields {
    pending_request: Option<CreateInlineSuggestionsRequest>,
    request_callback: Option<binder::SpIBinder>,
}
// Preserve original constructor state/roots; subsequent nonempty consumers remain unpaired.
#[allow(dead_code)]
pub(super) struct AutofillSuggestionsController {
    // Member backedge; real Binder requests/callbacks must root the original service.
    service: Weak<InputMethodManagerService>,
    method_map: Arc<Mutex<MethodMap>>,
    settings: Arc<InputMethodSettings>,
    fields: Mutex<Fields>,
}
impl AutofillSuggestionsController {
    pub(super) fn perform_on_create_inline_suggestions_request(&self)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        if self.fields.lock().unwrap_or_else(|e| e.into_inner()).pending_request.is_none() {
            return Ok(());
        }
        Err(crate::input_method::boundary("Autofill actual pending inline suggestions request is not yet paired"))
    }
    pub(super) fn invalidate_session(&self)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let callback = self.fields.lock().unwrap_or_else(|e| e.into_inner()).request_callback.clone();
        if callback.is_some() {
            return Err(crate::input_method::boundary("Autofill actual inline session invalidated callback producer"));
        }
        Ok(())
    }
    pub(super) fn new(service: &Arc<InputMethodManagerService>) -> Self {
        Self { service: Arc::downgrade(service), method_map: service.method_map.clone(),
            settings: service.settings.clone(), fields: Mutex::new(Fields {
                pending_request: None, request_callback: None }) }
    }
}
