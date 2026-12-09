// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/TextView.java
// Copyright (C) 2006 The Android Open Source Project

//! Paired object and methods for TextView's listener APIs.
use native_application_abi::Reference;
use super::ListenerView;
use std::ffi::c_void;

pub(crate) type NotifyChange =
    unsafe extern "C" fn(*const c_void, &Reference, i32, i32, i32) -> *mut c_void;
pub(crate) type NotifyAfter = unsafe extern "C" fn(*const c_void, &Reference) -> *mut c_void;
pub(crate) type NotifyEditor =
    unsafe extern "C" fn(*const c_void, &ListenerView<'_>, i32, *const c_void, &mut bool) -> *mut c_void;

/// TextWatcher descriptor issued by the SDK for one listener instance.
#[repr(C)]
#[derive(Clone)]
pub struct TextWatcherInput {
    pub(crate) instance: Reference,
    pub(crate) before: NotifyChange,
    pub(crate) changed: NotifyChange,
    pub(crate) after: NotifyAfter,
}

/// Editor-action descriptor issued for one listener instance.
#[repr(C)]
#[derive(Clone)]
pub struct EditorActionInput {
    pub(crate) instance: Reference,
    pub(crate) invoke: NotifyEditor,
}
