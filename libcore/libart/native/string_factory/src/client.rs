// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure String(byte[]) Android API SDK. The actual StringFactory and UTF-8
//! decoder execute only in the original shared core-libart/StringFactory owner.
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
/// Original String.hashCode for this non-null immutable String value.
pub fn hash_code(value:&[u16])->i32{
    extern "C"{fn native_string_sdk_hash_code(units:*const u16,length:usize)->i32;}
    unsafe{native_string_sdk_hash_code(value.as_ptr(),value.len())}
}
/// Original String.getBytes with the actual StandardCharsets.UTF_8 constant.
/// No charset selection, encoding algorithm or Android owner is in this SDK.
pub fn utf8_bytes(value:&[u16])->Result<Vec<u8>,CallbackFailure>{
    extern "C"{fn native_string_sdk_get_bytes_utf8(units:*const u16,length:usize,present:bool,
        context:*mut c_void,receive:unsafe extern "C" fn(*mut c_void,*const u8,usize)->*mut c_void)->*mut c_void;}
    // API: M:java.lang.String#getBytes(java.nio.charset.Charset)
    unsafe extern "C" fn receive(context:*mut c_void,bytes:*const u8,length:usize)->*mut c_void{
        let value=&mut *context.cast::<Vec<u8>>();
        if value.try_reserve_exact(length).is_err(){return native_throwable_sdk::out_of_memory_failure().into_owned_handle();}
        if length!=0{value.extend_from_slice(std::slice::from_raw_parts(bytes,length));}std::ptr::null_mut()
    }
    let mut bytes=Vec::new();
    let cause=unsafe{native_string_sdk_get_bytes_utf8(value.as_ptr(),value.len(),true,
        (&mut bytes as *mut Vec<u8>).cast(),receive)};
    if cause.is_null(){Ok(bytes)}else{Err(unsafe{CallbackFailure::from_owned_handle(cause)})}
}
extern "C" {
    fn native_string_sdk_from_bytes(bytes: *const u8, length: usize, present: bool,
        context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> *mut c_void) -> *mut c_void;
}
/// Original nullable byte-array constructor, preserving exact returned units.
pub fn from_bytes(bytes: Option<&[u8]>) -> Result<Vec<u16>, CallbackFailure> {
    let mut value = Vec::new();
    let cause = unsafe { native_string_sdk_from_bytes(
        bytes.map_or(std::ptr::null(), <[u8]>::as_ptr), bytes.map_or(0, <[u8]>::len),
        bytes.is_some(), (&mut value as *mut Vec<u16>).cast(), receive) };
    if cause.is_null() { Ok(value) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(cause) }) }
}
// API: C:java.lang.String#<init>(byte[])
unsafe extern "C" fn receive(context: *mut c_void, units: *const u16, length: usize) -> *mut c_void {
    let value = &mut *context.cast::<Vec<u16>>();
    if value.try_reserve_exact(length).is_err() {
        return native_throwable_sdk::out_of_memory_failure().into_owned_handle();
    }
    if length != 0 { value.extend_from_slice(std::slice::from_raw_parts(units, length)); }
    std::ptr::null_mut()
}
