// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! System's PropertiesWithNonOverrideableDefaults object. No copied property tables.
#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_system_property_object_abi;
#[cfg(not(native_framework_libcore))]
extern crate native_properties_abi;

pub use crate::native_properties_abi::Value;
use std::ffi::c_void;
#[repr(C)]
pub struct Access {
    /// 0 success; 1 System null key ("key can't be null"); 2 empty key
    /// ("key can't be empty"); 3 original null props receiver; 4 null value; 5 allocation.
    pub code: i32,
    /// Owned value/previous value; release using the original Properties value operation.
    pub value: Value,
}
extern "C" {
    pub fn native_system_capture_line_separator() -> Access;
    /// Retained original cached value, unaffected by subsequent System properties mutations.
    pub fn native_system_line_separator() -> Value;
    /// Original System field assignments: unchangeableProps, then initProperties, then props.
    /// defaults has completed all original unchangeable initialization passes; startup only.
    /// Does not perform remaining System initialization or mark runtime booted.
    pub fn native_system_initialize_property_fields(defaults: *const c_void) -> Access;
    /// Retained original protected object or null before props assignment.
    #[cfg(not(native_framework_libcore))]
    pub fn native_system_get_properties() -> *const c_void;
    pub fn native_system_get_property(key: *const u16, len: usize) -> Access;
    pub fn native_system_set_unchangeable_property(
        key: *const u16,
        len: usize,
        value: *const u16,
        value_len: usize,
    ) -> Access;
    /// Only the original System.setProperties(null) branch; non-null copying remains separate.
    pub fn native_system_reset_properties() -> Access;
    #[cfg(not(native_framework_libcore))]
    pub fn native_system_properties_release(owner: *const c_void);
    /// Direct Properties.getProperty on a readable non-null UTF-16 key.
    #[cfg(not(native_framework_libcore))]
    pub fn native_system_properties_get(owner: *const c_void, key: *const u16, len: usize)
        -> Value;
}
