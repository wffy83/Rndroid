// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original KLM device changes, IME enumeration and persistent layout mutations.
use super::*;
use native_framework::native_framework_input_device::InputDeviceIdentifier;
use std::collections::HashSet;

impl KeyboardLayoutManager {
    pub(super) fn reload_on_handler(&self) -> Result<(), CallbackFailure> {
        let owner = self.same.upgrade().expect("live KeyboardLayoutManager callback owner");
        let dispatcher: Arc<dyn TypedEventDispatcher<KeyboardLayoutMessage>> =
            Arc::new(KeyboardLayoutMessageDispatcher { owner });
        match self.handler.typed(dispatcher).send(KeyboardLayoutMessage::ReloadLayouts,
            MessageOptions { what: MSG_RELOAD_KEYBOARD_LAYOUTS, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    fn ime_info_for_layout_mapping(&self) -> Result<Vec<KeyboardImeInfo>, CallbackFailure> {
        let users = self.context.user_manager().map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let reference = self.context.input_method_manager()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let manager = native_framework::native_input_method_manager::InputMethodManager::from_reference(&reference);
        let internal = crate::input_method::InputMethodManagerService::get_local_service();
        let mut result = Vec::new();
        for user_id in users.user_handles(true)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)? {
            let Some(internal) = &internal else { continue; };
            for info in internal.enabled_input_method_list_as_user(user_id)? {
                let subtypes = manager.enabled_input_method_subtype_list(Some(&info), true)?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                for subtype in subtypes {
                    let subtype = subtype.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    if !subtype.is_suitable_for_physical_keyboard_layout_mapping() { continue; }
                    let subtype_handle = InputMethodSubtypeHandle::of(info.id(), Some(subtype.hash_code()));
                    result.push(KeyboardImeInfo { user_id, subtype_handle, subtype: Some(subtype) });
                }
            }
        }
        Ok(result)
    }

    // The legacy device-change path already holds the original mDataStore monitor.
    // Pass its storage borrow through the original nested getter/setter operations;
    // never acquire the non-recursive Rust storage mutex again.
    fn current_layout_locked(&self, store: &mut PersistentDataStore, identifier: &InputDeviceIdentifier)
        -> Result<Option<String>, CallbackFailure> {
        if self.use_new_settings_ui()? {
            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM,
                KEYBOARD_LAYOUT_TAG, "getCurrentKeyboardLayoutForInputDevice API not supported");
            return Ok(None);
        }
        let key = self.layout_descriptor(identifier)?;
        let mut layout = store.get_current_keyboard_layout(&key).map_err(backlight_callback_error)?;
        let descriptor = identifier.descriptor().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let descriptor = String::from_utf16(descriptor).map_err(CallbackFailure::new)?;
        if layout.is_none() && key != descriptor {
            layout = store.get_current_keyboard_layout(&descriptor).map_err(backlight_callback_error)?;
        }
        Ok(layout)
    }

    fn set_current_layout_locked(&self, store: &mut PersistentDataStore,
        identifier: &InputDeviceIdentifier, layout: &str) -> Result<(), CallbackFailure> {
        if self.use_new_settings_ui()? {
            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM,
                KEYBOARD_LAYOUT_TAG, "setCurrentKeyboardLayoutForInputDevice API not supported");
            return Ok(());
        }
        let key = self.layout_descriptor(identifier)?;
        let outcome = (|| {
            if store.set_current_keyboard_layout(&key, layout).map_err(backlight_callback_error)? {
                self.reload_on_handler()?;
            }
            Ok(())
        })();
        // Original finally runs even after a committed mutation or failed Handler send.
        store.save_if_needed().map_err(backlight_callback_error)?;
        outcome
    }

    pub(super) fn on_input_device_changed(&self, id: i32) -> Result<(), CallbackFailure> {
        let manager = self.context.input_manager().map_err(backlight_callback_error)?;
        let device = manager.input_device(id).map_err(backlight_callback_error)?;
        let Some(device) = device.filter(|device| !device.is_virtual() && device.is_full_keyboard()) else {
            return Ok(());
        };
        let config = self.configured_keyboards.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .entry(id).or_default().clone();
        let identifier = unsafe { native_framework::native_input_manager_global::with_device_for_platform(
            device.borrowed_owner_handle(), |device| device.identifier()) };
        let notify = if !self.use_new_settings_ui()? {
            let mut store = self.data_store.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut layout = self.current_layout_locked(&mut store, &identifier)?;
            if layout.is_none() {
                layout = unsafe { native_framework::native_input_manager_global::with_device_for_platform(
                    device.borrowed_owner_handle(), |device| self.legacy_default_layout(device)) }?;
                if let Some(layout) = &layout { self.set_current_layout_locked(&mut store, &identifier, layout)?; }
            }
            let missing = layout.is_none();
            config.lock().unwrap_or_else(std::sync::PoisonError::into_inner).current_layout = layout;
            missing
        } else {
            let key = self.layout_descriptor(&identifier)?;
            let mut selected = HashSet::new();
            for ime in self.ime_info_for_layout_mapping()? {
                match self.layout_for_identifier(&identifier, Some(&ime))? {
                    Some(layout) => { selected.insert(layout); },
                    None => { selected.clear(); break; },
                }
            }
            let selected = Arc::new(selected);
            config.lock().unwrap_or_else(std::sync::PoisonError::into_inner).configured_layouts = Some(selected.clone());
            {
                let _ime_lock = self.ime_info_lock.enter();
                let ime = self.current_ime_info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
                let layout = self.layout_for_identifier(&identifier, ime.as_ref())?;
                let changed = {
                    let mut config = config.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    if config.current_layout == layout { false }
                    else { config.current_layout = layout; true }
                };
                if changed { self.reload_on_handler()?; }
            }
            let mut store = self.data_store.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let outcome = store.set_selected_keyboard_layouts(&key, &selected).map_err(backlight_callback_error);
            store.save_if_needed().map_err(backlight_callback_error)?;
            outcome?
        };
        if notify { self.maybe_update_notification()?; }
        Ok(())
    }
}
