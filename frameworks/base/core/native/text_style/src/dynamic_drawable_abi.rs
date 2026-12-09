// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Declaring operations for the actual TintedDrawableSpan subclass. Text and
//! range arguments are not read by its selected size/draw bodies; their caller
//! still retains the original Layout/Text for the complete synchronous call.

#[cfg(not(native_framework_libcore))]
extern crate self as native_dynamic_drawable_span_abi;

use native_application_abi::{Reference, SharedReference};
use std::ffi::c_void;
#[repr(C)]
#[derive(Clone)]
/// Constructor-issued operations of the same original DynamicDrawableSpan subclass.
pub struct Operations {
    /// Original declaring instance, not a copied span or replacement drawable.
    pub instance: SharedReference,
    /// Original getDrawable; successful output declares whether the owned reference is present.
    pub get_drawable: unsafe extern "C" fn(*const c_void, *mut bool, *mut Reference) -> *mut c_void,
    /// Original getSize on the same declaring receiver/Paint and nullable font-metrics argument.
    pub size: unsafe extern "C" fn(*const c_void, *const Reference, *mut c_void, *const Reference, *mut i32) -> *mut c_void,
    /// Original draw on the borrowed Canvas and original supplied geometry.
    pub draw: unsafe extern "C" fn(*const c_void, *const Reference, &native_canvas_sdk_abi::Canvas,
        *mut c_void, f32, i32, i32, i32) -> *mut c_void,
}
