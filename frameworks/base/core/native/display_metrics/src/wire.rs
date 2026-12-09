// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/util/DisplayMetrics.java
// Copyright (C) 2006 The Android Open Source Project

//! Lossless synchronous C exchange for the reached DisplayMetrics value.
use super::{converter_reference, DisplayMetrics, FontScaleConverterSource};
use std::ffi::c_void;

/// Current and noncompat metrics without Rust tuple layout or integer-to-float conversion.
#[repr(C)]
pub struct DisplayMetricsWire {
    // Width, height, densityDpi, then the same three noncompat values.
    integers: [i32; 6],
    // Density, scaledDensity, xdpi, ydpi, then the same four noncompat values.
    floats: [f32; 8],
    // One owned opaque reference, with no Rust Arc/Option layout or converter code.
    converter_data: *const c_void,
    converter_retain: Option<unsafe extern "C" fn(*const c_void)>,
    converter_release: Option<unsafe extern "C" fn(*const c_void)>,
}
impl From<&DisplayMetrics> for DisplayMetricsWire {
    fn from(v: &DisplayMetrics) -> Self {
        let source = v.font_scale_converter.as_ref().map(|source| source.as_reference());
        if let Some(source) = source { unsafe { (source.retain_operation())(source.as_ptr()); } }
        Self {
            converter_data: source.map_or(std::ptr::null(), |source| source.as_ptr()),
            converter_retain: source.map(|source| source.retain_operation()),
            converter_release: source.map(|source| source.release_operation()),
            integers: [
                v.width_pixels,
                v.height_pixels,
                v.density_dpi,
                v.noncompat.0,
                v.noncompat.1,
                v.noncompat.2,
            ],
            floats: [
                v.density,
                v.scaled_density,
                v.xdpi,
                v.ydpi,
                v.noncompat.3,
                v.noncompat.4,
                v.noncompat.5,
                v.noncompat.6,
            ],
        }
    }
}
impl From<&DisplayMetricsWire> for DisplayMetrics {
    fn from(v: &DisplayMetricsWire) -> Self {
        Self {
            font_scale_converter: if v.converter_data.is_null() { None } else {
                // Private wire fields are constructed only from an actual owned source.
                // Clone before the wire is retired, preserving the same converter identity.
                unsafe {
                    (v.converter_retain.expect("converter retain"))(v.converter_data);
                    Some(FontScaleConverterSource::from_reference(converter_reference(
                        v.converter_data, v.converter_retain.expect("converter retain"),
                        v.converter_release.expect("converter release"))))
                }
            },
            width_pixels: v.integers[0],
            height_pixels: v.integers[1],
            density_dpi: v.integers[2],
            density: v.floats[0],
            scaled_density: v.floats[1],
            xdpi: v.floats[2],
            ydpi: v.floats[3],
            noncompat: (
                v.integers[3],
                v.integers[4],
                v.integers[5],
                v.floats[4],
                v.floats[5],
                v.floats[6],
                v.floats[7],
            ),
        }
    }
}

impl Drop for DisplayMetricsWire {
    fn drop(&mut self) {
        if let Some(release) = self.converter_release { unsafe { release(self.converter_data); } }
    }
}
