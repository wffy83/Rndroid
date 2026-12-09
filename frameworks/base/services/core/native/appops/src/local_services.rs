// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Provider tables for the two distinct AppOps local objects published by AppOpsService.
use super::system_server::{NativeAppOpsInternalAdapter, NativeAppOpsLocalAdapter};
use native_framework::native_appops_manager_internal_client::{AppOpsManagerInternalTable, Complete, StatusRef, CallError};
#[cfg(not(native_services_image))]
use crate::native_appops_manager_local_client::AppOpsManagerLocalTable;
use std::ffi::c_void;

unsafe extern "C" fn set_global(context: *mut c_void, code: i32, restricted: bool,
    token: *mut c_void, complete: Complete, output: *mut c_void) {
    use binder::unstable_api::{new_spibinder, AIBinder};
    extern "C" { fn AIBinder_incStrong(binder: *mut AIBinder); }
    // Retain the borrowed token for this call. Restriction state retains it independently
    // if the original operation installs the token; no Binder identity change or transaction.
    AIBinder_incStrong(token.cast());
    let token = new_spibinder(token.cast()).expect("paired AppOps local Binder token");
    let owner = &*context.cast::<NativeAppOpsInternalAdapter>();
    match owner.set_global_restriction(code as u32, restricted, &token) {
        Ok(()) => complete(output, StatusRef::OK, std::ptr::null(), 0),
        Err(error) => match error.downcast_ref::<binder::Status>() {
            Some(status) => complete(output, StatusRef::borrow(status), std::ptr::null(), 0),
            None => {
                let message = error.to_string();
                complete(output, StatusRef::OK, message.as_ptr(), message.len());
            }
        },
    }
}
unsafe extern "C" fn release_internal(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<NativeAppOpsInternalAdapter>()));
}
static INTERNAL: AppOpsManagerInternalTable = AppOpsManagerInternalTable {
    set_global_restriction: set_global,
    update_app_widget_visibility,
};
unsafe fn update_app_widget_visibility(context: *mut c_void,
    uid_package_names: &std::collections::BTreeMap<u32, String>, visible: bool)
    -> Result<(), CallError> {
    // LocalServices keeps the same original adapter alive for this synchronous call.
    (*context.cast::<NativeAppOpsInternalAdapter>())
        .update_app_widget_visibility(uid_package_names, visible).map_err(CallError::Native)
}
pub(crate) fn publish_internal(owner: NativeAppOpsInternalAdapter) -> Result<(), String> {
    unsafe { native_framework::native_appops_manager_internal_client::publish(Box::into_raw(Box::new(owner)).cast(),
        &INTERNAL, release_internal) }.map_err(|error| error.to_string())
}
#[cfg(not(native_services_image))]
unsafe extern "C" fn foreground(context: *mut c_void, uid: i32) -> bool {
    let owner = &*context.cast::<NativeAppOpsLocalAdapter>();
    owner.is_uid_in_foreground(uid as u32)
}
#[cfg(not(native_services_image))]
unsafe extern "C" fn release_local(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<NativeAppOpsLocalAdapter>()));
}
#[cfg(not(native_services_image))]
static LOCAL: AppOpsManagerLocalTable = AppOpsManagerLocalTable { is_uid_in_foreground: foreground };
pub(crate) fn publish_local(owner: NativeAppOpsLocalAdapter) -> Result<(), String> {
    #[cfg(native_services_image)]
    {
        crate::native_local_manager_registry::add_typed_manager(
            "com.android.server.appop.AppOpsManagerLocal", std::sync::Arc::new(owner))
            .map_err(|error| error.to_string())
    }
    #[cfg(not(native_services_image))]
    {
        unsafe { crate::native_appops_manager_local_client::publish(Box::into_raw(Box::new(owner)).cast(),
            &LOCAL, release_local) }.map_err(|error| error.to_string())
    }
}
