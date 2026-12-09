// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/ProgressBar.java
// Copyright (C) 2006 The Android Open Source Project

//! Stateless APP access to the Framework ProgressBar SDK.
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;

extern "C" {
    fn native_progress_bar_sdk_set_progress(view: *const native_application_abi::Reference,
        progress: i32) -> *mut c_void;
    fn native_progress_bar_sdk_set_indeterminate(view: *const native_application_abi::Reference,
        indeterminate: bool) -> *mut c_void;
}

fn complete(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}

/// Original android.widget.ProgressBar methods on a Framework View.
pub struct ProgressBar;
impl ProgressBar {
    /// Original ProgressBar.setProgress(int).
    /// # Safety
    /// Same live ProgressBar View on its UI thread.
    pub unsafe fn set_progress(view: &native_view_client::View, progress: i32) -> Result<(), CallbackFailure> {
        complete(native_progress_bar_sdk_set_progress(view.as_reference(), progress))
    }
    /// Original ProgressBar.setIndeterminate(boolean).
    /// # Safety
    /// Same live ProgressBar View on its UI thread.
    pub unsafe fn set_indeterminate(view: &native_view_client::View, indeterminate: bool)
        -> Result<(), CallbackFailure> {
        complete(native_progress_bar_sdk_set_indeterminate(view.as_reference(), indeterminate))
    }
}
