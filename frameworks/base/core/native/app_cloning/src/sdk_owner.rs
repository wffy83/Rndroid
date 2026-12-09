// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API projection of the original helper; ContextImpl and helper keep their existing owners.
use crate::app_cloning::AppCloningDeviceConfigHelper;
use std::ffi::c_void;

/// Original helper getInstance(Context), including original main Executor registration.
/// # Safety
/// context is a live SDK view issued by this Framework Context owner; output is writable.
// API: M:com.android.internal.config.appcloning.AppCloningDeviceConfigHelper#getInstance(Context)
#[no_mangle]
pub unsafe extern "C" fn native_app_cloning_sdk_get(context: *const native_application_abi::Context,
    output: *mut *const c_void) -> *mut c_void {
    let context = unsafe { &*context };
    let owner = unsafe { &*context.object.as_ptr().cast::<crate::native_context_impl::NativeApplicationContext>() };
    match AppCloningDeviceConfigHelper::get_instance_for_application(owner) {
        Ok(helper) => { *output = helper.as_static_owner(); std::ptr::null_mut() },
        Err(original) => original.into_owned_handle(),
    }
}
/// Reads the same helper's volatile flag, not DeviceConfig or a copied APP cache.
/// # Safety
/// owner is the original process-static helper returned by getInstance.
// API: M:com.android.internal.config.appcloning.AppCloningDeviceConfigHelper#getEnableAppCloningBuildingBlocks()
#[no_mangle]
pub unsafe extern "C" fn native_app_cloning_sdk_enabled(owner: *const c_void) -> bool {
    AppCloningDeviceConfigHelper::from_static_owner(owner).get_enable_app_cloning_building_blocks()
}
