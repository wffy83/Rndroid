// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Safe access to the original nullable View tooltip text.
#![deny(unsafe_op_in_unsafe_fn)]

use super::{result, View};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use native_spannable_client::CharSequence;
use std::{ffi::c_void, mem::MaybeUninit};

impl View<'_> {
    /// Replaces this View's tooltip text. Null and empty text clear the tooltip.
    pub fn set_tooltip_text(&self, text: Option<&CharSequence>) -> Result<(), CallbackFailure> {
        unsafe {
            result(native_view_sdk_set_tooltip_text(
                self.as_reference(),
                text.map(CharSequence::as_reference),
            ))
        }
    }

    /// Returns the same originally supplied tooltip text, if present.
    pub fn tooltip_text(&self) -> Result<Option<CharSequence>, CallbackFailure> {
        let mut present = false;
        let mut output = MaybeUninit::uninit();
        unsafe {
            result(native_view_sdk_tooltip_text(
                self.as_reference(),
                &mut present,
                output.as_mut_ptr(),
            ))?;
        }
        Ok(present.then(|| unsafe { CharSequence::from_reference(output.assume_init()) }))
    }
}

extern "C" {
    fn native_view_sdk_set_tooltip_text(view: &Reference, text: Option<&Reference>) -> *mut c_void;
    fn native_view_sdk_tooltip_text(
        view: &Reference,
        present: *mut bool,
        output: *mut Reference,
    ) -> *mut c_void;
}
