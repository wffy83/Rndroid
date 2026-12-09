// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/inputmethod/InputMethodInfo.java
// Copyright (C) 2007-2008 The Android Open Source Project

//! Stateless InputMethodInfo SDK; the original Info, ResolveInfo and SubtypeArray stay in Framework.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use native_input_method_subtype_client::{InputMethodSubtype, StringValue};
use std::{ffi::c_void, mem::MaybeUninit};
/// The same constructor/Parcel-issued Info reference, read only through its resident operations.
#[repr(C)]
#[derive(Clone)]
pub struct InputMethodInfo {
    /// Owned lease of the same Framework Info allocation.
    pub object: Reference,
    /// Original nullable getId result on that allocation.
    pub id: unsafe extern "C" fn(*const c_void) -> StringValue,
    /// Original getPackageName result on its retained ServiceInfo.
    pub package: unsafe extern "C" fn(*const c_void) -> StringValue,
    /// Original SubtypeArray count, without decompression.
    pub count: unsafe extern "C" fn(*const c_void) -> i32,
    /// Original getSubtypeAt, returning a nullable same-object lease or owned failure.
    pub subtype: unsafe extern "C" fn(*const c_void, i32, *mut InputMethodSubtype, *mut bool) -> *mut c_void,
    /// Original identity/id equality against a nullable owner-issued Info.
    pub equal: unsafe extern "C" fn(*const c_void, *const c_void, *mut bool) -> *mut c_void,
    /// Same retained ServiceInfo.applicationInfo.uid, not another package query.
    pub service_uid: unsafe extern "C" fn(*const c_void) -> i32,
}
unsafe impl Send for InputMethodInfo {}
unsafe impl Sync for InputMethodInfo {}
impl InputMethodInfo {
    /// Reads the original nullable ID through the resident owner.
    pub fn id(&self) -> Option<Vec<u16>> { unsafe { (self.id)(self.object.as_ptr()) }.copy() }
    /// Reads the package name from this same Info's ServiceInfo.
    pub fn package_name(&self) -> Vec<u16> {
        unsafe { (self.package)(self.object.as_ptr()) }.copy().expect("original nonnull ServiceInfo package")
    }
    /// Reads getServiceInfo().applicationInfo.uid from this same query/Parcel snapshot.
    /// The owner, not the APP, interprets the retained ServiceInfo representation.
    pub fn service_application_uid(&self) -> i32 {
        unsafe { (self.service_uid)(self.object.as_ptr()) }
    }
    /// Reads the original array count, without substituting another subtype list.
    pub fn subtype_count(&self) -> i32 { unsafe { (self.count)(self.object.as_ptr()) } }
    /// Retains the same nullable subtype and propagates the owner's original failure.
    pub fn subtype_at(&self, index: i32) -> Result<Option<InputMethodSubtype>, CallbackFailure> {
        let mut output = MaybeUninit::uninit(); let mut present = false;
        let error = unsafe { (self.subtype)(self.object.as_ptr(), index, output.as_mut_ptr(), &mut present) };
        if !error.is_null() { return Err(unsafe { CallbackFailure::from_owned_handle(error) }); }
        Ok(present.then(|| unsafe { output.assume_init() }))
    }
    /// Invokes original Info equality, including the same-object short circuit.
    pub fn equals(&self, other: Option<&Self>) -> Result<bool, CallbackFailure> {
        let mut output = false;
        let error = unsafe { (self.equal)(self.object.as_ptr(),
            other.map_or(std::ptr::null(), |v| v.object.as_ptr()), &mut output) };
        if !error.is_null() { Err(unsafe { CallbackFailure::from_owned_handle(error) }) } else { Ok(output) }
    }
}
/// Nullable original list/nullable Info elements, without any private Rust representation.
#[repr(C)]
#[derive(Clone)]
pub struct InfoList {
    /// Owned lease keeping the immutable result list and element pointers live.
    pub object: Reference,
    /// Borrowed nullable element references, valid under object.
    pub items: *const *const InputMethodInfo,
    /// Number of entries, including null elements.
    pub len: usize,
    /// Distinguishes an original null list from an empty list.
    pub present: bool,
}
unsafe impl Send for InfoList {}
unsafe impl Sync for InfoList {}
impl InfoList {
    /// Retains each same-object Info before the returned list lease can be released.
    pub fn retained_items(&self) -> Option<Vec<Option<InputMethodInfo>>> {
        if !self.present { return None; }
        let items = if self.len == 0 { &[] } else { unsafe { std::slice::from_raw_parts(self.items, self.len) } };
        Some(items.iter().map(|v| unsafe { v.as_ref().cloned() }).collect())
    }
}
