// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IMS inline-suggestion controller constructor and input-status state.
//! The constructor performs no Autofill service lookup or session creation.
use crate::native_abstract_input_method_service::service::InputMethodService;
use native_handler_runtime::{CallbackFailure, Handler, Looper};
use std::sync::{Mutex, Weak};

struct Fields {
    client_package: Option<Vec<u16>>,
    client_field: Option<std::sync::Arc<crate::native_autofill_id::AutofillId>>,
    input_started: bool,
    input_view_started: bool,
    // Original nullable mSession. A positive session is not created by onCreate;
    // its actual request/callback producer must be paired before accepting one.
    session: Option<native_application_abi::LocalFieldValue>,
}
pub(crate) struct InlineSuggestionSessionController {
    // Original three bound-method references are inward to the same Service.
    // Their active invocation promotes the whole object, not a permanent ring.
    service: Weak<InputMethodService>,
    // Distinct async Handler on Looper.getMainLooper, not the AT Handler identity.
    #[allow(dead_code)] // Retained constructor state for the original pending-session callback.
    main_handler: Handler,
    fields: Mutex<Fields>,
}
impl InlineSuggestionSessionController {
    pub(crate) fn notify_on_show_input_requested(&self) -> Result<(), CallbackFailure> {
        let session = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .session.clone();
        if session.is_some() {
            return Err(crate::native_abstract_input_method_service::service::unpaired("original inline session show-input callback"));
        }
        Ok(())
    }
    pub(crate) fn notify_on_start_input(&self, package: Option<Vec<u16>>,
        field: Option<std::sync::Arc<crate::native_autofill_id::AutofillId>>) -> Result<(), CallbackFailure> {
        // The original return occurs before changing any controller field.
        if package.is_none() || field.is_none() { return Ok(()); }
        let (old_package, old_field, session) = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.input_started = true;
            (std::mem::replace(&mut fields.client_package, package),
                std::mem::replace(&mut fields.client_field, field), fields.session.clone())
        };
        drop((old_package, old_field));
        if session.is_some() {
            let service = self.service.upgrade().ok_or_else(|| crate::native_abstract_input_method_service::service::unpaired(
                "same InlineSuggestionSessionController enclosing Service"))?;
            let (_, _source) = service.active()?;
            return Err(crate::native_abstract_input_method_service::service::unpaired("original positive inline session start callback"));
        }
        Ok(())
    }
    pub(crate) fn notify_on_start_input_view(&self) -> Result<(), CallbackFailure> {
        let session = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.input_view_started = true;
            fields.session.clone()
        };
        if session.is_some() {
            let service = self.service.upgrade().ok_or_else(|| crate::native_abstract_input_method_service::service::unpaired(
                "same InlineSuggestionSessionController enclosing Service"))?;
            let (_, _source) = service.active()?;
            return Err(crate::native_abstract_input_method_service::service::unpaired("original positive inline session start-view callback"));
        }
        Ok(())
    }
    pub(crate) fn new(service: Weak<InputMethodService>) -> Result<Self, CallbackFailure> {
        let queue = Looper::main_queue().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let main_handler = queue.create_handler(true, false);
        Ok(Self { service, main_handler, fields: Mutex::new(Fields {
            client_package: None, client_field: None, input_started: false,
            input_view_started: false, session: None,
        }) })
    }
    pub(crate) fn notify_on_finish_input(&self) -> Result<(), CallbackFailure> {
        let (retired_package, retired_field, session) = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let package = fields.client_package.take();
            let field = fields.client_field.take();
            fields.input_view_started = false;
            fields.input_started = false;
            (package, field, fields.session.clone())
        };
        drop((retired_package, retired_field));
        if session.is_some() {
            let service = self.service.upgrade().ok_or_else(|| crate::native_abstract_input_method_service::service::unpaired(
                "same InlineSuggestionSessionController enclosing Service"))?;
            let (_, _source) = service.active()?;
            return Err(crate::native_abstract_input_method_service::service::unpaired("original positive inline session finish callback"));
        }
        Ok(())
    }
    pub(crate) fn notify_on_finish_input_view(&self) -> Result<(), CallbackFailure> {
        let session = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.input_view_started = false;
            fields.session.clone()
        };
        if session.is_some() {
            let service = self.service.upgrade().ok_or_else(|| crate::native_abstract_input_method_service::service::unpaired(
                "same InlineSuggestionSessionController enclosing Service"))?;
            let (_, _source) = service.active()?;
            return Err(crate::native_abstract_input_method_service::service::unpaired("original positive inline session finish-view callback"));
        }
        Ok(())
    }
}
