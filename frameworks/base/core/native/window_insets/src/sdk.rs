// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/WindowInsets.java
// Copyright (C) 2014 The Android Open Source Project

//! The original WindowInsets value's same-object Android API reference. Both
//! WindowMetrics and View callbacks issue this one shared Frame allocation.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_window_insets::WindowInsets;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::{Arc, Mutex}};

/// Returns a strong Android API reference without copying any Insets state.
pub fn reference(value: &Arc<WindowInsets>) -> Reference {
    unsafe { Reference::from_class_parts(Arc::into_raw(value.clone()).cast(), retain, release, REFERENCE_CLASS.identity()) }
}
/// Issues the same reference with its WindowInsets type for View and APP callbacks.
pub(crate) fn issue_value(value: &Arc<WindowInsets>) -> crate::native_view::object_abi::WindowInsetsValue {
    unsafe { crate::native_view::object_abi::WindowInsetsValue::from_owner(reference(value)) }
}
// API: M:android.view.View#onApplyWindowInsets(android.view.WindowInsets)
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<WindowInsets>());
}
// API: M:android.view.View#onApplyWindowInsets(android.view.WindowInsets)
unsafe extern "C" fn release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<WindowInsets>()));
}
/// Adopts the paired APP callback's original value. Only the resident Frame
/// interprets this layout; an APP keeps an opaque Android API reference.
pub fn adopt_reference(reference: Reference) -> Result<Arc<WindowInsets>, CallbackFailure> {
    acquire_reference(&reference)
}
/// Acquires an independently rooted same-owner WindowInsets from a live borrow.
pub fn acquire_reference(reference: &Reference) -> Result<Arc<WindowInsets>, CallbackFailure> {
    if !reference.has_class(REFERENCE_CLASS.identity()) {
        return Err(CallbackFailure::new(InvalidWindowInsetsReference));
    }
    // The input still roots the same resident immutable allocation while this
    // independent Arc is retained. Its owned input reference then retires once.
    Ok(unsafe {
        Arc::increment_strong_count(reference.as_ptr().cast::<WindowInsets>());
        Arc::from_raw(reference.as_ptr().cast::<WindowInsets>())
    })
}
#[derive(Debug)]
struct InvalidWindowInsetsReference;
impl std::fmt::Display for InvalidWindowInsetsReference {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("WindowInsets reference is not its original shared Frame allocation")
    }
}
impl std::error::Error for InvalidWindowInsetsReference {}

fn builder_reference(value: Arc<Mutex<crate::native_window_insets::builder::Builder>>) -> Reference {
    unsafe { Reference::from_raw_parts(Arc::into_raw(value).cast(), retain_builder, release_builder) }
}
// API: C:android.view.WindowInsets.Builder#<init>(android.view.WindowInsets)
unsafe extern "C" fn retain_builder(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<Mutex<crate::native_window_insets::builder::Builder>>());
}
// API: C:android.view.WindowInsets.Builder#<init>(android.view.WindowInsets)
unsafe extern "C" fn release_builder(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<Mutex<crate::native_window_insets::builder::Builder>>()));
}

/// Original Builder(WindowInsets) with its original null failure and three array clones.
/// # Safety
/// source borrows a canonical reference or is null; output is an uninitialized slot.
// API: C:android.view.WindowInsets.Builder#<init>(android.view.WindowInsets)
#[no_mangle]
pub unsafe extern "C" fn native_window_insets_builder_sdk_new(source: *const Reference,
    output: *mut Reference) -> *mut c_void {
    let result = source.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)
        .and_then(acquire_reference);
    match result {
        Ok(source) => {
            output.write(builder_reference(Arc::new(Mutex::new(
                crate::native_window_insets::builder::Builder::from_window_insets(&source)))));
            std::ptr::null_mut()
        }
        Err(original) => original.into_owned_handle(),
    }
}

/// Original setInsets on this same Builder and same immutable Insets allocation.
/// # Safety
/// builder is a live original Builder; insets borrows its canonical API reference or null.
// API: M:android.view.WindowInsets.Builder#setInsets(int,android.graphics.Insets)
#[no_mangle]
pub unsafe extern "C" fn native_window_insets_builder_sdk_set(builder: *const c_void,
    types: i32, insets: *const Reference) -> *mut c_void {
    let insets = match acquire_insets(insets) {
        Ok(Some(insets)) => insets,
        Ok(None) => return native_throwable_sdk::null_pointer_failure().into_owned_handle(),
        Err(original) => return original.into_owned_handle(),
    };
    (*builder.cast::<Mutex<crate::native_window_insets::builder::Builder>>()).lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner).set_insets(types, insets);
    std::ptr::null_mut()
}

/// Original setInsetsIgnoringVisibility, including its exact-IME-before-null order.
/// # Safety
/// builder is a live original Builder; insets borrows its canonical API reference or null.
// API: M:android.view.WindowInsets.Builder#setInsetsIgnoringVisibility(int,android.graphics.Insets)
#[no_mangle]
pub unsafe extern "C" fn native_window_insets_builder_sdk_set_ignoring_visibility(
    builder: *const c_void, types: i32, insets: *const Reference) -> *mut c_void {
    // Keep Throwable construction outside the short Builder storage borrow.
    if types == 8 {
        return native_throwable_sdk::illegal_argument_message(Some(
            &"Maximum inset not available for IME".to_utf16_vec()))
            .into_owned_handle();
    }
    let insets = match acquire_insets(insets) {
        Ok(Some(insets)) => insets,
        Ok(None) => return native_throwable_sdk::null_pointer_failure().into_owned_handle(),
        Err(original) => return original.into_owned_handle(),
    };
    // Both failure predicates were resolved before borrowing this same object.
    // The owner method cannot throw for a non-IME mask and nonnull Insets.
    let result = (*builder.cast::<Mutex<crate::native_window_insets::builder::Builder>>()).lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .set_insets_ignoring_visibility(types, Some(insets));
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original build; output transfers the new WindowInsets with canonical Frame issuer.
/// # Safety
/// builder is a live original Builder; output is an uninitialized writable reference slot.
// API: M:android.view.WindowInsets.Builder#build()
#[no_mangle]
pub unsafe extern "C" fn native_window_insets_builder_sdk_build(builder: *const c_void,
    output: *mut Reference) {
    let value = (*builder.cast::<Mutex<crate::native_window_insets::builder::Builder>>()).lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner).build();
    output.write(reference(&Arc::new(value)));
}

/// Original canonical WindowInsets.CONSUMED singleton.
/// # Safety
/// output is an uninitialized writable reference slot.
// API: F:android.view.WindowInsets#CONSUMED
#[no_mangle]
pub unsafe extern "C" fn native_window_insets_sdk_consumed(output: *mut Reference) {
    output.write(reference(&WindowInsets::consumed()));
}

unsafe fn acquire_insets(value: *const Reference) -> Result<Option<Arc<crate::native_graphics_insets::Insets>>,
    CallbackFailure> {
    value.as_ref().map(|value| crate::native_graphics_insets::sdk::acquire(value)
        .ok_or_else(|| CallbackFailure::new(InvalidInsetsReference))).transpose()
}
#[derive(Debug)]
struct InvalidInsetsReference;
impl std::fmt::Display for InvalidInsetsReference {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("Insets reference is not its original shared Frame allocation")
    }
}
impl std::error::Error for InvalidInsetsReference {}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
