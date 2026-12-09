// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/KeyguardManager.java
// Copyright (C) 2007 The Android Open Source Project

//! KeyguardManager's constructor, not Window/Trust/Notification service authority.
mod abi;
#[cfg(native_framework_libcore)]
use crate::native_framework_service_manager;
#[cfg(not(native_framework_libcore))]
use native_framework_service_manager_client as native_framework_service_manager;
use binder::SpIBinder;
use native_application_abi::Reference;
use native_context_abi::StatusRef;
use crate::native_lock_pattern_utils_constructor::LockPatternUtils;
use crate::native_window_manager_global;
use crate::native_window_manager_global_client::Error;
use std::{ffi::c_void, sync::Arc};
use native_handler_runtime::CallbackFailure;

struct KeyguardManager {
    _context: Reference,
    _lock_pattern_utils: LockPatternUtils,
    _window: Option<Arc<native_window_manager_global::Service>>,
    _activity: Option<SpIBinder>,
    _trust: SpIBinder,
    _notification: SpIBinder,
    // The original empty listener map and unpublished callback never register, transact,
    // schedule or escape in this constructor. Listener operations are not exposed by this
    // surface; no empty callback is published as an implemented listener.
}
enum Failure { Call(Error), Original(native_handler_runtime::CallbackFailure), Missing(u8) }
impl From<binder::Status> for Failure {
    fn from(error: binder::Status) -> Self { Self::Call(Error::Binder(error)) }
}
fn required(name: &str, missing: u8) -> Result<SpIBinder, Failure> {
    native_framework_service_manager::get_service(name).map_err(|error|
        binder::Status::from_ndk_fields(error.exception_code, error.transaction_error,
            error.service_specific_error, Some(&error.message), None))?
        .ok_or(Failure::Missing(missing))
}
fn construct(context: &Reference) -> Result<KeyguardManager, Failure> {
    let context = context.clone();
    let lock_pattern_utils = LockPatternUtils::new(&context).map_err(Failure::Original)?;
    let window = native_window_manager_global::get_window_manager_service_platform()
        .map_err(Failure::Call)?;
    let activity = crate::native_activity_manager_framework_client::get_service()?;
    let trust = required("trust", 1)?;
    let notification = required("notification", 2)?;
    Ok(KeyguardManager { _context: context, _lock_pattern_utils: lock_pattern_utils,
        _window: window, _activity: activity, _trust: trust, _notification: notification })
}

/// Original KeyguardManager per-user query on its acquired ITrustManager.
pub fn is_device_locked(reference: &Reference, user: i32, display: i32)
    -> Result<bool, CallbackFailure> {
    if !reference.has_class(REFERENCE_CLASS.identity()) {
        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
            "KeyguardManager query has a different receiver")));
    }
    let manager = unsafe { &*reference.as_ptr().cast::<KeyguardManager>() };
    use native_binder_failure_sdk as wire;
    use native_binder_failure_sdk::BinderTransactionFailure;
    let result: Result<bool, BinderTransactionFailure> = (|| {
        let descriptor: Vec<_> = "android.app.trust.ITrustManager".encode_utf16().collect();
        let reply = wire::transact_with_descriptor(&manager._trust, &descriptor,
            binder::binder_impl::FIRST_CALL_TRANSACTION + 9, 0, true, |mut parcel| {
                wire::write_int(&mut parcel, user)?;
                wire::write_int(&mut parcel, display)
            })?;
        let parcel = reply.parcel.as_ref().ok_or_else(|| BinderTransactionFailure {
            remote_exception: false,
            failure: CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
                "ITrustManager.isDeviceLocked has no synchronous reply")),
        })?.borrowed_ref();
        wire::read_exception(parcel)?;
        Ok(native_binder_death::proxy::read_int(parcel) != 0)
    })();
    match result {
        Ok(locked) => Ok(locked),
        Err(error) if error.remote_exception => Ok(false),
        Err(error) => Err(error.failure),
    }
}
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<KeyguardManager>());
}
unsafe extern "C" fn release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<KeyguardManager>()));
}
/// # Safety
/// Borrowed actual ContextImpl reference and synchronous sink; original failures transfer
/// ownership, StatusRef and the success reference are borrowed only until the sink returns.
#[no_mangle]
pub unsafe extern "C" fn native_keyguard_manager_new(context: *const Reference,
    complete: abi::Complete, output: *mut c_void) {
    let null = std::ptr::null();
    match construct(&*context) {
        Ok(owner) => {
            let reference = unsafe { Reference::from_class_parts(Arc::into_raw(Arc::new(owner)).cast(), retain, release, REFERENCE_CLASS.identity()) };
            complete(output, StatusRef::OK, std::ptr::null_mut(), 0, &reference);
        }
        Err(Failure::Missing(service)) => complete(output, StatusRef::OK, std::ptr::null_mut(), service, null),
        Err(Failure::Call(Error::Binder(error))) =>
            complete(output, StatusRef::borrow(&error), std::ptr::null_mut(), 0, null),
        Err(Failure::Call(Error::Animation(error))) =>
            complete(output, StatusRef::OK, error.into_owned_handle(), 0, null),
        Err(Failure::Original(error)) =>
            complete(output, StatusRef::OK, error.into_owned_handle(), 0, null),
    }
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
