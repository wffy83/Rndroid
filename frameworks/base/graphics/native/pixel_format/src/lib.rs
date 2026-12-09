// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/PixelFormat.java
// Copyright (C) 2006 The Android Open Source Project

//! Original PixelFormat.formatHasAlpha. No format state or copied engine.

#[cfg(not(native_framework_libcore))]
extern crate self as native_graphics_pixel_format;

/// Original PixelFormat.formatHasAlpha classification, including translucent/transparent.
pub fn format_has_alpha(format: i32) -> bool {
    matches!(format, 8 | 10 | 7 | 6 | 1 | 0x16 | 0x2b | -3 | -2)
}

/// Original signed format switch, including deprecated names and decimal fallback.
/// OPAQUE has no named case in this original method and therefore yields "-1".
pub fn format_to_string(format:i32)->String {
    match format {
        0=>"UNKNOWN",-3=>"TRANSLUCENT",-2=>"TRANSPARENT",
        1=>"RGBA_8888",2=>"RGBX_8888",3=>"RGB_888",4=>"RGB_565",
        6=>"RGBA_5551",7=>"RGBA_4444",8=>"A_8",9=>"L_8",10=>"LA_88",11=>"RGB_332",
        16=>"YCbCr_422_SP",17=>"YCbCr_420_SP",20=>"YCbCr_422_I",22=>"RGBA_F16",
        43=>"RGBA_1010102",55=>"HSV_888",256=>"JPEG",56=>"R_8",
        value=>return value.to_string(),
    }.to_owned()
}
