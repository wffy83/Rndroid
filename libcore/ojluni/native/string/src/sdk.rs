// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless java.lang.String SDK calls into the original shared Core owner.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::MaybeUninit};

/// An owned immutable UTF-16 value loan for the native String API boundary.
/// This is a data/ownership view, with no Java object, class row or hash slot.
#[repr(C)]
#[derive(Clone)]
pub struct Utf16String {
    owner: Reference,
    data: *const u16,
    length: usize,
}
// The producer contract below requires immutable data and thread-safe ownership.
// Moving/cloning this view only moves/retains that same native owner and span.
unsafe impl Send for Utf16String {}
unsafe impl Sync for Utf16String {}
impl Utf16String {
    /// Transfers the actual value owner and its stable immutable UTF-16 span.
    /// # Safety
    /// The owner retains this exact span and its callback code through every
    /// alias's final release. Its retain/release operations are thread-safe;
    /// the value never changes. A nonempty span is aligned and readable for
    /// `length` units, and its byte size does not exceed `isize::MAX`.
    pub unsafe fn from_owned_parts(owner: Reference, data: *const u16, length: usize) -> Self {
        Self { owner, data, length }
    }
    /// Borrows the actual immutable value while its same owner remains held.
    pub fn units(&self) -> &[u16] {
        if self.length == 0 { &[] }
        else { unsafe { std::slice::from_raw_parts(self.data, self.length) } }
    }
    /// Borrows the same owning reference; this does not identify a Java object.
    pub fn as_reference(&self) -> &Reference { &self.owner }
}

/// Complete shared declaration for the original char-array constructor API.
pub type FromCharsApi = unsafe extern "C" fn(*const u16, usize, bool, *mut Utf16String) -> *mut c_void;

/// Borrows the input for this call; Core copies it into actual immutable UTF-16.
/// The result retains that same native value without a Java object wrapper.
pub fn from_chars(value:Option<&[u16]>)->Result<Utf16String,CallbackFailure>{
    extern "C"{
        fn native_string_sdk_from_chars(units:*const u16,length:usize,present:bool,
            output:*mut Utf16String)->*mut c_void;
    }
    const _: FromCharsApi = native_string_sdk_from_chars;
    let mut output=MaybeUninit::uninit();
    let error=unsafe{native_string_sdk_from_chars(
        value.map_or(std::ptr::null(),<[u16]>::as_ptr),value.map_or(0,<[u16]>::len),
        value.is_some(),output.as_mut_ptr())};
    if error.is_null(){Ok(unsafe{output.assume_init()})}
    else{Err(unsafe{CallbackFailure::from_owned_handle(error)})}
}
