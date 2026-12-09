// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Properties' string entries, original defaults reference and InputStream.load ABI.
//! No process-global configuration store and no copied owner state in this declaration crate.
#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_properties_abi;

pub use native_thread_abi::Failure;
use std::ffi::c_void;
#[repr(C)]
pub struct ReadResult {
    pub count: i32,
    pub failure: Failure,
}
/// Borrowed InputStream read operation; success count is -1..=capacity. Failure transfers
/// the original producer payload, unchanged. load never closes or retains the input.
pub type Read = unsafe extern "C" fn(*mut c_void, *mut u8, usize) -> ReadResult;
#[repr(C)]
pub struct LoadResult {
    /// 0 success; 1 original read failure; 2 malformed Unicode escape;
    /// 3 original char-array bounds; 4 allocation; 5 invalid Native reader contract.
    pub code: i32,
    pub failure: Failure,
}
#[repr(C)]
pub struct Value {
    pub units: *const u16,
    pub length: usize,
    /// Owned immutable value reference, null for an absent key. Release in this owner.
    pub reference: *const c_void,
}
#[repr(C)]
pub struct Mutation {
    /// 0 success; 1 null value; 2 null key; 3 allocation. put checks value before key.
    pub code: i32,
    /// Previous OWN table value, not a value inherited from defaults.
    pub previous: Value,
}
extern "C" {
    /// Execute the original Properties.setProperty virtual put under this SAME monitor.
    /// The callback is synchronous/non-unwinding; it may reenter this Properties object.
    #[cfg(not(native_framework_libcore))]
    pub fn native_properties_with_monitor(
        properties: *const c_void,
        context: *mut c_void,
        action: unsafe extern "C" fn(*mut c_void) -> Mutation,
    ) -> Mutation;
    pub fn native_properties_create() -> *const c_void;
    /// Retains the original nullable defaults Properties, not a snapshot or copied table.
    #[cfg(not(native_framework_libcore))]
    pub fn native_properties_create_with_defaults(defaults: *const c_void) -> *const c_void;
    pub fn native_properties_retain(properties: *const c_void);
    pub fn native_properties_release(properties: *const c_void);
    pub fn native_properties_get(
        properties: *const c_void,
        key: *const u16,
        length: usize,
    ) -> Value;
    /// Hashtable's local lookup, without walking Properties.defaults. Non-null key.
    #[cfg(not(native_framework_libcore))]
    pub fn native_properties_get_own(
        properties: *const c_void,
        key: *const u16,
        length: usize,
    ) -> Value;
    pub fn native_properties_contains_key(
        properties: *const c_void,
        key: *const u16,
        length: usize,
    ) -> bool;
    /// String-only put/setProperty; nullable value/key checked under the original this monitor.
    pub fn native_properties_put(
        properties: *const c_void,
        key: *const u16,
        key_length: usize,
        value: *const u16,
        value_length: usize,
    ) -> Mutation;
    pub fn native_properties_remove(
        properties: *const c_void,
        key: *const u16,
        length: usize,
    ) -> Mutation;
    pub fn native_properties_value_release(value: Value);
    /// Retain an existing immutable value reference, or return absent for null.
    pub fn native_properties_value_retain(reference: *const c_void) -> Value;
    pub fn native_properties_load(
        properties: *const c_void,
        context: *mut c_void,
        read: Read,
    ) -> LoadResult;
}
