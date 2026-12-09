// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Opaque original Pattern/Matcher Android API references. No regex or mutable state here.
#![deny(missing_docs)]
use std::ffi::c_void;
/// Borrowed nullable String/selected immutable CharSequence, preserving UTF-16.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Text {
    /// Null denotes null String.
    pub data: *const u16,
    /// Original code-unit length.
    pub length: usize,
}
/// Synchronous nullable original Matcher.group String result.
pub type TextReceiver = unsafe extern "C" fn(*mut c_void, Text);
/// Synchronous original String result; null return succeeds, nonnull owns a CF.
pub type FallibleTextReceiver = unsafe extern "C" fn(*mut c_void, Text) -> *mut c_void;
/// Owner-issued object reference. Retain/release do not clone private fields.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Object {
    /// Opaque original allocation.
    pub data: *const c_void,
    /// Acquire one reference to the same allocation.
    pub retain: unsafe extern "C" fn(*const c_void),
    /// Release one reference to the same allocation.
    pub release: unsafe extern "C" fn(*const c_void),
}
/// Original Pattern instance and its selected matcher API.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Pattern {
    /// Same CoreOj object.
    pub object: Object,
    /// Original matcher(CharSequence), returning one owned Matcher or one owned CF.
    pub matcher: unsafe extern "C" fn(*const c_void, Text, *mut Matcher) -> *mut c_void,
}
/// Original Matcher instance, not copied groups or an APP-owned matching engine.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Matcher {
    /// Same CoreOj object.
    pub object: Object,
    /// Original full matches with its same group/position state.
    pub matches: unsafe extern "C" fn(*const c_void, *mut bool) -> *mut c_void,
    /// Original find(), retaining the same Matcher peer, input and captured groups.
    pub find: unsafe extern "C" fn(*const c_void, *mut bool) -> *mut c_void,
    /// Original group(int); result is borrowed only until the synchronous receiver returns.
    pub group: unsafe extern "C" fn(*const c_void, i32, *mut c_void, TextReceiver) -> *mut c_void,
    /// Original replaceAll(String), on this same Matcher; result is borrowed to return.
    pub replace_all: unsafe extern "C" fn(*const c_void, Text, *mut c_void, FallibleTextReceiver) -> *mut c_void,
}
