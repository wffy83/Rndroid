// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/Window.java
// Copyright (C) 2006 The Android Open Source Project

//! Paired ownership metadata of the original Activity.getWindow result.
use native_application_abi::Reference;
use std::ffi::c_void;

/// Original Window plus an inward member of that SAME PhoneWindow allocation.
/// Retire metadata before its independent outward Context/component root.
#[repr(C)]
pub struct WindowSdkView {
    member: Reference,
    root: unsafe extern "C" fn(*const c_void, *mut Reference) -> *mut c_void,
    object: Reference,
}

impl WindowSdkView {
    /// Issues the original Window lease and its inward member.
    ///
    /// # Safety
    /// Both leases must belong to the same PhoneWindow on its UI thread.
    /// The root operation accepts this member and returns an independent lease.
    pub unsafe fn from_owner_parts(member: Reference,
        root: unsafe extern "C" fn(*const c_void, *mut Reference) -> *mut c_void,
        object: Reference) -> Self {
        Self { member, root, object }
    }

    pub(crate) fn into_parts(self)
        -> (Reference, unsafe extern "C" fn(*const c_void, *mut Reference) -> *mut c_void, Reference) {
        (self.member, self.root, self.object)
    }
}
