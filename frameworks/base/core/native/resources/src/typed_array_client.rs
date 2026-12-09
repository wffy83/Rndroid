// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/res/Resources.java
// Copyright (C) 2006 The Android Open Source Project

//! Stateless ownership of Resources' original TypedArray, released in its allocating image.
use super::ResourceReadError;
use native_resources_read_abi::ReadFailure;
use std::{ffi::c_void, ptr::NonNull};
extern "C" {
    fn native_resources_obtain_typed_array(resources: *const c_void, id: u32, output: *mut *mut c_void,
        failure: *const ReadFailure) -> i32;
    fn native_resources_typed_array_release(array: *mut c_void);
    fn native_resources_typed_array_scalar(array: *const c_void, op: i32, index: i32, fallback: i32,
        output: *mut i32, failure: *const ReadFailure) -> i32;
    fn native_resources_typed_array_string(array: *const c_void, index: i32,
        receive: unsafe extern "C" fn(*mut c_void, bool, *const u8, usize), context: *mut c_void,
        failure: *const ReadFailure) -> i32;
}
/// One transient TypedArray object. Drop releases its owner, not an implicit
/// Java recycle/finally. Explicit recycle is called only at the original call site.
pub struct TypedArray(NonNull<c_void>);
fn result<T>(status: i32, value: T, error: Option<ResourceReadError>) -> Result<T, ResourceReadError> {
    if status == 0 { Ok(value) } else { Err(error.expect("TypedArray supplied its original read failure")) }
}
impl TypedArray {
    pub(super) unsafe fn obtain(resources: *const c_void, id: u32) -> Result<Self, ResourceReadError> {
        let mut array = std::ptr::null_mut(); let mut error = None;
        let status = native_resources_obtain_typed_array(resources, id, &mut array, &ReadFailure::receiver(&mut error));
        result(status, (), error)?;
        Ok(Self(NonNull::new(array).expect("successful TypedArray owner allocation")))
    }
    /// Resources.getSystem().obtainTypedArray; package Contexts use their own reference instead.
    pub fn system(id: u32) -> Result<Self, ResourceReadError> { unsafe { Self::obtain(std::ptr::null(), id) } }
    fn scalar(&self, op: i32, index: i32, fallback: i32) -> Result<i32, ResourceReadError> {
        let mut value = 0; let mut error = None;
        let status = unsafe { native_resources_typed_array_scalar(self.0.as_ptr(), op, index, fallback,
            &mut value, &ReadFailure::receiver(&mut error)) };
        result(status, value, error)
    }
    /// Original mLength, including the second AssetManager read's negative result.
    pub fn length(&self) -> Result<i32, ResourceReadError> { self.scalar(0, 0, 0) }
    /// Numeric/default TypedArray.getBoolean; mismatch coercion is explicitly unfinished.
    pub fn boolean(&self, index: i32, fallback: bool) -> Result<bool, ResourceReadError> {
        self.scalar(1, index, i32::from(fallback)).map(|value| value != 0)
    }
    /// TypedArray.getDimensionPixelSize with its retained original metrics.
    pub fn dimension(&self, index: i32, fallback: i32) -> Result<i32, ResourceReadError> { self.scalar(2, index, fallback) }
    /// Resolved resource ID, without forcing a string lookup.
    pub fn resource_id(&self, index: i32, fallback: i32) -> Result<i32, ResourceReadError> { self.scalar(3, index, fallback) }
    /// Original getInt, including the shared StrictMode/XmlUtils coercion path.
    pub fn integer(&self, index: i32, fallback: i32) -> Result<i32, ResourceReadError> { self.scalar(4, index, fallback) }
    /// Original getType for this selected row.
    pub fn value_type(&self, index: i32) -> Result<i32, ResourceReadError> { self.scalar(6, index, 0) }
    /// Original getThemeAttributeId preserves the unresolved attribute identifier.
    pub fn theme_attribute(&self, index: i32, fallback: u32) -> Result<u32, ResourceReadError> {
        self.scalar(7, index, fallback as i32).map(|value| value as u32)
    }
    /// Original getColor, using the real ResourcesImpl for complex colors.
    pub fn color(&self, index: i32, fallback: u32) -> Result<u32, ResourceReadError> {
        self.scalar(8, index, fallback as i32).map(|value| value as u32)
    }
    /// Consumes this selected caller's last array reference at its explicit
    /// recycle point. Failed/unwinding callers only release, never synthesize it.
    pub fn recycle(self) -> Result<(), ResourceReadError> { self.scalar(5, 0, 0).map(|_| ()) }
    /// Original getString coercion on this selected entry; other entries are not read.
    pub fn string(&self, index: i32) -> Result<Option<String>, ResourceReadError> {
        unsafe extern "C" fn receive(context: *mut c_void, present: bool, data: *const u8, size: usize) {
            *context.cast::<Option<String>>() = if present { Some(if size == 0 { String::new() }
                else { std::str::from_utf8(std::slice::from_raw_parts(data, size)).expect("owner UTF-8").to_owned() }) } else { None };
        }
        let mut value = None; let mut error = None;
        let status = unsafe { native_resources_typed_array_string(self.0.as_ptr(), index, receive,
            (&mut value as *mut Option<String>).cast(), &ReadFailure::receiver(&mut error)) };
        result(status, value, error)
    }
}
impl Drop for TypedArray { fn drop(&mut self) { unsafe { native_resources_typed_array_release(self.0.as_ptr()) } } }
