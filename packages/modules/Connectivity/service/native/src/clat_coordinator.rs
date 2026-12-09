// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The constructor-time `Nat464Xlat` → `ClatCoordinator` map opens for the no-service NAI.
//! Each map is nullable after its own caught ErrnoException; the real native BPF map objects
//! and FDs stay live for the lifetime of this coordinator.

use binder::SpIBinder;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
use std::ptr::NonNull;

extern "C" {
    fn native_connectivity_clat_maps_new(
        context: *mut c_void,
        report_wtf: unsafe extern "C" fn(*mut c_void, *const u8, usize) -> *mut c_void,
        failure: *mut *mut c_void,
    ) -> *mut c_void;
    fn native_connectivity_clat_maps_delete(maps: *mut c_void);
}

/// One ClatCoordinator, held by the corresponding Nat464Xlat/NetworkAgentInfo.
#[allow(dead_code)] // The no-service NAI constructor consumes this exact object.
pub struct ClatCoordinator {
    netd: Option<SpIBinder>,
    maps: NonNull<c_void>,
}

// The coordinator is retained by a service shared across Binder/Handler threads. Its BPF map
// operations are performed only on the original ConnectivityService Handler; the opaque maps
// themselves have no Rust aliasing access through this type.
unsafe impl Send for ClatCoordinator {}
unsafe impl Sync for ClatCoordinator {}

impl ClatCoordinator {
    /// Runs the original ingress6, egress4 and cookie-tag getters in order. Map open errors
    /// leave their own field null after reporting; a reporting failure escapes at that getter.
    pub fn new(netd: Option<SpIBinder>) -> Result<Self, CallbackFailure> {
        unsafe extern "C" fn report_wtf(_: *mut c_void, bytes: *const u8, length: usize) -> *mut c_void {
            let message = String::from_utf8_lossy(std::slice::from_raw_parts(bytes, length));
            match native_log_wtf::wtf_message(native_log_wtf::SYSTEM, "ClatCoordinator", &message) {
                Ok(_) => std::ptr::null_mut(),
                Err(error) => error.into_callback_failure().into_owned_handle(),
            }
        }
        let mut failure = std::ptr::null_mut();
        let maps = unsafe {
            native_connectivity_clat_maps_new(std::ptr::null_mut(), report_wtf, &mut failure)
        };
        if !failure.is_null() {
            return Err(unsafe { CallbackFailure::from_owned_handle(failure) });
        }
        let maps = NonNull::new(maps)
            .ok_or_else(|| CallbackFailure::new(std::io::Error::from_raw_os_error(12)))?;
        Ok(Self { netd, maps })
    }
}

impl Drop for ClatCoordinator {
    fn drop(&mut self) {
        unsafe { native_connectivity_clat_maps_delete(self.maps.as_ptr()) };
    }
}
