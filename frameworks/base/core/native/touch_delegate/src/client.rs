// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/TouchDelegate.java
// Copyright (C) 2008 The Android Open Source Project

//! TouchDelegate constructor API; no Framework implementation is copied to APP.
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use native_rect_client::Rect;
use native_view_client::View;
use std::{ffi::c_void, mem::MaybeUninit};

/// Same original TouchDelegate allocation.
pub struct TouchDelegate {
    _object: SharedReference,
}
impl TouchDelegate {
    /// Original subclass constructor; the delegate holds its delegate View.
    pub fn new(bounds: &Rect, view: Option<&View>) -> Result<Self, CallbackFailure> {
        extern "C" {
            fn native_touch_delegate_sdk_new(
                bounds: *const Reference,
                view: *const Reference,
                object: *mut Reference,
            ) -> *mut c_void;
        }
        let mut object = MaybeUninit::uninit();
        let failure = unsafe {
            native_touch_delegate_sdk_new(
                bounds.as_reference(),
                view.map_or(std::ptr::null(), |view| view.as_reference()),
                object.as_mut_ptr(),
            )
        };
        if !failure.is_null() {
            return Err(unsafe { CallbackFailure::from_owned_handle(failure) });
        }
        Ok(Self { _object: unsafe { SharedReference::from_owned(object.assume_init()) } })
    }
}
