// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/StrictMode.java
// Copyright (C) 2010 The Android Open Source Project

//! Stateless StrictMode API reader; no policy/TLS owner is copied into an APP.
use native_handler_runtime::CallbackFailure;
use native_application_abi::Reference;
use std::ffi::c_void;

/// Immutable original ThreadPolicy, retaining its same listener/executor references.
pub struct ThreadPolicy(Reference);
impl Clone for ThreadPolicy {
    fn clone(&self) -> Self { Self(self.0.clone()) }
}
impl ThreadPolicy {
    /// Original selected detectAll/penaltyLog/build chain, reading the actual target SDK
    /// and Compatibility change on this same process at the call, not hardcoded Contacts facts.
    pub fn detect_all_penalty_log() -> Result<Self, CallbackFailure> {
        extern "C" { fn native_strict_mode_thread_policy_detect_all_log(output: *mut Reference) -> *mut c_void; }
        let mut output = std::mem::MaybeUninit::uninit();
        checked(unsafe { native_strict_mode_thread_policy_detect_all_log(output.as_mut_ptr()) })?;
        Ok(Self(unsafe { output.assume_init() }))
    }
}
/// Immutable original VmPolicy shared with StrictMode's process authority.
#[derive(Clone)]
pub struct VmPolicy(Reference);
impl VmPolicy {
    /// Original detectLeakedSqlLiteObjects/detectLeakedClosableObjects/penaltyLog/build.
    pub fn leaked_sqlite_closable_penalty_log() -> Result<Self, CallbackFailure> {
        extern "C" { fn native_strict_mode_vm_policy_leaks_log(output: *mut Reference) -> *mut c_void; }
        let mut output = std::mem::MaybeUninit::uninit();
        checked(unsafe { native_strict_mode_vm_policy_leaks_log(output.as_mut_ptr()) })?;
        Ok(Self(unsafe { output.assume_init() }))
    }
}
fn checked(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
/// Original process-wide setVmPolicy, preserving publication before subsequent owner errors.
pub fn set_vm_policy(policy: &VmPolicy) -> Result<(), CallbackFailure> {
    extern "C" { fn native_strict_mode_set_vm_policy(policy: *const Reference) -> *mut c_void; }
    checked(unsafe { native_strict_mode_set_vm_policy(&policy.0) })
}
/// Original allowThreadDiskReads; callers retain their original explicit finally boundary.
pub fn allow_thread_disk_reads() -> Result<ThreadPolicy, CallbackFailure> {
    extern "C" { fn native_strict_mode_allow_thread_disk_reads(output: *mut Reference) -> *mut c_void; }
    let mut policy = std::mem::MaybeUninit::uninit();
    let failure = unsafe { native_strict_mode_allow_thread_disk_reads(policy.as_mut_ptr()) };
    if failure.is_null() { Ok(ThreadPolicy(unsafe { policy.assume_init() })) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
/// Original setThreadPolicy on the caller's thread; dropping a value alone does not restore it.
pub fn set_thread_policy(policy: &ThreadPolicy) -> Result<(), CallbackFailure> {
    extern "C" { fn native_strict_mode_set_thread_policy(policy: *const Reference); }
    unsafe { native_strict_mode_set_thread_policy(&policy.0); }
    Ok(())
}
