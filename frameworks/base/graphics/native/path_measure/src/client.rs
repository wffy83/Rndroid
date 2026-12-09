// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/PathMeasure.java
// Copyright (C) 2007 The Android Open Source Project

//! Stateless selected PathMeasure SDK; native Pair and original mPath stay in Frame.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,mem::MaybeUninit};
extern "C"{
    fn native_path_measure_sdk_new(path:*const Reference,force_closed:bool,output:*mut Reference)->*mut c_void;
    fn native_path_measure_sdk_get_pos_tan(source:*const Reference,distance:f32,
        position:*mut f32,position_len:usize,position_present:bool,
        tangent:*mut f32,tangent_len:usize,tangent_present:bool,output:*mut bool)->*mut c_void;
}
fn completed(failure:*mut c_void)->Result<(),CallbackFailure>{
    if failure.is_null(){Ok(())}else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}
}
/// Original PathMeasure, retaining the same Path and native measure peer.
#[derive(Clone)]
pub struct PathMeasure(Reference);
impl PathMeasure{
    /// Original nullable-Path constructor, preserving forceClosed and source identity.
    pub fn new(path:Option<&native_graphics_path_sdk::Path>,force_closed:bool)->Result<Self,CallbackFailure>{
        let mut output=MaybeUninit::uninit();unsafe{completed(native_path_measure_sdk_new(
            path.map_or(std::ptr::null(),|path|path.as_reference()),force_closed,output.as_mut_ptr()))?;
            Ok(Self(output.assume_init()))}
    }
    /// Original getPosTan, including false without overwriting caller arrays.
    /// # Safety
    /// All original graphics/measure operations are serialized by the caller.
    pub unsafe fn position_tangent(&self,distance:f32,mut position:Option<&mut[f32]>,
        mut tangent:Option<&mut[f32]>)->Result<bool,CallbackFailure>{
        let mut output=false;
        let (p,pl,pp)=position.as_mut().map_or((std::ptr::null_mut(),0,false),
            |p|(p.as_mut_ptr(),p.len(),true));
        let (t,tl,tp)=tangent.as_mut().map_or((std::ptr::null_mut(),0,false),
            |t|(t.as_mut_ptr(),t.len(),true));
        completed(native_path_measure_sdk_get_pos_tan(&self.0,distance,p,pl,pp,t,tl,tp,&mut output))?;
        Ok(output)
    }
}
