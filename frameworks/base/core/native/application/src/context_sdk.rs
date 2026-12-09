// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Application.java
// Copyright (C) 2006 The Android Open Source Project

//! Pure Application/getApplicationContext SDK leases; original state remains in Framework.
use native_application_abi::{ApplicationContextResult, Context, Reference, ReferenceClass, ReferenceTransfer, SharedReference};
use std::ffi::c_void;

extern "C" {
    fn native_application_sdk_get_base_context(application: *const c_void, output: *mut Context) -> bool;
}
/// Opaque shared lease of the original inherited Application allocation.
#[repr(transparent)]
#[derive(Clone)]
pub struct ApplicationReference(SharedReference);

impl ApplicationReference {
    /// Admits a lease from the original Framework Application owner.
    #[doc(hidden)]
    pub fn from_owner_reference(reference: Reference) -> Option<Self> {
        reference.has_class(ReferenceClass::APPLICATION_BASE).then(|| {
            // The Framework Application owner permits retain and release on any thread.
            Self(unsafe { SharedReference::from_owned(reference) })
        })
    }

    /// Transfers this lease to the host's Application factory result.
    #[doc(hidden)]
    pub fn into_image_transfer(self) -> ReferenceTransfer {
        ReferenceTransfer::from_reference(self.0.into_reference())
    }

    /// Borrows this Application for a synchronous SDK call.
    #[doc(hidden)]
    pub fn as_ptr(&self) -> *mut c_void { self.0.as_ptr().cast_mut() }

    /// Original nullable ContextWrapper.mBase lease.
    pub fn base_context(&self) -> Option<Context> {
        let mut output = std::mem::MaybeUninit::uninit();
        unsafe {
            native_application_sdk_get_base_context(self.0.as_ptr(), output.as_mut_ptr())
                .then(|| output.assume_init())
        }
    }

    /// Original ContextWrapper lookup through the same attached Context.
    pub fn application_context(&self) -> Result<Option<ApplicationContextResult>, String> {
        let base = self.base_context().ok_or_else(|| "Application base context is not attached".to_owned())?;
        Ok(base.application_context())
    }
}
