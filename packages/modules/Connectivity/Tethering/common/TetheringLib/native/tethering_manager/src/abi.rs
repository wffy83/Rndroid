// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Typed Android API callback projections; no manager, queue or Binder observer state here.
use native_application_abi::{ErrorReceiver, Reference, SharedReference};
use std::ffi::c_void;
/// Same Context's reached getOpPackageName API projection.
pub type PackageName = unsafe extern "C" fn(*const c_void, *mut c_void, ErrorReceiver) -> *mut c_void;
/// Original Supplier result borrows its Binder during this synchronous completion.
pub type BinderResult = unsafe extern "C" fn(*mut c_void, *mut binder::unstable_api::AIBinder, *mut c_void);
/// The original retained Supplier<IBinder>, not a replacement service cache.
#[repr(C)]
#[derive(Clone)]
pub struct Supplier {
    /// Caller-owned supplier lifetime and identity.
    pub object: SharedReference,
    /// Original get(), returning a nullable Binder or one owned CallbackFailure.
    pub get: unsafe extern "C" fn(*const c_void, BinderResult, *mut c_void),
}
/// Original callback object and its reached override.
#[repr(C)]
#[derive(Clone)]
pub struct Callback {
    /// Same callback identity retained by registration and queued Binder work.
    pub object: SharedReference,
    /// Returns null success or one owned CallbackFailure.
    pub upstream: unsafe extern "C" fn(*const c_void, bool, i32) -> *mut c_void,
}
/// One original executor Runnable, consumed exactly once or released unexecuted.
#[repr(C)]
pub struct Work {
    /// Original owner allocated task lifetime.
    pub object: SharedReference,
    /// Runs the original task; null success or one owned failure.
    pub run: unsafe extern "C" fn(*const c_void) -> *mut c_void,
}
/// Original Executor.execute projection.
#[repr(C)]
#[derive(Clone)]
pub struct Executor {
    /// Client-local executor override and lifetime.
    pub object: SharedReference,
    /// Takes the work lease whether accepted, rejected or thrown.
    pub execute: unsafe extern "C" fn(*const c_void, Work) -> *mut c_void,
}
/// Returns an optional original manager reference and one owned escaping failure.
pub type Created = unsafe extern "C" fn(*mut c_void, *const Reference, *mut c_void);
/// Original callback method error and actual typed catch membership.
pub type Complete = unsafe extern "C" fn(*mut c_void, *mut c_void, bool);

