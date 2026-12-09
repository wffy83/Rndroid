// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/InsetsState.java
// Copyright (C) 2018 The Android Open Source Project

//! Same-object InsetsState SDK operations. This is the original allocating owner.
use super::InsetsState;
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::{Arc, Mutex, MutexGuard}};

/// Mutable original state; SDK field projections retain this same allocation.
pub struct InsetsStateObject(Arc<Mutex<InsetsState>>);
impl Default for InsetsStateObject {
    fn default() -> Self { Self::new() }
}
impl InsetsStateObject {
    /// Original constructor including its shared geometry defaults.
    pub fn new() -> Self { Self(Arc::new(Mutex::new(InsetsState::new()))) }
    /// The original platform producer's SAME state allocation, without a copy
    /// or a second mutable source collection. SDK identity is this allocation.
    pub fn from_shared_state(state: Arc<Mutex<InsetsState>>) -> Self { Self(state) }
    /// Same state reference, without a state or source clone.
    pub fn as_reference(&self) -> Reference {
        unsafe { Reference::from_class_parts(Arc::into_raw(self.0.clone()).cast(), retain, release, native_application_abi::ReferenceClass::INSETS_STATE) }
    }
    /// Constructor-issued state validation and retention, without APP layout reads.
    /// # Safety
    /// A live same-version reference is borrowed for this synchronous validation.
    pub unsafe fn from_borrowed_reference(value: &Reference) -> Result<Self, CallbackFailure> {
        adopt(value, native_application_abi::ReferenceClass::INSETS_STATE)
    }
    /// Same-platform mutation by the original insets producer. No guard or field
    /// reference may escape this private storage access or span virtual callbacks.
    pub fn with_state<R>(&self, read: impl FnOnce(&mut InsetsState) -> R) -> R {
        read(&mut fields(self))
    }
}
fn fields(object: &InsetsStateObject) -> MutexGuard<'_, InsetsState> {
    object.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
unsafe fn adopt(value: &Reference, class: native_application_abi::ReferenceClass)
    -> Result<InsetsStateObject, CallbackFailure> {
    if !value.has_class(class) {
        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
            "InsetsState SDK reference has an unpaired allocating issuer")));
    }
    Arc::increment_strong_count(value.as_ptr().cast::<Mutex<InsetsState>>());
    Ok(InsetsStateObject(Arc::from_raw(value.as_ptr().cast::<Mutex<InsetsState>>())))
}
fn complete(result: Result<(), CallbackFailure>) -> *mut c_void {
    match result { Ok(()) => std::ptr::null_mut(), Err(original) => original.into_owned_handle() }
}

