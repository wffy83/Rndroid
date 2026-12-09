// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/UserHandle.java
// Copyright (C) 2011 The Android Open Source Project

//! Pure UserHandle SDK. Canonical objects/cache/equals belong to Framework.
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::MaybeUninit};
mod original_text_client;
/// Same canonical Native UserHandle allocation, with no Java Object/class row.
#[repr(C)]
#[derive(Clone)]
pub struct UserHandle(SharedReference);
impl UserHandle {
    /// Original allocator/cache; aliases retain the same Native allocation.
    pub fn of(identifier: i32) -> Result<Self, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        unsafe {
            check(native_user_handle_sdk_of(identifier, output.as_mut_ptr()))?;
            Ok(Self::from_owned_reference(output.assume_init()))
        }
    }
    /// # Safety
    /// Reference was issued by an actual Native UserHandle producer; it is not
    /// another payload, a scalar identifier, or a transport envelope.
    pub unsafe fn from_owned_reference(value: Reference) -> Self {
        Self(unsafe { SharedReference::from_owned(value) })
    }
    /// # Safety
    /// Same actual UserHandle producer contract as from_owned_reference.
    pub unsafe fn from_borrowed_reference(value: &Reference) -> Self {
        unsafe { Self::from_owned_reference(value.clone()) }
    }
    /// Same actual allocation for another declared UserHandle API.
    pub fn as_reference(&self) -> &Reference {
        self.0.as_reference()
    }
    /// Live primitive field, without a second of()/cache lookup.
    pub fn identifier(&self) -> Result<i32, CallbackFailure> {
        let mut out = 0;
        unsafe {
            check(native_user_handle_sdk_identifier(self.as_reference(), &mut out))?;
        }
        Ok(out)
    }
    /// Original UserHandle value hash.
    pub fn hash_code(&self) -> Result<i32, CallbackFailure> {
        self.identifier()
    }
    /// Same Native type; foreign domains are admitted by their actual typed
    /// caller rather than a Java Class/retainer-address query.
    pub fn equals(&self, other: Option<&Self>) -> Result<bool, CallbackFailure> {
        let mut out = false;
        unsafe {
            check(native_user_handle_sdk_equals(
                self.as_reference(),
                other.map_or(std::ptr::null(), |other| other.as_reference()),
                &mut out,
            ))?;
        }
        Ok(out)
    }
}
unsafe fn check(error: *mut c_void) -> Result<(), CallbackFailure> {
    if error.is_null() {
        Ok(())
    } else {
        Err(CallbackFailure::from_owned_handle(error))
    }
}
extern "C" {
    fn native_user_handle_sdk_of(identifier: i32, output: *mut Reference) -> *mut c_void;
    fn native_user_handle_sdk_identifier(value: *const Reference, output: *mut i32) -> *mut c_void;
    fn native_user_handle_sdk_equals(
        left: *const Reference,
        right: *const Reference,
        output: *mut bool,
    ) -> *mut c_void;
}

/// Complete constructor contract, shared by both actual API ends.
pub type Constructor = unsafe extern "C" fn(i32, *mut Reference) -> *mut c_void;
const _: Constructor = native_user_handle_sdk_of;
mod map_data;
