// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/Bitmap.java
// Copyright (C) 2006 The Android Open Source Project

//! Bitmap.getDefaultDensity over its existing shared class field. Kept as a
//! same-Frame owner part so Canvas's native-pointer constructor can read the
//! original Bitmap state without depending on BitmapFactory/Resources.

#[cfg(not(native_framework_libcore))]
extern crate self as native_bitmap_density;
#[cfg(not(native_framework_libcore))]
extern crate native_display_metrics;

extern "C" {
    // ABI-INTEROP: createBitmap
    fn native_bitmap_default_density_value() -> i32;
    // ABI-INTEROP: Bitmap.setDefaultDensity
    fn native_bitmap_set_default_density(value:i32);
}
/// Original lazy class read, shared with Bitmap and ConfigurationController's
/// existing HWUI-owned field. No second cache or constructor constant exists.
pub fn get_default_density() -> i32 {
    unsafe {
        let value = native_bitmap_default_density_value();
        if value >= 0 { value } else {
            let value = crate::native_display_metrics::native_display_metrics_density(false);
            native_bitmap_set_default_density(value);
            value
        }
    }
}
