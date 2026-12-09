// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless graphics geometry public API clients; no APP coordinate mirror.
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::MaybeUninit};
#[derive(Clone)]
/// Same mutable Framework PointF allocation.
pub struct PointF(SharedReference);
#[derive(Clone)]
/// Same mutable Framework RectF allocation.
pub struct RectF(SharedReference);
fn new(kind: i32) -> Result<SharedReference, CallbackFailure> {
    let mut output = MaybeUninit::uninit();
    unsafe {
        checked(native_geometry_sdk_new(kind, output.as_mut_ptr()))?;
        Ok(SharedReference::from_owned(output.assume_init()))
    }
}
impl PointF {
    /// Calls the original zero-coordinate PointF constructor.
    pub fn new() -> Result<Self, CallbackFailure> {
        new(1).map(Self)
    }
    /// Reads the current original x/y fields.
    pub fn values(&self) -> Result<[f32; 2], CallbackFailure> {
        let mut values = [0.0; 2];
        unsafe {
            checked(native_geometry_sdk_pointf_fields(
                self.0.as_reference(),
                false,
                values.as_mut_ptr(),
            ))?;
        }
        Ok(values)
    }
    /// Writes the same original x/y fields in order.
    pub fn set(&self, mut values: [f32; 2]) -> Result<(), CallbackFailure> {
        unsafe {
            checked(native_geometry_sdk_pointf_fields(
                self.0.as_reference(),
                true,
                values.as_mut_ptr(),
            ))
        }
    }
}
impl RectF {
    /// Calls the original empty RectF constructor.
    pub fn new() -> Result<Self, CallbackFailure> {
        new(2).map(Self)
    }
    /// Calls the original four-bounds constructor without normalizing bounds.
    pub fn from_bounds(left:f32,top:f32,right:f32,bottom:f32)->Result<Self,CallbackFailure>{
        extern "C"{fn native_geometry_sdk_rectf_new(left:f32,top:f32,right:f32,bottom:f32,
            output:*mut Reference)->*mut c_void;}
        let mut output=MaybeUninit::uninit();unsafe{
            checked(native_geometry_sdk_rectf_new(left,top,right,bottom,output.as_mut_ptr()))?;
            Ok(Self(SharedReference::from_owned(output.assume_init())))
        }
    }
    /// Reads the current original left/top/right/bottom fields.
    pub fn fields(&self)->Result<[f32;4],CallbackFailure>{
        extern "C"{fn native_geometry_sdk_rectf_fields(input:*const Reference,write:bool,fields:*mut[f32;4])->*mut c_void;}
        let mut fields=MaybeUninit::uninit();unsafe{
            checked(native_geometry_sdk_rectf_fields(self.0.as_reference(),false,fields.as_mut_ptr()))?;Ok(fields.assume_init())
        }
    }
    /// Assigns the original left/top/right/bottom fields on this same object.
    pub fn set(&self,left:f32,top:f32,right:f32,bottom:f32)->Result<(),CallbackFailure>{
        extern "C"{fn native_geometry_sdk_rectf_set(input:*const Reference,left:f32,top:f32,right:f32,bottom:f32)->*mut c_void;}
        unsafe{checked(native_geometry_sdk_rectf_set(self.0.as_reference(),left,top,right,bottom))}
    }
    /// Performs the original setEmpty assignment of four zero bounds.
    pub fn set_empty(&self)->Result<(),CallbackFailure>{self.set(0.0,0.0,0.0,0.0)}
    /// Assigns the same four original public fields from this caller's values.
    pub fn set_fields(&self,mut fields:[f32;4])->Result<(),CallbackFailure>{
        extern "C"{fn native_geometry_sdk_rectf_fields(input:*const Reference,write:bool,fields:*mut[f32;4])->*mut c_void;}
        unsafe{checked(native_geometry_sdk_rectf_fields(self.0.as_reference(),true,&mut fields))}
    }
}
unsafe fn checked(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() {
        Ok(())
    } else {
        Err(CallbackFailure::from_owned_handle(failure))
    }
}
extern "C" {
    fn native_geometry_sdk_new(kind: i32, output: *mut Reference) -> *mut c_void;
    fn native_geometry_sdk_pointf_fields(
        input: *const Reference,
        write: bool,
        fields: *mut f32,
    ) -> *mut c_void;
}
