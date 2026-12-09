// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/inputmethodservice/InputMethodService.java
// Copyright (C) 2007-2008 The Android Open Source Project

//! InputMethodService.Insets: one original object and one original final Region.
use crate::native_abstract_input_method_service::insets_abi::InsetsReference;
use native_application_abi::Reference;
use crate::native_graphics_region_client::Region;
use std::{ffi::c_void, sync::{Arc, Mutex}};

#[derive(Default)]
struct Scalars { content_top: i32, visible_top: i32, touchable_insets: i32 }
/// Original same mTmpInsets object, also passed to the actual APP override.
pub struct Insets { scalars: Mutex<Scalars>, region: Arc<Mutex<Region>> }
impl Insets {
    /// Original public zero fields and final new Region().
    pub fn new() -> Arc<Self> { Arc::new(Self { scalars: Mutex::new(Scalars::default()),
        region: Arc::new(Mutex::new(Region::new())) }) }
    /// Reads contentTopInsets from this same original callback object.
    pub fn content_top(&self) -> i32 { self.scalars.lock().unwrap_or_else(std::sync::PoisonError::into_inner).content_top }
    /// Writes contentTopInsets in place, visible to its existing SDK aliases.
    pub fn set_content_top(&self, value: i32) { self.scalars.lock().unwrap_or_else(std::sync::PoisonError::into_inner).content_top = value; }
    /// Reads visibleTopInsets from this same original callback object.
    pub fn visible_top(&self) -> i32 { self.scalars.lock().unwrap_or_else(std::sync::PoisonError::into_inner).visible_top }
    /// Writes visibleTopInsets in place, without creating an Insets snapshot.
    pub fn set_visible_top(&self, value: i32) { self.scalars.lock().unwrap_or_else(std::sync::PoisonError::into_inner).visible_top = value; }
    /// Reads the original touchableInsets mode used by the actual hierarchy.
    pub fn touchable_insets(&self) -> i32 { self.scalars.lock().unwrap_or_else(std::sync::PoisonError::into_inner).touchable_insets }
    /// Writes touchableInsets on the same object; its final Region is unchanged.
    pub fn set_touchable_insets(&self, value: i32) { self.scalars.lock().unwrap_or_else(std::sync::PoisonError::into_inner).touchable_insets = value; }
    /// Same final Region cleared in place by the original superclass method.
    pub fn clear_region(&self) { self.region.lock().unwrap_or_else(std::sync::PoisonError::into_inner).set_empty(); }
    /// Original Region.set into the already-existing destination allocation.
    pub fn copy_region_to(&self, destination: &mut Region) {
        destination.set(&self.region.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
    }
    /// SDK capability for the SAME public object, not a scalar/Region copy.
    pub fn as_reference(self: &Arc<Self>) -> InsetsReference { InsetsReference {
        object: unsafe { Reference::from_class_parts(Arc::into_raw(self.clone()).cast(), retain, release, REFERENCE_CLASS.identity()) },
        content_top, set_content_top, visible_top, set_visible_top,
        touchable_insets, set_touchable_insets, touchable_region, set_region_rect,
    } }
    /// Allocating-owner validation at the superclass SDK call, not a class-name guess.
    /// # Safety
    /// reference is live through this call; successful adoption retains the same object.
    pub unsafe fn from_borrowed_reference(reference: &Reference) -> Result<Arc<Self>, native_handler_runtime::CallbackFailure> {
        if !reference.has_class(REFERENCE_CLASS.identity()) {
            return Err(crate::native_abstract_input_method_service::service::unpaired("original Insets constructor capability"));
        }
        Arc::increment_strong_count(reference.as_ptr().cast::<Self>());
        Ok(Arc::from_raw(reference.as_ptr().cast::<Self>()))
    }
}
// API: C:android.inputmethodservice.InputMethodService.Insets#<init>()
unsafe extern "C" fn retain(raw: *const c_void) { Arc::increment_strong_count(raw.cast::<Insets>()); }
// API: C:android.inputmethodservice.InputMethodService.Insets#<init>()
unsafe extern "C" fn release(raw: *const c_void) { Arc::decrement_strong_count(raw.cast::<Insets>()); }
// API: F:android.inputmethodservice.InputMethodService.Insets#contentTopInsets
unsafe extern "C" fn content_top(raw: *const c_void) -> i32 { (*raw.cast::<Insets>()).content_top() }
// API: F:android.inputmethodservice.InputMethodService.Insets#contentTopInsets
unsafe extern "C" fn set_content_top(raw: *const c_void, value: i32) { (*raw.cast::<Insets>()).set_content_top(value); }
// API: F:android.inputmethodservice.InputMethodService.Insets#visibleTopInsets
unsafe extern "C" fn visible_top(raw: *const c_void) -> i32 { (*raw.cast::<Insets>()).visible_top() }
// API: F:android.inputmethodservice.InputMethodService.Insets#visibleTopInsets
unsafe extern "C" fn set_visible_top(raw: *const c_void, value: i32) { (*raw.cast::<Insets>()).set_visible_top(value); }
// API: F:android.inputmethodservice.InputMethodService.Insets#touchableInsets
unsafe extern "C" fn touchable_insets(raw: *const c_void) -> i32 { (*raw.cast::<Insets>()).touchable_insets() }
// API: F:android.inputmethodservice.InputMethodService.Insets#touchableInsets
unsafe extern "C" fn set_touchable_insets(raw: *const c_void, value: i32) { (*raw.cast::<Insets>()).set_touchable_insets(value); }
// API: F:android.inputmethodservice.InputMethodService.Insets#touchableRegion
unsafe extern "C" fn touchable_region(raw: *const c_void) -> Reference {
    let region = (*raw.cast::<Insets>()).region.clone();
    unsafe { Reference::from_raw_parts(Arc::into_raw(region).cast(), retain_region, release_region) }
}
// API: M:android.graphics.Region#set(int,int,int,int)
unsafe extern "C" fn set_region_rect(raw: *const c_void, left: i32, top: i32, right: i32, bottom: i32)
    -> bool {
    (*raw.cast::<Mutex<Region>>()).lock().unwrap_or_else(std::sync::PoisonError::into_inner)
        .set_rect(left, top, right, bottom)
}
// API: F:android.inputmethodservice.InputMethodService.Insets#touchableRegion
unsafe extern "C" fn retain_region(raw: *const c_void) { Arc::increment_strong_count(raw.cast::<Mutex<Region>>()); }
// API: F:android.inputmethodservice.InputMethodService.Insets#touchableRegion
unsafe extern "C" fn release_region(raw: *const c_void) { Arc::decrement_strong_count(raw.cast::<Mutex<Region>>()); }

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
