// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/wm/LetterboxConfiguration.java
// Copyright (C) 2021 The Android Open Source Project

//! Android 14 WMS LetterboxConfiguration constructor and its original retained state.
//! Persister construction/read precedes the shared DeviceConfig listener; the persister
//! Thread starts only after every resource read and active-flag registration succeeds.

use native_framework::native_context_impl::NativeApplicationContext;
use native_device_config_system_server::SystemServerDeviceConfig;
use crate::window_manager::letterbox_device_config::{LetterboxConfigurationDeviceConfig, LetterboxFlag};
use crate::window_manager::letterbox_persister::{DefaultSupplier, LetterboxConfigurationPersister};
use std::error::Error;
use std::sync::Arc;

mod resources {
    include!(concat!(env!("OUT_DIR"), "/wm_letterbox_resource_ids.rs"));
}
use resources::*;

type AnyError = Box<dyn Error + Send + Sync>;

fn integer(context: &NativeApplicationContext, id: u32) -> Result<i32, AnyError> {
    Ok(context.context_integer_classified(id)?)
}
fn float(context: &NativeApplicationContext, id: u32) -> Result<f32, AnyError> {
    Ok(context.context_float(id)?)
}
fn boolean(context: &NativeApplicationContext, id: u32) -> Result<bool, AnyError> {
    Ok(context.context_boolean_classified(id)?)
}
fn dimension_pixel_size(context: &NativeApplicationContext, id: u32) -> Result<i32, AnyError> {
    Ok(context.context_dimension_pixel_size(id)?)
}
fn reachability_position(context: &NativeApplicationContext, id: u32) -> Result<i32, AnyError> {
    let position = integer(context, id)?;
    Ok(if (0..=2).contains(&position) { position } else { 1 })
}
fn background_type(context: &NativeApplicationContext) -> Result<i32, AnyError> {
    let value = integer(context, CONFIG_LETTERBOXBACKGROUNDTYPE)?;
    Ok(if (0..=3).contains(&value) { value } else { 0 })
}
fn default_position_supplier(context: NativeApplicationContext, id: u32) -> DefaultSupplier {
    Arc::new(move || reachability_position(&context, id))
}

// AOSP keeps these fields on one LetterboxConfiguration instance. They are not recomputed
// from Resources on each consumer read; dynamic color is the separate original exception.
#[allow(dead_code)] // Runtime UI consumers are added with the WMS/Root class batch.
struct Fields {
    fixed_orientation_aspect_ratio: f32,
    activity_corners_radius: i32,
    background_color_override: Option<u32>,
    background_color_resource_id_override: Option<u32>,
    background_type: i32,
    wallpaper_blur_radius: i32,
    wallpaper_dark_scrim_alpha: f32,
    horizontal_multiplier: f32,
    vertical_multiplier: f32,
    book_multiplier: f32,
    tabletop_multiplier: f32,
    horizontal_reachability_enabled: bool,
    vertical_reachability_enabled: bool,
    automatic_book_reachability_enabled: bool,
    default_horizontal_position: i32,
    default_vertical_position: i32,
    education_enabled: bool,
    default_min_aspect_ratio_unresizable: f32,
    split_screen_aspect_ratio_unresizable_enabled: bool,
    display_aspect_ratio_fixed_orientation_enabled: bool,
    translucent_letterboxing_enabled: bool,
    translucent_letterboxing_override_enabled: bool,
    camera_compat_treatment_enabled: bool,
    camera_compat_split_screen_aspect_ratio_enabled: bool,
    camera_compat_treatment_refresh_enabled: bool,
    camera_compat_refresh_cycle_through_stop_enabled: bool,
    compat_fake_focus_enabled: bool,
    ignore_requested_orientation_policy_enabled: bool,
    immersive_rotation_compat_policy_enabled: bool,
}

/// One WMS-owned LetterboxConfiguration, not a process-global resource snapshot.
pub(in crate::window_manager) struct LetterboxConfiguration {
    context: NativeApplicationContext,
    persister: LetterboxConfigurationPersister,
    device_config: LetterboxConfigurationDeviceConfig,
    fields: Fields,
}

impl LetterboxConfiguration {
    /// Default/resource overrides may depend on colors extracted from the current wallpaper.
    pub(in crate::window_manager) fn background_color(&self) -> Result<i32, native_framework::native_system_resources_client::ResourceReadError> {
        if let Some(override_color) = self.fields.background_color_override {
            return Ok(override_color as i32);
        }
        let color_resource = self.fields.background_color_resource_id_override.unwrap_or(CONFIG_LETTERBOXBACKGROUNDCOLOR);
        Ok(self.context.context_color(color_resource)? as i32)
    }

