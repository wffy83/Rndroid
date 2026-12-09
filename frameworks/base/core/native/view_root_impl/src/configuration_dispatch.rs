// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The real Root's configuration round trip. The same merged/global/override
//! objects cross the original class monitor and Activity callback in order.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::ViewRootImpl;
use crate::native_configuration::{ConfigurationReference, MergedConfiguration};
use native_handler_runtime::CallbackFailure;

impl ViewRootImpl {
    pub(super) unsafe fn update_root_configuration(&self, display_id: i32)
        -> Result<(), CallbackFailure> {
        let view = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .view.clone();
        let Some(view) = view else { return Ok(()); };
        let resources = view.rooted()?.allocation()?.get_resources()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let configuration = crate::native_system_resources::reference_configuration_object(
            resources.borrowed_handle()).map_err(super::resource_failure)?;
        if display_id != -1 { self.move_to_display(display_id, Some(&configuration))?; }
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .force_next_configuration_update
            || self.last_configuration_from_resources.snapshot().diff(
                &configuration.snapshot()) != 0 {
            let display = self.display.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            self.update_internal_display(display.id(), &resources)?;
            self.update_last_configuration_from_resources(&configuration)?;
            // Each mView use reads the live field after the preceding callbacks.
            let view = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .view.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            view.rooted()?.allocation()?.dispatch_configuration_changed(Some(&configuration))?;
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .force_next_window_relayout = true;
            self.request_layout()?;
        }
        self.update_force_dark_mode()
    }

    pub(super) unsafe fn update_last_configuration_from_resources(&self,
        configuration: &ConfigurationReference) -> Result<(), CallbackFailure> {
        let previous = self.last_configuration_from_resources.snapshot().screen_layout & 0xc0;
        let direction = i32::from(configuration.snapshot().screen_layout & 0xc0 == 0x80);
        self.last_configuration_from_resources.set_to(&configuration.snapshot());
        let view = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .view.clone();
        if i32::from(previous == 0x80) != direction && view.is_some()
            && self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .view_layout_direction_initial == 2 {
            view.expect("original preceding non-null mView test").rooted()?.allocation()?
                .inherited_view().set_layout_direction(direction)?;
        }
        Ok(())
    }

    pub(super) unsafe fn move_to_display(&self, display_id: i32,
        configuration: Option<&ConfigurationReference>) -> Result<(), CallbackFailure> {
        let display = self.display.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if display.id() == display_id { return Ok(()); }
        let view = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .view.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let resources = view.rooted()?.allocation()?.get_resources()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.update_internal_display(display_id, &resources)?;
        self.ime_focus_controller.get().expect("original ImeFocusController assigned")
            .on_moved_to_display();
        let display = self.display.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let state = crate::native_display_manager_global::display_state(&display)?;
        self.attach_info.get().expect("original AttachInfo assigned").fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).display_state = state;
        let view = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .view.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // Re-read mDisplay at the original dispatch argument evaluation.
        let display = self.display.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        view.rooted()?.allocation()?.dispatch_moved_to_display(display.as_ref(), configuration)
    }

    unsafe fn update_internal_display(&self, display_id: i32,
        resources: &native_system_resources_client::Resources) -> Result<(), CallbackFailure> {
        #[cfg(native_framework_libcore)]
        let parent = crate::native_system_resources::DisplayResources::retain(resources);
        #[cfg(not(native_framework_libcore))]
        let parent = unsafe { crate::native_system_resources::reference_for_display(resources.borrowed_handle()) }?;
        let preferred = crate::native_resources_manager::get_adjusted_display(display_id, Some(parent))?;
        self.unregister_current_hdr_sdr_ratio_listener()?;
        let display = if let Some(display) = preferred { Some(display) } else {
            crate::native_log_output::warning(crate::native_log_output::SYSTEM, "ViewRootImpl",
                &format!("Cannot get desired display with Id: {display_id}"));
            #[cfg(native_framework_libcore)]
            let parent = crate::native_system_resources::DisplayResources::retain(resources);
            #[cfg(not(native_framework_libcore))]
            let parent = unsafe { crate::native_system_resources::reference_for_display(resources.borrowed_handle()) }?;
            crate::native_resources_manager::get_adjusted_display(0, Some(parent))?
        };
        let previous = std::mem::replace(&mut *self.display.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), display);
        drop(previous);
        self.register_current_hdr_sdr_ratio_listener()?;
        let display = self.display.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.context.update_display(display.id())
    }

    pub(super) unsafe fn perform_configuration_change(&self,
        merged: Option<&MergedConfiguration>, force: bool, display_id: i32)
        -> Result<(), CallbackFailure> {
        let merged = merged.ok_or_else(|| native_throwable_sdk::illegal_argument_message(Some(
            &"No merged config provided.".to_utf16_vec())))?;
        let last_rotation = self.last_reported_merged_configuration.merged_reference()
            .snapshot().window.rotation;
        let new_rotation = merged.merged_reference().snapshot().window.rotation;
        if last_rotation != new_rotation {
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .update_surface_needed = true;
            if !self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).in_traversal {
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .force_next_window_relayout = true;
            }
        }
        let mut global = merged.global_reference();
        let override_config = merged.override_reference();
        let display = self.display.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let display = display.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let compatibility = crate::native_display_manager_global::display_compatibility_info(&display)?;
        if compatibility != crate::native_default_compatibility_info_client::default_compatibility_info() {
            global = ConfigurationReference::copy_of(&global.snapshot());
            let density = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .noncompat_density;
            global.with_fields_mut(|value| compatibility.apply_to_configuration(density, value));
        }
        crate::native_view_root_impl::dispatch_configuration_changed(&global)?;
        // Callback reentry can mutate the actual argument objects. Read them at
        // the original setConfiguration call, not from pre-callback snapshots.
        self.last_reported_merged_configuration.set_configuration_from_references(
            &global, &override_config,
            crate::native_activity_thread_package_manager::is_system())?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .force_next_configuration_update = force;
        let callback = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .activity_config_callback.clone();
        if let Some(callback) = callback {
            callback.on_configuration_changed(&override_config, display_id)?;
        } else {
            self.update_root_configuration(display_id)?;
        }
        // This is deliberately normal-only, not a finally reset.
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .force_next_configuration_update = false;
        Ok(())
    }
}
