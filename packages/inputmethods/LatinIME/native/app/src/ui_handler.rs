// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! LatinIME.UIHandler / LeakGuardHandlerWrapper on its original Looper.
use native_application_abi::SharedReference;
use native_handler_runtime::{CallbackFailure, Handler, Looper};
use native_message_client::{handler_with_dispatch, HandlerSubclass, Message};
use std::sync::{Arc, Mutex, Weak};
use super::latin_ime::LatinIME;

#[allow(dead_code)] // Original UIHandler editor/pending state remains before input message consumers.
struct Fields {
    suggestion_delay: i32, shift_delay: i32,
    orientation_changing: bool, pending_successive_callback: bool,
    pending_start_input: bool, pending_finish_input_view: bool,
    pending_finish_input: bool,
    applied_editor_info: Option<native_input_method_service_client::EditorInfo>,
}
impl Fields {
    fn reset_pending_ims_callback(&mut self) {
        self.pending_finish_input_view = false;
        self.pending_finish_input = false;
        self.pending_start_input = false;
    }
}
/// The subclass state is held by the SAME shared Handler binding. It does not
/// own that Handler again. LatinIME.mHandler owns the public handle; accepted
/// Message.target retains it after LatinIME dies, while this owner stays weak.
pub(crate) struct UIHandler {
    owner: Weak<LatinIME>,
    fields: Mutex<Fields>,
}
impl UIHandler {
    pub(crate) fn cancel_update_suggestion_strip(handler: &Handler) {
        const MSG_UPDATE_SUGGESTION_STRIP: i32 = 2;
        handler.remove_messages(MSG_UPDATE_SUGGESTION_STRIP);
    }

