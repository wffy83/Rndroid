// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! PMS's own `TestUtilityService` LocalServices identity.
//!
//! The full PMS owner is composed in two Native stages around User construction. Java allocates
//! `this` before either stage and publishes it under this key after PackageManagerLocal. This
//! allocation is the one stable `this` identity retained by both the early registry entry and
//! the eventual owner; it carries no second Package state or independent authority.

use std::ffi::c_void;
use std::sync::Arc;

/// The PMS object identity used for its process-local TestUtilityService and holdLock tokens.
pub(crate) struct PackageManagerServiceIdentity {
    _private: (),
}

impl PackageManagerServiceIdentity {
    pub(crate) fn new() -> Self {
        Self { _private: () }
    }
}

unsafe extern "C" fn release(context: *mut c_void) {
    drop(Arc::from_raw(
        context.cast::<PackageManagerServiceIdentity>(),
    ));
}

/// Publishes the same PMS identity at the original third local-registration slot.
pub(crate) fn publish(
    identity: &Arc<PackageManagerServiceIdentity>,
) -> Result<(), native_framework::native_test_utility_service_client::DuplicateService> {
    let context = Arc::into_raw(Arc::clone(identity)).cast_mut().cast();
    // The constructor only publishes and obtains this reference. The sole method,
    // verifyHoldLockToken, is not reached until the Package/AMS/WMS holdLock Binder path;
    // it remains an explicit unimplemented operation, not an accepting callback.
    unsafe { native_framework::native_test_utility_service_client::publish_identity(context, release) }
}
