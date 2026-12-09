// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless Collator SDK, without an APP-local engine or locale default.
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,mem::MaybeUninit};
/// SDK lease of the original monitor-protected Core/ICU collator.
#[derive(Clone)]pub struct Collator(SharedReference);
impl Collator{
    /// Creates the original collator using the actual GENERAL default Locale.
    pub fn get_instance()->Result<Self,CallbackFailure>{
        extern "C"{fn native_collator_sdk_get_instance(output:*mut Reference)->*mut c_void;}
        let mut output=MaybeUninit::uninit();check(unsafe{native_collator_sdk_get_instance(output.as_mut_ptr())})?;
        Ok(Self(unsafe{SharedReference::from_owned(output.assume_init())}))
    }
    /// Applies java.text strength mapping to this same original ICU object.
    pub fn set_strength(&self,value:i32)->Result<(),CallbackFailure>{
        extern "C"{fn native_collator_sdk_set_strength(source:*const Reference,value:i32)->*mut c_void;}
        check(unsafe{native_collator_sdk_set_strength(self.0.as_reference(),value)})
    }
    /// Validates the original Java decomposition mode before the same ICU call.
    pub fn set_decomposition(&self,value:i32)->Result<(),CallbackFailure>{
        extern "C"{fn native_collator_sdk_set_decomposition(source:*const Reference,value:i32)->*mut c_void;}
        check(unsafe{native_collator_sdk_set_decomposition(self.0.as_reference(),value)})
    }
    /// Same collator/locale/attributes, with original nullable String inputs.
    pub fn compare(&self,left:Option<&[u16]>,right:Option<&[u16]>)->Result<i32,CallbackFailure>{
        extern "C"{fn native_collator_sdk_compare(source:*const Reference,
            left:*const u16,left_length:usize,left_present:bool,
            right:*const u16,right_length:usize,right_present:bool,output:*mut i32)->*mut c_void;}
        let mut output=MaybeUninit::uninit();
        check(unsafe{native_collator_sdk_compare(self.0.as_reference(),
            left.map_or(std::ptr::null(),<[u16]>::as_ptr),left.map_or(0,<[u16]>::len),left.is_some(),
            right.map_or(std::ptr::null(),<[u16]>::as_ptr),right.map_or(0,<[u16]>::len),right.is_some(),
            output.as_mut_ptr())})?;
        Ok(unsafe{output.assume_init()})
    }
}
fn check(failure:*mut c_void)->Result<(),CallbackFailure>{
    if failure.is_null(){Ok(())}else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}
}
