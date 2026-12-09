// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SessionCallback registration APIs; the two delegate tables stay in Frame.
use super::super::super::{NativeContextLauncherApps, NativeContextPackageInstaller};
use native_application_abi::{Reference, SourceBinding};
use native_context_sdk::{InstallerSessionCallbackLoan, InstallerSessionExecutorLoan};
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;

/// Original synchronized LauncherApps registration with a direct PI callback Binder.
/// # Safety
/// Manager/loans/source are same-cohort API borrows through this synchronous call.
// API: M:android.content.pm.LauncherApps#registerPackageInstallerSessionCallback(java.util.concurrent.Executor,android.content.pm.PackageInstaller.SessionCallback)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_launcher_apps_register_installer_callback(
    manager: *const Reference, executor: *const InstallerSessionExecutorLoan,
    callback: *const InstallerSessionCallbackLoan, code: *const SourceBinding) -> *mut c_void {
    let code = &*code;
    (*(*manager).as_ptr().cast::<NativeContextLauncherApps>())
        .register_original_installer_callback(executor.as_ref().cloned(), callback.as_ref().cloned(), code)
        .err().map_or(std::ptr::null_mut(), |failure| failure.into_owned_handle())
}
/// Original LauncherApps traversal -> PackageInstaller's independent method -> remove.
/// # Safety
/// Manager/callback are the paired API references issued by this same Frame owner.
// API: M:android.content.pm.LauncherApps#unregisterPackageInstallerSessionCallback(android.content.pm.PackageInstaller.SessionCallback)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_launcher_apps_unregister_installer_callback(
    manager: *const Reference, callback: *const InstallerSessionCallbackLoan) -> *mut c_void {
    (*(*manager).as_ptr().cast::<NativeContextLauncherApps>())
        .unregister_original_installer_callback(callback.as_ref())
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// Original PackageInstaller unregister inspects only this PI's own mDelegates.
/// # Safety
/// manager is its original canonical PI reference; callback is borrowed nullable.
// API: M:android.content.pm.PackageInstaller#unregisterSessionCallback(android.content.pm.PackageInstaller.SessionCallback)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_installer_unregister_session_callback(
    manager: *const Reference, callback: *const InstallerSessionCallbackLoan) -> *mut c_void {
    (*(*manager).as_ptr().cast::<NativeContextPackageInstaller>())
        .unregister_session_callback(callback.as_ref().map(|value| value.object.as_ptr() as usize))
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
