// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original PacProxyManager/PacProxyService in-process Binder interface.
use native_application_abi::Reference;
use native_context_abi::StatusRef;
use std::ffi::c_void;

pub const DESCRIPTOR: &str = "android.net.IPacProxyManager";

/// Context identity kept by PacProxyManager. It must be the original cache-safe outer reference.
#[repr(C)]
pub struct ConstructorContext {
    pub context: Reference,
}

/// Synchronous local-interface result; the Status is borrowed only for this callback.
pub type PacResult = unsafe extern "C" fn(*mut c_void, StatusRef);

/// The one PacProxyService authority attached to its original Binder identity.
#[repr(C)]
pub struct PacProxyManagerLocal {
    pub add_listener: unsafe extern "C" fn(*mut c_void, *mut c_void, PacResult, *mut c_void),
    pub remove_listener: unsafe extern "C" fn(*mut c_void, *mut c_void, PacResult, *mut c_void),
}
