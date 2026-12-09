// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ATMS.retrieveSettings: read before the monitor, commit once under the shared monitor.
use crate::native_activity_task_manager::{ActivityTaskManagerAuthority, ActivityTaskManagerError, ActivityTaskWindowingCapabilities};
use native_framework::native_configuration::Configuration;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_system_resources_client::{ResourceReadError, styleables};

fn resource_failure(mut error: ResourceReadError) -> CallbackFailure {
    match error.original.take() {
        Some(original) => native_framework::native_binder_death::failure::status_to_callback_failure(
            binder::Status::from(binder::StatusCode::UNKNOWN_ERROR).with_local_exception(original)),
        None => CallbackFailure::new(error),
    }
}

impl ActivityTaskManagerAuthority {
    /// Original startup read on this ATMS Context/resolver, before Shell eligibility is evaluated.
    /// WMS's earlier constructors still observe the original false-initialized capability fields.
    pub fn retrieve_settings(&self) -> Result<(), CallbackFailure> {
        let context = &self.context;
        let settings = self.lock_state().map_err(ActivityTaskManagerError::into_callback_failure)?
            .configuration_settings.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let feature = |name: &str| {
            let package_manager = context.package_manager()
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            package_manager.has_system_feature(Some(name), 0)
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)
        };
        let freeform = feature("android.software.freeform_window_management")?
            || settings.global("enable_freeform_support", 0)? != 0;
        let supports_multi = native_framework::native_activity_task_manager_framework::multi_window::
            supports_multi_window(context)?;
        let supports_pip = supports_multi && feature("android.software.picture_in_picture")?;
        let expanded_pip = supports_pip && feature("android.software.expanded_picture_in_picture")?;
        let split = native_framework::native_activity_task_manager_framework::multi_window::
            supports_split_screen_multi_window(context)?;
        let multi_display = feature("android.software.activities_on_secondary_displays")?;
        let force_rtl = settings.global("debug.force_rtl", 0)? != 0;
        let force_resizable = settings.global("force_resizable_activities", 0)? != 0;
        let dev_non_resizable = settings.global("enable_non_resizable_multi_window", 0)? != 0;
        let non_resizable = context.context_integer_classified(
            styleables::CONFIG_SUPPORTSNONRESIZABLEMULTIWINDOW).map_err(resource_failure)?;
        let respects_min = context.context_integer_classified(
            styleables::CONFIG_RESPECTSACTIVITYMINWIDTHHEIGHTMULTIWINDOW).map_err(resource_failure)?;
        let min_height = context.context_float(
            styleables::CONFIG_MINPERCENTAGEMULTIWINDOWSUPPORTHEIGHT).map_err(resource_failure)?;
        let min_width = context.context_float(
            styleables::CONFIG_MINPERCENTAGEMULTIWINDOWSUPPORTWIDTH).map_err(resource_failure)?;

        // Original generated DisplayProperties setter formats this non-null Boolean as
        // "true"/"false", then performs the same SystemProperties validation/native write.
        native_framework::native_system_properties_values_owner::SystemProperties::set_str("debug.force_rtl", &force_rtl.to_string())
            .map_err(native_framework::native_property_invalidated_cache::property_write_failure)?;
        let mut configuration = Configuration::default();
        settings.get_configuration(&mut configuration)?;
        if force_rtl { configuration.set_layout_direction().map_err(|detail|
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, detail)))?; }

        let _global = self.global_lock.enter_monitor();
        let enabled = (supports_multi || force_resizable)
            && (freeform || split || supports_pip || multi_display);
        let window_manager = {
            let mut state = self.lock_state().map_err(ActivityTaskManagerError::into_callback_failure)?;
            state.windowing_capabilities = ActivityTaskWindowingCapabilities {
                force_resizable_activities: force_resizable,
                supports_multi_window: enabled,
                supports_freeform_window_management: enabled && freeform,
                supports_split_screen_multi_window: enabled && split,
                supports_picture_in_picture: enabled && supports_pip,
                supports_expanded_picture_in_picture: enabled && expanded_pip,
                supports_multi_display: enabled && multi_display,
                dev_enable_non_resizable_multi_window: dev_non_resizable,
                supports_non_resizable_multi_window: non_resizable,
                respects_activity_min_width_height_multi_window: respects_min,
                min_percentage_multi_window_support_height: min_height,
                min_percentage_multi_window_support_width: min_width,
            };
            state.window_manager.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?
        };
        window_manager.root_window_container().on_settings_retrieved()?;
        self.update_configuration_locked(Some(&configuration), window_manager.as_ref(), true)
            .map_err(ActivityTaskManagerError::into_callback_failure)?;
        if native_framework::native_protolog_owner::wm_debug_configuration_enabled() {
            let mut global = self.current_root_window_container()
                .map_err(ActivityTaskManagerError::into_callback_failure)?.global_configuration()
                .map_err(|detail| CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Other, detail)))?;
            global.fix_up_locale_list()?;
            native_framework::native_protolog_owner::verbose_wm_debug_configuration(
                -1305755880, &global.diagnostic_text()?)?;
        }
        // These are separate assignments after configuration propagation. A height read
        // failure must not undo the width assignment or earlier capability/configuration writes.
        let width = context.context_dimension_pixel_size(styleables::THUMBNAIL_WIDTH)
            .map_err(resource_failure)?;
        self.lock_state().map_err(ActivityTaskManagerError::into_callback_failure)?.thumbnail_width = width;
        let height = context.context_dimension_pixel_size(styleables::THUMBNAIL_HEIGHT)
            .map_err(resource_failure)?;
        self.lock_state().map_err(ActivityTaskManagerError::into_callback_failure)?.thumbnail_height = height;
        Ok(())
    }
}
