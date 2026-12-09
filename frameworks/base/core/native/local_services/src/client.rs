// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Stateless LocalServices add/get client. Only opaque references and owner-specific C tables
//! cross the shared registry boundary; service authority and state remain in their original owner.
mod abi;
use abi::{Release, View};
use std::ffi::c_void;

extern "C" {
    fn native_local_services_add(
        name: *const u8,
        length: usize,
        context: *mut c_void,
        table: *const c_void,
        release: Release,
    ) -> i32;
    fn native_local_services_get(name: *const u8, length: usize) -> View;
    fn native_local_services_release(lease: *const c_void);
}

/// Original IllegalStateException raised by adding an already registered interface.
#[derive(Debug, Eq, PartialEq)]
pub struct DuplicateService;
impl std::fmt::Display for DuplicateService {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Overriding service registration")
    }
}
impl std::error::Error for DuplicateService {}

/// Registers an original LocalService; consumes context on success and rejection.
/// # Safety
/// The name uniquely identifies the original Android interface. Its context/table are thread-safe
/// and remain valid until release. The providing image remains loaded, invokes no Rust ABI across
/// images, and releases context without unwinding. Callers retain their own reference separately.
pub unsafe fn add_service(
    name: &str,
    context: *mut c_void,
    table: *const c_void,
    release: Release,
) -> Result<(), DuplicateService> {
    if native_local_services_add(name.as_ptr(), name.len(), context, table, release) == 0 {
        Ok(())
    } else {
        Err(DuplicateService)
    }
}

/// An acquired LocalService reference; it carries neither a new registry nor a service replica.
pub struct LocalService(View);
unsafe impl Send for LocalService {}
unsafe impl Sync for LocalService {}
impl LocalService {
    /// Original getService: absence is nullable, not an unavailable-owner failure or fallback.
    pub fn get(name: &str) -> Option<Self> {
        let view = unsafe { native_local_services_get(name.as_ptr(), name.len()) };
        if view.lease.is_null() {
            None
        } else {
            Some(Self(view))
        }
    }

    /// Opaque service reference, borrowed for this acquired reference's lifetime.
    pub fn context(&self) -> *mut c_void {
        self.0.context
    }

    /// Borrows the original owner's interface table, not a Rust trait object.
    /// # Safety
    /// T must be the exact repr(C) table registered under this original interface's key. Foreign
    /// context may only be passed to its own table, never cast to another image's Rust object.
    pub unsafe fn table<T>(&self) -> &T {
        &*self.0.table.cast::<T>()
    }
}
impl Drop for LocalService {
    fn drop(&mut self) {
        unsafe { native_local_services_release(self.0.lease) };
    }
}
