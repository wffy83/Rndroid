// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless ContentProvider superclass capability, issued by the single Framework owner.
use std::ffi::c_void;
/// Nullable original String result, borrowed only during its synchronous receiver.
pub type TextReceiver = unsafe extern "C" fn(*mut c_void, *const u16, usize, bool);
/// One lease of the original superclass, not a readable Rust allocation.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Reference {
    /// Static identity of the issuing object layout.
    pub issuer: *const c_void,
    /// Same allocating Framework object.
    pub data: *const c_void,
    /// Retains that exact object.
    pub retain: unsafe extern "C" fn(*const c_void),
    /// Releases one reference in its allocator.
    pub release: unsafe extern "C" fn(*const c_void),
    /// Original getCallingPackage, including its AppOps verification at this read point.
    pub calling_package: unsafe extern "C" fn(*const c_void, *mut c_void, TextReceiver) -> *mut c_void,
}

/// Borrowed original String field of ProviderInfo for the public attachInfo call.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Text {
    /// UTF-16 data, borrowed synchronously.
    pub data: *const u16,
    /// Number of UTF-16 units.
    pub length: usize,
    /// Distinguishes null from an empty String.
    pub present: bool,
}
/// Actual ProviderInfo fields consumed by the superclass. No APP object layout is exposed.
#[repr(C)]
pub struct AttachmentInfo {
    /// Original authority String, before semicolon splitting.
    pub authority: Text,
    /// Original read permission.
    pub read_permission: Text,
    /// Original write permission.
    pub write_permission: Text,
    /// Original ProviderInfo flags (including SINGLE_USER).
    pub flags: i32,
    /// Original exported value.
    pub exported: bool,
    /// Whether the original path-permission array is nonempty.
    pub has_path_permissions: bool,
}
