// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/Insets.java
// Copyright (C) 2006 The Android Open Source Project

//! Same immutable android.graphics.Insets object and shared NONE at the API SDK.
use crate::native_graphics_insets::Insets;
use native_application_abi::Reference;
use std::{ffi::c_void, sync::Arc};

/// Issues this original immutable allocation, including canonical NONE identity.
pub fn reference(value: &Arc<Insets>) -> Reference {
    unsafe { Reference::from_class_parts(Arc::into_raw(value.clone()).cast(), retain, release, REFERENCE_CLASS.identity()) }
}

/// Acquires a borrowed same-owner API reference without interpreting APP data.
pub fn acquire(reference: &Reference) -> Option<Arc<Insets>> {
    if !reference.has_class(REFERENCE_CLASS.identity()) { return None; }
    Some(unsafe {
        Arc::increment_strong_count(reference.as_ptr().cast::<Insets>());
        Arc::from_raw(reference.as_ptr().cast::<Insets>())
    })
}

// API: M:android.graphics.Insets#of(int,int,int,int)
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<Insets>());
}
// API: M:android.graphics.Insets#of(int,int,int,int)
unsafe extern "C" fn release(data: *const c_void) { drop(Arc::from_raw(data.cast::<Insets>())); }

/// Original Insets.of; output is an uninitialized writable owned-reference slot.
/// # Safety
/// output is valid for one initialization, not an initialized reference to replace.
// API: M:android.graphics.Insets#of(int,int,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_graphics_insets_of_sdk(left: i32, top: i32, right: i32,
    bottom: i32, output: *mut Reference) {
    output.write(reference(&Insets::of(left, top, right, bottom)));
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
