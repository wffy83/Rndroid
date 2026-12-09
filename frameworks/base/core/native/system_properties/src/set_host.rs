// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/SystemProperties.java
// Copyright (C) 2006 The Android Open Source Project

//! SystemProperties.set: original validation, native write and producer-owned exception.
//! Stateless; the property service and shared Throwable/stack owners retain their authority.
#![allow(missing_docs)]
use std::{ffi::{c_char, c_void, CStr, CString}, ptr::NonNull};
use native_throwable_print_abi::{leaf, LocalExceptionReadout};
use native_throwable_text_abi::Description;

extern "C" {
    fn native_system_properties_write(key: *const c_char, value: *const c_char) -> bool;
    fn native_stack_trace_capture() -> *mut c_void;
}
#[repr(u8)]
#[derive(Clone, Copy, Debug)]
pub enum Kind { InvalidArgument = 1, Runtime = 2 }
/// Transfers one original immutable Throwable reference, or null for success. No Rust object
/// layout crosses this boundary. The receiving caller must adopt or release a non-null leaf.
#[repr(C)]
pub struct WriteResult { pub exception: *mut c_void, pub kind: u8 }
impl WriteResult {
    pub const OK: Self = Self { exception: std::ptr::null_mut(), kind: 0 };
    pub fn from_result(result: Result<(), Error>) -> Self {
        result.map_or_else(Error::into_wire, |()| Self::OK)
    }
    /// # Safety
    /// Must be an unconsumed result from this producer. Adopts its one owned reference.
    pub unsafe fn into_result(self) -> Result<(), Error> {
        let Some(exception) = NonNull::new(self.exception) else { return Ok(()); };
        let kind = match self.kind { 1 => Kind::InvalidArgument, 2 => Kind::Runtime,
            _ => unreachable!("paired SystemProperties exception kind") };
        Err(Error { exception, kind })
    }
}
#[derive(Debug)]
pub struct Error { exception: NonNull<c_void>, kind: Kind }
// The shared leaf is immutable and its retain/release operations are thread-safe.
unsafe impl Send for Error {}
unsafe impl Sync for Error {}
static LEAF: LocalExceptionReadout = LocalExceptionReadout { print_no_args: None,
    describe: Some(leaf::native_throwable_leaf_describe_utf8),
    print_stack: Some(leaf::native_throwable_leaf_print),
    leaf_view: Some(leaf::native_throwable_leaf_view), java_error: false, thread_death: false, runtime_exception: true,
    root_view: None, get_cause: None, unknown_host: false, dead_system: false,
};
static INCOMPLETE: LocalExceptionReadout = LocalExceptionReadout {
    describe: None, ..LEAF
};
impl Error {
    fn new(kind: Kind, message: &str) -> Self {
        let class = match kind { Kind::InvalidArgument => "java.lang.IllegalArgumentException",
            Kind::Runtime => "java.lang.RuntimeException" };
        // Capture at the original throw site, after evaluating the message argument.
        let trace = unsafe { native_stack_trace_capture() };
        let description = Description::utf8(class, Some(message));
        let exception = NonNull::new(unsafe { leaf::native_throwable_leaf_create(description, trace) })
            .expect("shared Throwable allocation");
        Self { exception, kind }
    }
    pub fn kind(&self) -> Kind { self.kind }
    /// Borrows the actual producer object; the caller must retain before outliving self.
    pub fn exception(&self) -> *mut c_void { self.exception.as_ptr() }
    pub fn readout(&self) -> &'static LocalExceptionReadout {
        if self.description().code() == 0 { &LEAF } else { &INCOMPLETE }
    }
    fn description(&self) -> &Description {
        unsafe { &*leaf::native_throwable_leaf_view(self.exception.as_ptr()).description }
    }
    pub fn into_wire(self) -> WriteResult {
        let owned = std::mem::ManuallyDrop::new(self);
        WriteResult { exception: owned.exception.as_ptr(), kind: owned.kind as u8 }
    }
}
impl Clone for Error {
    fn clone(&self) -> Self {
        unsafe { leaf::native_throwable_leaf_retain(self.exception.as_ptr()); }
        Self { exception: self.exception, kind: self.kind }
    }
}
impl Drop for Error {
    fn drop(&mut self) { unsafe { leaf::native_throwable_leaf_release(self.exception.as_ptr()); } }
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.description().message() {
            Some(message) => f.write_str(&String::from_utf16_lossy(message)),
            None => write!(f, "SystemProperties exception text unavailable ({})", self.description().code()),
        }
    }
}
impl std::error::Error for Error {}

const WRITE_FAILURE: &str = "failed to set system property (check logcat for reason)";
pub fn set(key: &str, value: &str) -> Result<(), Error> {
    if !key.starts_with("ro.") && value.len() > 91 {
        return Err(Error::new(Kind::InvalidArgument, &format!(
            "value of system property '{key}' is longer than 91 bytes: {value}")));
    }
    let key = CString::new(key).map_err(|_| Error::new(Kind::Runtime, WRITE_FAILURE))?;
    let value = CString::new(value).map_err(|_| Error::new(Kind::Runtime, WRITE_FAILURE))?;
    write_cstr(&key, &value)
}
/// Cache nonces are decimal strings, so they cannot reach the overlength validation branch.
/// This is the same native_set operation, not a cache-owned property writer.
pub fn set_nonce(key: &CStr, value: i64) -> Result<(), Error> {
    let value = CString::new(value.to_string()).expect("decimal long contains no NUL");
    write_cstr(key, &value)
}
fn write_cstr(key: &CStr, value: &CStr) -> Result<(), Error> {
    if unsafe { native_system_properties_write(key.as_ptr(), value.as_ptr()) } { Ok(()) }
    else { Err(Error::new(Kind::Runtime, WRITE_FAILURE)) }
}