    /// Original override-or-configured-and-current-DeviceConfig translucent gate.
    pub(in crate::window_manager) fn is_translucent_letterboxing_enabled(&self) -> bool {
        self.fields.translucent_letterboxing_override_enabled
            || (self.fields.translucent_letterboxing_enabled
                && self.device_config.get_flag(LetterboxFlag::TranslucentActivity))
    }
    /// Original getIsEducationEnabled, read from this WMS-owned configuration.
    pub(in crate::window_manager) fn is_education_enabled(&self) -> bool { self.fields.education_enabled }
    /// Original constructor-captured fixed-orientation ratio, including its configured value.
    pub(in crate::window_manager) fn fixed_orientation_letterbox_aspect_ratio(&self) -> f32 {
        self.fields.fixed_orientation_aspect_ratio
    }

    /// Original default minimum for unresizable apps, before the greater-than-one guard.
    pub(in crate::window_manager) fn default_min_aspect_ratio_for_unresizable_apps(&self) -> f32 {
        self.fields.default_min_aspect_ratio_unresizable
    }

    /// Whether fixed-orientation letterboxing uses the display's aspect ratio.
    pub(in crate::window_manager) fn display_aspect_ratio_for_fixed_orientation_enabled(&self) -> bool {
        self.fields.display_aspect_ratio_fixed_orientation_enabled
    }

    /// Whether unresizable activities use the split-screen aspect ratio.
    pub(in crate::window_manager) fn split_screen_aspect_ratio_for_unresizable_apps_enabled(&self) -> bool {
        self.fields.split_screen_aspect_ratio_unresizable_enabled
    }

    /// Whether camera compatibility may use the split-screen aspect ratio.
    pub(in crate::window_manager) fn camera_compat_split_screen_aspect_ratio_enabled(&self) -> bool {
        self.fields.camera_compat_split_screen_aspect_ratio_enabled
    }

    /// Original constructor gate for ignoring an app's requested orientation.
    pub(in crate::window_manager) fn is_policy_for_ignoring_requested_orientation_enabled(&self) -> bool {
        self.fields.ignore_requested_orientation_policy_enabled
    }

    /// Original fake-focus resource and active DeviceConfig flag, read on this same instance.
    pub(in crate::window_manager) fn is_compat_fake_focus_enabled(&self) -> bool {
        self.fields.compat_fake_focus_enabled
            && self.device_config.get_flag(LetterboxFlag::CompatFakeFocus)
    }

    /// Original camera-compat resource gate with optional dynamic DeviceConfig evaluation.
    pub(in crate::window_manager) fn is_camera_compat_treatment_enabled(&self, check_device_config: bool) -> bool {
        self.fields.camera_compat_treatment_enabled
            && (!check_device_config
                || self.device_config.get_flag(LetterboxFlag::CameraCompatTreatment))
    }

    /// DisplayContent's constructor passes `false` for checkDeviceConfig;
    /// only the original resource value gates CameraCompatPolicy allocation.
    pub(in crate::window_manager) fn is_camera_compat_treatment_enabled_without_device_config(&self) -> bool {
        self.fields.camera_compat_treatment_enabled
    }

    /// DisplayRotationImmersiveAppCompatPolicy.createIfNeeded checks this static resource
    /// without the dynamic DeviceConfig flag at construction time.
    pub(in crate::window_manager) fn is_display_rotation_immersive_compat_enabled_without_device_config(&self) -> bool {
        self.fields.immersive_rotation_compat_policy_enabled
    }

