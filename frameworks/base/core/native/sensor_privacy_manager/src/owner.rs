// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/hardware/SensorPrivacyManager.java
// Copyright (C) 2018 The Android Open Source Project

//! Original SensorPrivacyManager.getInstance(Context) singleton construction only.
//! The Binder methods are admitted with their actual consumers, not represented by a
//! second C++ manager or a service-local state cache.
#[cfg(native_framework_libcore)]
use crate::native_framework_service_manager;
#[cfg(not(native_framework_libcore))]
use native_framework_service_manager_client as native_framework_service_manager;
use native_application_abi::{Reference, SharedReference};
use std::{ffi::c_void, sync::{Arc, Mutex}};

struct SensorPrivacyManager {
    // Java's first constructor Context and ISensorPrivacyManager Binder are strong fields.
    _context: SharedReference,
    _service: binder::SpIBinder,
}

static INSTANCE: Mutex<Option<Arc<SensorPrivacyManager>>> = Mutex::new(None);

unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<SensorPrivacyManager>());
}
unsafe extern "C" fn release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<SensorPrivacyManager>()));
}

type Receive = unsafe extern "C" fn(*mut c_void, SharedReference);
type Failure = unsafe extern "C" fn(*mut c_void, i32, i32, i32, i32, *const u8, usize);

/// Same sInstanceLock around lookup, construction and publication. A failed lookup does not
/// cache null, so a later Context can become the first retained constructor Context.
/// Error kind 1 is getServiceOrThrow's ServiceNotFoundException, wrapped by the manager in
/// IllegalStateException; kind 2 retains the original Framework ServiceManager failure.
/// # Safety
/// `context` is an owned ContextImpl reference valid for this synchronous call. Callbacks
/// consume an owned manager reference before return and remain loaded for the call duration.
#[no_mangle]
pub unsafe extern "C" fn native_sensor_privacy_manager_get_instance(context: *const SharedReference,
    output: *mut c_void, receive: Receive, failure: Failure) {
    let mut instance = INSTANCE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let manager = if let Some(manager) = instance.as_ref() { manager.clone() } else {
        let service = match native_framework_service_manager::get_service("sensor_privacy") {
            Ok(Some(service)) => service,
            Ok(None) => {
                let message = b"No service published for: sensor_privacy";
                failure(output, 1, 0, 0, 0, message.as_ptr(), message.len());
                return;
            }
            Err(error) => {
                failure(output, 2, error.exception_code, error.transaction_error,
                    error.service_specific_error, error.message.as_ptr(), error.message.len());
                return;
            }
        };
        let manager = Arc::new(SensorPrivacyManager { _context: (*context).clone(),
            _service: service });
        *instance = Some(manager.clone());
        manager
    };
    receive(output, unsafe { SharedReference::from_owned(Reference::from_raw_parts(
        Arc::into_raw(manager).cast(), retain, release,
    )) });
}
