// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/ViewDebug.java
// Copyright (C) 2007 The Android Open Source Project

//! Original ViewDebug selected int/flag text mappings for WMS diagnostics.
//! Actual AOSP declared-field annotations are mechanical static metadata;
//! no reflection/VM/class registry or mutable View/Window state lives here.
#![deny(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_view_debug;

/// The actual declared field selected by these diagnostic callers.
#[derive(Clone,Copy)]
pub enum FlagField {
    /// Original WindowFlags declared annotation mapping.
    WindowFlags,
    /// Original WindowPrivateFlags declared annotation mapping.
    WindowPrivateFlags,
    /// Original ViewSystemUiVisibility declared annotation mapping.
    ViewSystemUiVisibility,
    /// Original InsetsAppearance declared annotation mapping.
    InsetsAppearance,
    /// Original InsetsBehavior declared annotation mapping.
    InsetsBehavior,
    /// Original FitInsetsTypes declared annotation mapping.
    FitInsetsTypes,
    /// Original FitInsetsSides declared annotation mapping.
    FitInsetsSides,
}

/// Original annotation order, outputIf test and single-space joining.
/// Unmatched/unknown bits are not replaced by Debug or hex.
pub fn flags_to_string(field:FlagField,flags:i32)->String {
    let entries:&[(u32,u32,&str,bool)]=match field {
        FlagField::WindowFlags=> &[
            (0x00000001,0x00000001,"ALLOW_LOCK_WHILE_SCREEN_ON",true),
            (0x00000002,0x00000002,"DIM_BEHIND",true),
            (0x00000004,0x00000004,"BLUR_BEHIND",true),
            (0x00000008,0x00000008,"NOT_FOCUSABLE",true),
            (0x00000010,0x00000010,"NOT_TOUCHABLE",true),
            (0x00000020,0x00000020,"NOT_TOUCH_MODAL",true),
            (0x00000040,0x00000040,"TOUCHABLE_WHEN_WAKING",true),
            (0x00000080,0x00000080,"KEEP_SCREEN_ON",true),
            (0x00000100,0x00000100,"LAYOUT_IN_SCREEN",true),
            (0x00000200,0x00000200,"LAYOUT_NO_LIMITS",true),
            (0x00000400,0x00000400,"FULLSCREEN",true),
            (0x00000800,0x00000800,"FORCE_NOT_FULLSCREEN",true),
            (0x00001000,0x00001000,"DITHER",true),
            (0x00002000,0x00002000,"SECURE",true),
            (0x00004000,0x00004000,"SCALED",true),
            (0x00008000,0x00008000,"IGNORE_CHEEK_PRESSES",true),
            (0x00010000,0x00010000,"LAYOUT_INSET_DECOR",true),
            (0x00020000,0x00020000,"ALT_FOCUSABLE_IM",true),
            (0x00040000,0x00040000,"WATCH_OUTSIDE_TOUCH",true),
            (0x00080000,0x00080000,"SHOW_WHEN_LOCKED",true),
            (0x00100000,0x00100000,"SHOW_WALLPAPER",true),
            (0x00200000,0x00200000,"TURN_SCREEN_ON",true),
            (0x00400000,0x00400000,"DISMISS_KEYGUARD",true),
            (0x00800000,0x00800000,"SPLIT_TOUCH",true),
            (0x01000000,0x01000000,"HARDWARE_ACCELERATED",true),
            (0x02000000,0x02000000,"LOCAL_FOCUS_MODE",true),
            (0x04000000,0x04000000,"TRANSLUCENT_STATUS",true),
            (0x08000000,0x08000000,"TRANSLUCENT_NAVIGATION",true),
            (0x10000000,0x10000000,"LOCAL_FOCUS_MODE",true),
            (0x20000000,0x20000000,"FLAG_SLIPPERY",true),
            (0x40000000,0x40000000,"FLAG_LAYOUT_ATTACHED_IN_DECOR",true),
            (0x80000000,0x80000000,"DRAWS_SYSTEM_BAR_BACKGROUNDS",true),
        ],
        FlagField::WindowPrivateFlags=> &[
            (0x00000002,0x00000002,"FORCE_HARDWARE_ACCELERATED",true),
            (0x00000004,0x00000004,"WANTS_OFFSET_NOTIFICATIONS",true),
            (0x00000010,0x00000010,"SHOW_FOR_ALL_USERS",true),
            (0x00000020,0x00000020,"UNRESTRICTED_GESTURE_EXCLUSION",true),
            (0x00000040,0x00000040,"NO_MOVE_ANIMATION",true),
            (0x00000080,0x00000080,"COMPATIBLE_WINDOW",true),
            (0x00000100,0x00000100,"SYSTEM_ERROR",true),
            (0x00000200,0x00000200,"OPTIMIZE_MEASURE",true),
            (0x00000400,0x00000400,"DISABLE_WALLPAPER_TOUCH_EVENTS",true),
            (0x00000800,0x00000800,"FORCE_STATUS_BAR_VISIBLE",true),
            (0x00001000,0x00001000,"LAYOUT_SIZE_EXTENDED_BY_CUTOUT",true),
            (0x00002000,0x00002000,"FORCE_DECOR_VIEW_VISIBILITY",true),
            (0x00004000,0x00004000,"LAYOUT_CHILD_WINDOW_IN_PARENT_FRAME",true),
            (0x00008000,0x00008000,"FORCE_DRAW_STATUS_BAR_BACKGROUND",true),
            (0x00010000,0x00010000,"SUSTAINED_PERFORMANCE_MODE",true),
            (0x00080000,0x00080000,"HIDE_NON_SYSTEM_OVERLAY_WINDOWS",true),
            (0x00100000,0x00100000,"IS_ROUNDED_CORNERS_OVERLAY",true),
            (0x00200000,0x00200000,"EXCLUDE_FROM_SCREEN_MAGNIFICATION",true),
            (0x00400000,0x00400000,"NOT_MAGNIFIABLE",true),
            (0x00800000,0x00800000,"STATUS_FORCE_SHOW_NAVIGATION",true),
            (0x01000000,0x01000000,"COLOR_SPACE_AGNOSTIC",true),
            (0x02000000,0x02000000,"USE_BLAST",true),
            (0x04000000,0x04000000,"APPEARANCE_CONTROLLED",true),
            (0x08000000,0x08000000,"BEHAVIOR_CONTROLLED",true),
            (0x10000000,0x10000000,"FIT_INSETS_CONTROLLED",true),
            (0x20000000,0x20000000,"TRUSTED_OVERLAY",true),
            (0x40000000,0x40000000,"INSET_PARENT_FRAME_BY_IME",true),
            (0x80000000,0x80000000,"INTERCEPT_GLOBAL_DRAG_AND_DROP",true),
            (0x00000008,0x00000008,"PRIVATE_FLAG_SYSTEM_APPLICATION_OVERLAY",true),
        ],
        FlagField::ViewSystemUiVisibility=> &[
            (0x00000001,0x00000001,"LOW_PROFILE",true),
            (0x00000002,0x00000002,"HIDE_NAVIGATION",true),
            (0x00000004,0x00000004,"FULLSCREEN",true),
            (0x00000100,0x00000100,"LAYOUT_STABLE",true),
            (0x00000200,0x00000200,"LAYOUT_HIDE_NAVIGATION",true),
            (0x00000400,0x00000400,"LAYOUT_FULLSCREEN",true),
            (0x00000800,0x00000800,"IMMERSIVE",true),
            (0x00001000,0x00001000,"IMMERSIVE_STICKY",true),
            (0x00002000,0x00002000,"LIGHT_STATUS_BAR",true),
            (0x00000010,0x00000010,"LIGHT_NAVIGATION_BAR",true),
            (0x00010000,0x00010000,"STATUS_BAR_DISABLE_EXPAND",true),
            (0x00020000,0x00020000,"STATUS_BAR_DISABLE_NOTIFICATION_ICONS",true),
            (0x00040000,0x00040000,"STATUS_BAR_DISABLE_NOTIFICATION_ALERTS",true),
            (0x00080000,0x00080000,"STATUS_BAR_DISABLE_NOTIFICATION_TICKER",true),
            (0x00100000,0x00100000,"STATUS_BAR_DISABLE_SYSTEM_INFO",true),
            (0x00200000,0x00200000,"STATUS_BAR_DISABLE_HOME",true),
            (0x00400000,0x00400000,"STATUS_BAR_DISABLE_BACK",true),
            (0x00800000,0x00800000,"STATUS_BAR_DISABLE_CLOCK",true),
            (0x01000000,0x01000000,"STATUS_BAR_DISABLE_RECENT",true),
            (0x02000000,0x02000000,"STATUS_BAR_DISABLE_SEARCH",true),
            (0x04000000,0x04000000,"STATUS_BAR_DISABLE_ONGOING_CALL_CHIP",true),
        ],
        FlagField::InsetsAppearance=> &[
            (0x00000001,0x00000001,"OPAQUE_STATUS_BARS",true),
            (0x00000002,0x00000002,"OPAQUE_NAVIGATION_BARS",true),
            (0x00000004,0x00000004,"LOW_PROFILE_BARS",true),
            (0x00000008,0x00000008,"LIGHT_STATUS_BARS",true),
            (0x00000010,0x00000010,"LIGHT_NAVIGATION_BARS",true),
            (0x00000020,0x00000020,"SEMI_TRANSPARENT_STATUS_BARS",true),
            (0x00000040,0x00000040,"SEMI_TRANSPARENT_NAVIGATION_BARS",true),
        ],
        FlagField::InsetsBehavior=> &[
            (0x00000001,0x00000001,"DEFAULT",true),
            (0x00000002,0x00000002,"SHOW_TRANSIENT_BARS_BY_SWIPE",true),
        ],
        FlagField::FitInsetsTypes=> &[
            (0x00000001,0x00000001,"STATUS_BARS",true),
            (0x00000002,0x00000002,"NAVIGATION_BARS",true),
            (0x00000004,0x00000004,"CAPTION_BAR",true),
            (0x00000008,0x00000008,"IME",true),
            (0x00000010,0x00000010,"SYSTEM_GESTURES",true),
            (0x00000020,0x00000020,"MANDATORY_SYSTEM_GESTURES",true),
            (0x00000040,0x00000040,"TAPPABLE_ELEMENT",true),
            (0x00000100,0x00000100,"WINDOW_DECOR",true),
        ],
        FlagField::FitInsetsSides=> &[
            (0x00000001,0x00000001,"LEFT",true),
            (0x00000002,0x00000002,"TOP",true),
            (0x00000004,0x00000004,"RIGHT",true),
            (0x00000008,0x00000008,"BOTTOM",true),
        ],
    };
    let mut result=String::new();
    for &(mask,equals,name,output) in entries {
        if (flags as u32)&mask==equals && output {
            if !result.is_empty(){result.push(' ');}
            result.push_str(name);
        }
    }
    result
}

