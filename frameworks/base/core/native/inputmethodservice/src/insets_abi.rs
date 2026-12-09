// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/inputmethodservice/InputMethodService.java
// Copyright (C) 2007-2008 The Android Open Source Project

//! Original InputMethodService.Insets SDK object/fields, not a serialized layout.
use native_application_abi::Reference;
use std::ffi::c_void;

/// Same original public Insets fields. Function pointers stay in the Framework
/// owner; APP code neither casts its state nor reconstructs the Region.
#[repr(C)]
#[derive(Clone)]
pub struct InsetsReference {
    /// One independent reference to the original Insets allocation.
    pub object: Reference,
    /// Original public contentTopInsets field.
    pub content_top: unsafe extern "C" fn(*const c_void) -> i32,
    /// Original public contentTopInsets assignment.
    pub set_content_top: unsafe extern "C" fn(*const c_void, i32),
    /// Original public visibleTopInsets field.
    pub visible_top: unsafe extern "C" fn(*const c_void) -> i32,
    /// Original public visibleTopInsets assignment.
    pub set_visible_top: unsafe extern "C" fn(*const c_void, i32),
    /// Original public touchableInsets field.
    pub touchable_insets: unsafe extern "C" fn(*const c_void) -> i32,
    /// Original public touchableInsets assignment.
    pub set_touchable_insets: unsafe extern "C" fn(*const c_void, i32),
    /// Original final Region field, transferring its independent object root.
    pub touchable_region: unsafe extern "C" fn(*const c_void) -> Reference,
    /// Region.set on that same original Region.
    pub set_region_rect: unsafe extern "C" fn(*const c_void, i32, i32, i32, i32) -> bool,
}
