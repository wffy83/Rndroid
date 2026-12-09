// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/pm/ActivityInfo.java
// Copyright (C) 2007 The Android Open Source Project

//! ActivityInfo's conversion between native resource and Android configuration-change bits.
#![deny(warnings)]
#![deny(missing_docs)]

mod default_value;
pub use default_value::{ActivityInfo, GeneratedActivityFields, Utf16ActivityInfo};
/// Original ActivityInfo.isResizeableMode; preserve all six Android resize modes.
pub fn is_resizeable_mode(mode: i32) -> bool {
    matches!(mode, 1 | 2 | 4 | 5 | 6 | 7)
}

/// Original ActivityInfo.screenOrientationToString used by WM's conditional
/// orientation warning. Unknown signed values retain Integer.toString output.
pub fn screen_orientation_to_string(orientation: i32) -> String {
    match orientation {
        -2 => "SCREEN_ORIENTATION_UNSET",
        -1 => "SCREEN_ORIENTATION_UNSPECIFIED",
        0 => "SCREEN_ORIENTATION_LANDSCAPE",
        1 => "SCREEN_ORIENTATION_PORTRAIT",
        2 => "SCREEN_ORIENTATION_USER",
        3 => "SCREEN_ORIENTATION_BEHIND",
        4 => "SCREEN_ORIENTATION_SENSOR",
        5 => "SCREEN_ORIENTATION_NOSENSOR",
        6 => "SCREEN_ORIENTATION_SENSOR_LANDSCAPE",
        7 => "SCREEN_ORIENTATION_SENSOR_PORTRAIT",
        8 => "SCREEN_ORIENTATION_REVERSE_LANDSCAPE",
        9 => "SCREEN_ORIENTATION_REVERSE_PORTRAIT",
        10 => "SCREEN_ORIENTATION_FULL_SENSOR",
        11 => "SCREEN_ORIENTATION_USER_LANDSCAPE",
        12 => "SCREEN_ORIENTATION_USER_PORTRAIT",
        13 => "SCREEN_ORIENTATION_FULL_USER",
        14 => "SCREEN_ORIENTATION_LOCKED",
        _ => return orientation.to_string(),
    }.to_owned()
}

// API-34 ActivityInfo.CONFIG_NATIVE_BITS, in Android configuration-bit order.
const NATIVE_BITS: [u32; 16] = [
    0x0002, 0x0001, 0x0004, 0x0008, 0x0010, 0x0020, 0x0040, 0x0080, 0x0800, 0x1000, 0x0200, 0x2000,
    0x0100, 0x4000, 0x10000, 0x20000,
];

/// Converts only mapped native bits, preserving API-34 ActivityInfo's MNC/MCC ordering.
pub fn from_native(input: u32) -> u32 {
    NATIVE_BITS
        .iter()
        .enumerate()
        .fold(0, |output, (index, native)| {
            if input & native != 0 {
                output | (1 << index)
            } else {
                output
            }
        })
}

/// Original activityInfoConfigJavaToNative, using the very same mapped bits.
/// Native resource readers use it only when projecting the already-committed
/// original TypedValue back into their existing native-value language carrier.
pub fn to_native(input: u32) -> u32 {
    NATIVE_BITS.iter().enumerate().fold(0, |output, (index, native)| {
        if input & (1 << index) != 0 { output | native } else { output }
    })
}

/// Original ActivityInfo.resizeModeToString, including unknown signed values.
pub fn resize_mode_to_string(mode:i32)->String {
    match mode {0=>"RESIZE_MODE_UNRESIZEABLE",1=>"RESIZE_MODE_RESIZEABLE_VIA_SDK_VERSION",2=>"RESIZE_MODE_RESIZEABLE",
        4=>"RESIZE_MODE_FORCE_RESIZEABLE",5=>"RESIZE_MODE_FORCE_RESIZABLE_LANDSCAPE_ONLY",6=>"RESIZE_MODE_FORCE_RESIZABLE_PORTRAIT_ONLY",
        7=>"RESIZE_MODE_FORCE_RESIZABLE_PRESERVE_ORIENTATION",_=>return format!("unknown={mode}")}.to_owned()
}
/// Original ActivityInfo.sizeChangesSupportModeToString on the actual result.
pub fn size_changes_support_mode_to_string(mode:i32)->String {
    match mode {0=>"SIZE_CHANGES_UNSUPPORTED_METADATA",1=>"SIZE_CHANGES_UNSUPPORTED_OVERRIDE",2=>"SIZE_CHANGES_SUPPORTED_METADATA",
        3=>"SIZE_CHANGES_SUPPORTED_OVERRIDE",_=>return format!("unknown={mode}")}.to_owned()
}

/// Original ActivityInfo.colorModeToString; unrecognized signed values remain
/// decimal, including 3 (COLOR_MODE_A8 is the actual original value 4).
pub fn color_mode_to_string(mode:i32)->String {
    match mode{0=>"COLOR_MODE_DEFAULT",1=>"COLOR_MODE_WIDE_COLOR_GAMUT",2=>"COLOR_MODE_HDR",
        4=>"COLOR_MODE_A8",value=>return value.to_string()}.to_owned()
}
