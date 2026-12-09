// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Read-only C views into the original process-lifetime Build state. No Rust ABI is exported.

use super::{boot_runtime_abi_facts, BootRuntimeAbiFacts};
use std::ffi::{c_char, c_void};

/// Returns a borrowed process-lifetime handle; the original static retains the allocation.
/// # Safety
/// The non-null error buffer must contain capacity writable bytes.
#[no_mangle]
pub unsafe extern "C" fn native_build_facts_get(error: *mut c_char, capacity: usize) -> *const c_void {
    match boot_runtime_abi_facts() {
        Ok(facts) => std::sync::Arc::as_ptr(&facts).cast(),
        Err(cause) => {
            let cause = cause.to_string();
            if !error.is_null() && capacity > 0 {
                let count = cause.len().min(capacity - 1);
                std::ptr::copy_nonoverlapping(cause.as_ptr(), error.cast(), count);
                *error.add(count) = 0;
            }
            std::ptr::null()
        }
    }
}

/// Gets an array length without serializing or copying its entries.
/// # Safety
/// handle must be returned by native_build_facts_get; kind must be 1, 2 or 3.
#[no_mangle]
pub unsafe extern "C" fn native_build_facts_list_len(handle: *const c_void, kind: i32) -> usize {
    let facts = &*handle.cast::<BootRuntimeAbiFacts>();
    match kind {
        1 => facts.supported_abis.len(),
        2 => facts.supported_32_bit_abis.len(),
        3 => facts.supported_64_bit_abis.len(),
        _ => unreachable!("invalid Build array selector"),
    }
}

/// Borrows one UTF-8 string, valid for the lifetime of this loaded Build owner.
/// # Safety
/// Valid handle, writable length and in-bounds index for kind (0=fingerprint, 1/2/3=ABI).
#[no_mangle]
pub unsafe extern "C" fn native_build_facts_string(handle: *const c_void, kind: i32,
    index: usize, length: *mut usize) -> *const u8 {
    let facts = &*handle.cast::<BootRuntimeAbiFacts>();
    let value = match kind {
        0 => &facts.build_fingerprint,
        1 => &facts.supported_abis[index],
        2 => &facts.supported_32_bit_abis[index],
        3 => &facts.supported_64_bit_abis[index],
        _ => unreachable!("invalid Build string selector"),
    };
    *length = value.len();
    value.as_ptr()
}

/// Reads Build.IS_DEBUGGABLE from that same state.
/// # Safety
/// handle must be returned by native_build_facts_get.
#[no_mangle]
pub unsafe extern "C" fn native_build_facts_is_debuggable(handle: *const c_void) -> bool {
    (*handle.cast::<BootRuntimeAbiFacts>()).is_debuggable
}
