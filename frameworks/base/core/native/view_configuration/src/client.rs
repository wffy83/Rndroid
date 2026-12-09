// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/ViewConfiguration.java
// Copyright (C) 2006 The Android Open Source Project

//! Stateless ViewConfiguration API over its original shared Frame class cache.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,mem::MaybeUninit};
extern "C"{
    fn native_view_configuration_sdk_get(context:*const native_view_client::ConstructorContext,
        output:*mut Reference)->*mut c_void;
    fn native_view_configuration_sdk_scaled_touch_slop(reference:*const Reference,output:*mut i32)->*mut c_void;
    fn native_view_configuration_sdk_scaled_paging_touch_slop(reference:*const Reference,output:*mut i32)->*mut c_void;
    fn native_view_configuration_sdk_scaled_maximum_fling_velocity(reference:*const Reference,output:*mut i32)->*mut c_void;
}
/// Same original configuration object returned by ViewConfiguration.get.
#[derive(Clone)]
pub struct ViewConfiguration(Reference);
impl ViewConfiguration{
    /// Reads this same configuration's scaled minimum fling velocity.
    pub fn scaled_minimum_fling_velocity(&self)->Result<i32,CallbackFailure>{
        extern "C"{fn native_view_configuration_sdk_scaled_minimum_fling_velocity(value:*const Reference,out:*mut i32)->*mut c_void;}
        let mut output=0;unsafe{check(native_view_configuration_sdk_scaled_minimum_fling_velocity(&self.0,&mut output))?;}Ok(output)
    }
    /// Reads the original horizontal scroll factor without a client-side scale copy.
    pub fn scaled_horizontal_scroll_factor(&self)->Result<f32,CallbackFailure>{
        extern "C"{fn native_view_configuration_sdk_scaled_horizontal_scroll_factor(value:*const Reference,out:*mut f32)->*mut c_void;}
        let mut output=0.0;unsafe{check(native_view_configuration_sdk_scaled_horizontal_scroll_factor(&self.0,&mut output))?;}Ok(output)
    }
    /// Reads the original vertical scroll factor from this same configuration.
    pub fn scaled_vertical_scroll_factor(&self)->Result<f32,CallbackFailure>{
        extern "C"{fn native_view_configuration_sdk_scaled_vertical_scroll_factor(value:*const Reference,out:*mut f32)->*mut c_void;}
        let mut output=0.0;unsafe{check(native_view_configuration_sdk_scaled_vertical_scroll_factor(&self.0,&mut output))?;}Ok(output)
    }
    /// Original static getScrollDefaultDelay.
    pub fn scroll_default_delay()->i32{
        extern "C"{fn native_view_configuration_sdk_scroll_default_delay()->i32;}
        unsafe{native_view_configuration_sdk_scroll_default_delay()}
    }
    /// Reads the original configuration cache through the owner-checked Context.
    pub fn get(context: &native_view_client::ConstructorContext) -> Result<Self, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        unsafe {
            check(native_view_configuration_sdk_get(context, output.as_mut_ptr()))?;
            Ok(Self(output.assume_init()))
        }
    }
    /// Original same-instance scaled touch slop.
    pub fn scaled_touch_slop(&self)->Result<i32,CallbackFailure>{
        let mut output=0;unsafe{check(native_view_configuration_sdk_scaled_touch_slop(&self.0,&mut output))?;}Ok(output)
    }
    /// Same original paging touch slop field.
    pub fn scaled_paging_touch_slop(&self)->Result<i32,CallbackFailure>{let mut output=0;
        unsafe{check(native_view_configuration_sdk_scaled_paging_touch_slop(&self.0,&mut output))?;}Ok(output)}
    /// Same original maximum fling velocity field.
    pub fn scaled_maximum_fling_velocity(&self)->Result<i32,CallbackFailure>{let mut output=0;
        unsafe{check(native_view_configuration_sdk_scaled_maximum_fling_velocity(&self.0,&mut output))?;}Ok(output)}
}
unsafe fn check(value:*mut c_void)->Result<(),CallbackFailure>{
    if value.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(value))}
}

impl ViewConfiguration {
    /// Reads the original API-34 edge slop from the same cached configuration.
    pub fn scaled_edge_slop(&self) -> Result<i32, CallbackFailure> {
        extern "C" {
            fn native_view_configuration_sdk_scaled_edge_slop(value: *const Reference, out: *mut i32) -> *mut c_void;
        }
        let mut output = 0;
        unsafe { check(native_view_configuration_sdk_scaled_edge_slop(&self.0, &mut output))?; }
        Ok(output)
    }
    /// Original shared live getLongPressTimeout; no APP-local timeout cache.
    pub fn long_press_timeout()->Result<i32,CallbackFailure>{
        extern "C"{fn native_view_configuration_sdk_long_press_timeout(out:*mut i32)->*mut c_void;}
        let mut out=0;unsafe{check(native_view_configuration_sdk_long_press_timeout(&mut out))?;}Ok(out)
    }
}
