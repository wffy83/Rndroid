// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure SDK projection of BaseProtoLogImpl and original IProtoLogGroup objects.
//! No Base fields, logging policy, TraceBuffer or APP enum state is duplicated.

#[cfg(not(native_framework_libcore))]
extern crate self as native_protolog_base_sdk;

use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, ptr::NonNull};

#[derive(Clone, Copy)]
#[repr(C)]
/// Synchronously borrowed original Java String units; null is distinct from empty.
pub struct Utf16 {
    /// Null for a nullable String, otherwise its live UTF-16 units.
    pub data: *const u16,
    /// Unit count, not a byte or Unicode scalar count.
    pub length: usize,
}
#[derive(Clone, Copy)]
#[repr(C)]
/// Immutable original enum declaration name, borrowed from its retained object.
pub struct Utf8 {
    /// Declaration-name bytes.
    pub data: *const u8,
    /// Number of bytes.
    pub length: usize,
}
/// The same original enum object's issuing reference and virtual flag readers.
/// Immutable name/tag views remain valid while object is retained. Framework's
/// protected class map holds that object, not a copy of the enum's atomic flags.
#[derive(Clone)]
#[repr(C)]
pub struct GroupReference {
    /// Same constructor-issued enum object; release remains in the APK.
    pub object: Reference,
    /// Original getName value.
    pub name: Utf8,
    /// Original getTag value.
    pub tag: Utf16,
    /// Actual virtual isLogToProto reader on that object.
    pub log_to_proto: unsafe extern "C" fn(*const c_void) -> bool,
    /// Actual virtual isLogToLogcat reader on that object.
    pub log_to_logcat: unsafe extern "C" fn(*const c_void) -> bool,
}
// Immutable views belong to object, whose issuing contract is Send + Sync.
unsafe impl Send for GroupReference {}
unsafe impl Sync for GroupReference {}

#[repr(C)]
/// Original constructor object or owned failure, not both.
pub struct Created {
    /// One shared Framework Base object reference on success.
    pub object: *mut c_void,
    /// One owned CallbackFailure on construction failure.
    pub original: *mut c_void,
}
extern "C" {
    fn native_protolog_base_sdk_new(file: Utf16, viewer: Utf16, capacity: i32) -> Created;
    fn native_protolog_base_sdk_release(object: *mut c_void);
    fn native_protolog_base_sdk_add_groups(groups: *const GroupReference, length: usize) -> *mut c_void;
    fn native_protolog_base_sdk_log(object: *const c_void, group: *const GroupReference,
        priority: i32, hash: i32, format: Utf16, args: *const Utf16, length: usize) -> *mut c_void;
    fn native_protolog_base_sdk_is_proto_enabled(object: *const c_void) -> bool;
}

/// Original Base superclass instance of the actual configured subclass.
pub struct Base(NonNull<c_void>);
unsafe impl Send for Base {}
unsafe impl Sync for Base {}
impl Base {
    /// Original live lock-free proto-enabled field, used by subclass isEnabled.
    pub fn is_proto_enabled(&self) -> bool {
        unsafe { native_protolog_base_sdk_is_proto_enabled(self.0.as_ptr()) }
    }
    /// Selected original File(path)/viewer-reader arguments and four-argument
    /// Base constructor; per-chunk size remains its original default zero.
    pub fn new(file: &[u16], viewer: &[u16], capacity: i32) -> Result<Self, CallbackFailure> {
        let result = unsafe { native_protolog_base_sdk_new(view(file), view(viewer), capacity) };
        if !result.original.is_null() {
            if !result.object.is_null() { unsafe { native_protolog_base_sdk_release(result.object); } }
            return Err(unsafe { CallbackFailure::from_owned_handle(result.original) });
        }
        NonNull::new(result.object).map(Self).ok_or_else(|| boundary("Base constructor output absent"))
    }
    /// Original addLogGroupEnum registration. Each entry owns its actual enum;
    /// application code is resident independently of that data ownership.
    pub fn add_groups(groups: &[GroupReference]) -> Result<(), CallbackFailure> {
        result(unsafe { native_protolog_base_sdk_add_groups(groups.as_ptr(), groups.len()) })
    }
    /// Selected transformed Base log call; typed integral values are converted
    /// by the caller's original String.valueOf evaluation for this text consumer.
    /// Positive proto output is explicitly unpaired by the shared Base owner.
    pub fn log_strings(&self, group: &GroupReference, priority: i32, hash: i32,
        format: Option<&[u16]>, args: &[Option<&[u16]>]) -> Result<(), CallbackFailure> {
        let format = optional_view(format);
        let args: Vec<_> = args.iter().map(|arg| optional_view(*arg)).collect();
        result(unsafe { native_protolog_base_sdk_log(self.0.as_ptr(), group,
            priority, hash, format, args.as_ptr(), args.len()) })
    }
}
impl Drop for Base {
    fn drop(&mut self) { unsafe { native_protolog_base_sdk_release(self.0.as_ptr()); } }
}
fn view(value: &[u16]) -> Utf16 { Utf16 { data: value.as_ptr(), length: value.len() } }
fn optional_view(value: Option<&[u16]>) -> Utf16 {
    value.map_or(Utf16 { data: std::ptr::null(), length: 0 }, view)
}
fn result(original: *mut c_void) -> Result<(), CallbackFailure> {
    if original.is_null() { Ok(()) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(original) }) }
}
fn boundary(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData, message))
}
