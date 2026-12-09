// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Thin original View state queries; no lifecycle state is cached here.
use crate::View;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use native_spannable_client::CharSequence;
use std::ffi::c_void;
use std::mem::MaybeUninit;
extern "C"{
    fn native_view_sdk_get_id(input:*const Reference,out:*mut i32)->*mut c_void;
    fn native_view_sdk_has_window_focus(input:*const Reference,out:*mut bool)->*mut c_void;
    fn native_view_sdk_get_state_description(
        input: *const Reference, present: *mut bool, output: *mut Reference,
    ) -> *mut c_void;
    fn native_view_sdk_set_state_description(
        input: *const Reference, description: *const Reference,
    ) -> *mut c_void;
    fn native_view_sdk_to_string(input:*const Reference,context:*mut c_void,
        receive:unsafe extern "C" fn(*mut c_void,*const u16,usize)->bool)->*mut c_void;
}
unsafe fn check(error:*mut c_void)->Result<(),CallbackFailure>{
    if error.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(error))}
}
impl View<'_> {
    /// Original getId on this same View, with no client-side cached state.
    pub fn id(&self)->Result<i32,CallbackFailure>{let mut out=0;
        unsafe{check(native_view_sdk_get_id(self.as_reference(),&mut out))?;}Ok(out)}
    /// Original attached-window focus query on this same View.
    pub fn has_window_focus(&self)->Result<bool,CallbackFailure>{let mut out=false;
        unsafe{check(native_view_sdk_has_window_focus(self.as_reference(),&mut out))?;}Ok(out)}
    /// Returns this View's nullable accessibility state description.
    pub fn state_description(&self) -> Result<Option<CharSequence>, CallbackFailure> {
        let mut present = false;
        let mut output = MaybeUninit::uninit();
        unsafe {
            check(native_view_sdk_get_state_description(self.as_reference(), &mut present, output.as_mut_ptr()))?;
            Ok(present.then(|| CharSequence::from_reference(output.assume_init())))
        }
    }
    /// Sets the accessibility state description. Passing None restores a widget's default.
    pub fn set_state_description(&self, description: Option<&CharSequence>) -> Result<(), CallbackFailure> {
        let description = description.map_or(std::ptr::null(), |text| text.as_reference());
        unsafe { check(native_view_sdk_set_state_description(self.as_reference(), description)) }
    }
    /// Original virtual Object.toString result as its actual UTF-16 units.
    pub fn to_string_units(&self)->Result<Vec<u16>,CallbackFailure>{
        // API: M:java.lang.Object#toString()
        unsafe extern "C" fn receive(context:*mut c_void,text:*const u16,len:usize)->bool{
            let out=&mut *context.cast::<Vec<u16>>();
            if out.try_reserve_exact(len).is_err(){return false;}
            if len!=0{out.extend_from_slice(std::slice::from_raw_parts(text,len));}true
        }
        let mut out=Vec::new();unsafe{check(native_view_sdk_to_string(self.as_reference(),
            (&mut out as *mut Vec<u16>).cast(),receive))?;}Ok(out)
    }
}
