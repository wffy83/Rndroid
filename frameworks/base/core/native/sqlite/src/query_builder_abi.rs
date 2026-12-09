// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SQLiteQueryBuilder's owner-issued API capability. It contains no SQL state.
#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_sqlite_query_builder_abi;

use std::ffi::c_void;
pub use native_database_cursor_abi::{Failure, CursorReference, Text};
#[repr(C)]
pub struct Strings { pub values: *const Text, pub length: usize, pub present: bool }
#[repr(C)]
pub struct Projection { pub names: Strings, pub values: Strings }
#[repr(C)]
pub struct Query {
    pub database: *const c_void,
    pub projection: Strings,
    pub selection: Text,
    pub arguments: Strings,
    pub order: Text,
}
pub type CursorReceiver = unsafe extern "C" fn(*mut c_void, *const CursorReference);
#[repr(C)]
pub struct Reference {
    pub data: *mut c_void,
    pub release: unsafe extern "C" fn(*mut c_void),
    pub tables: unsafe extern "C" fn(*mut c_void, Text),
    pub projection: unsafe extern "C" fn(*mut c_void, *const Projection),
    pub append_where: unsafe extern "C" fn(*mut c_void, Text) -> Failure,
    pub query: unsafe extern "C" fn(*const c_void, *const Query, *mut c_void, CursorReceiver) -> Failure,
}
impl Drop for Reference { fn drop(&mut self) { unsafe { (self.release)(self.data) } } }
