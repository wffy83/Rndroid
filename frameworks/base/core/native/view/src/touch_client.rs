// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Thin View input methods; state, dispatch and queues remain with their original owners.
use crate::{View,result};
use native_application_abi::Reference;
use native_handler_runtime::{CallbackFailure,Handler};
use std::ffi::c_void;
impl View<'_> {
    /// Performs this View's Android accessibility action on its owning Looper.
    pub fn perform_accessibility_action(&self, action: i32,
        arguments: Option<&native_bundle_object_client::Bundle>,
    ) -> Result<bool, CallbackFailure> {
        extern "C" {
            fn native_view_sdk_perform_accessibility_action(view: *const Reference, action: i32,
                arguments: *const Reference, output: *mut bool) -> *mut c_void;
        }
        let arguments = arguments.map(native_bundle_object_client::Bundle::as_reference);
        let mut output = false;
        unsafe {
            result(native_view_sdk_perform_accessibility_action(self.as_reference(), action,
                arguments.as_ref().map_or(std::ptr::null(), std::ptr::from_ref), &mut output))?;
        }
        Ok(output)
    }

    /// Original accessibility event through the actual View and accessibility state.
    pub fn send_accessibility_event(&self, event: i32) -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_view_sdk_send_accessibility_event(view: *const Reference, event: i32) -> *mut c_void;
        }
        unsafe {
            result(native_view_sdk_send_accessibility_event(self.as_reference(), event))
        }
    }
    /// Original isPressed on the same concrete View.
    pub fn is_pressed(&self)->Result<bool,CallbackFailure>{
        extern "C"{fn native_view_sdk_is_pressed(input:*const Reference,out:*mut bool)->*mut c_void;}
        unsafe {
            let mut out=false;result(native_view_sdk_is_pressed(self.as_reference(),&mut out))?;Ok(out)
        }
    }
    /// Original isLongClickable on the same concrete View.
    pub fn is_long_clickable(&self)->Result<bool,CallbackFailure>{
        extern "C"{fn native_view_sdk_is_long_clickable(input:*const Reference,out:*mut bool)->*mut c_void;}
        unsafe {
            let mut out=false;result(native_view_sdk_is_long_clickable(self.as_reference(),&mut out))?;Ok(out)
        }
    }
    /// Original performLongClick on the same concrete View.
    pub fn perform_long_click(&self)->Result<bool,CallbackFailure>{
        extern "C"{fn native_view_sdk_perform_long_click(input:*const Reference,out:*mut bool)->*mut c_void;}
        unsafe {
            let mut out=false;result(native_view_sdk_perform_long_click(self.as_reference(),&mut out))?;Ok(out)
        }
    }
    /// Original cancellation; the super entry bypasses only the APP override.
    pub fn cancel_long_press(&self)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_sdk_cancel_long_press(input:*const Reference)->*mut c_void;}
        unsafe {
            result(native_view_sdk_cancel_long_press(self.as_reference()))
        }
    }
    /// Original cancellation; the super entry bypasses only the APP override.
    pub fn super_cancel_long_press(&self)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_sdk_super_cancel_long_press(input:*const Reference)->*mut c_void;}
        unsafe {
            result(native_view_sdk_super_cancel_long_press(self.as_reference()))
        }
    }
    /// Original pressed-state transition and its concrete widget callbacks.
    pub fn set_pressed(&self,pressed:bool)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_sdk_set_pressed(input:*const Reference,pressed:bool)->*mut c_void;}
        unsafe {
            result(native_view_sdk_set_pressed(self.as_reference(),pressed))
        }
    }
    /// Original nullable ViewRootHandler; its returned capability retains that same Root.
    pub fn handler(&self)->Result<Option<Handler>,CallbackFailure>{
        extern "C"{fn native_view_sdk_handler(input:*const Reference,out:*mut *const c_void)->*mut c_void;}
        unsafe {
            let mut out=std::ptr::null();result(native_view_sdk_handler(self.as_reference(),&mut out))?;
            Ok(if out.is_null(){None}else{Some(Handler::from_owned_native_handle(out))})
        }
    }
    /// Original explicit-delay scrollbar overload; no APP-side cache.
    pub fn awaken_scroll_bars_after(&self,delay:i32)->Result<bool,CallbackFailure>{
        extern "C"{fn native_view_sdk_awaken_scroll_bars_after(input:*const Reference,delay:i32,out:*mut bool)->*mut c_void;}
        unsafe {
            let mut out=false;result(native_view_sdk_awaken_scroll_bars_after(self.as_reference(),delay,&mut out))?;Ok(out)
        }
    }
    /// Original nullable postDelayed through attached Handler or detached run queue.
    /// # Safety
    /// Same MAIN descriptor and complete enclosing View; private inward captures remain
    /// owned by that View through handler acceptance, callback and release RETURN.
    pub(crate) unsafe fn post_delayed(&self,runnable:Option<&native_handler_runtime::runnable_abi::Runnable>,delay:i64)->Result<bool,CallbackFailure>{
        extern "C"{fn native_view_sdk_post_delayed(input:*const Reference,runnable:*const native_handler_runtime::runnable_abi::Runnable,delay:i64,out:*mut bool)->*mut c_void;}
        let mut out=false;result(native_view_sdk_post_delayed(self.as_reference(),runnable.map_or(std::ptr::null(),|value|value),delay,&mut out))?;Ok(out)
    }
    /// Posts this local Runnable on the View's actual attached or detached owner.
    #[cfg(target_os = "android")]
    pub fn post_delayed_local<T: native_handler_runtime::RunnableAction>(&self, callback: std::rc::Rc<T>,
        token: native_handler_runtime::CallbackToken, delay: i64) -> Result<bool, CallbackFailure> {
        let runnable = native_handler_runtime::runnable_abi::Runnable::from_local(callback, token);
        unsafe { self.post_delayed(Some(&runnable), delay) }
    }
}
