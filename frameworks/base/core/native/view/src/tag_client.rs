// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/view/View.java
//   Copyright (C) 2006 The Android Open Source Project

//! The unkeyed View tag holds the original shared object.
use crate::{tag_value::Value, View, ViewResult, ViewTag};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use native_spannable_client::CharSequence;
use std::{ffi::c_void, mem::MaybeUninit};

impl ViewTag {
    /// Uses the same independently accepted View as the original tag/query.
    pub fn from_view(view: &ViewResult) -> Self {
        Self(Value::View(view.view().as_reference().clone(), view.member().identity()))
    }

    /// Borrows the original View on its owning thread through this tag's loan.
    pub fn as_view(&self) -> Option<View<'_>> {
        match &self.0 {
            Value::View(reference, _) => Some(View::issue(reference.clone(), self)),
            _ => None,
        }
    }

    /// Compares the complete View's original identity, independent of its SDK lease.
    pub fn is_same_view(&self, view: &ViewResult) -> bool {
        matches!(&self.0, Value::View(_, identity) if *identity == view.member().identity())
    }

    /// Retains the original styled CharSequence, including its spans.
    pub fn styled_sequence(&self) -> Option<CharSequence> {
        self.styled_text_reference().map(|text| {
            // Only the Framework text owner can publish this variant.
            unsafe { CharSequence::from_reference(text.clone()) }
        })
    }
}

impl View<'_> {
    /// Sets or clears the original unkeyed tag on this View.
    pub fn set_tag(&self, tag: Option<&ViewTag>) -> Result<(), CallbackFailure> {
        let tag = tag.map_or(std::ptr::null(), std::ptr::from_ref);
        check(unsafe { native_view_sdk_set_tag(self.as_reference(), tag) })
    }

    /// Reads the original unkeyed tag from this View.
    pub fn tag(&self) -> Result<Option<ViewTag>, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let mut present = false;
        unsafe {
            check(native_view_sdk_get_tag(self.as_reference(), &mut present, output.as_mut_ptr()))?;
            Ok(present.then(|| output.assume_init()))
        }
    }

    /// Finds the first View whose unkeyed tag matches the query's equality.
    pub fn find_view_with_tag(&self, tag: Option<&ViewTag>) -> Result<Option<ViewResult>, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let mut present = false;
        unsafe {
            check(native_view_sdk_find_view_with_tag(self.as_reference(), tag, &mut present, output.as_mut_ptr()))?;
            Ok(present.then(|| ViewResult::from_owned(output.assume_init())))
        }
    }
}

extern "C" {
    fn native_view_sdk_set_tag(view: *const Reference, tag: *const ViewTag) -> *mut c_void;
    fn native_view_sdk_get_tag(view: *const Reference, present: &mut bool, output: *mut ViewTag) -> *mut c_void;
    fn native_view_sdk_find_view_with_tag(view: *const Reference, tag: Option<&ViewTag>,
        present: &mut bool, output: *mut crate::object_abi::Object) -> *mut c_void;
}

fn check(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
