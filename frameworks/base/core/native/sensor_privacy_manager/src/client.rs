// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/hardware/SensorPrivacyManager.java
// Copyright (C) 2018 The Android Open Source Project

//! Stateless Context-side handle for SensorPrivacyManager's shared process singleton.
use native_application_abi::SharedReference;
use native_binder_death::BinderFailure;
use std::ffi::c_void;

extern "C" {
    fn native_sensor_privacy_manager_get_instance(context: *const SharedReference, output: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, SharedReference),
        failure: unsafe extern "C" fn(*mut c_void, i32, i32, i32, i32, *const u8, usize));
}

/// Original getServiceOrThrow failure remains distinct from a ServiceManager bridge error.
#[derive(Debug)]
pub enum Error {
    /// IllegalStateException wrapping ServiceNotFoundException("sensor_privacy").
    MissingService,
    /// Non-RemoteException failure from the shared Framework ServiceManager owner.
    ServiceManager(BinderFailure),
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingService => write!(f, "No service published for: sensor_privacy"),
            Self::ServiceManager(error) => std::fmt::Display::fmt(error, f),
        }
    }
}
impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self { Self::MissingService => None, Self::ServiceManager(error) => Some(error) }
    }
}

/// Same process-wide manager instance. Its first Context and Binder live in the shared owner.
#[derive(Clone)]
pub struct SensorPrivacyManager { _owner: SharedReference }

unsafe extern "C" fn receive(output: *mut c_void, owner: SharedReference) {
    *output.cast::<Option<Result<SensorPrivacyManager, Error>>>() =
        Some(Ok(SensorPrivacyManager { _owner: owner }));
}
unsafe extern "C" fn failure(output: *mut c_void, kind: i32, exception_code: i32,
    transaction_error: i32, service_specific_error: i32, message: *const u8, length: usize) {
    let error = if kind == 1 { Error::MissingService } else {
        let bytes = if length == 0 { &[] } else { std::slice::from_raw_parts(message, length) };
        Error::ServiceManager(BinderFailure { exception_code, transaction_error,
            service_specific_error, message: String::from_utf8_lossy(bytes).into_owned() })
    };
    *output.cast::<Option<Result<SensorPrivacyManager, Error>>>() = Some(Err(error));
}

impl SensorPrivacyManager {
    /// Java getInstance retains the first ContextImpl; later Context fetchers get this same
    /// object without a fresh Binder lookup, even when their own cache entries are empty.
    pub fn get_instance(context: &SharedReference) -> Result<Self, Error> {
        let mut result = None;
        unsafe { native_sensor_privacy_manager_get_instance(context,
            (&mut result as *mut Option<Result<Self, Error>>).cast(), receive, failure); }
        result.expect("synchronous SensorPrivacyManager.getInstance result")
    }
}
