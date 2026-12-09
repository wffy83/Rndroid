// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Activity.java
// Copyright (C) 2006 The Android Open Source Project

//! Stateless actual Activity/PhoneWindow back-dispatcher API. Only MAIN
//! invokes or retires this selected reference; it does not transport an Rc.
#[cfg(not(native_framework_libcore))]
#[path="back_abi.rs"] mod back_abi;
#[cfg(native_framework_libcore)]
use crate::native_activity::back_abi;
pub use back_abi::Callback as BackInvokedCallback;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,marker::PhantomData,mem::MaybeUninit,rc::Rc};
extern "C"{
    fn native_activity_sdk_get_on_back_dispatcher(activity:*const Reference,output:*mut Reference)->*mut c_void;
    fn native_on_back_invoked_dispatcher_sdk_register(dispatcher:*const Reference,priority:i32,callback:*const BackInvokedCallback)->*mut c_void;
}
/// Original Activity/PhoneWindow dispatcher reference, restricted to its MAIN owner.
pub struct BackInvokedDispatcher{object:Reference,_main:PhantomData<Rc<()>>}
impl super::Activity{
    /// Returns the original visual Activity's dispatcher on its UI thread.
    pub fn on_back_invoked_dispatcher(&self)->Result<BackInvokedDispatcher,CallbackFailure>{
        let mut output = MaybeUninit::uninit();
        unsafe {
            checked(native_activity_sdk_get_on_back_dispatcher(&self.0, output.as_mut_ptr()))?;
            Ok(BackInvokedDispatcher { object: output.assume_init(), _main: PhantomData })
        }
    }
}
impl BackInvokedDispatcher{
    /// # Safety
    /// Same MAIN owner, truthful original callback and independent code lease.
    pub unsafe fn register(&self,priority:i32,callback:Option<&BackInvokedCallback>)->Result<(),CallbackFailure>{
        checked(native_on_back_invoked_dispatcher_sdk_register(&self.object,priority,callback.map_or(std::ptr::null(),|value|value)))
    }
}
unsafe fn checked(failure:*mut c_void)->Result<(),CallbackFailure>{if failure.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(failure))}}
