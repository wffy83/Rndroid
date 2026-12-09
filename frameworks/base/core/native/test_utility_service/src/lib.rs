// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Narrow process-local `TestUtilityService` reference, not a second Package authority.

#[cfg(native_framework_libcore)]
use crate::native_local_services;
#[cfg(not(native_framework_libcore))]
use native_local_services_client as native_local_services;
use native_local_services::LocalService;
pub use native_local_services::DuplicateService;
use std::ffi::c_void;
use std::sync::Arc;

const NAME: &str = "android.content.pm.TestUtilityService";

/// Acquired lease on the original PackageManagerService identity.
#[derive(Clone)]
pub struct TestUtilityService {
    // The lease keeps the original PMS identity alive, including after constructor failure.
    #[allow(dead_code)]
    lease: Arc<LocalService>,
}

impl TestUtilityService {
    /// Original nullable `LocalServices.getService(TestUtilityService.class)`.
    pub fn get() -> Option<Self> {
        LocalService::get(NAME).map(|lease| Self { lease: Arc::new(lease) })
    }
}

/// Registers PMS's already allocated `this` identity at its original constructor slot.
///
/// # Safety
/// `context` owns exactly one strong reference to PMS's stable identity. `release` must consume
/// it once without unwinding, including duplicate registration. The provider image remains
/// loaded while LocalServices or any acquired lease retains it.
pub unsafe fn publish_identity(
    context: *mut c_void,
    release: unsafe extern "C" fn(*mut c_void),
) -> Result<(), DuplicateService> {
    // verifyHoldLockToken is not reached by construction. No callable table is installed until
    // its debuggable/Binder-identity validation path is implemented by the PMS owner.
    native_local_services::add_service(NAME, context, std::ptr::null(), release)
}
