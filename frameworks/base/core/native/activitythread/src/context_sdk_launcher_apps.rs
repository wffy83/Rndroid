// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Context LauncherApps fetcher and its callback API projection.
//! All service/cache/list/Handler state stays in the original Frame owners.
use super::NativeApplicationContext;
use native_application_abi::{Reference, SourceBinding};
use native_context_sdk::LauncherCallbackLoan;
use native_handler_runtime::{CallbackFailure, MessageQueue};
use std::ffi::c_void;

#[path = "context_sdk_launcher_apps_read.rs"]
mod read;
#[path = "context_sdk_installer_callback.rs"]
mod installer_callback;

/// Returns the same Context-cached LauncherApps, including its nullable service.
/// # Safety
/// Context is its Frame-issued payload; output is writable uninitialized storage.
// API: M:android.content.Context#getSystemService(Class<T>)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_launcher_apps(context: *const c_void,
    output: *mut ::native_context_sdk::LauncherApps) -> *mut c_void {
    match unsafe { (*context.cast::<NativeApplicationContext>()).launcher_apps() } {
        Ok(manager) => {
            unsafe { output.write(manager.into_sdk()) };
            std::ptr::null_mut()
        },
        Err(original) => native_binder_failure_sdk::status_to_callback_failure(original).into_owned_handle(),
    }
}

/// Same LauncherApps registerCallback nullable overload and exact callback identity.
/// # Safety
/// Manager/callback/source are borrowed paired references. Nonnull queue transfers
/// one actual MessageQueue lease even when registration returns a failure.
// API: M:android.content.pm.LauncherApps#registerCallback(android.content.pm.LauncherApps.Callback,android.os.Handler)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_launcher_apps_register_callback(
    manager: *const Reference, callback: *const LauncherCallbackLoan,
    owned_queue: *const c_void, source: *const SourceBinding) -> *mut c_void {
    let source = source.as_ref().expect("Launcher callback independent code binding").clone();
    let queue = (!owned_queue.is_null()).then(|| MessageQueue::from_owned_native_handle(owned_queue));
    let manager = manager.as_ref().expect("same original LauncherApps reference");
    (*manager.as_ptr().cast::<super::super::NativeContextLauncherApps>())
        .register_original_callback(callback.as_ref().cloned(), queue, &source)
        .err().map_or(std::ptr::null_mut(), |original|
            original.into_owned_handle())
}

/// Explicit original unregister; no additional rollback, death rebind or Drop IPC.
/// # Safety
/// Manager and optional callback belong to this same-version pair and remain live.
// API: M:android.content.pm.LauncherApps#unregisterCallback(android.content.pm.LauncherApps.Callback)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_launcher_apps_unregister_callback(
    manager: *const Reference, callback: *const LauncherCallbackLoan) -> *mut c_void {
    let manager = manager.as_ref().expect("same original LauncherApps reference");
    (*manager.as_ptr().cast::<super::super::NativeContextLauncherApps>())
        .unregister_original_callback(callback.as_ref())
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
