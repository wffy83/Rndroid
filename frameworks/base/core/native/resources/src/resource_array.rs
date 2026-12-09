// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/res/Resources.java
// Copyright (C) 2006 The Android Open Source Project

//! AssetManager raw array access used by Resources array readers.
use super::{PackageResourcesError, ResourceAssets};
use std::ffi::{c_char, c_void, CStr};
extern "C" {
    fn native_resource_manager_array_raw(manager: *const c_void, id: u32,
        append: unsafe extern "C" fn(*mut c_void, *const u32), context: *mut c_void) -> i32;
    fn native_resource_manager_get_string(manager: *const c_void, cookie: i32, index: u32,
        receive: unsafe extern "C" fn(*mut c_void, *const c_char) -> bool, context: *mut c_void,
        error: *mut c_char, capacity: usize) -> bool;
}
/// The actual returned mLength can be -1 after the second AssetManager read fails.
pub struct RawArray {
    /// Original resolved array slots, without eager string coercion or lookup.
    pub rows: Vec<[u32; 7]>,
    /// AssetManager.getResourceArray result, not inferred from the allocated capacity.
    pub length: i32,
}
/// Reads the original bag in one operation. An unresolved reference can leave a partial
/// prefix with length -1. Resources decides whether that prefix is observable.
pub fn read(assets: &ResourceAssets, id: u32) -> Result<RawArray, PackageResourcesError> {
    unsafe extern "C" fn append(context: *mut c_void, row: *const u32) {
        let row = std::slice::from_raw_parts(row, 7);
        (*context.cast::<Vec<[u32; 7]>>()).push(row.try_into().unwrap());
    }
    let mut rows = Vec::new();
    // Original manager lock spans resolution, not a caller-side resource cache.
    let length = unsafe { assets.with_live_asset_manager(|manager| Ok(
        native_resource_manager_array_raw(manager, id, append, (&mut rows as *mut Vec<[u32; 7]>).cast())))? };
    Ok(RawArray { rows, length })
}
/// TypedArray's selected TYPE_STRING lookup on its retained original AssetManager.
pub fn string(assets: &ResourceAssets, row: &[u32; 7]) -> Result<String, PackageResourcesError> {
    unsafe extern "C" fn receive(context: *mut c_void, text: *const c_char) -> bool {
        *context.cast::<Option<String>>() = Some(CStr::from_ptr(text).to_string_lossy().into_owned()); true
    }
    let mut value = None;
    let mut error = [0 as c_char; 512];
    unsafe { assets.with_live_asset_manager(|manager| {
        if native_resource_manager_get_string(manager, row[2] as i32, row[1], receive,
            (&mut value as *mut Option<String>).cast(), error.as_mut_ptr(), error.len()) {
            Ok(value.expect("selected resource string callback"))
        } else { Err(PackageResourcesError::Bridge(CStr::from_ptr(error.as_ptr()).to_string_lossy().into_owned())) }
    }) }
}
