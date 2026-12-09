// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ICUResourceBundleReader's ICU data namespaces and immutable value queries.
#![allow(missing_docs)]
use std::ffi::c_void;
pub use native_direct_buffer_abi::Failure;
#[repr(C)]
pub struct OpenView {
    /// 0 normal (null reader = original NULL_READER); 2 ByteBuffer failure;
    /// 3 resource format/pool failure; 4 allocation; 5 corrupt header IOException;
    /// 6 original ICUBinary outcome (borrowed data below, never resource absence).
    pub code: i32,
    pub detail: i32,
    pub reader: *const c_void,
    pub data_version: u32,
    pub message: *const u8,
    pub message_length: usize,
    pub data: *const c_void,
}
#[repr(C)]
pub struct Query {
    /// 0 value, 1 wrong resource type, 2 ByteBuffer bounds/state, 3 malformed resource,
    /// 4 allocation. Container misses/out-of-range indices are normal RES_BOGUS (-1).
    pub code: i32,
    pub detail: i32,
    pub value: i32,
}
pub type Text = unsafe extern "C" fn(*mut c_void, *const u16, usize);
pub type Ints = unsafe extern "C" fn(*mut c_void, *const i32, usize);
pub type Bytes = unsafe extern "C" fn(*mut c_void, *const u8, usize);
/// Borrowed ReaderValue used during the original UResource.Sink callback.
/// The enclosing Bundle node pins reader; neither this value nor derived values retain it.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ResourceValue {
    pub reader: *const c_void,
    pub resource: i32,
}
extern "C" {
    /// ReaderValue.getArray; the array remains borrowed from the same reader.
    pub fn native_icu_resource_reader_value_array_size(value: ResourceValue) -> Query;
    /// Array.getValue leaves output unchanged on an out-of-range (value=0) result.
    pub fn native_icu_resource_reader_value_array_entry(value: ResourceValue, index: i32, output: *mut ResourceValue) -> Query;
    /// ReaderValue.getTable, preserving wrong-type failure before table decoding.
    pub fn native_icu_resource_reader_value_table_size(value: ResourceValue) -> Query;
    /// Original Table.getKeyAndValue: key callback then borrowed value update.
    /// Normal value=0 is end-of-table; value=1 means output was assigned.
    pub fn native_icu_resource_reader_value_table_entry(value: ResourceValue, index: i32, context: *mut c_void, key: Text, output: *mut ResourceValue) -> Query;
    /// bundle is the original localeID under ICUData.ICU_BASE_NAME (e.g. zoneinfo64).
    pub fn native_icu_resource_reader_acquire(bundle: *const u16, length: usize) -> *mut c_void;
    /// Original (baseName, localeID) cache identity and same-base pool loading.
    /// base must be ICU_BASE_NAME or its slash-separated data subdirectory.
    pub fn native_icu_resource_reader_acquire_in(base: *const u16, base_length: usize, bundle: *const u16, length: usize) -> *mut c_void;
    pub fn native_icu_resource_reader_open_view(result: *const c_void, view: *mut OpenView);
    pub fn native_icu_resource_reader_take(result: *mut c_void) -> *const c_void;
    /// Transfers a root/pool ICUBinary error to its original handling/release protocol.
    pub fn native_icu_resource_reader_take_data(result: *mut c_void) -> *mut c_void;
    /// Drain each original buffer/Cleaner outcome before result release. Non-null failures
    /// must reach the existing Cleaner/Runtime boundary, never be caught as resource absence.
    pub fn native_icu_resource_reader_cleanup_next(result: *mut c_void, failure: *mut Failure) -> bool;
    pub fn native_icu_resource_reader_result_release(result: *mut c_void) -> bool;
    /// Non-mutating prerequisite for an enclosing result's all-or-nothing release.
    /// The caller exclusively owns result; no Reader/data reference may remain.
    pub fn native_icu_resource_reader_result_drained(result: *const c_void) -> bool;
    pub fn native_icu_resource_reader_retain(reader: *const c_void);
    /// Consumes one reference. Returns final view cleanup and transfers any pool reference
    /// to pool; release that reference with this same function after handling the failure.
    pub fn native_icu_resource_reader_release(reader: *const c_void, pool: *mut *const c_void) -> Failure;
    pub fn native_icu_resource_reader_root(reader: *const c_void) -> i32;
    /// The ResB noFallback flag controls ICUResourceBundle parent construction.
    pub fn native_icu_resource_reader_no_fallback(reader: *const c_void) -> bool;
    pub fn native_icu_resource_reader_find(reader: *const c_void, table: i32, key: *const u16, length: usize) -> Query;
    pub fn native_icu_resource_reader_size(reader: *const c_void, resource: i32) -> Query;
    pub fn native_icu_resource_reader_item(reader: *const c_void, resource: i32, index: i32) -> Query;
    /// Table.getKey: ISO-8859-1 key text, with original local/pool offsets.
    /// Normal value -1 means out of range (callback is not invoked); 0 means found.
    pub fn native_icu_resource_reader_key(reader: *const c_void, table: i32, index: i32, context: *mut c_void, receive: Text) -> Query;
    /// Each callback synchronously borrows immutable result storage; no owner lock is held.
    /// alias selects getAlias; false selects getString and must reject alias resources.
    pub fn native_icu_resource_reader_string(reader: *const c_void, resource: i32, alias: bool, context: *mut c_void, receive: Text) -> Query;
    pub fn native_icu_resource_reader_vector(reader: *const c_void, resource: i32, context: *mut c_void, receive: Ints) -> Query;
    pub fn native_icu_resource_reader_binary(reader: *const c_void, resource: i32, context: *mut c_void, receive: Bytes) -> Query;
}
