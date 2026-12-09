// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Narrow C ABI of the shared framework PersistableBundle owner.
#![allow(missing_docs)]
use std::ffi::c_void;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Text { pub data: *const u8, pub length: usize }
impl Text {
    pub fn new(text: &str) -> Self { Self { data: text.as_ptr(), length: text.len() } }
    pub fn null() -> Self { Self { data: std::ptr::null(), length: 0 } }
    /// # Safety
    /// Non-null data must designate valid UTF-8 bytes that remain borrowed for `'a`.
    pub unsafe fn read<'a>(self) -> Option<&'a str> {
        if self.data.is_null() { None } else {
            Some(std::str::from_utf8_unchecked(std::slice::from_raw_parts(self.data, self.length)))
        }
    }
}
pub type TextReceiver = unsafe extern "C" fn(*mut c_void, Text);

#[repr(C)]
pub struct Value {
    /// -2 missing, -1 null; otherwise original Parcel tags 0/1/6/8/9/25.
    pub tag: i32,
    pub bits: i64,
    pub text: Text,
    /// Borrowed reference valid through the synchronous callback/put call.
    pub bundle: *const c_void,
}
pub type ValueReceiver = unsafe extern "C" fn(*mut c_void, Text, Value);

extern "C" {
    pub fn native_pb_new() -> *const c_void;
    pub fn native_pb_retain(value: *const c_void);
    pub fn native_pb_release(value: *const c_void);
    pub fn native_pb_copy(value: *const c_void, deep: bool, output: *mut *const c_void) -> *mut c_void;
    pub fn native_pb_len(value: *const c_void, output: *mut usize) -> *mut c_void;
    pub fn native_pb_put(value: *const c_void, key: Text, item: Value) -> *mut c_void;
    pub fn native_pb_get(value: *const c_void, key: Text, context: *mut c_void, receive: ValueReceiver) -> *mut c_void;
    pub fn native_pb_entries(value: *const c_void, context: *mut c_void, receive: ValueReceiver) -> *mut c_void;
    pub fn native_pb_read(parcel: *const c_void, output: *mut *const c_void) -> i32;
    pub fn native_pb_write(value: *const c_void, parcel: *mut c_void) -> i32;
}
