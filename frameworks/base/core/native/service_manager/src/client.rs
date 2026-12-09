// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/ServiceManager.java
//   Copyright (C) 2007 The Android Open Source Project
// frameworks/base/core/jni/android_os_ServiceManager.cpp
//   Copyright (C) 2020 The Android Open Source Project

//! Stateless clients of the single Framework ServiceManager owner, not NDK's bool-only shim.
//!
//! `core/jni/android_os_ServiceManager.cpp` has one native method, waitForServiceNative.
//! Its UTF-16 copy and wait are supplied by the original libbinder owner through wait.cpp;
//! Java String/IBinder conversion and RegisterMethodsOrDie retire with the VM. The Native
//! return owns the same real Binder, with the existing BinderProxy owner retaining identity.
mod abi;

#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
use abi::{DeclarationResult, LookupResult, StatusResult, StatusView};
use binder::unstable_api::{new_spibinder, AIBinder, AsNative};
use binder::SpIBinder;
pub use native_binder_failure_sdk::BinderFailure;
use std::ffi::c_void;
use native_handler_failure_client::CallbackFailure;
mod types;
pub use types::{GetServiceError, ServiceNotFoundException,
    DUMP_FLAG_PRIORITY_CRITICAL, DUMP_FLAG_PRIORITY_DEFAULT, DUMP_FLAG_PRIORITY_HIGH,
    DUMP_FLAG_PRIORITY_NORMAL, DUMP_FLAG_PROTO};

extern "C" {
    fn native_framework_service_manager_get_service_original(name: *const u8,
        length: usize, output: *mut *mut AIBinder) -> *mut c_void;
    fn native_framework_service_manager_add_service(name: *const u8, length: usize,
        service: *mut AIBinder, allow_isolated: bool, dump_priority: i32,
        callback: StatusResult, context: *mut c_void);
    fn native_service_manager_wait(name: *const u16, length: usize) -> *mut AIBinder;
    fn native_framework_service_manager_get_service_result(
        name: *const u8, length: usize, callback: LookupResult, context: *mut c_void);
    fn native_framework_service_manager_is_declared(
        name: *const u8,
        length: usize,
        callback: DeclarationResult,
        context: *mut c_void,
    );
}

/// Original same shared getService cache and Remote-only catch, preserving the
/// exact unchecked failure instead of rebuilding it from legacy status fields.
pub fn get_service_original(name: &str)
    -> Result<Option<SpIBinder>, native_handler_failure_client::CallbackFailure> {
    let mut raw = std::mem::MaybeUninit::<*mut AIBinder>::uninit();
    let failure = unsafe { native_framework_service_manager_get_service_original(
        name.as_ptr(), name.len(), raw.as_mut_ptr()) };
    if failure.is_null() { Ok(unsafe { new_spibinder(raw.assume_init()) }) }
    else { Err(unsafe {
        native_handler_failure_client::CallbackFailure::from_owned_handle(failure)
    }) }
}

/// ServiceManager's two-argument overload, not the NDK default registration policy.
pub fn add_service(name: &str, service: SpIBinder) -> Result<(), BinderFailure> {
    add_service_with_options(name, service, false, DUMP_FLAG_PRIORITY_DEFAULT)
}

/// Calls the one Framework owner with the original options and catch boundary. A successful
/// return also includes a caught RemoteException; it is not a service-readiness assertion.
pub fn add_service_with_options(name: &str, mut service: SpIBinder,
    allow_isolated: bool, dump_priority: i32) -> Result<(), BinderFailure> {
    unsafe extern "C" fn receive(context: *mut c_void, status: *const StatusView) {
        let result = if (*status).exception_code == 0 { Ok(()) }
            else { Err((*status).failure()) };
        *context.cast::<Option<Result<(), BinderFailure>>>() = Some(result);
    }
    let mut result: Option<Result<(), BinderFailure>> = None;
    unsafe {
        native_framework_service_manager_add_service(name.as_ptr(), name.len(),
            service.as_native_mut(), allow_isolated, dump_priority, receive,
            (&mut result as *mut Option<Result<(), BinderFailure>>).cast());
    }
    result.expect("synchronous ServiceManager publication result")
}

