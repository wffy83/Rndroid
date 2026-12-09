// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless Rect SDK. Original fields live in the one shared Frame allocation.
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,mem::MaybeUninit};
/// Same original mutable Rect. Cloning retains object identity, not its coordinates.
#[derive(Clone)]
pub struct Rect(SharedReference);
impl Rect{
    /// Adopts the original Rect returned by another Framework API field.
    /// # Safety
    /// value is an owned reference issued by the actual Rect SDK owner.
    pub unsafe fn from_owned_reference(value: Reference) -> Self { Self(SharedReference::from_owned(value)) }
    /// Original Rect(), before this same object enters any View/list field.
    pub fn new()->Result<Self,CallbackFailure>{
        extern "C"{fn native_rect_sdk_new(output:*mut Reference)->*mut c_void;}
        let mut output=MaybeUninit::uninit();unsafe{
            checked(native_rect_sdk_new(output.as_mut_ptr()))?;Ok(Self::from_owned_reference(output.assume_init()))
        }
    }
    /// Retains this exact original object as an Android API argument.
    pub fn as_reference(&self)->&Reference{self.0.as_reference()}
    /// Reads this same Rect's four original public fields at the call point.
    pub fn values(&self)->Result<[i32;4],CallbackFailure>{
        extern "C"{fn native_rect_sdk_values(value:*const Reference,output:*mut i32)->*mut c_void;}
        let mut output=[0;4];
        unsafe{checked(native_rect_sdk_values(self.as_reference(),output.as_mut_ptr()))?;}
        Ok(output)
    }
    /// Original point containment on the same shared Rect object.
    pub fn contains(&self,x:i32,y:i32)->Result<bool,CallbackFailure>{
        extern "C"{fn native_rect_sdk_contains(input:*const Reference,x:i32,y:i32,output:*mut bool)->*mut c_void;}
        let mut output=false;
        unsafe{checked(native_rect_sdk_contains(self.as_reference(),x,y,&mut output))?;}
        Ok(output)
    }
    /// Original Rect.set mutates aliases already held in View's copied elementData.
    pub fn set(&self,coordinates:[i32;4])->Result<(),CallbackFailure>{
        extern "C"{fn native_rect_sdk_set(input:*const Reference,left:i32,top:i32,right:i32,bottom:i32)->*mut c_void;}
        unsafe{checked(native_rect_sdk_set(self.as_reference(),coordinates[0],coordinates[1],coordinates[2],coordinates[3]))}
    }
}
unsafe fn checked(failure:*mut c_void)->Result<(),CallbackFailure>{
    if failure.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(failure))}
}
