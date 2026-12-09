// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Same WindowInsets-issued DisplayCutout's immutable geometry.
use crate::native_display_geometry_value_client::DefaultCutout;
use std::ffi::c_void;

/// # Safety
/// cutout is the geometry allocation issued by WindowInsets.getDisplayCutout;
/// values has four writable slots. The issuing reference roots it until return.
// API: M:android.view.DisplayCutout#getWaterfallInsets()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_display_cutout_waterfall_insets(
    cutout: *const c_void, values: *mut i32) {
    let borrowed = std::mem::ManuallyDrop::new(DefaultCutout::adopt(cutout));
    std::ptr::copy_nonoverlapping(borrowed.waterfall_insets().as_ptr(), values, 4);
}

/// # Safety
/// Same live WindowInsets-issued DisplayCutout, with writable Rect storage.
// API: M:android.view.DisplayCutout#getBoundingRectTop()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_display_cutout_bounding_rect_top(
    cutout: *const c_void, output: *mut [i32; 4]) {
    let cutout = std::mem::ManuallyDrop::new(DefaultCutout::adopt(cutout));
    output.write(cutout.bounds()[1]);
}

/// # Safety
/// Both immutable cutouts were issued by WindowInsets and survive the comparison.
// API: M:java.lang.Object#equals(Object)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_display_cutout_equals(
    cutout: *const c_void, other: *const c_void) -> bool {
    let cutout = std::mem::ManuallyDrop::new(DefaultCutout::adopt(cutout));
    let other = std::mem::ManuallyDrop::new(DefaultCutout::adopt(other));
    *cutout == *other
}
