// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/Intent.java
// Copyright (C) 2006 The Android Open Source Project

//! Intent(Context,Class) with the actual synchronous Context getter. No View
//! or Activity owner is linked into the Intent SDK or retained by the result.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::MaybeUninit};
type TextReceiver = unsafe extern "C" fn(*mut c_void, *const u16, usize, bool) -> *mut c_void;
impl super::Intent {
    /// The source Class's finite declaring name and original Context getter.
    /// This is constructor argument lowering, not a cached package substitute.
    pub fn new_context_class<F>(class: Option<&[u16]>, get_package: F) -> Result<Self, CallbackFailure>
    where F: FnOnce() -> Result<Option<Vec<u16>>, CallbackFailure> {
        // API: C:android.content.Intent#<init>(android.content.Context,Class<?>)
        unsafe extern "C" fn package<F>(context: *mut c_void, output: *mut c_void, receive: TextReceiver) -> *mut c_void
        where F: FnOnce() -> Result<Option<Vec<u16>>, CallbackFailure> {
            let original = (*context.cast::<Option<F>>()).take().expect("same synchronous constructor getter once");
            match original() {
                Ok(value) => receive(output, value.as_ref().map_or(std::ptr::null(), |value| value.as_ptr()),
                    value.as_ref().map_or(0, Vec::len), value.is_some()),
                Err(failure) => failure.into_owned_handle(),
            }
        }
        extern "C" { fn native_intent_sdk_new_context_class(context: *mut c_void,
            get_package: unsafe extern "C" fn(*mut c_void, *mut c_void, TextReceiver) -> *mut c_void,
            class: *const u16, length: usize, present: bool, output: *mut Reference) -> *mut c_void; }
        let mut callback = Some(get_package); let mut output = MaybeUninit::uninit();
        let failure = unsafe { native_intent_sdk_new_context_class((&mut callback as *mut Option<F>).cast(), package::<F>,
            class.map_or(std::ptr::null(), <[u16]>::as_ptr), class.map_or(0, <[u16]>::len), class.is_some(), output.as_mut_ptr()) };
        if failure.is_null() { Ok(unsafe { Self::from_owned_reference(output.assume_init()) }) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
}
