// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original immutable DisplayCutout geometry/value operations for SDK readers.
use native_application_abi::Reference;
use std::ffi::c_void;

// API: M:android.view.DisplayCutout#getBoundingRects()
pub(super) unsafe extern "C" fn bounds(value: *const c_void, output: *mut [i32; 4]) {
    let value = &*value.cast::<crate::native_display_geometry_value_client::DefaultCutout>();
    std::ptr::copy_nonoverlapping(value.bounds().as_ptr(), output, 4);
}

// API: M:android.view.DisplayCutout#equals(Object)
pub(super) unsafe extern "C" fn equals(value: *const c_void, other: *const Reference) -> bool {
    let Some(other) = other.as_ref() else { return false; };
    if !other.has_class(native_application_abi::ReferenceClass::DISPLAY_CUTOUT) { return false; }
    *value.cast::<crate::native_display_geometry_value_client::DefaultCutout>()
        == *other.as_ptr().cast::<crate::native_display_geometry_value_client::DefaultCutout>()
}
