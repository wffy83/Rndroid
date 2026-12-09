// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/RenderNode.java
// Copyright (C) 2010 The Android Open Source Project

//! Stateless original RenderNode public constructor SDK.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::MaybeUninit};
/// Owned lease of the same mature HWUI RenderNode, not a copied node.
pub struct RenderNode(Reference);
impl RenderNode {
    /// Same mature HWUI-backed original constructor, no renderer/cache copy.
    pub fn new(name: Option<&[u16]>) -> Result<Self, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let failure = unsafe {
            native_render_node_sdk_new(
                name.map_or(std::ptr::null(), |name| name.as_ptr()),
                name.map_or(0, <[u16]>::len),
                name.is_some(),
                output.as_mut_ptr(),
            )
        };
        if failure.is_null() {
            Ok(Self(unsafe { output.assume_init() }))
        } else {
            Err(unsafe { CallbackFailure::from_owned_handle(failure) })
        }
    }
}
extern "C" {
    fn native_render_node_sdk_new(
        name: *const u16,
        length: usize,
        present: bool,
        output: *mut Reference,
    ) -> *mut c_void;
}

impl RenderNode{
    /// Original beginRecording returns the same pooled RecordingCanvas and its active node lease.
    pub fn begin_recording(&self,width:i32,height:i32)->Result<native_canvas_sdk::Canvas,CallbackFailure>{
        let mut out=MaybeUninit::uninit();
        unsafe {
            let error=native_render_node_sdk_begin(&self.0,width,height,out.as_mut_ptr());
            if error.is_null(){Ok(native_canvas_sdk::Canvas::from_owned_api(out.assume_init()))}else{Err(CallbackFailure::from_owned_handle(error))}
        }
    }
    /// Original explicit completion, with its original clear/finish/recycle ordering.
    pub fn end_recording(&self)->Result<(),CallbackFailure>{
        unsafe {
            let error=native_render_node_sdk_end(&self.0);
            if error.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(error))}
        }
    }
}
extern "C"{
    fn native_render_node_sdk_begin(value:*const Reference,width:i32,height:i32,out:*mut native_canvas_sdk_abi::Canvas)->*mut c_void;
    fn native_render_node_sdk_end(value:*const Reference)->*mut c_void;
}
