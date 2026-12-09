// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Retained client of the process-shared android.net.LinkAddress value owner.
use binder::binder_impl::BorrowedParcel;
use binder::unstable_api::AsNative;
use binder::StatusCode;
use std::ffi::c_void;
use native_handler_runtime::CallbackFailure;
use std::ptr::NonNull;

type Emit = unsafe extern "C" fn(*mut c_void, *const u8, usize);
extern "C" {
    fn native_connectivity_link_address_new_string(
        input: *const u8,
        length: usize,
        flags: i32,
        scope: i32,
        error: *mut c_void,
        emit: Emit,
        failure: *mut *mut c_void,
    ) -> *const c_void;
    fn native_connectivity_link_address_retain(value: *const c_void);
    fn native_connectivity_link_address_release(value: *const c_void);
    fn native_connectivity_link_address_write(value: *const c_void, parcel: *mut c_void) -> i32;
}

/// Existing LinkAddress constructor message or unchanged original owner completion.
#[derive(Debug)]
pub enum LinkAddressError {
    /// Existing UTF-8 validation/message branch.
    Message(String),
    /// Same original Throwable/native CF transferred by the declaring owner.
    Original(CallbackFailure),
}
impl std::fmt::Display for LinkAddressError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::Message(message)=>output.write_str(message),
            Self::Original(original)=>std::fmt::Display::fmt(original,output) }
    }
}
impl std::error::Error for LinkAddressError {}
impl LinkAddressError {
    /// Preserves an original owner completion; legacy messages keep their
    /// existing opaque error carrier rather than forging a Throwable category.
    pub fn into_callback_failure(self)->CallbackFailure {
        match self { Self::Original(original)=>original, other=>CallbackFailure::new(other) }
    }
}

/// One retained immutable LinkAddress object in its original framework owner.
pub struct LinkAddress(NonNull<c_void>);
unsafe impl Send for LinkAddress {}
unsafe impl Sync for LinkAddress {}
impl LinkAddress {
    /// Original LinkAddress(String, flags, scope), including numeric parse and validation.
    pub fn from_string(value: &str, flags: i32, scope: i32) -> Result<Self, LinkAddressError> {
        unsafe extern "C" fn emit(context: *mut c_void, bytes: *const u8, length: usize) {
            *context.cast::<String>() =
                std::str::from_utf8_unchecked(std::slice::from_raw_parts(bytes, length)).to_owned();
        }
        let mut error = String::new();
        let mut failure=std::ptr::null_mut();
        let pointer = unsafe {
            native_connectivity_link_address_new_string(
                value.as_ptr(),
                value.len(),
                flags,
                scope,
                (&mut error as *mut String).cast(),
                emit,
                &mut failure,
            )
        };
        if !failure.is_null() {
            return Err(LinkAddressError::Original(unsafe { CallbackFailure::from_owned_handle(failure) }));
        }
        NonNull::new(pointer.cast_mut())
            .map(Self)
            .ok_or(LinkAddressError::Message(error))
    }
    /// Borrow only. The caller must keep this value alive and never cast to a local Rust struct.
    pub fn as_owner_reference(&self) -> *const c_void {
        self.0.as_ptr()
    }
    /// Writes LinkAddress.writeToParcel's body, preserving flags, scope and unknown lifetimes.
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        binder::binder_impl::status_result(unsafe {
            native_connectivity_link_address_write(self.0.as_ptr(), parcel.as_native_mut().cast())
        })
    }
}
impl Clone for LinkAddress {
    fn clone(&self) -> Self {
        unsafe {
            native_connectivity_link_address_retain(self.0.as_ptr());
        }
        Self(self.0)
    }
}
impl Drop for LinkAddress {
    fn drop(&mut self) {
        unsafe {
            native_connectivity_link_address_release(self.0.as_ptr());
        }
    }
}
