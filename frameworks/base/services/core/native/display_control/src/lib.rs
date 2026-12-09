// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! DisplayControl physical enumeration for LocalDisplayAdapter; not a display authority.
use binder::unstable_api::{new_spibinder, AIBinder};
use binder::SpIBinder;
use std::ffi::c_void;
extern "C" {
    fn native_display_control_physical_ids(context: *mut c_void,
        accept: unsafe extern "C" fn(*mut c_void, *const i64, usize));
    fn native_display_control_physical_token(id: i64) -> *mut AIBinder;
    fn native_display_control_hdr_conversion_support() -> bool;
    fn native_display_control_hdr_output_types(with_latency: bool, context: *mut c_void,
        accept: unsafe extern "C" fn(*mut c_void, *const i32, usize));
    fn native_display_control_set_hdr_conversion(mode: i32, preferred_type: i32,
        automatic_types: *const i32, automatic_count: usize) -> i32;
}

/// Preserves the original SurfaceComposerClient result order, including an empty result.
pub fn physical_display_ids() -> Vec<i64> {
    unsafe extern "C" fn accept(context: *mut c_void, ids: *const i64, count: usize) {
        *context.cast::<Vec<i64>>() = if count == 0 { Vec::new() } else {
            std::slice::from_raw_parts(ids, count).to_vec()
        };
    }
    let mut result = Vec::new();
    unsafe { native_display_control_physical_ids((&mut result as *mut Vec<i64>).cast(), accept) };
    result
}

/// Invalid physical IDs or absent displays return null as in DisplayControl, not a logical token.
pub fn physical_display_token(id: i64) -> Option<SpIBinder> {
    // The C boundary transfers exactly one Binder reference; SpIBinder releases it on drop.
    unsafe { new_spibinder(native_display_control_physical_token(id)) }
}

/// Original DisplayControl.getHdrOutputConversionSupport. A failed composer call is false.
pub fn hdr_output_conversion_support() -> bool {
    unsafe { native_display_control_hdr_conversion_support() }
}

/// Original sorted/distinct HDR output types, excluding SDR; no DMS-private capability cache.
pub fn supported_hdr_output_types() -> Vec<i32> { hdr_output_types(false) }

/// Original sorted/distinct HDR output types whose conversion adds latency.
pub fn hdr_output_types_with_latency() -> Vec<i32> { hdr_output_types(true) }

fn hdr_output_types(with_latency: bool) -> Vec<i32> {
    unsafe extern "C" fn accept(context: *mut c_void, types: *const i32, count: usize) {
        *context.cast::<Vec<i32>>() = if count == 0 { Vec::new() } else {
            std::slice::from_raw_parts(types, count).to_vec()
        };
    }
    let mut types = Vec::new();
    unsafe { native_display_control_hdr_output_types(with_latency,
        (&mut types as *mut Vec<i32>).cast(), accept) };
    types
}

/// Original DisplayControl.setHdrConversionMode; the DMS caller supplies the validated mode
/// and, for SYSTEM/AUTO, the actual enabled output array. SDR is reported as HDR_TYPE_INVALID.
pub fn set_hdr_conversion_mode(mode: i32, preferred_type: i32, automatic_types: Option<&[i32]>) -> i32 {
    let (types, count) = automatic_types.map_or((std::ptr::null(), 0), |types|
        (types.as_ptr(), types.len()));
    unsafe { native_display_control_set_hdr_conversion(mode, preferred_type, types, count) }
}
