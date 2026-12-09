// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/SurfaceControl.java
// Copyright (C) 2013 The Android Open Source Project

//! Original Transaction methods required by BaseDepthController. All native
//! state remains the same SurfaceComposerClient::Transaction and SurfaceControl.
use super::{Transaction,SurfaceControl,CallbackFailure};
use std::ffi::c_void;
extern "C"{
    // ABI-INTEROP: original nativeSetBackgroundBlurRadius.
    fn native_surface_control_transaction_background_blur(transaction:*mut c_void,surface:*mut c_void,radius:i32);
    // ABI-INTEROP: original nativeSetEarlyWakeupStart/nativeSetEarlyWakeupEnd.
    fn native_surface_control_transaction_early_wakeup(transaction:*mut c_void,start:bool);
}
impl Transaction{
    pub fn set_background_blur_radius(&mut self,surface:&SurfaceControl,radius:i32)->Result<&mut Self,CallbackFailure>{
        let native=surface.checked_native_lease()?;
        unsafe{native_surface_control_transaction_background_blur(self.0,native.borrowed_native_handle(),radius);}
        Ok(self)
    }
    pub fn set_early_wakeup_start(&mut self)->&mut Self{unsafe{native_surface_control_transaction_early_wakeup(self.0,true);}self}
    pub fn set_early_wakeup_end(&mut self)->&mut Self{unsafe{native_surface_control_transaction_early_wakeup(self.0,false);}self}
}