    /// Original `new LetterboxConfiguration(systemUiContext)` argument and constructor chain.
    /// `device_config` is the same process-shared DeviceConfig client used by WMS's other classes.
    pub(in crate::window_manager) fn new(context: NativeApplicationContext,
        device_config: SystemServerDeviceConfig) -> Result<Self, AnyError> {
        // Java evaluates the second constructor argument before entering the delegated ctor:
        // its four Suppliers are captured, then the Persister reads AtomicFile synchronously.
        let defaults = [
            default_position_supplier(context.clone(),
                CONFIG_LETTERBOXDEFAULTPOSITIONFORHORIZONTALREACHABILITY),
            default_position_supplier(context.clone(),
                CONFIG_LETTERBOXDEFAULTPOSITIONFORVERTICALREACHABILITY),
            default_position_supplier(context.clone(),
                CONFIG_LETTERBOXDEFAULTPOSITIONFORBOOKMODEREACHABILITY),
            default_position_supplier(context.clone(),
                CONFIG_LETTERBOXDEFAULTPOSITIONFORTABLETOPMODEREACHABILITY),
        ];
        let persister = LetterboxConfigurationPersister::new(&context, defaults)?;
        let flags = LetterboxConfigurationDeviceConfig::new(&context, device_config)?;
        // Struct field evaluation follows this exact source order; keep AOSP's resource
        // failure priority and avoid prefetching/reordering values through a map.
        let fields = Fields {
            fixed_orientation_aspect_ratio: float(&context,
                CONFIG_FIXEDORIENTATIONLETTERBOXASPECTRATIO)?,
            activity_corners_radius: integer(&context,
                CONFIG_LETTERBOXACTIVITYCORNERSRADIUS)?,
            background_color_override: None,
            background_color_resource_id_override: None,
            background_type: background_type(&context)?,
            wallpaper_blur_radius: dimension_pixel_size(&context,
                CONFIG_LETTERBOXBACKGROUNDWALLPAPERBLURRADIUS)?,
            wallpaper_dark_scrim_alpha: float(&context,
                CONFIG_LETTERBOXBACKGROUNDWALLAPERDARKSCRIMALPHA)?,
            horizontal_multiplier: float(&context,
                CONFIG_LETTERBOXHORIZONTALPOSITIONMULTIPLIER)?,
            vertical_multiplier: float(&context,
                CONFIG_LETTERBOXVERTICALPOSITIONMULTIPLIER)?,
            book_multiplier: float(&context,
                CONFIG_LETTERBOXBOOKMODEPOSITIONMULTIPLIER)?,
            tabletop_multiplier: float(&context,
                CONFIG_LETTERBOXTABLETOPMODEPOSITIONMULTIPLIER)?,
            horizontal_reachability_enabled: boolean(&context,
                CONFIG_LETTERBOXISHORIZONTALREACHABILITYENABLED)?,
            vertical_reachability_enabled: boolean(&context,
                CONFIG_LETTERBOXISVERTICALREACHABILITYENABLED)?,
            automatic_book_reachability_enabled: boolean(&context,
                CONFIG_LETTERBOXISAUTOMATICREACHABILITYINBOOKMODEENABLED)?,
            default_horizontal_position: reachability_position(&context,
                CONFIG_LETTERBOXDEFAULTPOSITIONFORHORIZONTALREACHABILITY)?,
            default_vertical_position: reachability_position(&context,
                CONFIG_LETTERBOXDEFAULTPOSITIONFORVERTICALREACHABILITY)?,
            education_enabled: boolean(&context,
                CONFIG_LETTERBOXISEDUCATIONENABLED)?,
            default_min_aspect_ratio_unresizable: float(&context,
                CONFIG_LETTERBOXDEFAULTMINASPECTRATIOFORUNRESIZABLEAPPS)?,
            split_screen_aspect_ratio_unresizable_enabled: boolean(&context,
                CONFIG_LETTERBOXISSPLITSCREENASPECTRATIOFORUNRESIZABLEAPPSENABLED)?,
            display_aspect_ratio_fixed_orientation_enabled: boolean(&context,
                CONFIG_LETTERBOXISDISPLAYASPECTRATIOFORFIXEDORIENTATIONLETTERBOXENABLED)?,
            translucent_letterboxing_enabled: boolean(&context,
                CONFIG_LETTERBOXISENABLEDFORTRANSLUCENTACTIVITIES)?,
            translucent_letterboxing_override_enabled: false,
            camera_compat_treatment_enabled: boolean(&context,
                CONFIG_ISWINDOWMANAGERCAMERACOMPATTREATMENTENABLED)?,
            camera_compat_split_screen_aspect_ratio_enabled: boolean(&context,
                CONFIG_ISWINDOWMANAGERCAMERACOMPATSPLITSCREENASPECTRATIOENABLED)?,
            camera_compat_treatment_refresh_enabled: true,
            camera_compat_refresh_cycle_through_stop_enabled: true,
            compat_fake_focus_enabled: boolean(&context,
                CONFIG_ISCOMPATFAKEFOCUSENABLED)?,
            ignore_requested_orientation_policy_enabled: boolean(&context,
                CONFIG_LETTERBOXISPOLICYFORIGNORINGREQUESTEDORIENTATIONENABLED)?,
            immersive_rotation_compat_policy_enabled: boolean(&context,
                CONFIG_LETTERBOXISDISPLAYROTATIONIMMERSIVEAPPCOMPATPOLICYENABLED)?,
        };
        // The original active-key calls happen after every resource read and in this order;
        // inactive flags keep their true initializer and do not perform a DeviceConfig read.
        flags.update_flag_active_status(fields.camera_compat_treatment_enabled,
            LetterboxFlag::CameraCompatTreatment)?;
        flags.update_flag_active_status(fields.immersive_rotation_compat_policy_enabled,
            LetterboxFlag::DisplayRotationImmersiveCompat)?;
        flags.update_flag_active_status(true, LetterboxFlag::AllowIgnoreOrientationRequest)?;
        flags.update_flag_active_status(fields.compat_fake_focus_enabled,
            LetterboxFlag::CompatFakeFocus)?;
        flags.update_flag_active_status(fields.translucent_letterboxing_enabled,
            LetterboxFlag::TranslucentActivity)?;
        persister.start()?;
        Ok(Self { context, persister, device_config: flags, fields })
    }

