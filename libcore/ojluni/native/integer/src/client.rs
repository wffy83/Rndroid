// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless Integer.parseInt SDK; the parsing/Throwable owners remain in core-oj.
#![deny(missing_docs)]
use native_handler_runtime::CallbackFailure;
use native_application_abi::Reference;

/// Original Integer.toString(int); only the actual Core API crosses this boundary.
pub fn to_string(value: i32) -> Result<Vec<u16>, CallbackFailure> {
    extern "C" { fn native_integer_to_string_sdk(value: i32, context: *mut std::ffi::c_void,
        receive: unsafe extern "C" fn(*mut std::ffi::c_void, *const u16, usize) -> bool) -> *mut std::ffi::c_void; }
    // API: M:java.lang.Integer#toString(int)
    unsafe extern "C" fn receive(context: *mut std::ffi::c_void, data: *const u16, len: usize) -> bool {
        let output = &mut *context.cast::<Vec<u16>>();
        if output.try_reserve_exact(len).is_err() { return false; }
        if len != 0 { output.extend_from_slice(std::slice::from_raw_parts(data, len)); }
        true
    }
    let mut output = Vec::new();
    let error = unsafe { native_integer_to_string_sdk(value, (&mut output as *mut Vec<u16>).cast(), receive) };
    if error.is_null() { Ok(output) } else { Err(unsafe { CallbackFailure::from_owned_handle(error) }) }
}

/// Original Integer.valueOf(int), including shared small-box identity.
pub fn value_of(value:i32)->Result<Reference,CallbackFailure>{
    value_of_object(value).map(native_object_sdk::Object::into_reference)
}
/// Same Core-issued boxed value in Message.obj, including the shared IntegerCache identity.
pub fn value_of_message_object(value: i32)
    -> Result<native_handler_runtime::runnable_abi::Object, CallbackFailure> {
    extern "C" { fn native_integer_value_of_message_object_sdk(value: i32,
        output: *mut native_handler_runtime::runnable_abi::Object) -> *mut std::ffi::c_void; }
    let mut output = std::mem::MaybeUninit::uninit();
    let failure = unsafe { native_integer_value_of_message_object_sdk(value, output.as_mut_ptr()) };
    if failure.is_null() { Ok(unsafe { output.assume_init() }) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
/// Original Integer.valueOf with its SAME constructor-issued class operations.
/// No extra Integer allocation or per-Map metadata lookup is performed.
pub fn value_of_object(value:i32)->Result<native_object_sdk::Object,CallbackFailure>{
    extern "C"{fn native_integer_value_of_sdk(value:i32,output:*mut native_object_sdk::Object)->*mut std::ffi::c_void;}
    const _:native_object_sdk::IntObjectConstructor=native_integer_value_of_sdk;
    let mut output=std::mem::MaybeUninit::uninit();
    let cause=unsafe{native_integer_value_of_sdk(value,output.as_mut_ptr())};
    if cause.is_null(){Ok(unsafe{output.assume_init()})}
    else{Err(unsafe{CallbackFailure::from_owned_handle(cause)})}
}
/// Read the original Integer field through its allocating owner.
pub fn int_value(value:Option<&Reference>)->Result<i32,CallbackFailure>{
    extern "C"{fn native_integer_int_value_sdk(value:*const Reference,output:*mut i32)->*mut std::ffi::c_void;}
    let mut output=0;
    let cause=unsafe{native_integer_int_value_sdk(value.map_or(std::ptr::null(),|value|value),&mut output)};
    if cause.is_null(){Ok(output)}else{Err(unsafe{CallbackFailure::from_owned_handle(cause)})}
}

/// Original Integer.decode(String), immediately reading the resulting intValue.
pub fn decode(input: Option<&[u16]>) -> Result<i32, CallbackFailure> {
    extern "C" { fn native_integer_decode_sdk(input: *const u16, length: usize,
        present: bool, output: *mut i32) -> *mut std::ffi::c_void; }
    let mut output = 0;
    let cause = unsafe { native_integer_decode_sdk(input.map_or(std::ptr::null(), <[u16]>::as_ptr),
        input.map_or(0, <[u16]>::len), input.is_some(), &mut output) };
    if cause.is_null() { Ok(output) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(cause) }) }
}
use std::ffi::c_void;
extern "C" {
    fn native_integer_parse_int_sdk(input: *const u16, length: usize,
        present: bool, output: *mut i32) -> *mut c_void;
    fn native_integer_parse_int_radix_sdk(input: *const u16, length: usize,
        present: bool, radix: i32, output: *mut i32) -> *mut c_void;
}
/// Integer.parseInt(String,int), using the same core-oj parser and original
/// NumberFormatException for null, invalid radix, digits, signs or overflow.
pub fn parse_int_radix(input: Option<&[u16]>, radix: i32) -> Result<i32, CallbackFailure> {
    let mut output = 0;
    let (data, length) = input.map_or((std::ptr::null(), 0), |input| (input.as_ptr(), input.len()));
    let failure = unsafe { native_integer_parse_int_radix_sdk(data, length,
        input.is_some(), radix, &mut output) };
    if failure.is_null() { Ok(output) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
/// Integer.parseInt(String), retaining the original UTF-16/NFE/null/overflow result.
pub fn parse_int(input: Option<&[u16]>) -> Result<i32, CallbackFailure> {
    let mut output = 0;
    let (data, length) = input.map_or((std::ptr::null(), 0), |input| (input.as_ptr(), input.len()));
    let failure = unsafe { native_integer_parse_int_sdk(data, length, input.is_some(), &mut output) };
    if failure.is_null() { Ok(output) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
