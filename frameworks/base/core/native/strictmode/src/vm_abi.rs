// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/StrictMode.java
//   Copyright (C) 2010 The Android Open Source Project

//! StrictMode VM operations at the original process-root boundary.
//!
//! Pure C-layout declarations: no policy, cache, initialization state or Rust object ABI.

#[cfg(not(native_framework_libcore))]
extern crate self as native_strictmode_vm_abi;

use std::ffi::c_void;

/// Borrowed original Context; callbacks run synchronously only after their original guards.
#[repr(C)]
pub struct UiContext {
    /// Actual original outer Context, borrowed for this one assertion.
    pub context: *const c_void,
    /// Reads the original ContextImpl kind; called only when detection is enabled.
    pub is_ui_context: unsafe extern "C" fn(*const c_void) -> bool,
    /// Streams Context.toString UTF-16. Null is success; a non-null result transfers an
    /// original Handler CallbackFailure. No callback or pointer is retained.
    pub describe: unsafe extern "C" fn(*const c_void, *mut c_void,
        unsafe extern "C" fn(*mut c_void, *const u16, usize)) -> *mut c_void,
}

/// Borrowed operations of the process's existing StrictMode Runtime owner.
///
/// The allocating root image must stay loaded while these functions or a returned failure
/// are retained. Contexts copy this table, never the owner's VM policy state.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct StrictModeVmOperations {
    /// Reads the owner's current VM detection mask, including its original initial LAX policy.
    pub vm_implicit_direct_boot_enabled: unsafe extern "C" fn() -> bool,
    /// Calls onImplicitDirectBoot synchronously on the current thread, without rechecking
    /// the detection bit. Null is success; non-null transfers one owned shared Handler
    /// CallbackFailure handle. Adopt it with CallbackFailure::from_owned_handle, or release
    /// it exactly once using native_handler_runtime_failure_release. Cloning a handle must
    /// retain the NEW pointer returned by native_handler_runtime_failure_clone.
    pub on_implicit_direct_boot: unsafe extern "C" fn() -> *mut c_void,
    /// Original current-policy query, also valid before explicit defaults initialization.
    pub vm_cleartext_network_enabled: unsafe extern "C" fn() -> bool,
    /// Borrowed non-null packet; same failure ownership as on_implicit_direct_boot.
    /// Runs directly on the caller's thread without rechecking the detection bit.
    pub on_cleartext_network_detected: unsafe extern "C" fn(*const u8, usize) -> *mut c_void,
    /// Original assertUiContext. The method-name bytes are valid borrowed UTF-8.
    /// Same failure ownership as on_implicit_direct_boot; never copies process policy.
    pub assert_ui_context: unsafe extern "C" fn(*const UiContext, *const u8, usize) -> *mut c_void,
}
