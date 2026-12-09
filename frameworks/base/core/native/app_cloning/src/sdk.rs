// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! APP SDK retaining the original process-static helper, not an APP singleton.
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, ptr::NonNull};

/// Original process-static AppCloning helper allocation; explicit release is not an Android API.
#[derive(Clone, Copy)]
pub struct AppCloningDeviceConfigHelper(NonNull<c_void>);
unsafe impl Send for AppCloningDeviceConfigHelper {}
unsafe impl Sync for AppCloningDeviceConfigHelper {}
impl AppCloningDeviceConfigHelper {
    /// Original getInstance with this caller's actual attached Context.
    pub fn get_instance(context: &native_application_abi::Context) -> Result<Self, CallbackFailure> {
        extern "C" { fn native_app_cloning_sdk_get(context: *const native_application_abi::Context,
            output: *mut *const c_void) -> *mut c_void; }
        let mut output = std::ptr::null();
        let failure = unsafe { native_app_cloning_sdk_get(context, &mut output) };
        if failure.is_null() { Ok(Self(NonNull::new(output.cast_mut()).expect("original helper singleton"))) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Original volatile read, without another DeviceConfig lookup or listener.
    pub fn get_enable_app_cloning_building_blocks(&self) -> bool {
        extern "C" { fn native_app_cloning_sdk_enabled(owner: *const c_void) -> bool; }
        unsafe { native_app_cloning_sdk_enabled(self.0.as_ptr()) }
    }
}
