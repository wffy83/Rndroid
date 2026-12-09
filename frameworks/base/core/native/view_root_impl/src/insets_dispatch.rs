// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Binder-caller Insets dispatch prefix and the same Root H consumers.
//! These calls retain the actual nullable State, array and tracker token. The
//! only State copy is Java's explicit same-process copy constructor branch.
#[cfg(native_framework_libcore)]
use crate::native_binder_process_owner as native_binder_process;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use crate::native_insets_source_control::{ControlList, InsetsSourceControl};
use crate::native_insets_state::InsetsState;
use crate::native_ime_tracker_token::Token;

impl ViewRootImpl {
    pub(super) fn prepare_control_change(&self, mut state: Option<Arc<Mutex<InsetsState>>>,
        controls: Option<Arc<ControlList>>)
        -> Result<(Option<Arc<Mutex<InsetsState>>>, Option<Arc<ControlList>>), CallbackFailure> {
        if native_binder_process::calling_pid() == std::process::id() as i32 {
            // Java initializes the new State before dereferencing its nullable
            // constructor argument. Its sources are the actual deep-copy branch.
            let mut copy = InsetsState::new();
            {
                let original = state.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let original = original.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                copy.set(&original, true);
            }
            state = Some(Arc::new(Mutex::new(copy)));
            if let Some(controls) = &controls {
                // This changes the caller's SAME local array, in reverse order.
                // A later null/constructor failure keeps preceding replacements.
                for index in (0..controls.len()).rev() {
                    let original = unsafe { controls.get(index) }
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    let copy = InsetsSourceControl::copy_of(&original)?;
                    unsafe { controls.set(index, Some(Arc::new(copy))); }
                }
            }
        }
        let translator = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .translator.clone();
        if let Some(translator) = translator {
            match &state {
                Some(state) => translator.translate_insets_state_in_screen_to_app_window(
                    Some(&mut state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)))?,
                None => translator.translate_insets_state_in_screen_to_app_window(None)?,
            }
            translator.translate_source_controls_in_screen_to_app_window(controls.as_deref())?;
        }
        let ime_visible = state.as_ref().map_or(false, |state|
            state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .is_source_or_default_visible(crate::native_insets_source_client::ID_IME, 8));
        if ime_visible {
            let tracing = crate::native_ime_tracing::get_instance()?;
            self.trigger_control_client_dump(&tracing,
                &"ViewRootImpl#dispatchInsetsControlChanged".to_utf16_vec())?;
        }
        Ok((state, controls))
    }

    pub(super) fn trigger_control_client_dump(&self, tracing: &crate::native_ime_tracing::ImeTracing,
        where_: &[u16]) -> Result<(), CallbackFailure> {
        // Original getHost().getInputMethodManager argument is evaluated even
        // when tracing is disabled. The same Context getter supports this
        // original Binder calling thread; no APP main-only Rc is borrowed here.
        let imm = self.context.input_method_manager()?.as_ref()
            .map(crate::native_input_method_manager::InputMethodManager::from_reference);
        tracing.trigger_client_dump(Some(where_),
            imm.as_deref().map(|imm| imm as &dyn crate::native_ime_tracing::ClientDump), None)
    }

    pub(super) unsafe fn control_change_on_handler(&self,
        state: Option<Arc<Mutex<InsetsState>>>, controls: Option<Arc<ControlList>>)
        -> Result<(), CallbackFailure> {
        let controller = self.insets_controller.get().expect("original Controller field assigned");
        controller.on_state_changed_reference(state.as_ref())?;
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).added {
            controller.on_controls_changed(controls.as_deref())?;
        } else if let Some(controls) = &controls {
            for index in 0..controls.len() {
                if let Some(control) = controls.get(index) {
                    control.release(|leash| leash.release())?;
                }
            }
        }
        Ok(())
    }

    pub(super) unsafe fn request_insets_on_handler(&self, show: bool, types: i32, from_ime: bool,
        token: Option<Arc<Token>>) -> Result<(), CallbackFailure> {
        crate::native_ime_tracker::for_logging()?.on_progress(token.as_deref(), if show { 30 } else { 31 })?;
        let controller = self.insets_controller.get().expect("original Controller field assigned");
        if show {
            if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view.is_none() {
                crate::native_log_output::error_record(crate::native_log_output::MAIN, "ViewRootImpl", &format!(
                        "Calling showInsets({types},{from_ime}) on window that no longer has views."
                    ));
            }
            self.clear_low_profile_mode_if_needed(types, from_ime)?;
            controller.show(types, from_ime, token)
        } else { controller.hide(types, from_ime, token) }
    }

    unsafe fn clear_low_profile_mode_if_needed(&self, types: i32, from_ime: bool)
        -> Result<(), CallbackFailure> {
        let dispatch = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let info = &mut fields.compatible_visibility;
            if types & 519 == 0 || from_ime || info.global_visibility & 1 == 0 { return Ok(()); }
            info.global_visibility &= !1;
            info.local_changes |= 1;
            let visibility = info.global_visibility;
            fields.dispatched_system_ui_visibility != visibility
        };
        if dispatch {
            self.handler.remove_messages(17);
            let message = native_message_client::Message::obtain();
            message.set_what(17);
            let _posted = message.send_to_handler(&self.outward_handler()?)?;
        }
        Ok(())
    }
}
