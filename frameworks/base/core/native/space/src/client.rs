// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/Space.java
// Copyright (C) 2011 The Android Open Source Project

//! Programmatic construction of Framework's actual final Space.
use native_handler_runtime::CallbackFailure;
use native_view_client::{ConstructorContext, ViewObjectResult, ViewResult};
use std::{ffi::c_void, mem::MaybeUninit};

/// Stateless entry to the existing Framework object.
pub struct Space;

impl Space {
    /// Original Space(Context), using the owner-checked constructor argument.
    pub fn new(context: &ConstructorContext) -> Result<ViewResult, CallbackFailure> {
        extern "C" {
            fn native_space_sdk_new(
                context: *const ConstructorContext, output: *mut ViewObjectResult,
            ) -> *mut c_void;
        }
        let mut output = MaybeUninit::uninit();
        unsafe {
            let failure = native_space_sdk_new(context, output.as_mut_ptr());
            if failure.is_null() {
                Ok(ViewResult::from_owned(output.assume_init()))
            } else {
                Err(CallbackFailure::from_owned_handle(failure))
            }
        }
    }
}
