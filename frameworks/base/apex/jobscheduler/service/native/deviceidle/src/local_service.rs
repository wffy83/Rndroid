// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original DeviceIdleController.onStart LocalServices publication, on the same authority.
use crate::native_device_idle::{NativeDeviceIdleLocalService, NativeDeviceIdleVerificationAllowlistLocalService,
    TemporaryAllowlistRequest};
use crate::native_device_idle::system_server::NativeDeviceIdlePowerAllowlistLocalService;
use crate::native_device_idle::verification_allowlist::NativeDeviceIdleVerificationPowerAllowlistLocalService;
use crate::native_device_idle::published_array::PublishedAppIdArray;
use crate::native_device_idle_internal_client::{AppIdArrayCallback, AppIdArrayLease, AppIdItems,
    DeviceIdleInternalTable, TempAllowlistRequest, BoolCallback,
    PowerAllowlistInternalTable, StatusCallback, StatusRef,
    TempAllowlistListenerHandle};
use std::ffi::c_void;
use std::sync::Arc;

enum Owner {
    /// Retained only for the explicit core-recovery diagnostic profile.
    Staged(NativeDeviceIdleVerificationAllowlistLocalService),
    /// The one full DeviceIdle authority used by the normal product.
    Full(NativeDeviceIdleLocalService),
}

fn status(error: crate::native_device_idle::DeviceIdleError) -> binder::Status {
    match error.downcast::<binder::Status>() {
        Ok(status) => *status,
        // Existing consumer boundary retained, not claimed as complete Throwable transport.
        Err(error) => binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE,
            Some(&error.to_string())),
    }
}

fn local_error(message: &str) -> binder::Status {
    binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE, Some(message))
}

unsafe extern "C" fn add_temp(context: *mut c_void, request: *const TempAllowlistRequest,
    callback: StatusCallback, output: *mut c_void) {
    let owner = &*context.cast::<Owner>();
    let request = &*request;
    // Only the stateless Native client creates these borrowed UTF-8 views.
    let text = |ptr, len| std::str::from_utf8_unchecked(std::slice::from_raw_parts(ptr, len));
    let request = TemporaryAllowlistRequest {
        calling_uid: request.calling_uid,
        package_name: text(request.package, request.package_len).to_owned(),
        duration_millis: request.duration, user_id: request.user, sync: request.sync,
        reason_code: request.reason_code,
        reason: if request.reason.is_null() { None }
            else { Some(text(request.reason, request.reason_len).to_owned()) },
        temp_allowlist_type: request.allowlist_type,
    };
    let result = match owner {
        Owner::Staged(service) => service.add_power_save_temp_allowlist_app(request),
        Owner::Full(service) => service.add_power_save_temp_allowlist_app(request),
    }.map(|_| ()).map_err(status);
    match result { Ok(()) => callback(output, StatusRef::OK),
        Err(status) => callback(output, StatusRef::borrow(&status)) }
}
unsafe extern "C" fn release(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<Owner>()));
}
unsafe extern "C" fn is_app_on_whitelist(context: *mut c_void, app_id: i32,
    callback: BoolCallback, output: *mut c_void) {
    let owner = &*context.cast::<Owner>();
    let result = match owner {
        Owner::Staged(service) => service.is_app_on_whitelist(app_id),
        Owner::Full(service) => service.is_app_on_whitelist(app_id),
    };
    match result {
        Ok(value) => callback(output, StatusRef::OK, value),
        Err(message) => {
            let status = local_error(&message);
            callback(output, StatusRef::borrow(&status), false);
        }
    }
}
unsafe extern "C" fn set_alarms_active(context: *mut c_void, active: bool,
    callback: StatusCallback, output: *mut c_void) {
    let owner = &*context.cast::<Owner>();
    let result = match owner {
        Owner::Full(service) => service.set_alarms_active(active).map_err(|message| local_error(&message)),
        Owner::Staged(service) => service.set_alarms_active(active)
            .map_err(native_binder_death::failure::callback_failure_to_status),
    };
    match result {
        Ok(()) => callback(output, StatusRef::OK),
        Err(status) => {
            callback(output, StatusRef::borrow(&status));
        }
    }
}
unsafe extern "C" fn retain_array(context: *const c_void) {
    Arc::increment_strong_count(context.cast::<PublishedAppIdArray>());
}
unsafe extern "C" fn set_jobs_active(context: *mut c_void, active: bool,
    callback: StatusCallback, output: *mut c_void) {
    let result = match &*context.cast::<Owner>() {
        Owner::Full(service) => service.set_jobs_active(active).map_err(|message| local_error(&message)),
        Owner::Staged(service) => service.set_jobs_active(active)
            .map_err(native_binder_death::failure::callback_failure_to_status),
    };
    match result {
        Ok(()) => callback(output, StatusRef::OK),
        Err(status) => callback(output, StatusRef::borrow(&status)),
    }
}
unsafe extern "C" fn release_array(context: *const c_void) {
    Arc::decrement_strong_count(context.cast::<PublishedAppIdArray>());
}
unsafe extern "C" fn array_contains_sorted(context: *const c_void, app_id: i32) -> bool {
    (*context.cast::<PublishedAppIdArray>()).contains_sorted(app_id)
}
unsafe extern "C" fn array_contains(context: *const c_void, app_id: i32) -> bool {
    (*context.cast::<PublishedAppIdArray>()).contains(app_id)
}
unsafe extern "C" fn array_copy(context: *const c_void, items: AppIdItems,
    output: *mut c_void) {
    let ids = (*context.cast::<PublishedAppIdArray>()).snapshot();
    items(output, ids.as_ptr(), ids.len());
}
fn app_id_array_lease(array: Arc<PublishedAppIdArray>) -> AppIdArrayLease {
    // One owner Arc is transferred into this C lease. The client clones it synchronously
    // before the callback returns; every later clone/read/release stays on the producer side.
    unsafe { AppIdArrayLease::from_owner(Arc::into_raw(array).cast(), retain_array,
        release_array, array_contains_sorted, array_contains, array_copy) }
}
unsafe extern "C" fn get_user_app_ids(context: *mut c_void,
    callback: AppIdArrayCallback, output: *mut c_void) {
    let owner = &*context.cast::<Owner>();
    let result = match owner {
        Owner::Staged(service) => service.user_app_id_array(),
        Owner::Full(service) => service.user_app_id_array(),
    };
    match result {
        Ok(array) => {
            let lease = app_id_array_lease(array);
            callback(output, StatusRef::OK, &lease);
        }
        Err(message) => {
            let status = local_error(&message);
            callback(output, StatusRef::borrow(&status), std::ptr::null());
        }
    }
}
unsafe extern "C" fn get_temp_app_ids(context: *mut c_void,
    callback: AppIdArrayCallback, output: *mut c_void) {
    let owner = &*context.cast::<Owner>();
    let result = match owner {
        Owner::Staged(service) => service.temporary_app_id_array(),
        Owner::Full(service) => service.temporary_app_id_array(),
    };
    match result {
        Ok(array) => {
            let lease = app_id_array_lease(array);
            callback(output, StatusRef::OK, &lease);
        }
        Err(message) => {
            let status = local_error(&message);
            callback(output, StatusRef::borrow(&status), std::ptr::null());
        }
    }
}
static TABLE: DeviceIdleInternalTable = DeviceIdleInternalTable {
    add_temp, is_app_on_whitelist, set_alarms_active,
    get_power_save_whitelist_user_app_ids: get_user_app_ids,
    get_power_save_temp_whitelist_app_ids: get_temp_app_ids,
    set_jobs_active,
};
pub(in crate::native_device_idle) fn publish(service: NativeDeviceIdleVerificationAllowlistLocalService)
    -> Result<(), crate::native_device_idle_internal_client::DuplicateService> {
    unsafe { crate::native_device_idle_internal_client::publish(
        Box::into_raw(Box::new(Owner::Staged(service))).cast(), &TABLE, release) }
}

