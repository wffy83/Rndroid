// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Same core-oj Boolean constants, not APP-local boxes or copied Object tags.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,mem::MaybeUninit};
#[derive(Clone)]
/// Owned lease of the same Core Boolean constant.
pub struct Boolean(Reference);
impl Boolean{
    /// Returns the same Core TRUE or FALSE object, without APP-local boxing.
    pub fn value_of(value:bool)->Self{let mut output=MaybeUninit::uninit();unsafe{
        native_boolean_sdk_value_of(value,output.as_mut_ptr());Self(output.assume_init())}}
    /// Borrows this original constant's canonical reference.
    pub fn as_reference(&self)->&Reference{&self.0}
    /// # Safety
    /// Reference is this original Boolean, not an arbitrary Object/type guess.
    pub unsafe fn from_borrowed(value:&Reference)->Self{Self(value.clone())}
    /// Reads the primitive value from this same original Boolean.
    pub fn boolean_value(&self)->Result<bool,CallbackFailure>{let mut output=false;
        let failure=unsafe{native_boolean_sdk_boolean_value(&self.0,&mut output)};
        if failure.is_null(){Ok(output)}else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}}
}
extern "C"{
    fn native_boolean_sdk_value_of(value:bool,output:*mut Reference);
    fn native_boolean_sdk_boolean_value(value:*const Reference,output:*mut bool)->*mut c_void;
}
