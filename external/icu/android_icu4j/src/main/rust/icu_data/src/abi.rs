// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ICUData's original module-resource lookup, without a Java ClassLoader carrier.
#![allow(missing_docs)]
#[repr(C)]
pub struct Resource {
    /// Read-only bytes owned by the shared ICUData module, valid while the module is loaded.
    pub data: *const u8,
    pub length: usize,
    /// ICUData.getStream decision: 0 present (possibly empty), 1 optional absent,
    /// 2 required missing resource ("could not locate data").
    pub code: i32,
}
extern "C" {
    /// Enumerate direct module resource names under the exact slash-terminated prefix.
    /// This replaces only ClassLoader/URL traversal; no disk or package registry scan.
    pub fn native_icu_data_children(prefix: *const u16, length: usize, context: *mut std::ffi::c_void,
        receive: unsafe extern "C" fn(*mut std::ffi::c_void, *const u16, usize));
    /// name is a borrowed non-null UTF-16 module-relative resource name. Exact lookup;
    /// no path normalization, external directory search or hardcoded missing-resource list.
    pub fn native_icu_data_resource(name: *const u16, length: usize, required: bool) -> Resource;
}
