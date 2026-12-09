// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/Picture.java
// Copyright (C) 2007 The Android Open Source Project

//! Stateless public Picture SDK; no picture state or recorder is compiled into APPs.
use native_application_abi::Reference;
use native_bitmap_client::Bitmap;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::MaybeUninit};
extern "C" {
    fn native_picture_sdk_new(output: *mut Reference) -> *mut c_void;
    fn native_picture_sdk_begin_recording(source: *const Reference, width:i32,height:i32,
        output: *mut native_canvas_sdk_abi::Canvas) -> *mut c_void;
    fn native_picture_sdk_end_recording(source: *const Reference) -> *mut c_void;
    fn native_bitmap_sdk_create_from_picture(source: *const Reference,
        present: *mut bool, output: *mut Reference) -> *mut c_void;
}
fn completed(failure:*mut c_void)->Result<(),CallbackFailure> {
    if failure.is_null(){Ok(())}else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}
}
/// The same original Frame Picture allocation, with its original recording state.
#[derive(Clone)]
pub struct Picture(Reference);
impl Picture {
    /// Original new Picture().
    pub fn new()->Result<Self,CallbackFailure> {
        let mut output=MaybeUninit::uninit();
        unsafe { completed(native_picture_sdk_new(output.as_mut_ptr()))?;
            Ok(Self(output.assume_init())) }
    }
    /// Original beginRecording returns the actual same enclosing PictureCanvas.
    pub fn begin_recording(&self,width:i32,height:i32)
        ->Result<native_canvas_sdk::Canvas,CallbackFailure> {
        let mut output=MaybeUninit::uninit();
        unsafe {
            completed(native_picture_sdk_begin_recording(&self.0,width,height,output.as_mut_ptr()))?;
            Ok(native_canvas_sdk::Canvas::from_owned_api(output.assume_init()))
        }
    }
    /// Original endRecording.
    pub fn end_recording(&self)->Result<(),CallbackFailure> {
        completed(unsafe { native_picture_sdk_end_recording(&self.0) })
    }
    /// Original Bitmap.createBitmap(Picture), including the native early-null result.
    pub fn create_bitmap(source: Option<&Self>) -> Result<Option<Bitmap>, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let mut present = false;
        let source = source.map_or(std::ptr::null(), |picture| &picture.0);
        unsafe {
            completed(native_bitmap_sdk_create_from_picture(source, &mut present, output.as_mut_ptr()))?;
            Ok(present.then(|| Bitmap::from_owned_reference(output.assume_init())))
        }
    }
}