unsafe fn state(value: *const Reference) -> Result<InsetsStateObject, CallbackFailure> {
    InsetsStateObject::from_borrowed_reference(value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)
}
// Original state methods are not Java synchronized. Short native storage guards
// use one consistent address order, never opposite A/B acquisition or self locking.
fn with_two<R>(first: &InsetsStateObject, second: &InsetsStateObject,
    operation: impl FnOnce(&mut InsetsState, &mut InsetsState) -> R) -> R {
    if Arc::as_ptr(&first.0) < Arc::as_ptr(&second.0) {
        let mut first = fields(first); let mut second = fields(second); operation(&mut first, &mut second)
    } else {
        let mut second = fields(second); let mut first = fields(first); operation(&mut first, &mut second)
    }
}
// API: M:android.view.InsetsState#equals(Object)
#[no_mangle]
/// Original same-class state equality; nullable other remains distinct from empty state.
/// # Safety
/// References are live issuing state objects and output is aligned writable bool storage.
pub unsafe extern "C" fn native_insets_state_sdk_equals(value: *const Reference, other: *const Reference, output: *mut bool) -> *mut c_void {
    complete((|| { let value = state(value)?;
        let Some(other) = other.as_ref() else { output.write(false); return Ok(()); };
        let other = InsetsStateObject::from_borrowed_reference(other)?;
        output.write(if Arc::ptr_eq(&value.0, &other.0) { true }
            else { with_two(&value, &other, |first, second| first.equals(second))? }); Ok(()) })())
}
// API: M:android.view.InsetsState#set(android.view.InsetsState,boolean)
#[no_mangle]
/// Original set, retaining shallow source identity or using the real copy constructor.
/// # Safety
/// Both reference pointers are live, with source storage owned by the same issuer.
pub unsafe extern "C" fn native_insets_state_sdk_set(value: *const Reference, other: *const Reference, copy_sources: bool) -> *mut c_void {
    complete((|| { let value = state(value)?; let other = state(other)?;
        if Arc::ptr_eq(&value.0, &other.0) {
            // Original set clears mSources before traversing other.mSources;
            // aliasing `this` therefore clears the source map in either mode.
            let mut value = fields(&value);
            for index in (0..value.source_size()).rev() { value.remove_source_at(index); }
        } else { with_two(&value, &other, |first, second| first.set(second, copy_sources)); }
        Ok(()) })())
}
// API: M:android.view.InsetsState#peekSource(int)
#[no_mangle]
/// Original nullable source lookup; success returns that same issuing Source allocation.
/// # Safety
/// value is live and output/present are aligned writable slots, read only on success.
pub unsafe extern "C" fn native_insets_state_sdk_peek_source(value: *const Reference, id: i32, output: *mut Reference, present: *mut bool) -> *mut c_void {
    present.write(false);
    complete((|| { let value = state(value)?; let value = fields(&value);
        if let Some(source) = value.peek_source(id) {
            output.write(crate::native_insets_source::source_reference(source.as_handle())); present.write(true);
        } Ok(()) })())
}
// API: M:android.view.InsetsState#isSourceOrDefaultVisible(int,int)
#[no_mangle]
/// Original source/default visibility, preserving the absent-source type-mask branch.
/// # Safety
/// value is a live state reference and output is aligned writable bool storage.
pub unsafe extern "C" fn native_insets_state_sdk_source_or_default_visible(value: *const Reference, id: i32, types: i32, output: *mut bool) -> *mut c_void {
    complete((|| { let value = state(value)?; output.write(fields(&value).is_source_or_default_visible(id, types)); Ok(()) })())
}
// API: M:android.view.InsetsState#setSourceVisible(int,boolean)
#[no_mangle]
/// Original mutation of a present source only; absent sources are not manufactured.
/// # Safety
/// value is a live state reference with the same issuing source collection.
pub unsafe extern "C" fn native_insets_state_sdk_set_source_visible(value: *const Reference, id: i32, visible: bool) -> *mut c_void {
    complete((|| { let value = state(value)?; let value = fields(&value);
        if let Some(source) = value.peek_source(id) { crate::native_insets_source::source_set_visible(source.as_handle(), visible); }
        Ok(()) })())
}
// API: C:android.view.InsetsState#<init>()
unsafe extern "C" fn retain(object: *const c_void) { Arc::increment_strong_count(object.cast::<Mutex<InsetsState>>()); }
// API: C:android.view.InsetsState#<init>()
unsafe extern "C" fn release(object: *const c_void) { drop(Arc::from_raw(object.cast::<Mutex<InsetsState>>())); }
// The Rect has its own class identity while keeping the same InsetsState allocation alive.
static DISPLAY_FRAME_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
/// Original no-argument construction into one uninitialized output.
/// # Safety
/// output is writable for a complete same-version Reference.
// API: C:android.view.InsetsState#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_insets_state_sdk_new(output: *mut SharedReference) -> *mut c_void {
    output.write(SharedReference::from_owned(InsetsStateObject::new().as_reference()));
    std::ptr::null_mut()
}
/// Original final Rect member, keeping its state allocation without reading fields.
/// # Safety
/// state is live and output is writable; loans are synchronous.
// API: M:android.view.InsetsState#getDisplayFrame()
#[no_mangle]
pub unsafe extern "C" fn native_insets_state_sdk_display_frame(state: *const Reference,
    output: *mut Reference) -> *mut c_void {
    complete((|| {
        let state = state.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let state = InsetsStateObject::from_borrowed_reference(state)?;
        output.write(unsafe {
            Reference::from_class_parts(Arc::into_raw(state.0).cast(), retain, release, DISPLAY_FRAME_CLASS.identity())
        });
        Ok(())
    })())
}
/// Original source traversal against the frame's fields read at this actual call.
/// # Safety
/// References and output are valid for the synchronous operation, output has four ints.
// API: M:android.view.InsetsState#calculateInsets(android.graphics.Rect,int,boolean)
#[no_mangle]
pub unsafe extern "C" fn native_insets_state_sdk_calculate_insets(state: *const Reference,
    frame: *const Reference, types: i32, ignore_visibility: bool, output: *mut i32) -> *mut c_void {
    complete((|| {
        let state = InsetsStateObject::from_borrowed_reference(
            state.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let frame = adopt(frame.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?,
            DISPLAY_FRAME_CLASS.identity())?;
        // No simultaneous field locks: the usual argument is this same state's Rect.
        let frame = fields(&frame).display_frame();
        let value = fields(&state).calculate_insets(frame, types, ignore_visibility);
        std::ptr::copy_nonoverlapping(value.as_ptr(), output, value.len());
        Ok(())
    })())
}
