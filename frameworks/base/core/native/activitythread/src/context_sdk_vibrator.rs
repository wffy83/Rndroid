// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Same ContextImpl CachedServiceFetcher projection of its real SystemVibrator.
use super::super::NativeApplicationContext;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
/// Original Context.getSystemService(Vibrator.class), not an APP replacement
/// manager or another service-manager lookup/cache.
/// # Safety
/// Same resident ContextImpl API receiver and uninitialized writable output.
// API: M:android.content.Context#getSystemService(Class<T>)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_vibrator(context:*const c_void,
    output:*mut native_vibrator_reference::VibratorReference)->*mut c_void{
    let result=(||{let context=context.cast::<NativeApplicationContext>().as_ref()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let value=context.vibrator().map_err(crate::native_vibrator_client::into_callback_failure)?;
        output.write(value.sdk_reference());Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
