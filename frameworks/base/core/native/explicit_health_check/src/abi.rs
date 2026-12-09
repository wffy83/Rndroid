// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! In-process Service subclass virtual calls. No APP depends on a Framework Rust ABI.
use std::ffi::c_void;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct StringView { pub data: *const u8, pub length: usize }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct PackageConfigView { pub package_name: StringView, pub timeout_millis: i64 }
pub type SupportedResult = unsafe extern "C" fn(*mut c_void, *const PackageConfigView, usize);
pub type RequestedResult = unsafe extern "C" fn(*mut c_void, *const StringView, usize);
/// Callback operations retain the original component object. Errors are owned Handler failures.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ServiceCallbacks {
    pub data: *const c_void,
    pub retain: unsafe extern "C" fn(*const c_void),
    pub release: unsafe extern "C" fn(*const c_void),
    pub request: unsafe extern "C" fn(*const c_void, StringView) -> *mut c_void,
    pub cancel: unsafe extern "C" fn(*const c_void, StringView) -> *mut c_void,
    pub supported: unsafe extern "C" fn(*const c_void, SupportedResult, *mut c_void) -> *mut c_void,
    pub requested: unsafe extern "C" fn(*const c_void, RequestedResult, *mut c_void) -> *mut c_void,
}
unsafe impl Send for ServiceCallbacks {}
unsafe impl Sync for ServiceCallbacks {}
