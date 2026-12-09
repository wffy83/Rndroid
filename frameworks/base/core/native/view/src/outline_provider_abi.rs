// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Original ViewOutlineProvider object capture at View.setOutlineProvider.
use native_application_abi::Reference;
use std::ffi::c_void;
/// Same original outline provider and its actual captured View backedge.
#[repr(C)]
pub struct Provider{
    /// Original opaque provider allocation.
    pub instance:Reference,
    /// Captured View's inward backedge, or null when no View is captured.
    pub enclosing:*const super::object_abi::Weak,
    /// Original getOutline callback borrowing the actual View and Outline.
    pub get_outline:unsafe extern "C" fn(*const c_void,&super::object_abi::Object,*const Reference)->*mut c_void,
}
