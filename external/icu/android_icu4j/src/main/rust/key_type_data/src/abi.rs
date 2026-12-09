// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! KeyTypeData's C lookup/result boundary. The one live KEYMAP stays in its owner.
#![allow(missing_docs)]
pub use native_icu_resource_reader_abi::Failure;
use std::ffi::c_void;
#[repr(C)]
pub struct View {
    /// 0 success (missing distinguishes real lookup miss); 1 original Bundle
    /// result; 2 original value query; 3 allocation; 4 consumer null-key dereference;
    /// detail 1 enum name, 2 key equals, 3 alias replace, 4 type charAt, 5 lowercase.
    /// 5 Enum.valueOf;
    /// 6 legacyTypeId.charAt(0) on an empty key.
    pub code: i32,
    pub detail: i32,
    pub query_code: i32,
    pub missing: bool,
    pub source: *const c_void,
    pub value: *const u16,
    pub value_length: usize,
    pub enum_class: *const u8,
    pub enum_class_length: usize,
}
extern "C" {
    pub fn native_icu_key_type_legacy_key(key: *const u16, length: usize) -> *mut c_void;
    pub fn native_icu_key_type_legacy_type(
        key: *const u16,
        key_length: usize,
        value: *const u16,
        value_length: usize,
    ) -> *mut c_void;
    pub fn native_icu_key_type_view(result: *const c_void, view: *mut View);
    pub fn native_icu_key_type_take_data_error(result: *mut c_void) -> *mut c_void;
    pub fn native_icu_key_type_cleanup_next(result: *mut c_void, failure: *mut Failure) -> bool;
    pub fn native_icu_key_type_result_drained(result: *const c_void) -> bool;
    pub fn native_icu_key_type_result_release(result: *mut c_void) -> bool;
}
