// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/SurfaceControl.java
// Copyright (C) 2013 The Android Open Source Project

//! Pure SDK; no SurfaceControl/Transaction business state is duplicated.
use super::{SurfaceControl,Transaction};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
extern "C"{
    fn native_surface_control_sdk_background_blur(transaction:*const Reference,surface:*const Reference,radius:i32)->*mut c_void;
    fn native_surface_control_sdk_opaque(transaction:*const Reference,surface:*const Reference,opaque:bool)->*mut c_void;
    fn native_surface_control_sdk_early_wakeup(transaction:*const Reference,start:bool)->*mut c_void;
}
fn checked(failure:*mut c_void)->Result<(),CallbackFailure>{if failure.is_null(){Ok(())}else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}}
impl Transaction{
    /// Same libgui static apply token; null retains original native log/return.
    pub fn set_default_apply_token(token:Option<&binder::SpIBinder>){
        extern "C"{fn native_surface_control_sdk_set_default_apply_token(token:*mut binder::unstable_api::AIBinder);}
        unsafe{native_surface_control_sdk_set_default_apply_token(token.map_or(std::ptr::null_mut(),|token|token.as_raw()));}
    }
    /// Sets background blur on the same original surface/Transaction.
    pub fn set_background_blur_radius(&self,surface:Option<&SurfaceControl>,radius:i32)->Result<(),CallbackFailure>{unsafe{
        checked(native_surface_control_sdk_background_blur(self.as_reference(),surface.map_or(std::ptr::null(),|value|value.as_reference()as *const Reference),radius))}}
    /// Sets opacity on the same original surface/Transaction.
    pub fn set_opaque(&self,surface:Option<&SurfaceControl>,opaque:bool)->Result<(),CallbackFailure>{unsafe{
        checked(native_surface_control_sdk_opaque(self.as_reference(),surface.map_or(std::ptr::null(),|value|value.as_reference()as *const Reference),opaque))}}
    /// Records the original early-wakeup-start hint in this Transaction.
    pub fn set_early_wakeup_start(&self)->Result<(),CallbackFailure>{unsafe{checked(native_surface_control_sdk_early_wakeup(self.as_reference(),true))}}
    /// Records the original early-wakeup-end hint in this Transaction.
    pub fn set_early_wakeup_end(&self)->Result<(),CallbackFailure>{unsafe{checked(native_surface_control_sdk_early_wakeup(self.as_reference(),false))}}
}
