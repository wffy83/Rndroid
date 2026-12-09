// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/Size.java
//   Copyright (C) 2013 The Android Open Source Project

//! Stateless Size.parseSize and immutable same-object field readers.
#![deny(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_size_sdk;

use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
/// Original final android.util.Size object, allocated by its one Framework owner.
#[repr(C)]
#[derive(Clone)]
pub struct SizeLoan {
    /// One same-owner reference, retained on clone and released after final use.
    pub object: Reference,
    /// Original getWidth.
    pub width: unsafe extern "C" fn(*const c_void) -> i32,
    /// Original getHeight.
    pub height: unsafe extern "C" fn(*const c_void) -> i32,
}
extern "C" {
    fn native_size_sdk_new(width:i32,height:i32,output:*mut SizeLoan);
    fn native_size_sdk_equals(left:*const c_void,right:*const c_void)->bool;
    fn native_size_sdk_hash_code(object:*const c_void)->i32;
    fn native_size_sdk_to_string(object:*const c_void,context:*mut c_void,
        emit:unsafe extern "C" fn(*mut c_void,*const u16,usize)->bool)->*mut c_void;
    fn native_size_sdk_parse(
        input: *const u16,
        length: usize,
        present: bool,
        output: *mut SizeLoan,
    ) -> *mut c_void;
}
/// Original immutable Size reference; values are not copied into a caller-side Size owner.
#[derive(Clone)]
pub struct Size(SizeLoan);
impl Size {
    /// Original constructor; all state is allocated by the same Framework owner.
    pub fn new(width:i32,height:i32)->Self{
        let mut output=std::mem::MaybeUninit::uninit();
        unsafe{native_size_sdk_new(width,height,output.as_mut_ptr());Self(output.assume_init())}
    }
    /// Original nullable parseSize, with exact separator and NumberFormat catch behavior.
    pub fn parse(input: Option<&[u16]>) -> Result<Self, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        let failure = unsafe {
            native_size_sdk_parse(
                input.map_or(std::ptr::null(), |value| value.as_ptr()),
                input.map_or(0, <[u16]>::len),
                input.is_some(),
                output.as_mut_ptr(),
            )
        };
        if failure.is_null() {
            Ok(Self(unsafe { output.assume_init() }))
        } else {
            Err(unsafe { CallbackFailure::from_owned_handle(failure) })
        }
    }
    /// Original immutable width field on this same object.
    pub fn width(&self) -> i32 {
        unsafe { (self.0.width)(self.0.object.as_ptr()) }
    }
    /// Original immutable height field on this same object.
    pub fn height(&self) -> i32 {
        unsafe { (self.0.height)(self.0.object.as_ptr()) }
    }
    /// Original equality, including null/non-Size after native type dispatch.
    pub fn equals(&self,other:Option<&Self>)->bool{unsafe{
        native_size_sdk_equals(self.0.object.as_ptr(),other.map_or(std::ptr::null(),|other|other.0.object.as_ptr()))
    }}
    /// Original class hash; no value state is cached in this client.
    pub fn hash_code(&self)->i32{unsafe{native_size_sdk_hash_code(self.0.object.as_ptr())}}
    /// Original UTF-16 representation, with the owner's allocation failure.
    pub fn to_string_native(&self)->Result<Vec<u16>,CallbackFailure>{
        // One defensive String result, not another Size object or field cache.
        // API: M:java.lang.Object#toString()
        unsafe extern "C" fn receive(context:*mut c_void,data:*const u16,length:usize)->bool{
            let out=&mut *context.cast::<Vec<u16>>();
            if out.try_reserve(length).is_err(){return false}
            if length!=0{out.extend_from_slice(std::slice::from_raw_parts(data,length))}true
        }
        let mut out=Vec::<u16>::new();
        let failure=unsafe{native_size_sdk_to_string(self.0.object.as_ptr(),(&mut out as*mut Vec<u16>).cast(),receive)};
        if failure.is_null(){Ok(out)}else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}
    }
}
