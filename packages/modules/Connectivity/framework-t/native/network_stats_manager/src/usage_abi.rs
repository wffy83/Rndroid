// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Owner-specific local IUsageCallback / INetworkStatsService projection. These synchronous
//! C-layout tables preserve original Binder identity and avoid copying Rust layout between
//! the Framework manager DSO and Connectivity service image. A null failure is success;
//! non-null failures are one owned native_handler_runtime CallbackFailure handle.
#![allow(missing_docs)]

use std::ffi::c_void;

pub const SERVICE_DESCRIPTOR: &str = "android.net.INetworkStatsService";
pub const CALLBACK_DESCRIPTOR: &str = "android.net.netstats.IUsageCallback";

/// One synchronously borrowed DataUsageRequest. A non-null template is an opaque pointer to
/// the shared Framework NetworkTemplate owner; consumers retain it before storing the request.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RequestRef {
    pub request_id: i32,
    pub template: *const c_void,
    pub threshold_bytes: i64,
}

/// The normalized response contains the generated ID and threshold. The returned request
/// retains the exact input template object rather than constructing a second template.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct NormalizedRequest {
    pub request_id: i32,
    pub threshold_bytes: i64,
}

#[repr(C)]
pub struct LocalStatsService {
    /// Same-platform original local Binder call, preserving calling identity and failure.
    pub note_uid_foreground: unsafe fn(*mut c_void, i32, bool)
        -> Result<(), native_handler_runtime::CallbackFailure>,
    /// `request` and `callback_binder` may be null so original requireNonNull checks execute in
    /// their original order. `package` is UTF-16 nullable; empty and null are distinct.
    /// `output` is written only on success.
    pub register_usage_callback: unsafe extern "C" fn(
        context: *mut c_void,
        package: *const u16,
        package_len: usize,
        request: *const RequestRef,
        callback_binder: *mut c_void,
        output: *mut NormalizedRequest,
    ) -> *mut c_void,
    pub unregister_usage_request: unsafe extern "C" fn(
        context: *mut c_void,
        request: *const RequestRef,
    ) -> *mut c_void,
    /// Original forceUpdate transaction 8 on this same local Service Binder.
    pub force_update: unsafe extern "C" fn(context: *mut c_void) -> *mut c_void,
    /// Original advisePersistThreshold transaction on the same cached Service instance.
    pub advise_persist_threshold: unsafe extern "C" fn(
        context: *mut c_void, threshold_bytes: i64,
    ) -> *mut c_void,
}

#[repr(C)]
pub struct LocalUsageCallback {
    /// The callback is the Framework manager's actual Binder object. The service can invoke
    /// these methods only while its LocalInterface lease is retained. A non-null failure remains
    /// the originating executor/callback error and must not be treated as RemoteException.
    pub on_threshold_reached: unsafe extern "C" fn(
        context: *mut c_void,
        request: RequestRef,
    ) -> *mut c_void,
    pub on_callback_released: unsafe extern "C" fn(
        context: *mut c_void,
        request: RequestRef,
    ) -> *mut c_void,
}

/// One manager-created UsageCallbackWrapper's references back to its caller-owned Executor
/// and UsageCallback. Each registration creates a distinct wrapper and consumes one context;
/// two registrations of the same callback therefore retain two independent Binder lifetimes.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct UsageCallbackOps {
    pub on_threshold: unsafe extern "C" fn(
        context: *mut c_void,
        template: *const c_void,
    ) -> *mut c_void,
    pub on_released: unsafe extern "C" fn(context: *mut c_void),
    pub release: unsafe extern "C" fn(context: *mut c_void),
}
