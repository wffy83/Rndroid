// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! RuntimeHooks' one shared supplier and its original callback lifetime.
#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_runtime_hooks_abi;

pub use native_block_guard_abi::Failure;
pub use native_thread_abi::{UncaughtFailure, Failure as ThreadFailure};
use std::ffi::c_void;
pub type Text = unsafe extern "C" fn(*mut c_void, *const u16, usize);
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Supplier {
    /// Ownership transfers to create. Context supports calls from default-query threads.
    pub context: *mut c_void,
    /// Null text means Supplier.get returned null, not an empty string. No unwind across C.
    pub get: unsafe extern "C" fn(*mut c_void, *mut c_void, Text) -> Failure,
    pub release: unsafe extern "C" fn(*mut c_void),
}
extern "C" {
    pub fn native_runtime_hooks_supplier_create(callbacks: Supplier) -> *const c_void;
    pub fn native_runtime_hooks_supplier_acquire() -> *const c_void;
    pub fn native_runtime_hooks_supplier_get(
        supplier: *const c_void,
        context: *mut c_void,
        text: Text,
    ) -> Failure;
    pub fn native_runtime_hooks_supplier_release(supplier: *const c_void);
    /// Borrows supplier. Null error payload means installed; otherwise owns the original
    /// UnsupportedOperationException (checked first) or NullPointerException.
    /// Stores before original TimeZone.setDefault(null); no eager supplier query.
    pub fn native_runtime_hooks_set_time_zone_supplier(supplier: *const c_void) -> UncaughtFailure;
}
