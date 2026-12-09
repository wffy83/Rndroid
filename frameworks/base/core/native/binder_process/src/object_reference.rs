// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Strong loan of the original NDK Binder for native Object fields.
use binder::{SpIBinder, unstable_api::{AIBinder, AsNative}};
use std::ffi::c_void;

extern "C" {
    fn AIBinder_incStrong(binder: *mut AIBinder);
    fn AIBinder_decStrong(binder: *mut AIBinder);
}

// ABI-INTEROP: AIBinder_incStrong
unsafe extern "C" fn retain(data: *const c_void) {
    unsafe { AIBinder_incStrong(data.cast_mut().cast()) };
}

// ABI-INTEROP: AIBinder_decStrong
unsafe extern "C" fn release(data: *const c_void) {
    unsafe { AIBinder_decStrong(data.cast_mut().cast()) };
}

/// One retained reference to this same original Binder, for the shared Core
/// ArrayList Object slot. The opaque data is the actual AIBinder, not a second
/// object allocation. Its lifetime functions are the existing libbinder_ndk
/// C entrypoints; source/outer-owner retention follows that same native peer.
pub fn object_reference(binder: &SpIBinder) -> native_application_abi::Reference {
    let data = binder.as_native().cast();
    unsafe {
        retain(data);
        native_application_abi::Reference::from_raw_parts(data, retain, release)
    }
}

/// Acquires an independent strong view from this producer's original Binder
/// reference. The source remains retained through acquisition.
/// # Safety
/// `reference` was issued by object_reference for a live nonnull Binder;
/// arbitrary Object references, including IInterface objects, are not valid.
pub unsafe fn binder_from_object_reference(reference: &native_application_abi::Reference) -> SpIBinder {
    (reference.retain_operation())(reference.as_ptr());
    binder::unstable_api::new_spibinder(reference.as_ptr().cast_mut().cast())
        .expect("retained nonnull original Binder reference")
}
