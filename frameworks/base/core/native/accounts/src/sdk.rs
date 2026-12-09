// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless APP projection of the original immutable Framework Account API value.
#![deny(warnings)]
#![deny(missing_docs)]
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
use std::ptr::NonNull;
mod listener_sdk;
pub use listener_sdk::{
    AccountManager, AccountsUpdateListener, ListenerDispatch, OnAccountsUpdateListener,
    OptionalAccountType,
};

extern "C" {
    fn native_account_value_new(
        name: *const u16,
        name_len: usize,
        kind: *const u16,
        kind_len: usize,
        output: *mut *mut c_void,
    ) -> *mut c_void;
    fn native_account_value_retain(value: *const c_void) -> *mut c_void;
    fn native_account_value_release(value: *mut c_void);
    fn native_account_value_field(
        value: *const c_void,
        kind: bool,
        output: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u16, usize),
    );
    fn native_account_value_equals(left: *const c_void, right: *const c_void) -> bool;
}

/// An owned reference to the same original Account allocation, not an APP-side DTO.
#[derive(Debug)]
pub struct Account(NonNull<c_void>);
// SAFETY: The Framework owner allocation and its final String fields are immutable.
unsafe impl Send for Account {}
// SAFETY: Shared reads and retention do not mutate the original Account.
unsafe impl Sync for Account {}

impl Account {
    /// Original Parcelable writer including the same nullable accessId; flags have no effect.
    pub fn write_to_parcel(&self, parcel: &mut binder::binder_impl::BorrowedParcel<'_>, _flags: i32)
        -> Result<(), CallbackFailure> {
        use binder::unstable_api::AsNative;
        extern "C" { fn native_account_value_write_to_parcel(value: *const c_void,
            parcel: *mut c_void) -> *mut c_void; }
        let failure = unsafe { native_account_value_write_to_parcel(self.as_raw(), parcel.as_native_mut().cast()) };
        if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Original Account(String,String), preserving null/empty argument validation order.
    pub fn new(name: Option<&[u16]>, kind: Option<&[u16]>) -> Result<Self, CallbackFailure> {
        let mut output = std::ptr::null_mut();
        let failure = unsafe {
            native_account_value_new(
                name.map_or(std::ptr::null(), |value| value.as_ptr()),
                name.map_or(0, |v| v.len()),
                kind.map_or(std::ptr::null(), |value| value.as_ptr()),
                kind.map_or(0, |v| v.len()),
                &mut output,
            )
        };
        if !failure.is_null() {
            return Err(unsafe { CallbackFailure::from_owned_handle(failure) });
        }
        Ok(Self(
            NonNull::new(output).expect("Account constructor transfers a nonnull owner"),
        ))
    }

    /// Adopts exactly one Account retention supplied by the allocating Framework owner.
    /// # Safety
    /// value is a live independently owned Account handle in this API cohort.
    pub unsafe fn from_owned_handle(value: NonNull<c_void>) -> Self {
        Self(value)
    }

    /// Borrows the original owner handle for one synchronous Account API operation.
    pub fn as_raw(&self) -> *const c_void {
        self.0.as_ptr()
    }

    /// Original public final name String contents, including arbitrary UTF-16 code units.
    pub fn name(&self) -> Vec<u16> {
        self.field(false)
    }
    /// Original public final type String contents, not a service or class discriminator.
    pub fn account_type(&self) -> Vec<u16> {
        self.field(true)
    }

    fn field(&self, kind: bool) -> Vec<u16> {
        // API: F:android.accounts.Account#name, F:android.accounts.Account#type
        unsafe extern "C" fn receive(output: *mut c_void, text: *const u16, length: usize) {
            *output.cast::<Vec<u16>>() = std::slice::from_raw_parts(text, length).to_vec();
        }
        let mut output = Vec::new();
        unsafe {
            native_account_value_field(
                self.0.as_ptr(),
                kind,
                (&mut output as *mut Vec<u16>).cast(),
                receive,
            );
        }
        output
    }
}
impl Clone for Account {
    fn clone(&self) -> Self {
        Self(
            NonNull::new(unsafe { native_account_value_retain(self.0.as_ptr()) })
                .expect("live original Account retention"),
        )
    }
}
impl PartialEq for Account {
    fn eq(&self, other: &Self) -> bool {
        unsafe { native_account_value_equals(self.0.as_ptr(), other.0.as_ptr()) }
    }
}
impl Eq for Account {}
impl Drop for Account {
    fn drop(&mut self) {
        unsafe {
            native_account_value_release(self.0.as_ptr());
        }
    }
}
