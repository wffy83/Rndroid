// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure System API calls and the lifetime of the original captured line-separator String.
use std::ffi::c_void;
mod exception_log;
pub use exception_log::{log_error_record, log_error_with_exception, log_info_with_exception, stack_trace_or_summary};

/// Immutable original String projection. Its backing remains in the core-oj producer.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct StringReference {
    /// Borrowed UTF-16 code units; null and an empty retained String remain distinct.
    pub units: *const u16,
    /// Number of code units.
    pub length: usize,
    /// Opaque original immutable String reference, null only if no field was captured.
    pub data: *const c_void,
    /// Retains that same original String.
    pub retain: unsafe extern "C" fn(*const c_void),
    /// Releases one original String reference.
    pub release: unsafe extern "C" fn(*const c_void),
}
/// One lease of the original System.lineSeparator field; no property table is exposed.
pub struct LineSeparator(StringReference);
impl LineSeparator {
    /// Original code units, including any unpaired surrogate.
    pub fn units(&self) -> &[u16] {
        if self.0.length == 0 { &[] }
        else { unsafe { std::slice::from_raw_parts(self.0.units, self.0.length) } }
    }
}
impl Clone for LineSeparator {
    fn clone(&self) -> Self { unsafe { (self.0.retain)(self.0.data) }; Self(self.0) }
}
impl Drop for LineSeparator {
    fn drop(&mut self) { unsafe { (self.0.release)(self.0.data) }; }
}
#[cfg(not(native_framework_libcore))]
extern "C" {
    fn native_system_sdk_line_separator() -> StringReference;
    fn native_system_current_time_millis() -> i64;
}
/// Acquires the original captured field; an unpublished/null field is not an empty String.
pub fn line_separator() -> Option<LineSeparator> {
    #[cfg(native_framework_libcore)]
    let reference = crate::native_system_property_object::sdk_line_separator();
    #[cfg(not(native_framework_libcore))]
    let reference = unsafe { native_system_sdk_line_separator() };
    if reference.data.is_null() { None } else { Some(LineSeparator(reference)) }
}
/// Calls the original System.currentTimeMillis clock operation, with no local clock/cache.
#[cfg(not(native_framework_libcore))]
pub fn current_time_millis() -> i64 { unsafe { native_system_current_time_millis() } }

#[cfg(native_framework_libcore)]
pub use crate::native_system_time::current_time_millis;
