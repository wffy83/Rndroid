// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AppHibernationManagerInternal's one constructor-time LocalServices object. The C table
//! retains the same service authority; it does not cache user, package or hibernation state.

use crate::native_app_hibernation_service::service::AppHibernationAuthority;
use crate::native_app_hibernation_internal_client::{AppHibernationManagerInternalTable,
    HibernationResult};
use native_framework::native_context_abi::StatusRef;
use std::{ffi::c_void, sync::Arc};

fn package(data: *const u8, length: usize) -> binder::Result<String> {
    let bytes = if length == 0 { &[] } else {
        if data.is_null() {
            return Err(binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                Some("AppHibernation package name is null")));
        }
        unsafe { std::slice::from_raw_parts(data, length) }
    };
    String::from_utf8(bytes.to_vec()).map_err(|_| binder::Status::new_exception_str(
        binder::ExceptionCode::ILLEGAL_ARGUMENT,
        Some("AppHibernation package name is not UTF-8")))
}

fn reply(result: binder::Result<bool>, callback: HibernationResult, output: *mut c_void) {
    match result {
        Ok(value) => unsafe { callback(output, value, StatusRef::OK) },
        Err(error) => unsafe { callback(output, false, StatusRef::borrow(&error)) },
    }
}

unsafe extern "C" fn release(context: *mut c_void) {
    drop(Arc::from_raw(context.cast::<AppHibernationAuthority>()));
}

unsafe extern "C" fn is_hibernating_for_user(context: *mut c_void, data: *const u8,
    length: usize, user: i32, callback: HibernationResult, output: *mut c_void) {
    let owner = &*context.cast::<AppHibernationAuthority>();
    let result = if !crate::native_app_hibernation_service::phase500::is_service_enabled() { Ok(false) }
        else { package(data, length).and_then(|name| owner.is_hibernating_for_user(&name, user)) };
    reply(result, callback, output);
}

unsafe extern "C" fn set_hibernating_for_user(context: *mut c_void, data: *const u8,
    length: usize, user: i32, hibernating: bool, callback: HibernationResult,
    output: *mut c_void) {
    let owner = &*context.cast::<AppHibernationAuthority>();
    let result = if !crate::native_app_hibernation_service::phase500::is_service_enabled() { Ok(false) } else {
        package(data, length).and_then(|name|
            owner.set_hibernating_for_user(&name, user, hibernating).map(|()| false))
    };
    reply(result, callback, output);
}

unsafe extern "C" fn set_hibernating_globally(context: *mut c_void, data: *const u8,
    length: usize, hibernating: bool, callback: HibernationResult, output: *mut c_void) {
    let owner = &*context.cast::<AppHibernationAuthority>();
    let result = if !crate::native_app_hibernation_service::phase500::is_service_enabled() { Ok(false) } else {
        package(data, length).and_then(|name|
            owner.set_hibernating_globally(&name, hibernating).map(|()| false))
    };
    reply(result, callback, output);
}

unsafe extern "C" fn is_hibernating_globally(context: *mut c_void, data: *const u8,
    length: usize, callback: HibernationResult, output: *mut c_void) {
    let owner = &*context.cast::<AppHibernationAuthority>();
    let result = if !crate::native_app_hibernation_service::phase500::is_service_enabled() { Ok(false) }
        else { package(data, length).and_then(|name| owner.is_hibernating_globally(&name)) };
    reply(result, callback, output);
}

static TABLE: AppHibernationManagerInternalTable = AppHibernationManagerInternalTable {
    is_hibernating_for_user,
    set_hibernating_for_user,
    set_hibernating_globally,
    is_hibernating_globally,
};

/// The receiver registration has already succeeded when this original constructor step runs.
/// A duplicate-service error does not undo that receiver or reset its same-owner reference.
pub(in crate::native_app_hibernation_service) fn publish(owner: &Arc<AppHibernationAuthority>)
    -> Result<(), native_framework::native_local_services::DuplicateService> {
    let context = Arc::into_raw(Arc::clone(owner)).cast_mut().cast();
    unsafe { crate::native_app_hibernation_internal_client::publish(context, &TABLE, release) }
}
