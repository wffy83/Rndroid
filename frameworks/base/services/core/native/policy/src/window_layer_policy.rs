// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! WindowManagerPolicy's default window-type layer mapping, owned by the same
//! PhoneWindowManager passed to WMS. DisplayAreaPolicyBuilder consumes these
//! methods while constructing each display's actual feature hierarchy.

use super::PhoneWindowManager;

impl PhoneWindowManager {
    /// Android 14 WindowManagerPolicy.getMaxWindowLayer, including the reserved
    /// rounded-corner overlay layer above all ordinary windows.
    pub fn max_window_layer(&self) -> i32 {
        36
    }

    /// Android 14 WindowManagerPolicy.getWindowLayerFromTypeLw(type, internal,
    /// roundedCornerOverlay). The no-permission overload for system-alert types
    /// is deliberately not used by DisplayAreaPolicyBuilder.Feature.Builder.
    pub fn window_layer_from_type(
        &self,
        window_type: i32,
        can_add_internal_system_window: bool,
        rounded_corner_overlay: bool,
    ) -> i32 {
        if rounded_corner_overlay && can_add_internal_system_window {
            return self.max_window_layer();
        }
        if (1..=99).contains(&window_type) {
            return 2; // WindowManagerPolicyConstants.APPLICATION_LAYER
        }
        match window_type {
            2013 => 1, // WALLPAPER
            2037 | 2030 | 2034 | 2035 | 2002 => 3,
            2001 => 4,  // SEARCH_BAR
            2022 => 5,  // INPUT_CONSUMER
            2008 => 6,  // SYSTEM_DIALOG
            2005 => 7,  // TOAST
            2007 => 8,  // PRIORITY_PHONE
            2003 => if can_add_internal_system_window { 12 } else { 9 }, // SYSTEM_ALERT
            2038 => 11, // APPLICATION_OVERLAY
            2011 => 13, // INPUT_METHOD
            2012 => 14, // INPUT_METHOD_DIALOG
            2000 => 15, // STATUS_BAR
            2041 => 16, // STATUS_BAR_ADDITIONAL
            2040 => 17, // NOTIFICATION_SHADE
            2017 => 18, // STATUS_BAR_SUB_PANEL
            2009 => 19, // KEYGUARD_DIALOG
            2033 => 20, // VOICE_INTERACTION_STARTING
            2031 => 21, // VOICE_INTERACTION
            2020 => 22, // VOLUME_OVERLAY
            2006 => if can_add_internal_system_window { 23 } else { 10 }, // SYSTEM_OVERLAY
            2019 => 24, // NAVIGATION_BAR
            2024 => 25, // NAVIGATION_BAR_PANEL
            2036 => 26, // SCREENSHOT
            2010 => if can_add_internal_system_window { 27 } else { 9 }, // SYSTEM_ERROR
            2027 => 28, // MAGNIFICATION_OVERLAY
            2026 => 29, // DISPLAY_OVERLAY
            2016 => 30, // DRAG
            2032 => 31, // ACCESSIBILITY_OVERLAY
            2039 => 32, // ACCESSIBILITY_MAGNIFICATION_OVERLAY
            2015 => 33, // SECURE_SYSTEM_OVERLAY
            2021 => 34, // BOOT_PROGRESS
            2018 => 35, // POINTER
            _ => {
                native_framework::native_log_output::error(
                    native_framework::native_log_output::SYSTEM,
                    "WindowManager",
                    &format!("Unknown window type: {window_type}"),
                );
                3
            }
        }
    }
}

impl PhoneWindowManager {
    /// Original WindowManagerPolicy.getSubWindowLayerFromTypeLw default method.
    pub fn sub_window_layer_from_type(&self, window_type: i32) -> i32 {
        match window_type {
            1000 | 1003 => 1,
            1001 => -2,
            1004 => -1,
            1002 => 2,
            1005 => 3,
            _ => {
                native_framework::native_log_output::error(
                    native_framework::native_log_output::SYSTEM, "WindowManager",
                    &format!("Unknown sub-window type: {window_type}"));
                0
            }
        }
    }
}
