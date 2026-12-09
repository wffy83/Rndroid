// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/Matrix.java
// Copyright (C) 2006 The Android Open Source Project

//! Same original Matrix API object; SkMatrix state stays in Framework/libhwui.
#![deny(warnings)]
#![deny(missing_docs)]
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,mem::MaybeUninit};
extern "C"{
    fn native_matrix_sdk_new(output:*mut Reference);
    fn native_matrix_sdk_reset(source:*const Reference)->*mut c_void;
    fn native_matrix_sdk_set_scale(source:*const Reference,x:f32,y:f32)->*mut c_void;
    fn native_matrix_sdk_set_rotate(source:*const Reference,degrees:f32,px:f32,py:f32)->*mut c_void;
    fn native_matrix_sdk_post_scale(source:*const Reference,x:f32,y:f32,px:f32,py:f32,output:*mut bool)->*mut c_void;
    fn native_matrix_sdk_post_translate(source:*const Reference,x:f32,y:f32,output:*mut bool)->*mut c_void;
    fn native_matrix_sdk_is_identity(source:*const Reference,output:*mut bool)->*mut c_void;
    fn native_matrix_sdk_map_rect(source:*const Reference,rectangle:*mut f32,output:*mut bool)->*mut c_void;
}
/// Same canonical Matrix handle; cloning does not copy the mutable SkMatrix.
#[derive(Clone)]
pub struct Matrix(SharedReference);
impl Matrix{
    /// Adopts an owned same-owner Matrix API result without copying its values.
    /// # Safety
    /// Original paired allocating issuer/reference, retained through use.
    pub unsafe fn from_reference(reference:Reference)->Self{Self(SharedReference::from_owned(reference))}
    /// Original identity constructor.
    pub fn new()->Result<Self,CallbackFailure>{
        let mut output=MaybeUninit::uninit();
        unsafe{native_matrix_sdk_new(output.as_mut_ptr());Ok(Self(SharedReference::from_owned(output.assume_init())))}
    }
    /// Borrows the same object for the original Path.transform API.
    pub fn as_reference(&self)->&Reference{self.0.as_reference()}
    /// Original same-Matrix identity query.
    pub fn is_identity(&self)->Result<bool,CallbackFailure>{
        let mut output=false;completed(unsafe{native_matrix_sdk_is_identity(self.0.as_reference(),&mut output)})?;Ok(output)
    }
    /// Original in-place mapping of the actual RectF's four live fields. The
    /// bool is rectStaysRect, not an indication that bounds were not written.
    pub fn map_rect(&self,rectangle:&mut[f32;4])->Result<bool,CallbackFailure>{
        let mut output=false;completed(unsafe{native_matrix_sdk_map_rect(self.0.as_reference(),rectangle.as_mut_ptr(),&mut output)})?;Ok(output)
    }
    /// Original same-object reset.
    pub fn reset(&self)->Result<(),CallbackFailure>{completed(unsafe{native_matrix_sdk_reset(self.0.as_reference())})}
    /// Original scale resets this same Matrix, preserving native float behavior.
    pub fn set_scale(&self,x:f32,y:f32)->Result<(),CallbackFailure>{
        completed(unsafe{native_matrix_sdk_set_scale(self.0.as_reference(),x,y)})
    }
    /// Original pivot rotation on this same Matrix, without APP geometry.
    pub fn set_rotate(&self,degrees:f32,px:f32,py:f32)->Result<(),CallbackFailure>{
        completed(unsafe{native_matrix_sdk_set_rotate(self.0.as_reference(),degrees,px,py)})
    }
    /// Original pivot scale composed by SkMatrix, followed by Java's true.
    pub fn post_scale(&self,x:f32,y:f32,px:f32,py:f32)->Result<bool,CallbackFailure>{
        let mut output=false;
        completed(unsafe{native_matrix_sdk_post_scale(self.0.as_reference(),x,y,px,py,&mut output)})?;
        Ok(output)
    }
    /// Original native postTranslate followed by Java's true result.
    pub fn post_translate(&self,x:f32,y:f32)->Result<bool,CallbackFailure>{
        let mut output=MaybeUninit::uninit();
        completed(unsafe{native_matrix_sdk_post_translate(self.0.as_reference(),x,y,output.as_mut_ptr())})?;
        Ok(unsafe{output.assume_init()})
    }
}
fn completed(failure:*mut c_void)->Result<(),CallbackFailure>{
    if failure.is_null(){Ok(())}else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}
}

impl Matrix{
    /// Original postConcat, including an alias of this same Matrix.
    pub fn post_concat(&self,other:&Matrix)->Result<bool,CallbackFailure>{
        let mut out=false;completed(unsafe{native_matrix_sdk_post_concat(self.0.as_reference(),other.as_reference(),&mut out)})?;Ok(out)
    }
    /// Original invert retains the previous destination when the input is singular.
    pub fn invert(&self,destination:&Matrix)->Result<bool,CallbackFailure>{
        let mut out=false;completed(unsafe{native_matrix_sdk_invert(self.0.as_reference(),destination.as_reference(),&mut out)})?;Ok(out)
    }
    /// Original in-place mapPoints(float[]); null fails and odd trailing values remain.
    pub fn map_points(&self,points:Option<&mut[f32]>)->Result<(),CallbackFailure>{
        let (ptr,len)=points.map_or((std::ptr::null_mut(),0),|points|(points.as_mut_ptr(),points.len()));
        completed(unsafe{native_matrix_sdk_map_points(self.0.as_reference(),ptr,len)})
    }
}
extern "C"{
    fn native_matrix_sdk_post_concat(source:*const Reference,other:*const Reference,out:*mut bool)->*mut c_void;
    fn native_matrix_sdk_invert(source:*const Reference,destination:*const Reference,out:*mut bool)->*mut c_void;
    fn native_matrix_sdk_map_points(source:*const Reference,points:*mut f32,length:usize)->*mut c_void;
}
