// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Borrowed UTF-16 strings for the owner-specific database query boundary.
/// Payload lifetime spans one synchronous ABI call; null represents a null string.
#[repr(C)]
pub struct Text {
    /// UTF-16 units.
    pub data: *const u16,
    /// Number of units.
    pub length: usize,
}

/// Original SQLiteTransactionListener object and virtual calls. Errors transfer a shared
/// DatabaseError; source remains outside the callback allocation through its final release.
#[repr(C)]
#[derive(Clone)]
pub struct TransactionListener {
    /// Same listener object identity.
    pub object: native_application_abi::Reference,
    /// Original onBegin.
    pub begin: unsafe extern "C" fn(*const std::ffi::c_void) -> *mut std::ffi::c_void,
    /// Original onCommit.
    pub commit: unsafe extern "C" fn(*const std::ffi::c_void) -> *mut std::ffi::c_void,
    /// Original onRollback.
    pub rollback: unsafe extern "C" fn(*const std::ffi::c_void) -> *mut std::ffi::c_void,
    /// The actual supplying APP image/Application lease, never a new registry.
    pub source: native_application_abi::Reference,
}
