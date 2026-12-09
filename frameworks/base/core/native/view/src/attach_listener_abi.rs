// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Original View.OnAttachStateChangeListener and its actual capture metadata.
use native_application_abi::Reference;
use super::object_abi;
use std::ffi::c_void;

/// Original notification borrowing the View through the listener call.
pub type Notify = unsafe extern "C" fn(*const c_void, &object_abi::View<'_>) -> *mut c_void;

/// Borrowed API registration input. APP instance operations are main-only;
/// resident transport keeps actual data through its final MAIN release.
#[repr(C)]
pub struct Listener {
    /// Original opaque listener allocation, not a Framework copy.
    pub instance: Reference,
    /// Same captured View's inward backedge, or null for no captured View.
    pub enclosing: *const object_abi::Weak,
    /// Original attached callback with the actual View; returns owned CF or null.
    pub attached: Notify,
    /// Original detached callback with the same actual View and failure contract.
    pub detached: Notify,
}
