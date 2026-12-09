// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ByteArrayOutputStream API allocation, never an APP buffer/state copy.
use super::ByteArrayOutputStream;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::Arc};
type ByteReceiver = unsafe extern "C" fn(*mut c_void, *const u8, usize) -> *mut c_void;
/// Original explicit-size constructor, with the same canonical stream issuer.
/// # Safety
/// output is exclusive uninitialized Reference storage, written on success only.
// API: C:java.io.ByteArrayOutputStream#<init>(int)
#[no_mangle]
pub unsafe extern "C" fn native_byte_array_output_stream_sdk_new_size(size:i32,output:*mut Reference)->*mut c_void{
    match ByteArrayOutputStream::with_capacity(size){
        Ok(value)=>{output.write(unsafe { Reference::from_class_parts(Arc::into_raw(Arc::new(value)).cast(),retain,release, REFERENCE_CLASS.identity()) });std::ptr::null_mut()},
        Err(cause)=>cause.into_owned_handle(),
    }
}
/// Original inherited OutputStream.flush is an empty method for this class.
/// # Safety
/// reference is a live canonical stream loan through return.
// API: M:java.io.OutputStream#flush()
#[no_mangle]
pub unsafe extern "C" fn native_byte_array_output_stream_sdk_flush(reference:*const Reference)->*mut c_void{
    reference.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)
        .and_then(|reference|borrowed(reference)).and_then(|stream|stream.flush()).err()
        .map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original ByteArrayOutputStream.close has no effect; subsequent writes work.
/// # Safety
/// reference is a live canonical stream loan through return.
// API: M:java.io.OutputStream#close()
#[no_mangle]
pub unsafe extern "C" fn native_byte_array_output_stream_sdk_close(reference:*const Reference)->*mut c_void{
    reference.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)
        .and_then(|reference|borrowed(reference)).err()
        .map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
// API: C:java.io.ByteArrayOutputStream#<init>()
unsafe extern "C" fn retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<ByteArrayOutputStream>()); }
// API: C:java.io.ByteArrayOutputStream#<init>()
unsafe extern "C" fn release(data: *const c_void) { drop(Arc::from_raw(data.cast::<ByteArrayOutputStream>())); }
/// Borrows the same API-created object for a same-platform FileUtils call.
/// # Safety
/// The original constructor-issued reference remains live through the returned loan.
pub unsafe fn borrowed(reference: &Reference) -> Result<&ByteArrayOutputStream, CallbackFailure> {
    if !reference.has_class(REFERENCE_CLASS.identity()) {
        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
            "ByteArrayOutputStream has another allocating issuer")));
    }
    Ok(&*reference.as_ptr().cast::<ByteArrayOutputStream>())
}
/// Original default constructor, transferring one original stream reference.
/// # Safety
/// Output is writable, uninitialized Reference storage.
// API: C:java.io.ByteArrayOutputStream#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_byte_array_output_stream_sdk_new(output: *mut Reference) -> *mut c_void {
    match ByteArrayOutputStream::new() {
        Ok(value) => { output.write(unsafe { Reference::from_class_parts(Arc::into_raw(Arc::new(value)).cast(), retain, release, REFERENCE_CLASS.identity()) });
            std::ptr::null_mut() },
        Err(cause) => cause.into_owned_handle(),
    }
}
/// Original synchronized defensive array copy, not a loan of the mutable buffer.
/// # Safety
/// Stream and synchronous receiver remain live through completion.
// API: M:java.io.ByteArrayOutputStream#toByteArray()
#[no_mangle]
pub unsafe extern "C" fn native_byte_array_output_stream_sdk_to_byte_array(reference: *const Reference,
    context: *mut c_void, receive: ByteReceiver) -> *mut c_void {
    let result = reference.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)
        .and_then(|reference| borrowed(reference)).and_then(ByteArrayOutputStream::to_byte_array);
    match result {
        Ok(value) => receive(context, value.as_ptr(), value.len()),
        Err(cause) => cause.into_owned_handle(),
    }
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
