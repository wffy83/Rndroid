// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/policy/PhoneWindow.java
// Copyright (C) 2006 The Android Open Source Project

//! Same PhoneWindow/attributes APIs, not a replacement Window or title field.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
use super::*;
unsafe fn complete(result:Result<(),CallbackFailure>)->*mut c_void{
    match result{Ok(())=>std::ptr::null_mut(),Err(error)=>{
        error.into_owned_handle()
    }}
}
/// # Safety
/// Same original MAIN Window/callback source and scalar input.
// API: M:android.view.Window#setSoftInputMode(int)
#[no_mangle]
pub unsafe extern "C" fn native_window_sdk_set_soft_input_mode(input:*const Reference,value:i32)->*mut c_void{
    complete(receiver(input).and_then(|phone|phone.window().set_soft_input_mode(value)))
}
/// # Safety
/// Same original MAIN Window/callback source and scalar input.
// API: M:android.view.Window#addPrivateFlags(int)
#[no_mangle]
pub unsafe extern "C" fn native_window_sdk_add_private_flags(input:*const Reference,value:i32)->*mut c_void{
    complete(receiver(input).and_then(|phone|phone.window().add_private_flags(value)))
}
/// # Safety
/// The receiver copies the actual current immutable title synchronously.
// API: M:android.view.WindowManager.LayoutParams#getTitle()
#[no_mangle]
pub unsafe extern "C" fn native_window_sdk_attributes_title(input:*const Reference,context:*mut c_void,
    receive:unsafe extern "C" fn(*mut c_void,*const u16,usize)->bool)->*mut c_void{
    complete((||{let phone=receiver(input)?;
        let text=phone.window().attributes().get_title();
        if !receive(context,text.as_ptr(),text.len()){return Err(native_throwable_sdk::out_of_memory_failure());}
        Ok(())})())
}
/// # Safety
/// Actual PhoneWindow identity, never its SdkLease or superclass wrapper.
// API: M:java.lang.Object#toString()
#[no_mangle]
pub unsafe extern "C" fn native_window_sdk_to_string(input:*const Reference,context:*mut c_void,
    receive:unsafe extern "C" fn(*mut c_void,*const u16,usize)->bool)->*mut c_void{
    complete((||{let phone=receiver(input)?;
        let text=native_core_oj::native_java_lang_object::default_to_string(
            "com.android.internal.policy.PhoneWindow",(phone as *const PhoneWindow as usize)as u32 as i32)
            .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        if !receive(context,text.as_ptr(),text.len()){return Err(native_throwable_sdk::out_of_memory_failure());}
        Ok(())})())
}
