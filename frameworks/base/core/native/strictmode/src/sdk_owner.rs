// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/StrictMode.java
//   Copyright (C) 2010 The Android Open Source Project

//! Original ThreadPolicy API values over StrictMode's same per-thread policy authority.

#[cfg(native_core_libart_image)]
use crate::native_vm_runtime;
#[cfg(all(target_os = "android", not(native_core_libart_image)))]
use native_framework::native_vm_runtime;
#[cfg(not(target_os = "android"))]
use native_vm_runtime_compat_client as native_vm_runtime;

use super::{install_snapshot, NativeStrictMode, ThreadPolicySnapshot};
use native_application_abi::Reference;
use std::{ffi::c_void, sync::Arc};

// API: M:android.os.StrictMode#allowThreadDiskReads()
unsafe extern "C" fn retain(value: *const c_void) {
    Arc::increment_strong_count(value.cast::<ThreadPolicySnapshot>());
}
// API: M:android.os.StrictMode#allowThreadDiskReads()
unsafe extern "C" fn release(value: *const c_void) {
    drop(Arc::from_raw(value.cast::<ThreadPolicySnapshot>()));
}
/// Original allowThreadDiskReads returns an immutable old policy, not an auto-restoring scope.
/// # Safety
/// output is uninitialized storage, written with one owned ThreadPolicy only on success.
// API: M:android.os.StrictMode#allowThreadDiskReads()
#[no_mangle]
pub unsafe extern "C" fn native_strict_mode_allow_thread_disk_reads(output: *mut Reference) -> *mut c_void {
    match NativeStrictMode::allow_thread_disk_reads() {
        Ok(mut lease) => {
            let old = lease.saved.take().expect("original preceding policy");
            output.write(unsafe { Reference::from_raw_parts(Arc::into_raw(Arc::new(old)).cast(), retain, release) });
            std::ptr::null_mut()
        },
        Err(error) => error.into_callback_failure().into_owned_handle(),
    }
}
/// Original setThreadPolicy installs this exact mask/listener/executor snapshot on this thread.
/// # Safety
/// policy is a live capability issued by this same original owner.
// API: M:android.os.StrictMode#setThreadPolicy(android.os.StrictMode.ThreadPolicy)
#[no_mangle]
pub unsafe extern "C" fn native_strict_mode_set_thread_policy(policy: *const Reference) {
    install_snapshot((*(*policy).as_ptr().cast::<ThreadPolicySnapshot>()).clone());
}

/// Selected original ThreadPolicy.Builder().detectAll().penaltyLog().build().
/// # Safety
/// output is uninitialized storage written with one policy reference on success.
// API: M:android.os.StrictMode.ThreadPolicy.Builder#build()
#[no_mangle]
pub unsafe extern "C" fn native_strict_mode_thread_policy_detect_all_log(output: *mut Reference) -> *mut c_void {
    let target = native_vm_runtime::target_sdk_version();
    let mut mask = super::DETECT_THREAD_DISK_READ | super::DETECT_THREAD_DISK_WRITE
        | super::DETECT_THREAD_NETWORK;
    if target >= 11 { mask |= super::DETECT_THREAD_CUSTOM; }
    if target >= 23 { mask |= super::DETECT_THREAD_RESOURCE_MISMATCH; }
    if target >= 26 { mask |= super::DETECT_THREAD_UNBUFFERED_IO; }
    if native_compatibility_client::is_change_enabled(3_400_644) {
        mask |= super::DETECT_THREAD_EXPLICIT_GC;
    }
    let policy = ThreadPolicySnapshot { initialized: true,
        policy: super::NativeStrictModeThreadPolicy::new(mask | super::PENALTY_LOG),
        penalty_sink: None, listener: None, listener_executor: None };
    output.write(unsafe { Reference::from_raw_parts(Arc::into_raw(Arc::new(policy)).cast(), retain, release) });
    std::ptr::null_mut()
}
// API: M:android.os.StrictMode.VmPolicy.Builder#build()
unsafe extern "C" fn retain_vm(value: *const c_void) {
    Arc::increment_strong_count(value.cast::<super::NativeStrictModeVmPolicy>());
}
// API: M:android.os.StrictMode.VmPolicy.Builder#build()
unsafe extern "C" fn release_vm(value: *const c_void) {
    drop(Arc::from_raw(value.cast::<super::NativeStrictModeVmPolicy>()));
}
/// Selected original leaked-SQLite/Closable detection with penaltyLog, not a new policy owner.
/// # Safety
/// output is uninitialized storage written with one policy reference on success.
// API: M:android.os.StrictMode.VmPolicy.Builder#build()
#[no_mangle]
pub unsafe extern "C" fn native_strict_mode_vm_policy_leaks_log(output: *mut Reference) -> *mut c_void {
    match super::NativeStrictModeVmPolicyBuilder::new().enable(super::DETECT_VM_CURSOR_LEAKS
        | super::DETECT_VM_CLOSABLE_LEAKS | super::PENALTY_LOG).build() {
        Ok(policy) => {
            output.write(unsafe { Reference::from_raw_parts(Arc::into_raw(Arc::new(policy)).cast(), retain_vm, release_vm) });
            std::ptr::null_mut()
        }
        Err(original) => original.into_callback_failure().into_owned_handle(),
    }
}
/// Original setVmPolicy including its existing CloseGuard/BlockGuard publication and errors.
/// # Safety
/// policy borrows an immutable value issued by this owner.
// API: M:android.os.StrictMode#setVmPolicy(android.os.StrictMode.VmPolicy)
#[no_mangle]
pub unsafe extern "C" fn native_strict_mode_set_vm_policy(policy: *const Reference) -> *mut c_void {
    let policy = (*(*policy).as_ptr().cast::<super::NativeStrictModeVmPolicy>()).clone();
    match NativeStrictMode::install_process_vm_policy(super::NativeStrictModeVmPolicyConfiguration::new(policy)) {
        Ok(()) => std::ptr::null_mut(), Err(original) => original.into_callback_failure().into_owned_handle(),
    }
}
