// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! KeyboardLayoutManager notifications through the original Context/PI/NMS owners.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{KeyboardLayoutManager, CallbackFailure, backlight_callback_error, resources as ids};
use native_framework::native_system_resources_client::Resources;
use native_framework::native_system_resources::resource_string_arguments;
use native_framework::native_input_manager_global_client::InputDevice;
use native_framework::native_notification::Builder;
use native_framework::native_bundle::{Bundle, BundleWriteEntry, BundleWriteValue};
use native_framework::native_intent::{Intent, ParcelledIntent};
use native_framework::native_binder_death::failure::status_to_callback_failure;

const NOTE_SELECT_KEYBOARD_LAYOUT: i32 = 19;

fn resource_string(resources: &Resources, id: u32) -> Result<Vec<u16>, CallbackFailure> {
    Ok(resources.string(id).map_err(|error| error.into_callback_failure())?.to_utf16_vec())
}

impl KeyboardLayoutManager {
    fn notification_resources(&self) -> Result<Resources, CallbackFailure> {
        self.context.context_resources().map_err(|error| error.into_callback_failure())?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    fn first_keyboard_id(&self) -> Result<i32, CallbackFailure> {
        self.configured_keyboards.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .keys().next().copied().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)
    }

    pub(super) fn maybe_update_notification(&self) -> Result<(), CallbackFailure> {
        let count = self.configured_keyboards.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
        if count == 0 {
            if let Some(manager) = self.context.notification_manager().map_err(status_to_callback_failure)? {
                manager.cancel_as_user(None, NOTE_SELECT_KEYBOARD_LAYOUT, -1)?;
            }
            return Ok(());
        }
        for index in 0..count {
            let config = self.configured_keyboards.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .values().nth(index).cloned().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            let configured = config.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .configured_layouts.as_ref().map_or(false, |layouts| !layouts.is_empty());
            if !configured { return self.show_missing_notification(); }
        }
        self.show_configured_notification()
    }

    fn show_missing_notification(&self) -> Result<(), CallbackFailure> {
        let resources = self.notification_resources()?;
        let content = resource_string(&resources, ids::SELECT_KEYBOARD_LAYOUT_NOTIFICATION_MESSAGE)?;
        let count = self.configured_keyboards.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
        if count == 1 {
            let manager = self.context.input_manager().map_err(backlight_callback_error)?;
            let Some(device) = manager.input_device(self.first_keyboard_id()?).map_err(backlight_callback_error)? else {
                return Ok(());
            };
            let name = unsafe { native_framework::native_input_manager_global::with_device_for_platform(
                device.borrowed_owner_handle(), |device| device.name()) };
            let title = resource_string_arguments(&resources, ids::SELECT_KEYBOARD_LAYOUT_NOTIFICATION_TITLE,
                &[name.as_deref()])?;
            self.show_keyboard_notification(title, content, Some(&device))
        } else {
            self.show_keyboard_notification(resource_string(&resources,
                ids::SELECT_MULTIPLE_KEYBOARDS_LAYOUT_NOTIFICATION_TITLE)?, content, None)
        }
    }

    fn show_configured_notification(&self) -> Result<(), CallbackFailure> {
        let resources = self.notification_resources()?;
        let count = self.configured_keyboards.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
        if count != 1 {
            return self.show_keyboard_notification(
                resource_string(&resources, ids::KEYBOARD_LAYOUT_NOTIFICATION_MULTIPLE_SELECTED_TITLE)?,
                resource_string(&resources, ids::KEYBOARD_LAYOUT_NOTIFICATION_MULTIPLE_SELECTED_MESSAGE)?, None);
        }
        let manager = self.context.input_manager().map_err(backlight_callback_error)?;
        let device = manager.input_device(self.first_keyboard_id()?).map_err(backlight_callback_error)?;
        let config = self.configured_keyboards.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .values().next().cloned().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
        let Some(device) = device else { return Ok(()); };
        let selected = config.lock().unwrap_or_else(std::sync::PoisonError::into_inner).configured_layouts.clone();
        let Some(selected) = selected.filter(|layouts| !layouts.is_empty()) else { return Ok(()); };
        let name = unsafe { native_framework::native_input_manager_global::with_device_for_platform(
            device.borrowed_owner_handle(), |device| device.name()) };
        let title = resource_string_arguments(&resources, ids::KEYBOARD_LAYOUT_NOTIFICATION_SELECTED_TITLE,
            &[name.as_deref()])?;
        let content = self.configured_notification_text(&selected)?;
        self.show_keyboard_notification(title, content, Some(&device))
    }

