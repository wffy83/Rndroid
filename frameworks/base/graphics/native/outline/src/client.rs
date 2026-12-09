// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/Outline.java
// Copyright (C) 2014 The Android Open Source Project

//! Stateless SDK for the original shared Outline object.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
/// Owned canonical Outline SDK lease; its mutable fields stay in HWUI/Frame.
#[derive(Clone)]
pub struct Outline(Reference);
impl Outline{
    /// Original setConvexPath copies the same source Path into this Outline's
    /// private Path. API 34 does not reject a nonconvex source.
    /// # Safety
    /// Both objects remain serialized on the original graphics caller.
    pub unsafe fn set_convex_path(&self,path:Option<&native_graphics_path_sdk::Path>)->Result<(),CallbackFailure>{
        extern "C"{fn native_outline_sdk_set_convex_path(value:*const Reference,path:*const Reference)->*mut c_void;}
        let failure=native_outline_sdk_set_convex_path(&self.0,path.map_or(std::ptr::null(),|path|path.as_reference()));
        if failure.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(failure))}
    }
    /// # Safety
    /// An owned canonical Outline argument from its actual API producer.
    pub unsafe fn from_reference(value:Reference)->Self{Self(value)}
    /// Original setRoundRect changes the same mutable owner allocation.
    pub fn set_round_rect(&self,rect:[i32;4],radius:f32)->Result<(),CallbackFailure>{
        extern "C"{fn native_outline_sdk_set_round_rect(value:*const Reference,l:i32,t:i32,r:i32,b:i32,radius:f32)->*mut c_void;}
        let failure=unsafe{native_outline_sdk_set_round_rect(&self.0,rect[0],rect[1],rect[2],rect[3],radius)};
        if failure.is_null(){Ok(())}else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}
    }
}
