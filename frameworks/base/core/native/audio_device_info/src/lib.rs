// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 AudioDeviceInfo's current wired internal-to-public device mapping.

#![deny(missing_docs)]
#![deny(warnings)]

/// Internal output wired headset.
pub const DEVICE_OUT_WIRED_HEADSET: i32 = 0x4;
/// Internal output wired headphones.
pub const DEVICE_OUT_WIRED_HEADPHONE: i32 = 0x8;
/// Internal output HDMI.
pub const DEVICE_OUT_HDMI: i32 = 0x400;
/// Internal output analog dock headset.
pub const DEVICE_OUT_ANLG_DOCK_HEADSET: i32 = 0x800;
/// Internal output digital dock headset.
pub const DEVICE_OUT_DGTL_DOCK_HEADSET: i32 = 0x1000;
/// Internal output analog line.
pub const DEVICE_OUT_LINE: i32 = 0x20000;
/// Internal input wired headset.
pub const DEVICE_IN_WIRED_HEADSET: i32 = 0x8000_0010_u32 as i32;

/// The currently reached entries of `AudioDeviceInfo.INT_TO_EXT_DEVICE_MAPPING`.
/// Unknown entries retain the original `TYPE_UNKNOWN` result (zero).
pub fn convert_internal_device_to_device_type(native_type: i32) -> i32 {
    match native_type {
        DEVICE_OUT_WIRED_HEADSET | DEVICE_IN_WIRED_HEADSET => 3,
        DEVICE_OUT_WIRED_HEADPHONE => 4,
        DEVICE_OUT_LINE => 5,
        DEVICE_OUT_HDMI => 9,
        DEVICE_OUT_DGTL_DOCK_HEADSET => 13,
        DEVICE_OUT_ANLG_DOCK_HEADSET => 31,
        _ => 0,
    }
}
