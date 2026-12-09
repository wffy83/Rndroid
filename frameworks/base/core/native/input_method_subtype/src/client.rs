// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/inputmethod/InputMethodSubtype.java
// Copyright (C) 2010 The Android Open Source Project

//! Stateless SDK views of the original Framework InputMethodSubtype.
//! No subtype fields, caches, Locale defaults or constructor implementation live in the APP.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::MaybeUninit};

/// Nullable UTF-16 API input. Its units are synchronously borrowed, never a Rust String ABI.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Text {
    /// Borrowed original UTF-16 units; null is allowed for an absent value.
    pub data: *const u16,
    /// Number of units when the value is present.
    pub len: usize,
    /// Distinguishes Java null from a present empty String.
    pub present: bool,
}
impl Text {
    /// Borrows one nullable original API argument for a synchronous SDK call.
    pub fn new(value: Option<&[u16]>) -> Self {
        value.map_or(Self { data: std::ptr::null(), len: 0, present: false },
            |value| Self { data: value.as_ptr(), len: value.len(), present: true })
    }
    /// # Safety
    /// This is the original synchronous API argument; all present units remain readable.
    pub unsafe fn borrowed<'a>(&self) -> Option<&'a [u16]> {
        self.present.then(|| if self.len == 0 { &[] } else { std::slice::from_raw_parts(self.data, self.len) })
    }
}
/// A returned String value rooted in its original allocating Framework's operations.
#[repr(C)]
#[derive(Clone)]
pub struct StringValue {
    /// Retention of the allocating Framework String value.
    pub object: Reference,
    /// Borrowed units kept live by `object`.
    pub text: Text,
}
unsafe impl Send for StringValue {}
unsafe impl Sync for StringValue {}
impl StringValue {
    /// Copies the nullable String's units while retaining its original owner.
    pub fn copy(&self) -> Option<Vec<u16>> { unsafe { self.text.borrowed().map(<[u16]>::to_vec) } }
}
/// Same original subtype object; only SDK operations can read its owner-issued reference.
#[repr(C)]
#[derive(Clone)]
pub struct InputMethodSubtype {
    /// Owned reference to the same Framework subtype allocation.
    pub object: Reference,
    /// Original locale, language tag, mode and extra-value String getters.
    pub text: unsafe extern "C" fn(*const c_void, u32) -> StringValue,
    /// Original auxiliary, implicit-override and ASCII-capable flag getters.
    pub flag: unsafe extern "C" fn(*const c_void, u32) -> bool,
    /// Original subtype hashCode, including its parcelled hash.
    pub hash: unsafe extern "C" fn(*const c_void) -> i32,
    /// Original equals against a nullable same-owner subtype reference.
    pub equal: unsafe extern "C" fn(*const c_void, *const c_void, *mut bool) -> *mut c_void,
    /// Original containsExtraValueKey, preserving nullable key and owned failure.
    pub contains_extra: unsafe extern "C" fn(*const c_void, Text, *mut bool) -> *mut c_void,
    /// Original getExtraValueOf, returning a nullable retained String.
    pub extra: unsafe extern "C" fn(*const c_void, Text, *mut StringValue) -> *mut c_void,
    /// Original name resource ID of this same subtype.
    pub name_res_id: unsafe extern "C" fn(*const c_void) -> i32,
}
unsafe impl Send for InputMethodSubtype {}
unsafe impl Sync for InputMethodSubtype {}
impl InputMethodSubtype {
    /// Invokes the original eight-argument InputMethodSubtype constructor once.
    #[allow(clippy::too_many_arguments)] // Preserve the original eight-argument API rather than a new field DTO.
    pub fn new(name: i32, icon: i32, locale: Option<&[u16]>, mode: Option<&[u16]>,
        extra: Option<&[u16]>, auxiliary: bool, implicit: bool, id: i32) -> Result<Self, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let failure = unsafe { native_input_method_subtype_sdk_new(name, icon, Text::new(locale),
            Text::new(mode), Text::new(extra), auxiliary, implicit, id, output.as_mut_ptr()) };
        completed(failure)?; Ok(unsafe { output.assume_init() })
    }
    /// Reads the original nullable legacy locale String.
    pub fn locale(&self) -> Option<Vec<u16>> { unsafe { (self.text)(self.object.as_ptr(), 0) }.copy() }
    /// Reads the original non-null language-tag String.
    pub fn language_tag(&self) -> Vec<u16> { unsafe { (self.text)(self.object.as_ptr(), 1) }.copy().expect("original nonnull subtype language tag") }
    /// Reads the original nullable mode String.
    pub fn mode(&self) -> Option<Vec<u16>> { unsafe { (self.text)(self.object.as_ptr(), 2) }.copy() }
    /// Reads the original nullable extra-value String.
    pub fn extra_value(&self) -> Option<Vec<u16>> { unsafe { (self.text)(self.object.as_ptr(), 3) }.copy() }
    /// Reads this subtype's auxiliary flag.
    pub fn is_auxiliary(&self) -> bool { unsafe { (self.flag)(self.object.as_ptr(), 0) } }
    /// Reads the original implicit-enabled-subtype override flag.
    pub fn overrides_implicitly_enabled_subtype(&self) -> bool { unsafe { (self.flag)(self.object.as_ptr(), 1) } }
    /// Reads this subtype's ASCII-capable flag.
    pub fn is_ascii_capable(&self) -> bool { unsafe { (self.flag)(self.object.as_ptr(), 2) } }
    /// Returns the same owner's original subtype hash.
    pub fn hash_code(&self) -> i32 { unsafe { (self.hash)(self.object.as_ptr()) } }
    /// Returns the same owner's original name resource ID.
    pub fn name_resource_id(&self) -> i32 { unsafe { (self.name_res_id)(self.object.as_ptr()) } }
    /// Performs original equals, preserving null and Throwable results.
    pub fn equals(&self, other: Option<&Self>) -> Result<bool, CallbackFailure> {
        let mut value = false;
        let failure = unsafe { (self.equal)(self.object.as_ptr(),
            other.map_or(std::ptr::null(), |v| v.object.as_ptr()), &mut value) };
        completed(failure)?; Ok(value)
    }
    /// Tests the original lazily parsed extra-value map with a nullable key.
    pub fn contains_extra_value_key(&self, key: Option<&[u16]>) -> Result<bool, CallbackFailure> {
        let mut value = false;
        let failure = unsafe { (self.contains_extra)(self.object.as_ptr(), Text::new(key), &mut value) };
        completed(failure)?; Ok(value)
    }
    /// Reads the original nullable extra value without reconstructing the subtype.
    pub fn extra_value_of(&self, key: Option<&[u16]>) -> Result<Option<Vec<u16>>, CallbackFailure> {
        let mut value = MaybeUninit::uninit();
        let failure = unsafe { (self.extra)(self.object.as_ptr(), Text::new(key), value.as_mut_ptr()) };
        completed(failure)?; Ok(unsafe { value.assume_init() }.copy())
    }
}
extern "C" {
    fn native_input_method_subtype_sdk_new(name: i32, icon: i32, locale: Text, mode: Text,
        extra: Text, auxiliary: bool, implicit: bool, id: i32, output: *mut InputMethodSubtype) -> *mut c_void;
}
fn completed(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
/// Original nullable List and its nullable elements. The allocating owner retains every element
/// and the pointer table until this value is released; no private Vec/Arc layout crosses the SDK.
#[repr(C)]
#[derive(Clone)]
pub struct SubtypeList {
    /// Retains the original list and all owner-issued element references.
    pub object: Reference,
    /// Borrowed nullable-element pointer table held by `object`.
    pub items: *const *const InputMethodSubtype,
    /// Number of elements in the present list.
    pub len: usize,
    /// Distinguishes a null list from an empty present list.
    pub present: bool,
}
unsafe impl Send for SubtypeList {}
unsafe impl Sync for SubtypeList {}
impl SubtypeList {
    /// Retains each same-owner element, preserving nullable list and elements.
    pub fn retained_items(&self) -> Option<Vec<Option<InputMethodSubtype>>> {
        if !self.present { return None; }
        let items = if self.len == 0 { &[] } else { unsafe { std::slice::from_raw_parts(self.items, self.len) } };
        Some(items.iter().map(|item| unsafe { item.as_ref().cloned() }).collect())
    }
}
