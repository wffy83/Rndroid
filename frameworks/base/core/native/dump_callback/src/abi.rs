// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IDumpCallback.Stub constructor's finite override metadata.
//! No Binder, ParcelFileDescriptor Rust layout, opcode table or process state.
use native_application_abi::Reference;
use std::ffi::c_void;

#[repr(C)]
pub struct Override {
    pub object: Reference,
    
    /// Original concrete anonymous declaration's immutable binary name,
    /// borrowed only during construction (not object/class identity).
    pub class_name: *const u8,
    pub class_name_length: usize,
    // API: C:android.window.IDumpCallback.Stub#<init>()
    pub root: unsafe extern "C" fn(*const c_void, *mut Reference) -> *mut c_void,
    // API: M:android.window.IDumpCallback#onDump(android.os.ParcelFileDescriptor)
    pub on_dump: unsafe extern "C" fn(*const c_void, *const Reference) -> *mut c_void,
}
