// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless ContentValues API capability, not its private ArrayMap layout.
use std::ffi::c_void;

/// Borrowed nullable original String.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Text {
    /// Null preserves the original null, including a null map key.
    pub data: *const u16,
    /// UTF-16 code units, without surrogate normalization.
    pub length: usize,
}
/// Synchronous nullable String result receiver.
pub type TextReceiver = unsafe extern "C" fn(*mut c_void, Text);
/// One retained original Framework ContentValues object.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Reference {
    /// Opaque allocation owned by Framework.
    pub data: *const c_void,
    /// Retains that same object.
    pub retain: unsafe extern "C" fn(*const c_void),
    /// Releases a reference to that same object.
    pub release: unsafe extern "C" fn(*const c_void),
    /// Original put(String,String), including nullable key/value.
    pub put_string: unsafe extern "C" fn(*const c_void, Text, Text) -> *mut c_void,
    /// Original put(String,Integer), including nullable boxed value.
    pub put_integer: unsafe extern "C" fn(*const c_void, Text, i32, bool) -> *mut c_void,
    /// Original put(String,Long), including nullable boxed value.
    pub put_long: unsafe extern "C" fn(*const c_void, Text, i64, bool) -> *mut c_void,
    /// Original getAsString.
    pub string: unsafe extern "C" fn(*const c_void, Text, *mut c_void, TextReceiver) -> *mut c_void,
    /// Original getAsInteger; present=false is a successful original null.
    pub integer: unsafe extern "C" fn(*const c_void, Text, *mut i32, *mut bool) -> *mut c_void,
    /// Original getAsLong; present=false is a successful original null.
    pub long: unsafe extern "C" fn(*const c_void, Text, *mut i64, *mut bool) -> *mut c_void,
    /// Original ContentValues.toString result, borrowing units for the synchronous sink.
    pub spelling: unsafe extern "C" fn(*const c_void, *mut c_void, TextReceiver) -> *mut c_void,
    /// Original Object get(String)==null, without coercing a non-String value.
    pub is_null: unsafe extern "C" fn(*const c_void, Text, *mut bool) -> *mut c_void,
}