    pub(crate) fn start_orientation_changing(&self, handler: &Handler) -> Result<(), CallbackFailure> {
        handler.remove_messages(1);
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.reset_pending_ims_callback();
            fields.orientation_changing = true;
        }
        if let Some(owner) = self.owner.upgrade() {
            if owner.base()?.is_input_view_shown() { owner.save_keyboard_state()?; }
        }
        Ok(())
    }

    pub(crate) fn on_start_input_view(&self, handler: &Handler,
        editor: Option<native_input_method_service_client::EditorInfo>, restarting: bool)
        -> Result<(), CallbackFailure> {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if handler.has_messages(1, None)
            && equivalent_editor_for_keyboard(editor.as_ref(), fields.applied_editor_info.as_ref()) {
            fields.reset_pending_ims_callback();
            return Ok(());
        }
        if fields.pending_successive_callback {
            fields.pending_successive_callback = false;
            fields.reset_pending_ims_callback();
            drop(fields);
            let message = native_message_client::Message::obtain();
            message.set_what(1);
            message.send_delayed_to_handler(handler, 800)?;
        } else {
            drop(fields);
        }
        if let Some(owner) = self.owner.upgrade() {
            self.execute_pending(&owner, editor.as_ref(), restarting)?;
            owner.on_start_input_view_internal(editor.as_ref(), restarting)?;
            let retired = std::mem::replace(&mut self.fields.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).applied_editor_info, editor);
            drop(retired);
        }
        handler.remove_messages(9);
        Ok(())
    }
    fn execute_pending(&self, owner: &LatinIME, info: Option<&native_input_method_service_client::EditorInfo>,
        restarting: bool) -> Result<(), CallbackFailure> {
        // Each field is read after preceding reentrant callbacks, not captured
        // as a tuple; no storage lock crosses a virtual APP callback.
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pending_finish_input_view {
            let finishing = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pending_finish_input;
            owner.on_finish_input_view_internal(finishing)?;
        }
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pending_finish_input {
            owner.on_finish_input_internal()?;
        }
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pending_start_input {
            owner.on_start_input_internal(info, restarting)?;
        }
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.reset_pending_ims_callback();
        Ok(())
    }
    pub(crate) fn on_start_input(&self, handler: &Handler, info: Option<native_input_method_service_client::EditorInfo>,
        restarting: bool) -> Result<(), CallbackFailure> {
        if handler.has_messages(1, None) {
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pending_start_input = true;
            return Ok(());
        }
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.orientation_changing && restarting {
                fields.orientation_changing = false;
                fields.pending_successive_callback = true;
            }
        }
        if let Some(owner) = self.owner.upgrade() {
            self.execute_pending(&owner, info.as_ref(), restarting)?;
            owner.on_start_input_internal(info.as_ref(), restarting)?;
        }
        Ok(())
    }
    /// Original UIHandler.onFinishInputView, including the delayed MSG_DEALLOCATE_MEMORY.
    pub(crate) fn on_finish_input_view(&self, handler: &Handler, finishing: bool) -> Result<(), CallbackFailure> {
        if handler.has_messages(1, None) {
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pending_finish_input_view = true;
            return Ok(());
        }
        if let Some(owner) = self.owner.upgrade() {
            owner.on_finish_input_view_internal(finishing)?;
            let retired = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).applied_editor_info.take();
            drop(retired);
        }
        if !handler.has_messages(9, None) {
            let message = native_message_client::Message::obtain();
            message.set_what(9);
            message.send_delayed_to_handler(handler, 10_000)?;
        }
        Ok(())
    }
    pub(crate) fn on_finish_input(&self, handler: &Handler) -> Result<(), CallbackFailure> {
        if handler.has_messages(1, None) {
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pending_finish_input = true;
        } else if let Some(owner) = self.owner.upgrade() {
            self.execute_pending(&owner, None, false)?;
            owner.on_finish_input_internal()?;
        }
        Ok(())
    }
    pub(crate) fn on_create(&self) -> Result<(), CallbackFailure> {
        let Some(owner) = self.owner.upgrade() else { return Ok(()); };
        let resources = owner.base()?.resources()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let suggestion_delay = resources.integer(super::resource_ids::CONFIG_DELAY_IN_MILLISECONDS_TO_UPDATE_SUGGESTIONS)
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .suggestion_delay = suggestion_delay;
        let shift_delay = resources.integer(super::resource_ids::CONFIG_DELAY_IN_MILLISECONDS_TO_UPDATE_SHIFT_STATE)
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).shift_delay = shift_delay;
        Ok(())
    }
    pub(crate) fn new(owner: Weak<LatinIME>, application: &SharedReference)
        -> Result<(Handler, Arc<Self>), CallbackFailure> {
        let state = Arc::new(Self { owner, fields: Mutex::new(Fields {
            suggestion_delay: 0, shift_delay: 0, orientation_changing: false,
            pending_successive_callback: false, pending_start_input: false,
            pending_finish_input_view: false, pending_finish_input: false,
            applied_editor_info: None,
        }) });
        // All metadata and callbacks belong to this real APP class. The
        // resident binding separately retains its already-published Application
        // code root until APP release returns; no source field self-unloads.
        let queue = Looper::current_queue();
        let handler = handler_with_dispatch(queue.as_ref(), state.clone(), application)?;
        Ok((handler, state))
    }
    fn handle_message(&self, message: &native_message_client::Message)
        -> Result<(), CallbackFailure> {
        // Original getOwnerInstance null check comes before switch and target
        // operations. An accepted Message does not keep the enclosing IME alive.
        let Some(owner) = self.owner.upgrade() else { return Ok(()); };
        match message.scalars().what {
            1 => Ok(()), // Original switch has no case for MSG_PENDING_IMS_CALLBACK.
            8 => {
                native_log_output::info_nullable(native_log_output::MAIN,
                    Some(&"LatinIME".encode_utf16().collect::<Vec<_>>()),
                    Some(&"Timeout waiting for dictionary load".encode_utf16().collect::<Vec<_>>()))?;
                Ok(())
            }
            0..=11 => owner.handle_ui_message(message),
            _ => Ok(()), // Original switch has no default body.
        }
    }
}

fn equivalent_editor_for_keyboard(a: Option<&native_input_method_service_client::EditorInfo>,
    b: Option<&native_input_method_service_client::EditorInfo>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => a.input_type() == b.input_type()
            && a.ime_options() == b.ime_options() && a.private_ime_options() == b.private_ime_options(),
        _ => false,
    }
}
impl HandlerSubclass for UIHandler {
    const CLASS_NAME: &'static str = "com.android.inputmethod.latin.LatinIME$UIHandler";

    fn handle_message(&self, message: &Message) -> Result<(), CallbackFailure> {
        UIHandler::handle_message(self, message)
    }
}
