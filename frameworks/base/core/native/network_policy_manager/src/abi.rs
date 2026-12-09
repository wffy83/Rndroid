// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/net/NetworkPolicyManager.java
// Copyright (C) 2011 The Android Open Source Project

//! Process-local ABI for the original NetworkPolicyManager and its listener objects.

use native_application_abi::Reference;
use native_context_abi::StatusRef;
use std::ffi::c_void;

pub const SERVICE_DESCRIPTOR: &str = "android.net.INetworkPolicyManager";
pub const LISTENER_DESCRIPTOR: &str = "android.net.INetworkPolicyListener";

/// The original manager retains its Context identity without retaining its own Context cache.
#[repr(C)]
pub struct ConstructorContext {
    pub context: Reference,
}

/// A callback result is an owned `CallbackFailure` handle, or null on success.
/// The one listener Binder owns this reference until its final release.
#[repr(C)]
pub struct ListenerReference {
    pub identity: *const c_void,
    pub context: *mut c_void,
    pub uid_rules_changed: unsafe extern "C" fn(*mut c_void, i32, i32) -> *mut c_void,
    pub metered_ifaces_changed:
        unsafe extern "C" fn(*mut c_void, *const PolicyString16, usize) -> *mut c_void,
    pub restrict_background_changed: unsafe extern "C" fn(*mut c_void, bool) -> *mut c_void,
    pub uid_policies_changed: unsafe extern "C" fn(*mut c_void, i32, i32) -> *mut c_void,
    pub blocked_reason_changed: unsafe extern "C" fn(*mut c_void, i32, i32, i32) -> *mut c_void,
    pub release: unsafe extern "C" fn(*mut c_void),
}

/// One borrowed Java String element. Null `data` is null, while non-null with zero `len` is "".
#[repr(C)]
pub struct PolicyString16 {
    /// Borrowed UTF-16 units, or null for a null String element.
    pub data: *const u16,
    /// Number of UTF-16 units at `data`.
    pub len: usize,
}
unsafe impl Send for ListenerReference {}
unsafe impl Sync for ListenerReference {}

impl Drop for ListenerReference {
    fn drop(&mut self) {
        unsafe { (self.release)(self.context) }
    }
}

/// Synchronous manager operation result; `StatusRef` is borrowed only for the call.
pub type ManagerResult = unsafe extern "C" fn(*mut c_void, StatusRef);

/// Synchronous manager integer query result.
pub type ManagerIntResult = unsafe extern "C" fn(*mut c_void, i32, StatusRef);

/// Same-process Stub.asInterface path attached to the one NPMS Binder. All permission checks
/// execute inside the service while retaining the inbound Binder identity.
#[repr(C)]
pub struct NetworkPolicyServiceLocal {
    pub listener: unsafe extern "C" fn(*mut c_void, *mut c_void, bool, ManagerResult, *mut c_void),
    pub int_query: unsafe extern "C" fn(*mut c_void, i32, i32, bool, ManagerIntResult, *mut c_void),
}

/// Original `INetworkPolicyListener.Stub.asInterface` local shortcut. This preserves direct
/// callback exception and reentrancy behavior when both owners live in system_server.
#[repr(C)]
pub struct NetworkPolicyListenerLocal {
    pub uid_rules_changed: unsafe extern "C" fn(*mut c_void, i32, i32, ManagerResult, *mut c_void),
    pub metered_ifaces_changed: unsafe extern "C" fn(*mut c_void, *const PolicyString16,
        usize, ManagerResult, *mut c_void),
    pub restrict_background_changed:
        unsafe extern "C" fn(*mut c_void, bool, ManagerResult, *mut c_void),
    pub uid_policies_changed:
        unsafe extern "C" fn(*mut c_void, i32, i32, ManagerResult, *mut c_void),
    pub blocked_reason_changed:
        unsafe extern "C" fn(*mut c_void, i32, i32, i32, ManagerResult, *mut c_void),
}