    /// WMS's original orientation-request guard reads the active DeviceConfig cache.
    pub(in crate::window_manager) fn is_ignore_orientation_request_allowed(&self) -> bool {
        self.device_config.get_flag(LetterboxFlag::AllowIgnoreOrientationRequest)
    }

    /// The existing WMS owner continues to hold the same System UI Context reference.
    pub(in crate::window_manager) fn context(&self) -> &NativeApplicationContext { &self.context }

    /// Original horizontal reachability gate stored on this same configuration.
    pub(in crate::window_manager) fn horizontal_reachability_enabled(&self) -> bool {
        self.fields.horizontal_reachability_enabled
    }

    /// Original vertical reachability gate stored on this same configuration.
    pub(in crate::window_manager) fn vertical_reachability_enabled(&self) -> bool {
        self.fields.vertical_reachability_enabled
    }

    /// Non-book-mode horizontal position from the original static configuration.
    pub(in crate::window_manager) fn horizontal_position_multiplier(&self) -> f32 {
        let multiplier = self.fields.horizontal_multiplier;
        if multiplier < 0.0 || multiplier > 1.0 { 0.5 } else { multiplier }
    }

    /// Non-tabletop vertical position from the original static configuration.
    pub(in crate::window_manager) fn vertical_position_multiplier(&self) -> f32 {
        let multiplier = self.fields.vertical_multiplier;
        if multiplier < 0.0 || multiplier > 1.0 { 0.5 } else { multiplier }
    }

    /// Original normal-posture horizontal stop advancement.
    pub(in crate::window_manager) fn advance_horizontal_reachability(&self, direction: i32) {
        let position = (self.horizontal_reachability_position(false) + direction).clamp(0, 2);
        self.persister.set_horizontal_position(false, position);
    }

    /// Original normal-posture vertical stop advancement.
    pub(in crate::window_manager) fn advance_vertical_reachability(&self, direction: i32) {
        let position = (self.vertical_reachability_position(false) + direction).clamp(0, 2);
        self.persister.set_vertical_position(false, position);
    }

    /// Original configured radius. A negative value selects the Display's bottom radii.
    pub(in crate::window_manager) fn activity_corners_radius(&self) -> i32 { self.fields.activity_corners_radius }

    /// Original wallpaper blur request for the Letterbox controller.
    pub(in crate::window_manager) fn wallpaper_blur_radius(&self) -> i32 { self.fields.wallpaper_blur_radius }

    /// Original wallpaper scrim opacity for the Letterbox controller.
    pub(in crate::window_manager) fn wallpaper_dark_scrim_alpha(&self) -> f32 { self.fields.wallpaper_dark_scrim_alpha }

    /// Current horizontal reachability position comes from the original persisted volatile.
    pub(in crate::window_manager) fn horizontal_reachability_position(&self, for_book_mode: bool) -> i32 {
        self.persister.horizontal_position(for_book_mode)
    }

    /// Current vertical reachability position comes from the original persisted volatile.
    pub(in crate::window_manager) fn vertical_reachability_position(&self, for_tabletop_mode: bool) -> i32 {
        self.persister.vertical_position(for_tabletop_mode)
    }

    /// Initial background type selected from Resources and sanitized by AOSP's helper.
    pub(in crate::window_manager) fn background_type(&self) -> i32 { self.fields.background_type }
}
