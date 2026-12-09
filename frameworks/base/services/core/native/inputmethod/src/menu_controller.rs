// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! InputMethodMenuController's constructor and startup updateKeyboardFromSettings.
use crate::input_method::{boundary, service::InputMethodManagerService, settings::InputMethodSettings,
    switching::SwitchingController, MethodMap};
#[cfg(target_os = "android")]
use native_framework::native_handler_runtime;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, Weak};

pub(super) struct InputMethodMenuController {
    _service: Weak<InputMethodManagerService>,
    settings: Arc<InputMethodSettings>,
    _switching: Arc<SwitchingController>,
    _method_map: Arc<Mutex<MethodMap>>,
    _window_manager: Option<crate::window_manager::window_manager_local_service::WindowManagerInternalBinding>,
    show_with_hard_keyboard: Mutex<bool>,
    // The original UI members are null at construction. Their first real construction
    // remains in showInputMethodMenu, outside this boot constructor/update prefix.
    switching_dialog: Mutex<Option<native_application_abi::LocalFieldValue>>,
    switching_dialog_title: Mutex<Option<native_application_abi::LocalFieldValue>>,
}

impl InputMethodMenuController {
    pub(super) fn switching_dialog_present(&self) -> bool {
        self.switching_dialog.lock().unwrap_or_else(|e| e.into_inner()).is_some()
    }
    pub(super) fn new(service: &Arc<InputMethodManagerService>) -> Self {
        Self { _service: Arc::downgrade(service), settings: service.settings.clone(),
            _switching: service.switching.clone(), _method_map: service.method_map.clone(),
            // Preserve the original second LocalServices lookup at this constructor point.
            _window_manager: crate::window_manager::window_manager_local_service::WindowManagerInternal::get()
                .map(crate::window_manager::window_manager_local_service::WindowManagerInternal::into_binding),
            show_with_hard_keyboard: Mutex::new(false),
            switching_dialog: Mutex::new(None), switching_dialog_title: Mutex::new(None) }
    }
    pub(super) fn update_keyboard_from_settings_locked(&self) -> Result<(), CallbackFailure> {
        let show = self.settings.show_ime_with_hard_keyboard()?;
        *self.show_with_hard_keyboard.lock().unwrap_or_else(|error| error.into_inner()) = show;
        if self.switching_dialog.lock().unwrap_or_else(|error| error.into_inner()).is_some()
            && self.switching_dialog_title.lock().unwrap_or_else(|error| error.into_inner()).is_some() {
            return Err(boundary("InputMethodMenuController's non-null dialog isShowing/setChecked is not yet paired"));
        }
        Ok(())
    }
    pub(super) fn handle_hard_keyboard_status_change(&self, _available: bool)
        -> Result<(), CallbackFailure> {
        // Original handleHardKeyboardStatusChange checks both original nullable UI fields
        // before dialog.isShowing/findView/setVisibility. Detached boot has those fields null;
        // a later actual dialog must use its real reader, not this constructor prefix.
        if self.switching_dialog.lock().unwrap_or_else(|error| error.into_inner()).is_some()
            && self.switching_dialog_title.lock().unwrap_or_else(|error| error.into_inner()).is_some() {
            return Err(boundary("InputMethodMenuController's non-null hard-key dialog update is not yet paired"));
        }
        Ok(())
    }
    pub(super) fn hide_input_method_menu_locked(&self) -> Result<(), CallbackFailure> {
        if self.switching_dialog.lock().unwrap_or_else(|e| e.into_inner()).is_some() {
            return Err(boundary("InputMethodMenuController non-null dismiss and UI/reset suffix is not yet paired"));
        }
        Ok(())
    }
}
