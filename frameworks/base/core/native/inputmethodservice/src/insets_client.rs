// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/inputmethodservice/InputMethodService.java
// Copyright (C) 2007-2008 The Android Open Source Project

//! APP SDK view of the original public InputMethodService.Insets object/fields.

#[cfg(not(native_framework_libcore))]
extern crate self as native_input_method_service_insets_client;

#[cfg(not(native_framework_libcore))]
#[path = "insets_abi.rs"] mod abi;
#[cfg(native_framework_libcore)]
use crate::native_abstract_input_method_service::insets_abi as abi;
pub use abi::InsetsReference;
use native_application_abi::Reference;
use std::ffi::c_void;

/// No Framework Rust layout or private state enters an APP.
#[derive(Clone)]
pub struct Insets { reference: InsetsReference }
impl Insets {
    /// Same original object capability, including its independent Region root.
    pub fn as_reference(&self) -> &InsetsReference { &self.reference }
    /// # Safety
    /// Borrows the live original capability supplied to onComputeInsets; all
    /// reads/writes obey the original callback/main-thread serialization.
    pub unsafe fn from_borrowed(reference: &InsetsReference) -> Self { Self { reference: reference.clone() } }
    /// Reads contentTopInsets from the same callback object.
    pub fn content_top(&self) -> i32 { unsafe { (self.reference.content_top)(self.reference.object.as_ptr()) } }
    /// Writes contentTopInsets on the same callback object.
    pub fn set_content_top(&self, value: i32) { unsafe { (self.reference.set_content_top)(self.reference.object.as_ptr(), value) } }
    /// Reads visibleTopInsets from the same callback object.
    pub fn visible_top(&self) -> i32 { unsafe { (self.reference.visible_top)(self.reference.object.as_ptr()) } }
    /// Writes visibleTopInsets on the same callback object.
    pub fn set_visible_top(&self, value: i32) { unsafe { (self.reference.set_visible_top)(self.reference.object.as_ptr(), value) } }
    /// Reads touchableInsets from the same callback object.
    pub fn touchable_insets(&self) -> i32 { unsafe { (self.reference.touchable_insets)(self.reference.object.as_ptr()) } }
    /// Writes touchableInsets on the same callback object.
    pub fn set_touchable_insets(&self, value: i32) { unsafe { (self.reference.set_touchable_insets)(self.reference.object.as_ptr(), value) } }
    /// Original final Region, with its own independent object root.
    pub fn touchable_region(&self) -> InsetsRegion {
        let object = unsafe { (self.reference.touchable_region)(self.reference.object.as_ptr()) };
        InsetsRegion { object, set_rect: self.reference.set_region_rect }
    }
}
/// Original Region value, not a private APP Region/Insets allocation.
pub struct InsetsRegion {
    object: Reference,
    set_rect: unsafe extern "C" fn(*const c_void, i32, i32, i32, i32) -> bool,
}
impl InsetsRegion {
    /// Original Region.set(int,int,int,int).
    pub fn set_rect(&mut self, left: i32, top: i32, right: i32, bottom: i32) -> bool {
        unsafe { (self.set_rect)(self.object.as_ptr(), left, top, right, bottom) }
    }
}
