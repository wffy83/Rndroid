// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/transition/Transition.java
// Copyright (C) 2013 The Android Open Source Project

//! Safe access to the original parsed Transition resource and its Context.
#![deny(unsafe_op_in_unsafe_fn)]

use crate::ConstructorContext;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::MaybeUninit};

/// The same original Android Transition allocation, with its owner lease.
#[derive(Clone)]
pub struct Transition(Reference);

impl Transition {
    pub(crate) fn from_owned(reference: Reference) -> Self {
        Self(reference)
    }
    pub(crate) fn as_reference(&self) -> &Reference {
        &self.0
    }
}

/// Original TransitionInflater bound to its creating Context and Looper.
pub struct TransitionInflater(ConstructorContext);

impl TransitionInflater {
    /// Retains the same Context that supplies XML, theme and declared classes.
    pub fn from_context(context: &ConstructorContext) -> Self {
        Self(context.clone())
    }

    /// Inflates the original transition resource or returns its owner-issued failure.
    pub fn inflate_transition(&self, resource: u32) -> Result<Option<Transition>, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let mut present = false;
        let failure = unsafe {
            native_transition_sdk_inflate(&self.0, resource, &mut present, output.as_mut_ptr())
        };
        if !failure.is_null() {
            return Err(unsafe { CallbackFailure::from_owned_handle(failure) });
        }
        Ok(present.then(|| Transition(unsafe { output.assume_init() })))
    }
}

extern "C" {
    fn native_transition_sdk_inflate(
        context: &ConstructorContext,
        resource: u32,
        present: *mut bool,
        output: *mut Reference,
    ) -> *mut c_void;
}
