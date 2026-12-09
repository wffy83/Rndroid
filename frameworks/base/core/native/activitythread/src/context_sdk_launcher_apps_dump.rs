// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The two actual LauncherApps hidden Android APIs, not an untyped callback RPC.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;

/// # Safety
/// manager is the original Context-issued LauncherApps; callback is null or
/// the canonical original Frame logical Stub reference from its constructor.
// API: M:android.content.pm.LauncherApps#registerDumpCallback(android.window.IDumpCallback)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_launcher_apps_register_dump_callback(manager: *const Reference,
    callback: *const Reference) -> *mut c_void {
    let result = manager.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure).and_then(|manager|
        (*manager.as_ptr().cast::<super::super::NativeContextLauncherApps>()).register_dump_callback_original(callback.as_ref()));
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same original manager/canonical callback. Unregister never clears its peer cache.
// API: M:android.content.pm.LauncherApps#unRegisterDumpCallback(android.window.IDumpCallback)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_launcher_apps_unregister_dump_callback(manager: *const Reference,
    callback: *const Reference) -> *mut c_void {
    let result = manager.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure).and_then(|manager|
        (*manager.as_ptr().cast::<super::super::NativeContextLauncherApps>()).unregister_dump_callback_original(callback.as_ref()));
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