    fn configured_notification_text(&self, selected: &std::collections::HashSet<String>)
        -> Result<Vec<u16>, CallbackFailure> {
        let resources = self.notification_resources()?;
        let mut labels = Vec::new();
        for descriptor in selected {
            let mut found = None;
            let package = self.current_package_name.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            super::super::keyboard_layout_scan::visit_layout(&self.context, package.as_deref(), descriptor,
                |_, _, layout| { found = Some(layout.label().to_utf16_vec()); Ok(()) })?;
            labels.push(found.ok_or_else(native_throwable_sdk::null_pointer_failure)?);
        }
        labels.sort_unstable(); // Original String Comparable order, in UTF-16 units.
        let id = match labels.len() {
            1 => ids::KEYBOARD_LAYOUT_NOTIFICATION_ONE_SELECTED_MESSAGE,
            2 => ids::KEYBOARD_LAYOUT_NOTIFICATION_TWO_SELECTED_MESSAGE,
            3 => ids::KEYBOARD_LAYOUT_NOTIFICATION_THREE_SELECTED_MESSAGE,
            _ => ids::KEYBOARD_LAYOUT_NOTIFICATION_MORE_THAN_THREE_SELECTED_MESSAGE,
        };
        let count = match labels.len() { 1 => 1, 2 => 2, _ => 3 };
        let mut arguments = Vec::new();
        for index in 0..count {
            arguments.push(Some(labels.get(index).ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?.as_slice()));
        }
        resource_string_arguments(&resources, id, &arguments)
    }

    fn show_keyboard_notification(&self, title: Vec<u16>, content: Vec<u16>, device: Option<&InputDevice>)
        -> Result<(), CallbackFailure> {
        let Some(manager) = self.context.notification_manager().map_err(status_to_callback_failure)? else {
            return Ok(());
        };
        let mut intent = ParcelledIntent { value: Intent::with_action("android.settings.HARD_KEYBOARD_SETTINGS"),
            ..ParcelledIntent::default() };
        if let Some(device) = device {
            let identifier = unsafe { native_framework::native_input_manager_global::with_device_for_platform(
                device.borrowed_owner_handle(), |device| device.identifier()) };
            // The existing Bundle callback carries raw Parcel status. Preserve this
            // original owner's richer write failure across that synchronous call.
            let failure = std::cell::RefCell::new(None);
            let write = |parcel: &mut binder::binder_impl::BorrowedParcel<'_>| {
                identifier.write_to_parcel(parcel).map_err(|error| {
                    *failure.borrow_mut() = Some(error);
                    binder::StatusCode::UNKNOWN_ERROR
                })
            };
            let bundle = Bundle::from_original_typed_entries(&[BundleWriteEntry {
                key: "input_device_identifier", value: BundleWriteValue::Parcelable {
                    class_name: "android.hardware.input.InputDeviceIdentifier", write: &write,
                },
            }]);
            if let Some(error) = failure.into_inner() { return Err(status_to_callback_failure(error)); }
            intent.extras = Some(bundle?);
        }
        intent.value.flags = 0x1420_0000;
        let pending = native_framework::native_pending_intent_client::get_activity_as_user(
            &self.context.for_application_attach(), 0, &intent,
            native_framework::native_pending_intent_client::FLAG_IMMUTABLE, None, -2)?;
        let tint = self.context.context_boolean_classified(ids::CONFIG_TINTNOTIFICATIONACTIONBUTTONS)
            .map_err(CallbackFailure::new)?;
        let night_enabled = self.context.context_boolean_classified(ids::CONFIG_ENABLENIGHTMODE)
            .map_err(CallbackFailure::new)?;
        let night = night_enabled && self.context.context_ui_mode().map_err(backlight_callback_error)? & 0x30 == 0x20;
        let target_sdk = self.context.application_target_sdk().map_err(backlight_callback_error)?;
        let builder = Builder::new("PHYSICAL_KEYBOARD", self.context.package_name(), target_sdk, tint, night)
            .content_title(title).content_text(content).content_intent(pending.map(|value| value.as_binder()))
            .small_icon(ids::IC_SETTINGS_LANGUAGE as i32);
        let color = self.context.context_color(ids::SYSTEM_NOTIFICATION_ACCENT_COLOR).map_err(CallbackFailure::new)?;
        manager.notify_as_user(None, NOTE_SELECT_KEYBOARD_LAYOUT,
            &builder.color(color as i32).auto_cancel(true).build(), -1)
    }
}
