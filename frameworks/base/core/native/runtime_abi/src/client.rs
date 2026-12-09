// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless C client for the one process-shared Build owner. No property/cache copy here.

#[cfg(not(native_framework_libcore))]
extern crate self as native_runtime_abi;

use std::ffi::{c_char, c_void, CStr};
use std::sync::Arc;
mod vm;
pub use vm::is_64_bit_instruction_set;

extern "C" {
    fn native_build_facts_get(error: *mut c_char, capacity: usize) -> *const c_void;
    fn native_build_facts_list_len(handle: *const c_void, kind: i32) -> usize;
    fn native_build_facts_string(handle: *const c_void, kind: i32, index: usize,
        length: *mut usize) -> *const u8;
    fn native_build_facts_is_debuggable(handle: *const c_void) -> bool;
}

/// A borrowed handle to the original immutable Build state, retained by its process static.
#[derive(Debug, Eq, PartialEq)]
pub struct BootRuntimeAbiFacts { handle: *const c_void }

// The owner retains immutable fields for the entire process. This handle never frees them.
unsafe impl Send for BootRuntimeAbiFacts {}
unsafe impl Sync for BootRuntimeAbiFacts {}

/// Original Build initialization failure, not an empty/default snapshot.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RuntimeAbiFactsError(String);
impl std::fmt::Display for RuntimeAbiFactsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(&self.0) }
}
impl std::error::Error for RuntimeAbiFactsError {}

/// Returns a view of the shared owner's initialized state, including its retained failure.
pub fn boot_runtime_abi_facts() -> Result<Arc<BootRuntimeAbiFacts>, RuntimeAbiFactsError> {
    let mut error = [0 as c_char; 512];
    let handle = unsafe { native_build_facts_get(error.as_mut_ptr(), error.len()) };
    if handle.is_null() {
        return Err(RuntimeAbiFactsError(unsafe { CStr::from_ptr(error.as_ptr()) }
            .to_string_lossy().into_owned()));
    }
    Ok(Arc::new(BootRuntimeAbiFacts { handle }))
}

impl BootRuntimeAbiFacts {
    fn string(&self, kind: i32, index: usize) -> &str {
        let mut len = 0;
        // Original Rust owner guarantees valid UTF-8 and process-lifetime storage; the DSO
        // is a DT_NEEDED dependency, not a dynamically released application image.
        unsafe {
            let bytes = native_build_facts_string(self.handle, kind, index, &mut len);
            std::str::from_utf8_unchecked(std::slice::from_raw_parts(bytes, len))
        }
    }
    fn array(&self, kind: i32) -> Vec<&str> {
        let len = unsafe { native_build_facts_list_len(self.handle, kind) };
        (0..len).map(|index| self.string(kind, index)).collect()
    }
    /// Borrows the original Build.FINGERPRINT string, without a second persistent copy.
    pub fn build_fingerprint(&self) -> &str { self.string(0, 0) }
    /// Reads Build.IS_DEBUGGABLE from the same initialization as ABI/fingerprint fields.
    pub fn is_debuggable(&self) -> bool { unsafe { native_build_facts_is_debuggable(self.handle) } }
    /// Borrows SUPPORTED_ABIS entries in original order, with duplicates and inner empties.
    pub fn supported_abis(&self) -> Vec<&str> { self.array(1) }
    /// Borrows SUPPORTED_32_BIT_ABIS entries from the original Build allocation.
    pub fn supported_32_bit_abis(&self) -> Vec<&str> { self.array(2) }
    /// Borrows SUPPORTED_64_BIT_ABIS entries from the original Build allocation.
    pub fn supported_64_bit_abis(&self) -> Vec<&str> { self.array(3) }
    /// Original stateless VMRuntime ABI mapping, not another Build authority.
    pub fn instruction_set_for_abi(&self, abi: &str) -> Result<&'static str, RuntimeAbiFactsError> {
        vm::instruction_set_for_abi(abi)
    }
    /// Original VMRuntime.is64BitAbi, including unknown ABI failure.
    pub fn is_64_bit_abi(&self, abi: &str) -> Result<bool, RuntimeAbiFactsError> {
        self.instruction_set_for_abi(abi).map(is_64_bit_instruction_set)
    }
}
