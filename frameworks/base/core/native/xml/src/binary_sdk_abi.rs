// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! C SDK value loans for the existing Xml binary parser/serializer APIs.
use std::ffi::c_void;

/// UTF-8 scalar text used by the existing Native SettingsProvider consumer.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Text {
    /// Borrowed scalar-text bytes, valid for this synchronous operation.
    pub data: *const u8,
    /// Byte count; a present empty string has zero length.
    pub length: usize,
}
impl Text {
    /// A synchronous view of the actual scalar Native string.
    pub fn new(value: &str) -> Self {
        Self {
            data: value.as_ptr(),
            length: value.len(),
        }
    }
}
/// Complete Android String code units, including isolated surrogates.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Utf16 {
    /// Borrowed UTF-16 storage, live through its synchronous SDK loan.
    pub data: *const u16,
    /// UTF-16 code-unit count.
    pub length: usize,
}
impl Utf16 {
    /// Borrows the actual code units without a scalar-string conversion.
    pub fn new(value: &[u16]) -> Self {
        Self {
            data: value.as_ptr(),
            length: value.len(),
        }
    }
}

/// Current XmlPullParser nextToken/getDepth/getName results, lent until
/// the next parser operation or final SDK release. No Rust layout crosses C.
#[repr(C)]
pub struct Event {
    /// Original XmlPullParser event constant.
    pub kind: i32,
    /// Original element depth.
    pub depth: i32,
    /// Original local tag name, when present.
    pub name: Text,
    /// Whether the current token has a tag name.
    pub name_present: bool,
}
/// Actual borrowed OutputStream.write/flush operations. The APP SDK retains
/// the same output and its original errors; Framework owns only XML state.
#[repr(C)]
pub struct Output {
    /// Actual APP-owned output context, stable through final SDK release.
    pub context: *mut c_void,
    /// Original bulk write, returning false while retaining its actual error upstream.
    pub write: unsafe extern "C" fn(*mut c_void, *const u8, usize) -> bool,
    /// Original flush with the same error ownership.
    pub flush: unsafe extern "C" fn(*mut c_void) -> bool,
}
