// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Only original JobService/JobParameters API capabilities. State and Binder/Handler live in Frame.
use native_application_abi::{Reference, SharedReference};
use std::ffi::c_void;

/// The SAME original JobParameters, not a Parcel copy or APP-owned model.
#[repr(C)]
#[derive(Clone)]
pub struct JobParametersReference {
    /// Retained SAME Framework parameter allocation.
    pub object: Reference,
    /// Original getJobId on that allocation.
    pub job_id: unsafe extern "C" fn(*const c_void) -> i32,
    /// Transfers one API reference to its original extras object.
    pub extras: unsafe extern "C" fn(*const c_void, *mut Reference),
}

/// Original subclass virtuals over weak inward allocation metadata.
/// Accepted work acquires the actual whole target separately before queue acceptance.
#[repr(C)]
#[derive(Clone)]
pub struct JobServiceVirtualReference {
    /// Weak inward subclass metadata, not a strong enclosing-Application root.
    pub object: SharedReference,
    /// Transfers a whole subclass target only after independent code admission.
    pub acquire_target: unsafe extern "C" fn(*const c_void, *mut SharedReference) -> bool,
    /// Actual subclass onStartJob, returning its original boolean or owned failure.
    pub on_start_job: unsafe extern "C" fn(*const c_void, *const JobParametersReference,
        *mut bool) -> *mut c_void,
    /// Actual subclass onStopJob with the SAME parameter allocation.
    pub on_stop_job: unsafe extern "C" fn(*const c_void, *const JobParametersReference,
        *mut bool) -> *mut c_void,
}

/// Constructor-issued original JobService superclass, with its own lazy engine.
#[repr(C)]
#[derive(Clone)]
pub struct JobServiceReference {
    /// Retained SAME Framework superclass.
    pub object: SharedReference,
    /// Original final onBind; success transfers one NDK Binder strong reference.
    pub on_bind: unsafe extern "C" fn(*const c_void, *mut *mut c_void) -> *mut c_void,
}
