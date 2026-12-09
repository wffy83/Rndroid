// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/SurfaceSession.java
// Copyright (C) 2006 The Android Open Source Project

//! Pure constructor lease; the original Framework SurfaceSession owns its libgui client.
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,mem::MaybeUninit};
/// Same SurfaceSession object and its distinct connection, not the default client.
#[derive(Clone)]
pub struct SurfaceSession(SharedReference);
impl SurfaceSession{
    /// Original SurfaceSession() construction.
    pub fn new()->Result<Self,CallbackFailure>{
        extern "C"{fn native_surface_session_sdk_new(output:*mut SharedReference)->*mut c_void;}
        let mut output=MaybeUninit::uninit();
        let failure=unsafe{native_surface_session_sdk_new(output.as_mut_ptr())};
        if failure.is_null(){Ok(Self(unsafe{output.assume_init()}))}
        else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}
    }
    /// Same constructor-issued original object.
    pub fn as_reference(&self)->&Reference{self.0.as_reference()}
}
