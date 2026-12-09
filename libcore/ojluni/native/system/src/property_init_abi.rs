// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless ABI for System's original property-assignment initialization operations.
#![allow(missing_docs)]
#[repr(C)]
pub struct InitResult {
    /// 0 success; 1 getcwd errno; 2 allocation; 3 oversized String; 4 malformed assignment;
    /// 5 original Properties null value; 6 original uname returned null; 7 ICU metadata failure;
    /// 8 field initialization error (original Access code retained in error_number).
    pub code: i32,
    pub error_number: i32,
    /// Failing array index; earlier successfully parsed assignments are not rolled back.
    pub index: usize,
}
impl InitResult {
    pub fn new(code: i32, index: usize) -> Self {
        Self {
            code,
            error_number: 0,
            index,
        }
    }
}
#[repr(C)]
pub struct StartupResult {
    /// 0 success; phases 1/2 retired with VM paths; 3 platform; 4 special; 5 locale
    /// assignments; 6 hardcoded; 7 original fields/default-changeable initialization;
    /// 8 legacy-locale properties; phase 9 retired with VM Version; 10 lineSeparator.
    pub phase: i32,
    pub result: InitResult,
}
#[cfg(not(native_framework_libcore))]
extern "C" {
    /// Startup Android locale input; no VM property production or class-init readiness.
    pub fn native_system_initialize_android_properties(
        locale: *const std::ffi::c_char,
    ) -> StartupResult;
}