pub(in crate::native_device_idle) fn publish_full(service: NativeDeviceIdleLocalService)
    -> Result<(), crate::native_device_idle_internal_client::DuplicateService> {
    unsafe { crate::native_device_idle_internal_client::publish(
        Box::into_raw(Box::new(Owner::Full(service))).cast(), &TABLE, release) }
}

unsafe extern "C" fn register_power_listener(context: *mut c_void,
    listener: *const TempAllowlistListenerHandle, callback: StatusCallback, output: *mut c_void) {
    let service = &*context.cast::<PowerOwner>();
    let result = match service {
        PowerOwner::Staged(owner) => owner.register(&*listener),
        PowerOwner::Full(owner) => owner.register(&*listener),
    };
    match result {
        Ok(()) => callback(output, StatusRef::OK),
        Err(message) => {
            let status = local_error(&message);
            callback(output, StatusRef::borrow(&status));
        }
    }
}

unsafe extern "C" fn unregister_power_listener(context: *mut c_void,
    listener: *const TempAllowlistListenerHandle, callback: StatusCallback, output: *mut c_void) {
    let service = &*context.cast::<PowerOwner>();
    let result = match service {
        PowerOwner::Staged(owner) => owner.unregister(&*listener),
        PowerOwner::Full(owner) => owner.unregister(&*listener),
    };
    match result {
        Ok(()) => callback(output, StatusRef::OK),
        Err(message) => {
            let status = local_error(&message);
            callback(output, StatusRef::borrow(&status));
        }
    }
}

unsafe extern "C" fn release_power(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<PowerOwner>()));
}

enum PowerOwner {
    Staged(NativeDeviceIdleVerificationPowerAllowlistLocalService),
    Full(NativeDeviceIdlePowerAllowlistLocalService),
}

static POWER_TABLE: PowerAllowlistInternalTable = PowerAllowlistInternalTable {
    register: register_power_listener,
    unregister: unregister_power_listener,
};

pub(in crate::native_device_idle) fn publish_power(service: NativeDeviceIdlePowerAllowlistLocalService)
    -> Result<(), crate::native_device_idle_internal_client::DuplicateService> {
    unsafe { crate::native_device_idle_internal_client::publish_power_allowlist_internal(
        Box::into_raw(Box::new(PowerOwner::Full(service))).cast(), &POWER_TABLE, release_power) }
}

pub(in crate::native_device_idle) fn publish_power_staged(service: NativeDeviceIdleVerificationPowerAllowlistLocalService)
    -> Result<(), crate::native_device_idle_internal_client::DuplicateService> {
    unsafe { crate::native_device_idle_internal_client::publish_power_allowlist_internal(
        Box::into_raw(Box::new(PowerOwner::Staged(service))).cast(), &POWER_TABLE, release_power) }
}
