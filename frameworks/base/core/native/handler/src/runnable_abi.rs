// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/Handler.java
// Copyright (C) 2006 The Android Open Source Project

//! Constructor-issued original Runnable at Handler's Android API boundary.
use native_application_abi::{Reference, SharedReference};
use std::ffi::c_void;

/// Borrowed for this API call. Actual Looper-local or shared Runnable transport is
/// fixed by the constructing owner; it is not a scheduling choice. Code and the
/// independently supplied full enclosing source outlive callback/release RETURN.
#[repr(C)]
pub struct Runnable {
    pub instance: Reference,
    pub callback_token: u64,
    pub run: unsafe extern "C" fn(*const c_void) -> *mut c_void,
    
    /// Original compiler/declaring-class metadata, not a Rust/interface name.
    /// Zero length explicitly leaves an unavailable native producer unprojected.
    pub class_name: *const u16,
    pub class_name_length: usize,
    /// True for a payload borrowed from the current prepared Looper. False requires
    /// actual thread-safe instance retain/release and run on its target Looper.
    pub owner_local: bool,
}

/// The original Runnable whose owner allows use from a different posting thread.
pub struct SharedRunnable<'a> {
    instance: SharedReference,
    token: super::CallbackToken,
    run: unsafe extern "C" fn(*const c_void) -> *mut c_void,
    class_name: &'a [u16],
}

impl<'a> SharedRunnable<'a> {
    /// Takes the existing shared instance and original callback identity.
    ///
    /// # Safety
    /// The instance is the receiver of `run` and retains its complete payload
    /// and supplying image through the original callback and final release.
    pub unsafe fn from_owned(instance: SharedReference, token: super::CallbackToken,
        run: unsafe extern "C" fn(*const c_void) -> *mut c_void, class_name: &'a [u16]) -> Self
    {
        Self { instance, token, run, class_name }
    }

    /// Supplies the original descriptor during synchronous queue admission.
    pub fn descriptor(&self) -> Runnable {
        Runnable {
            instance: self.instance.as_reference().clone(),
            callback_token: self.token.as_raw(),
            run: self.run,
            class_name: self.class_name.as_ptr(),
            class_name_length: self.class_name.len(),
            owner_local: false,
        }
    }
}

/// Original Object argument to Handler.postAtTime or Message.obj. This
/// descriptor retains the SAME owner allocation; identity is its original
/// issued ObjectToken.as_raw(), not the descriptor or clone-handle address.
/// Selected producers are the thread-safe class-static empty Object and the
/// retained Framework ComponentName/RunningTaskInfo, never an erased MAIN Rc.
#[repr(C)]
pub struct Object {
    pub instance:Reference,
    pub identity:u64,
    /// Original Object.toString; null String emits nothing, nonnull (including
    /// empty) emits once. Failure transfers the original owned CF.
    pub to_string:unsafe extern "C" fn(*const c_void,*mut c_void,
        unsafe extern "C" fn(*mut c_void,*const u16,usize))->*mut c_void,
    /// Actual captured data, released after the original instance.
    pub source:Reference,
}
