// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/res/Resources.java
// Copyright (C) 2006 The Android Open Source Project

//! AnimatorInflater.loadAnimator Context overload at the existing Resources
//! cache adapter. The actual Animator/PVH objects stay in their original owner.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
/// # Safety
/// Same retained Resources/Theme handle pair and writable output. A successful
/// null Animator initializes present=false only, not a fabricated empty object.
// API: M:android.animation.AnimatorInflater#loadAnimator(android.content.Context,int)
#[no_mangle]
pub unsafe extern "C" fn native_animator_inflater_sdk_load_animator(resources_present:bool,resources:*const c_void,theme:*const c_void,id:u32,
    present:*mut bool,output:*mut Reference)->*mut c_void{
    let result=(||{
        if !resources_present{return Err(native_throwable_sdk::null_pointer_failure());}
        let animator=super::system_drawable_resources::reference_animator(resources,theme,id)?;
        present.write(animator.is_some());if let Some(animator)=animator{output.write(animator.api_reference());}
        Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
