// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/util/ProviderAccessStats.java
//   Copyright (C) 2018 The Android Open Source Project

//! Pure SDK of the original per-Provider Framework statistics object.
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
extern "C" {
    fn native_provider_access_stats_sdk_new(output: *mut SharedReference) -> *mut c_void;
    fn native_provider_access_stats_sdk_query(value: *const Reference, uid: i32) -> *mut c_void;
    fn native_provider_access_stats_sdk_update(value: *const Reference, uid: i32, batch: bool) -> *mut c_void;
    fn native_provider_access_stats_sdk_insert(value: *const Reference, uid: i32, batch: bool) -> *mut c_void;
    fn native_provider_access_stats_sdk_finish(value: *const Reference, uid: i32) -> *mut c_void;
}
fn checked(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
/// Retained same Framework allocation; cloning does not copy statistics/timing state.
/// - 0 / external loan / same provider-owned Framework counters and timing / final SDK holder.
#[derive(Clone)]
pub struct ProviderAccessStats(SharedReference);
impl ProviderAccessStats {
    /// Original default constructor.
    pub fn new() -> Result<Self, CallbackFailure> {
        let mut value = std::mem::MaybeUninit::uninit();
        checked(unsafe { native_provider_access_stats_sdk_new(value.as_mut_ptr()) })?;
        Ok(Self(unsafe { value.assume_init() }))
    }
    /// Same original incrementQueryStats.
    pub fn increment_query(&self, uid: i32) -> Result<(), CallbackFailure> {
        checked(unsafe { native_provider_access_stats_sdk_query(self.0.as_reference(), uid) })
    }
    /// Same original incrementUpdateStats and inBatch selection.
    pub fn increment_update(&self, uid: i32, batch: bool) -> Result<(), CallbackFailure> {
        checked(unsafe { native_provider_access_stats_sdk_update(self.0.as_reference(), uid, batch) })
    }
    /// Original incrementInsertStats, even when the original caller is delete().
    pub fn increment_insert(&self, uid: i32, batch: bool) -> Result<(), CallbackFailure> {
        checked(unsafe { native_provider_access_stats_sdk_insert(self.0.as_reference(), uid, batch) })
    }
    /// Same original finishOperation, after the caller restores Binder identity.
    pub fn finish(&self, uid: i32) -> Result<(), CallbackFailure> {
        checked(unsafe { native_provider_access_stats_sdk_finish(self.0.as_reference(), uid) })
    }
}
