// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/database/Observable.java
// Copyright (C) 2007 The Android Open Source Project

//! Original Observable observer arguments and protected mObservers field loans.
//! These declarations transport the same objects, not another observer registry.
use native_application_abi::Reference;
use std::ffi::c_void;
/// Same original observer allocation and the actual capture metadata.
#[repr(C)]
pub struct Observer {
    /// Constructor-issued original opaque observer. Its data address uniquely
    /// identifies the live observer for inherited Object.equals.
    pub instance: Reference,
    /// Actual captured View's inward backedge, if present.
    pub enclosing_view: *const super::view_abi::Weak,
    /// Original toString with a synchronous borrowed UTF-16 receiver and owned CF.
    pub to_string: unsafe extern "C" fn(*const c_void, *mut c_void,
        unsafe extern "C" fn(*mut c_void, *const u16, usize) -> *mut c_void) -> *mut c_void,
}

pub(super) type ReceiveObserver = unsafe extern "C" fn(*mut c_void, *const Reference) -> *mut c_void;
