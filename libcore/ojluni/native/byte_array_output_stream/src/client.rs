// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure ByteArrayOutputStream API SDK over its original shared CoreOj object.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::MaybeUninit};
extern "C" {
    fn native_byte_array_output_stream_sdk_new_size(size:i32,output:*mut Reference)->*mut c_void;
    fn native_byte_array_output_stream_sdk_flush(reference:*const Reference)->*mut c_void;
    fn native_byte_array_output_stream_sdk_close(reference:*const Reference)->*mut c_void;
    fn native_byte_array_output_stream_sdk_new(output: *mut Reference) -> *mut c_void;
    fn native_byte_array_output_stream_sdk_to_byte_array(reference: *const Reference, context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u8, usize) -> *mut c_void) -> *mut c_void;
}
/// The same constructor-issued mutable stream; no SDK-side buffer or count.
pub struct ByteArrayOutputStream(Reference);
impl ByteArrayOutputStream {
    /// Original size constructor; the shared owner allocates its same array.
    pub fn with_capacity(size:i32)->Result<Self,CallbackFailure>{
        let mut output=MaybeUninit::uninit();
        checked(unsafe{native_byte_array_output_stream_sdk_new_size(size,output.as_mut_ptr())})?;
        Ok(Self(unsafe{output.assume_init()}))
    }
    /// Original inherited empty flush method on this same stream.
    pub fn flush(&self)->Result<(),CallbackFailure>{checked(unsafe{native_byte_array_output_stream_sdk_flush(&self.0)})}
    /// Original empty close method, which does not retire or close its array.
    pub fn close(&self)->Result<(),CallbackFailure>{checked(unsafe{native_byte_array_output_stream_sdk_close(&self.0)})}
    /// Original default constructor.
    pub fn new() -> Result<Self, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        checked(unsafe { native_byte_array_output_stream_sdk_new(output.as_mut_ptr()) })?;
        Ok(Self(unsafe { output.assume_init() }))
    }
    /// Same original stream as an argument to FileUtils.copy(InputStream,OutputStream).
    pub fn as_reference(&self) -> &Reference { &self.0 }
    /// Original defensive byte array, independent of subsequent stream writes.
    pub fn to_byte_array(&self) -> Result<Vec<u8>, CallbackFailure> {
        let mut bytes = Vec::new();
        checked(unsafe { native_byte_array_output_stream_sdk_to_byte_array(&self.0,
            (&mut bytes as *mut Vec<u8>).cast(), receive) })?;
        Ok(bytes)
    }
}
// API: M:java.io.ByteArrayOutputStream#toByteArray()
unsafe extern "C" fn receive(context: *mut c_void, bytes: *const u8, length: usize) -> *mut c_void {
    let output = &mut *context.cast::<Vec<u8>>();
    if output.try_reserve_exact(length).is_err() {
        return native_throwable_sdk::out_of_memory_failure().into_owned_handle();
    }
    if length != 0 { output.extend_from_slice(std::slice::from_raw_parts(bytes, length)); }
    std::ptr::null_mut()
}
fn checked(cause: *mut c_void) -> Result<(), CallbackFailure> {
    if cause.is_null() { Ok(()) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(cause) }) }
}
