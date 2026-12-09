// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Public Object default hashCode/toString transport. Their implementation
//! remains in shared CoreOj; subclasses still own their actual overrides.
#![deny(missing_docs)]
mod reference;
pub use reference::{BorrowedObject, ClassName, ComparableOperand, IntObjectConstructor, LongObjectConstructor, Object, ObjectCompare, ObjectEquals, ObjectHash,
    ObjectIdentity, ObjectMethods, ObjectText, TextReceive, MapMembership,MapMethods,MapReceive,BorrowedMap};
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
use std::sync::atomic::AtomicI32;
extern "C"{
    fn native_object_sdk_hash_code(slot:*mut i32)->i32;
    fn native_object_sdk_default_to_string(class:*const u8,length:usize,hash:i32,
        output:*mut c_void,receive:unsafe extern "C" fn(*mut c_void,*const u16,usize)->*mut c_void)->*mut c_void;
}
/// Original inherited Object.hashCode for this actual receiver's identity slot.
/// The instance owns one zero-initialized slot shared by every alias. Only the
/// shared CoreOj issuer writes it; a wrapper/address is never a hash substitute.
/// Classes overriding hashCode must execute that original override instead.
pub fn hash_code(slot:&AtomicI32)->i32{
    unsafe{native_object_sdk_hash_code(slot.as_ptr())}
}
/// Calls the inherited Object default body with this real receiver's binary
/// class name and virtual hashCode result, not a wrapper/trait/lease address.
pub fn default_to_string(class_name:&str,virtual_hash_code:i32)->Result<Vec<u16>,CallbackFailure>{
    // API: M:java.lang.Object#toString()
    unsafe extern "C" fn receive(output:*mut c_void,text:*const u16,length:usize)->*mut c_void{
        let output=&mut *output.cast::<Vec<u16>>();
        if output.try_reserve_exact(length).is_err(){return native_throwable_sdk::out_of_memory_failure().into_owned_handle();}
        if length!=0{output.extend_from_slice(std::slice::from_raw_parts(text,length));}
        std::ptr::null_mut()
    }
    let mut output=Vec::new();
    let failure=unsafe{native_object_sdk_default_to_string(class_name.as_ptr(),class_name.len(),
        virtual_hash_code,(&mut output as *mut Vec<u16>).cast(),receive)};
    if failure.is_null(){Ok(output)}else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}
}
