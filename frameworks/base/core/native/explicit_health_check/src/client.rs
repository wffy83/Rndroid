// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless original Framework service client plus the shared-owner construction lease.
#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_explicit_health_check_client;
#[cfg(not(native_framework_libcore))]
extern crate native_remote_callback_client;

#[cfg(not(native_framework_libcore))]
mod wire;
#[cfg(native_framework_libcore)]
use crate::native_explicit_health_check_service::wire;
pub use wire::*;
#[cfg(not(native_framework_libcore))]
pub mod abi;
#[cfg(native_framework_libcore)]
pub use crate::native_explicit_health_check_service::abi;
use binder::unstable_api::{new_spibinder, AIBinder};
use std::{ffi::c_void, ptr::NonNull};
extern "C" {
    fn native_explicit_health_check_service_new(callbacks: *const abi::ServiceCallbacks,
        output: *mut *mut c_void) -> *mut c_void;
    fn native_explicit_health_check_service_binder(service: *mut c_void,
        source: *const native_application_abi::SourceBinding, output: *mut *mut AIBinder) -> *mut c_void;
    fn native_explicit_health_check_service_destroy(service: *mut c_void);
}
pub struct ExplicitHealthCheckService { owner: NonNull<c_void> }
impl ExplicitHealthCheckService {
    /// Constructs the original wrapper and main Handler in the shared Framework owner.
    /// # Safety
    /// The callback table's data is live and its retain/release pair protects every acquired
    /// reference. Callback code remains resident for every Binder/queued-work lease.
    pub unsafe fn new(callbacks: &abi::ServiceCallbacks)
        -> Result<Self, native_handler_runtime::CallbackFailure> {
        let mut output = std::ptr::null_mut();
        let error = native_explicit_health_check_service_new(callbacks, &mut output);
        if !error.is_null() { return Err(native_handler_runtime::CallbackFailure::from_owned_handle(error)); }
        Ok(Self { owner: NonNull::new(output).expect("paired ExplicitHealthCheckService constructor") })
    }
    pub fn on_bind(&self, source: &native_application_abi::SourceBinding)
        -> Result<binder::SpIBinder, native_handler_runtime::CallbackFailure> {
        let mut output = std::ptr::null_mut();
        let error = unsafe { native_explicit_health_check_service_binder(
            self.owner.as_ptr(), source, &mut output) };
        if !error.is_null() {
            return Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(error) });
        }
        Ok(unsafe { new_spibinder(output) }.expect("same ExplicitHealthCheckService wrapper Binder"))
    }
}
impl Drop for ExplicitHealthCheckService {
    fn drop(&mut self) { unsafe { native_explicit_health_check_service_destroy(self.owner.as_ptr()) } }
}
