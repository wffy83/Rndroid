// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/Window.java
// Copyright (C) 2006 The Android Open Source Project

//! Original Window APIs used by Launcher and its ViewCapture library.
use super::Window;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
extern "C"{
    fn native_window_sdk_set_soft_input_mode(input:*const Reference,value:i32)->*mut c_void;
    fn native_window_sdk_add_private_flags(input:*const Reference,value:i32)->*mut c_void;
    fn native_window_sdk_attributes_title(input:*const Reference,context:*mut c_void,
        receive:unsafe extern "C" fn(*mut c_void,*const u16,usize)->bool)->*mut c_void;
    fn native_window_sdk_to_string(input:*const Reference,context:*mut c_void,
        receive:unsafe extern "C" fn(*mut c_void,*const u16,usize)->bool)->*mut c_void;
}
unsafe fn check(error:*mut c_void)->Result<(),CallbackFailure>{
    if error.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(error))}
}
// API: M:java.lang.Object#toString(), M:android.view.WindowManager.LayoutParams#getTitle()
unsafe extern "C" fn receive(context:*mut c_void,text:*const u16,len:usize)->bool{
    let out=&mut *context.cast::<Vec<u16>>();
    if out.try_reserve_exact(len).is_err(){return false;}
    if len!=0{out.extend_from_slice(std::slice::from_raw_parts(text,len));}true
}
impl Window{
    /// Updates the original Window's soft input mode.
    pub fn set_soft_input_mode(&self,value:i32)->Result<(),CallbackFailure>{
        unsafe {
            check(native_window_sdk_set_soft_input_mode(self.as_reference(),value))
        }
    }
    /// Adds flags to this Window's original private attribute bits.
    pub fn add_private_flags(&self,value:i32)->Result<(),CallbackFailure>{
        unsafe {
            check(native_window_sdk_add_private_flags(self.as_reference(),value))
        }
    }
    /// Window.getAttributes().getTitle().toString on the actual current
    /// attributes; no Window title, resource or activity-name cache is created.
    pub fn attributes_title(&self)->Result<Vec<u16>,CallbackFailure>{
        unsafe {
            let mut out=Vec::new();check(native_window_sdk_attributes_title(self.as_reference(),
                (&mut out as *mut Vec<u16>).cast(),receive))?;Ok(out)
        }
    }
    /// Original Object.toString for this SAME PhoneWindow allocation.
    pub fn to_string_units(&self)->Result<Vec<u16>,CallbackFailure>{
        unsafe {
            let mut out=Vec::new();check(native_window_sdk_to_string(self.as_reference(),
                (&mut out as *mut Vec<u16>).cast(),receive))?;Ok(out)
        }
    }
}