/// Original LayoutParams.type mapping and signed decimal fallback.
pub fn window_type_to_string(value:i32)->String {
    match value {
        1=>"BASE_APPLICATION",
        2=>"APPLICATION",
        3=>"APPLICATION_STARTING",
        4=>"DRAWN_APPLICATION",
        1000=>"APPLICATION_PANEL",
        1001=>"APPLICATION_MEDIA",
        1002=>"APPLICATION_SUB_PANEL",
        1005=>"APPLICATION_ABOVE_SUB_PANEL",
        1003=>"APPLICATION_ATTACHED_DIALOG",
        1004=>"APPLICATION_MEDIA_OVERLAY",
        2000=>"STATUS_BAR",
        2001=>"SEARCH_BAR",
        2002=>"PHONE",
        2003=>"SYSTEM_ALERT",
        2005=>"TOAST",
        2006=>"SYSTEM_OVERLAY",
        2007=>"PRIORITY_PHONE",
        2008=>"SYSTEM_DIALOG",
        2009=>"KEYGUARD_DIALOG",
        2010=>"SYSTEM_ERROR",
        2011=>"INPUT_METHOD",
        2012=>"INPUT_METHOD_DIALOG",
        2013=>"WALLPAPER",
        2014=>"STATUS_BAR_PANEL",
        2015=>"SECURE_SYSTEM_OVERLAY",
        2016=>"DRAG",
        2017=>"STATUS_BAR_SUB_PANEL",
        2018=>"POINTER",
        2019=>"NAVIGATION_BAR",
        2020=>"VOLUME_OVERLAY",
        2021=>"BOOT_PROGRESS",
        2022=>"INPUT_CONSUMER",
        2024=>"NAVIGATION_BAR_PANEL",
        2026=>"DISPLAY_OVERLAY",
        2027=>"MAGNIFICATION_OVERLAY",
        2037=>"PRESENTATION",
        2030=>"PRIVATE_PRESENTATION",
        2031=>"VOICE_INTERACTION",
        2033=>"VOICE_INTERACTION_STARTING",
        2034=>"DOCK_DIVIDER",
        2035=>"QS_DIALOG",
        2036=>"SCREENSHOT",
        2038=>"APPLICATION_OVERLAY",
        value=>return value.to_string(),
    }.to_owned()
}
