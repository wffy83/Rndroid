// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/view/autofill/AutofillValue.java
//   Copyright (C) 2017 The Android Open Source Project

//! Safe ownership of Framework AutofillValue objects.
#![deny(unsafe_op_in_unsafe_fn)]

use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use native_spannable_client::CharSequence;
use std::{ffi::c_void, mem::MaybeUninit, ptr};

const TEXT: i32 = 1;
const TOGGLE: i32 = 2;
const LIST: i32 = 3;
const DATE: i32 = 4;

/// A strong SDK handle to an original AutofillValue.
#[derive(Clone)]
pub struct AutofillValue(Reference);

impl AutofillValue {
    /// # Safety
    /// Use only a strong reference returned from the AutofillValue SDK.
    #[doc(hidden)]
    pub unsafe fn from_reference(value: Reference) -> Self {
        Self(value)
    }

    #[doc(hidden)]
    pub fn as_reference(&self) -> &Reference {
        &self.0
    }

    /// Creates an AutofillValue from the supplied text, trimming NoCopySpans.
    pub fn for_text(value: Option<&CharSequence>) -> Result<Option<Self>, CallbackFailure> {
        let source = value.map_or(ptr::null(), |value| value.as_reference());
        let mut present = false;
        let mut output = MaybeUninit::uninit();
        unsafe {
            check(native_autofill_value_sdk_for_text(
                source,
                &mut present,
                output.as_mut_ptr(),
            ))?;
            Ok(present.then(|| Self(output.assume_init())))
        }
    }

    /// Creates a value for a toggle field.
    pub fn for_toggle(value: bool) -> Result<Self, CallbackFailure> {
        Self::from_scalar(TOGGLE, i64::from(value))
    }

    /// Creates a selection-list value.
    pub fn for_list(value: i32) -> Result<Self, CallbackFailure> {
        Self::from_scalar(LIST, i64::from(value))
    }

    /// Creates a date value.
    pub fn for_date(value: i64) -> Result<Self, CallbackFailure> {
        Self::from_scalar(DATE, value)
    }

    fn from_scalar(kind: i32, value: i64) -> Result<Self, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        unsafe {
            check(native_autofill_value_sdk_for_scalar(
                kind,
                value,
                output.as_mut_ptr(),
            ))?;
            Ok(Self(output.assume_init()))
        }
    }

    fn kind(&self) -> Result<i32, CallbackFailure> {
        let mut output = 0;
        unsafe { check(native_autofill_value_sdk_kind(&self.0, &mut output))? };
        Ok(output)
    }

    /// Reports whether this value contains a CharSequence.
    pub fn is_text(&self) -> Result<bool, CallbackFailure> {
        Ok(self.kind()? == TEXT)
    }

    /// Reports whether this value contains a toggle.
    pub fn is_toggle(&self) -> Result<bool, CallbackFailure> {
        Ok(self.kind()? == TOGGLE)
    }

    /// Reports whether this value contains a selection-list index.
    pub fn is_list(&self) -> Result<bool, CallbackFailure> {
        Ok(self.kind()? == LIST)
    }

    /// Reports whether this value contains a date.
    pub fn is_date(&self) -> Result<bool, CallbackFailure> {
        Ok(self.kind()? == DATE)
    }

    /// Returns the same text object, including null as decoded from a parcel.
    pub fn text(&self) -> Result<Option<CharSequence>, CallbackFailure> {
        let mut present = false;
        let mut output = MaybeUninit::uninit();
        unsafe {
            check(native_autofill_value_sdk_text(
                &self.0,
                &mut present,
                output.as_mut_ptr(),
            ))?;
            Ok(present.then(|| CharSequence::from_reference(output.assume_init())))
        }
    }

    /// Returns the toggle or the original type-mismatch exception.
    pub fn toggle(&self) -> Result<bool, CallbackFailure> {
        Ok(self.scalar(TOGGLE)? != 0)
    }

    /// Returns the selection-list index or the original type-mismatch exception.
    pub fn list(&self) -> Result<i32, CallbackFailure> {
        Ok(self.scalar(LIST)? as i32)
    }

    /// Returns the date or the original type-mismatch exception.
    pub fn date(&self) -> Result<i64, CallbackFailure> {
        self.scalar(DATE)
    }

    fn scalar(&self, kind: i32) -> Result<i64, CallbackFailure> {
        let mut output = 0;
        unsafe { check(native_autofill_value_sdk_scalar(&self.0, kind, &mut output))? };
        Ok(output)
    }

    /// Compares original AutofillValue contents.
    pub fn equals(&self, other: Option<&Self>) -> Result<bool, CallbackFailure> {
        let other = other.map_or(ptr::null(), |other| &other.0);
        let mut output = false;
        unsafe {
            check(native_autofill_value_sdk_equals(
                &self.0,
                other,
                &mut output,
            ))?
        };
        Ok(output)
    }

    /// Returns the original AutofillValue hash.
    pub fn hash_code(&self) -> Result<i32, CallbackFailure> {
        let mut output = 0;
        unsafe { check(native_autofill_value_sdk_hash_code(&self.0, &mut output))? };
        Ok(output)
    }

    /// Returns the original formatted representation, with text contents redacted.
    pub fn java_string(&self) -> Result<CharSequence, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        unsafe {
            check(native_autofill_value_sdk_to_string(
                &self.0,
                output.as_mut_ptr(),
            ))?;
            Ok(CharSequence::from_reference(output.assume_init()))
        }
    }
}

unsafe fn check(error: *mut c_void) -> Result<(), CallbackFailure> {
    if error.is_null() {
        Ok(())
    } else {
        Err(unsafe { CallbackFailure::from_owned_handle(error) })
    }
}

extern "C" {
    fn native_autofill_value_sdk_for_text(
        text: *const Reference,
        present: *mut bool,
        out: *mut Reference,
    ) -> *mut c_void;
    fn native_autofill_value_sdk_for_scalar(
        kind: i32,
        value: i64,
        out: *mut Reference,
    ) -> *mut c_void;
    fn native_autofill_value_sdk_kind(value: &Reference, out: *mut i32) -> *mut c_void;
    fn native_autofill_value_sdk_text(
        value: &Reference,
        present: *mut bool,
        out: *mut Reference,
    ) -> *mut c_void;
    fn native_autofill_value_sdk_scalar(value: &Reference, kind: i32, out: *mut i64)
        -> *mut c_void;
    fn native_autofill_value_sdk_equals(
        value: &Reference,
        other: *const Reference,
        out: *mut bool,
    ) -> *mut c_void;
    fn native_autofill_value_sdk_hash_code(value: &Reference, out: *mut i32) -> *mut c_void;
    fn native_autofill_value_sdk_to_string(value: &Reference, out: *mut Reference) -> *mut c_void;
}
