// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Context argument projection for the shared original SystemBarUtils API.
//! Display and Resources getters stay on this exact Context; the calculation
//! remains in the same Framework policy utility shared by all consumers.
use super::NativeApplicationContext;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;

/// # Safety
/// context is borrowed from this Context SDK issuer; output is writable until return.
// API: M:com.android.internal.policy.SystemBarUtils#getStatusBarHeightForRotation(android.content.Context,int)
#[no_mangle]
pub unsafe extern "C" fn native_system_bar_utils_sdk_get_status_bar_height_for_rotation(
    context: *const c_void, target_rotation: i32, output: *mut i32) -> *mut c_void {
    let result = (|| {
        let context = &*context.cast::<NativeApplicationContext>();
        let rotation = context.get_display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?.rotation()?;
        // Original second getDisplay call, rather than retaining the first getter result.
        let cutout = context.get_display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?.cutout()?;
        let height = crate::native_system_bar_utils::status_bar_height_for_rotation(cutout.as_ref(), rotation,
            target_rotation, || context.context_resources()
                .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure))?;
        output.write(height);
        Ok::<_, CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