/// Original waitForServiceNative followed by ServiceManager.waitForService's allowBlocking.
/// A null name is the original NullPointerException; permission or fatal waiter failure is
/// a genuine null Binder. The caller's Binder identity and thread remain unchanged. This
/// bypasses the Framework bootstrap cache/statistics, as the original JNI did.
///
/// The name is borrowed only for this call and copied by C++ before waiting. The unchanged
/// libbinder waiter owns its callback/returned Binder until its RAII unregister boundary;
/// the returned SpIBinder adopts one transferred strong reference, released on its last Drop.
pub fn wait_for_service(name: Option<&[u16]>)
    -> Result<Option<SpIBinder>, native_handler_failure_client::CallbackFailure> {
    let name = name.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    Ok(wait_for_service_nonnull(name))
}

fn wait_for_service_nonnull(name: &[u16]) -> Option<SpIBinder> {
    let service = unsafe { new_spibinder(native_service_manager_wait(name.as_ptr(), name.len())) };
    if let Some(service) = &service { native_framework_binder_client::allow_blocking(service); }
    service
}

/// Original waitForDeclaredService: preserve isDeclared's exception/catch boundary and only
/// enter the native waiter for a declared service. No owner-local cache or polling loop.
pub fn wait_for_declared_service(name: &str) -> Result<Option<SpIBinder>, BinderFailure> {
    if !is_declared(name)? { return Ok(None); }
    let name: Vec<u16> = name.encode_utf16().collect();
    Ok(wait_for_service_nonnull(&name))
}

/// Original nonblocking ServiceManager.getService. The shared Framework owner retains its
/// cache, proxy, timing and RemoteException catch; non-remote errors do not become absence.
pub fn get_service(name: &str) -> Result<Option<SpIBinder>, BinderFailure> {
    unsafe extern "C" fn receive(context: *mut c_void, status: *const StatusView, raw: *mut AIBinder) {
        let service = new_spibinder(raw); // Adopt the transferred reference even on a bad reply.
        let result = if (*status).exception_code == 0 { Ok(service) }
            else { Err((*status).failure()) };
        *context.cast::<Option<Result<Option<SpIBinder>, BinderFailure>>>() = Some(result);
    }
    let mut result: Option<Result<Option<SpIBinder>, BinderFailure>> = None;
    unsafe {
        native_framework_service_manager_get_service_result(name.as_ptr(), name.len(), receive,
            (&mut result as *mut Option<Result<Option<SpIBinder>, BinderFailure>>).cast());
    }
    result.expect("synchronous ServiceManager lookup result")
}

/// Original ServiceManager.getServiceOrThrow: perform the same shared getService first,
/// then construct ServiceNotFoundException only for its actual null result.
pub fn get_service_or_throw(name: &str) -> Result<SpIBinder, GetServiceError> {
    match get_service(name).map_err(GetServiceError::Lookup)? {
        Some(service) => Ok(service),
        None => Err(GetServiceError::NotFound(ServiceNotFoundException::new(name))),
    }
}

/// Original ServiceManager.isDeclared, preserving non-remote exceptions. Names are length-
/// delimited so an embedded NUL reaches the original authority instead of being rejected here.
pub fn is_declared(name: &str) -> Result<bool, BinderFailure> {
    unsafe extern "C" fn receive(context: *mut c_void, status: *const StatusView, declared: bool) {
        let status = &*status;
        let result = if status.exception_code == 0 {
            Ok(declared)
        } else {
            Err(status.failure())
        };
        *context.cast::<Option<Result<bool, BinderFailure>>>() = Some(result);
    }
    let mut result = None;
    unsafe {
        native_framework_service_manager_is_declared(
            name.as_ptr(),
            name.len(),
            receive,
            (&mut result as *mut Option<Result<bool, BinderFailure>>).cast(),
        );
    }
    result.expect("synchronous ServiceManager result callback")
}
