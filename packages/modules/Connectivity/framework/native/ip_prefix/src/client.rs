// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Opaque, process-shared android.net.IpPrefix value and its original Parcelable body.
use binder::binder_impl::BorrowedParcel;
use binder::unstable_api::AsNative;
use binder::StatusCode;
use std::ffi::c_void;
use std::ptr::NonNull;

type Emit = unsafe extern "C" fn(*mut c_void, *const u8, usize);
extern "C" {
    fn native_connectivity_ip_prefix_new_string(
        input: *const u8,
        length: usize,
        kind: *mut i32,
        context: *mut c_void,
        emit: Emit,
    ) -> *const c_void;
    fn native_connectivity_ip_prefix_new_bytes(
        bytes: *const u8,
        length: usize,
        prefix: i32,
        kind: *mut i32,
        context: *mut c_void,
        emit: Emit,
    ) -> *const c_void;
    fn native_connectivity_ip_prefix_retain(value: *const c_void);
    fn native_connectivity_ip_prefix_release(value: *const c_void);
    fn native_connectivity_ip_prefix_fields(
        value: *const c_void,
        bytes: *mut u8,
        length: *mut i32,
        prefix: *mut i32,
    );
    fn native_connectivity_ip_prefix_write(value: *const c_void, parcel: *mut c_void) -> i32;
}

/// Java constructor exception class and exact owner message.
#[derive(Debug)]
pub struct IpPrefixError {
    kind: i32,
    message: String,
}
impl IpPrefixError {
    /// True for the original IllegalArgumentException; false for NetUtils RuntimeException.
    pub fn is_illegal_argument(&self) -> bool {
        self.kind == 1
    }
}
impl std::fmt::Display for IpPrefixError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str(&self.message)
    }
}
impl std::error::Error for IpPrefixError {}

/// One retained original IpPrefix object, never a service-local copy of its mutable storage.
pub struct IpPrefix(NonNull<c_void>);
unsafe impl Send for IpPrefix {}
unsafe impl Sync for IpPrefix {}
impl IpPrefix {
    /// # Safety
    /// `reference` must be a live borrowed reference from the IpPrefix owner. This retains the
    /// same immutable owner object; it must not be interpreted as a local Rust struct.
    pub unsafe fn retain_from_borrowed(reference: *const c_void) -> Option<Self> {
        let reference = NonNull::new(reference.cast_mut())?;
        native_connectivity_ip_prefix_retain(reference.as_ptr());
        Some(Self(reference))
    }
    fn construct(
        call: impl FnOnce(*mut i32, *mut c_void, Emit) -> *const c_void,
    ) -> Result<Self, IpPrefixError> {
        unsafe extern "C" fn emit(context: *mut c_void, bytes: *const u8, length: usize) {
            *context.cast::<String>() =
                std::str::from_utf8_unchecked(std::slice::from_raw_parts(bytes, length)).to_owned();
        }
        let mut kind = 0;
        let mut message = String::new();
        let value = call(&mut kind, (&mut message as *mut String).cast(), emit);
        NonNull::new(value.cast_mut())
            .map(Self)
            .ok_or(IpPrefixError { kind, message })
    }

    /// Original IpPrefix(String): legacy numeric parse, then mask to prefix.
    pub fn from_string(value: &str) -> Result<Self, IpPrefixError> {
        Self::construct(|kind, context, emit| unsafe {
            native_connectivity_ip_prefix_new_string(
                value.as_ptr(),
                value.len(),
                kind,
                context,
                emit,
            )
        })
    }
    /// Original IpPrefix(byte[],int), cloning then masking the input.
    pub fn from_bytes(address: &[u8], prefix: i32) -> Result<Self, IpPrefixError> {
        Self::construct(|kind, context, emit| unsafe {
            native_connectivity_ip_prefix_new_bytes(
                address.as_ptr(),
                address.len(),
                prefix,
                kind,
                context,
                emit,
            )
        })
    }
    /// Borrows the actual owner value; caller must not cast it into a Rust struct.
    pub fn as_owner_reference(&self) -> *const c_void {
        self.0.as_ptr()
    }
    /// Masked address and original signed prefix, cloned from the owner.
    pub fn fields(&self) -> (Vec<u8>, i32) {
        let mut bytes = [0u8; 16];
        let mut length = 0;
        let mut prefix = 0;
        unsafe {
            native_connectivity_ip_prefix_fields(
                self.0.as_ptr(),
                bytes.as_mut_ptr(),
                &mut length,
                &mut prefix,
            );
        }
        (bytes[..length as usize].to_vec(), prefix)
    }
    /// Original IpPrefix.writeToParcel body; outer typed/Parcelable marker stays with caller.
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        binder::binder_impl::status_result(unsafe {
            native_connectivity_ip_prefix_write(self.0.as_ptr(), parcel.as_native_mut().cast())
        })
    }
}
impl Clone for IpPrefix {
    fn clone(&self) -> Self {
        unsafe {
            native_connectivity_ip_prefix_retain(self.0.as_ptr());
        }
        Self(self.0)
    }
}
impl Drop for IpPrefix {
    fn drop(&mut self) {
        unsafe {
            native_connectivity_ip_prefix_release(self.0.as_ptr());
        }
    }
}
