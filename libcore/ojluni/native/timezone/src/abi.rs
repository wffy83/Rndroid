// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! java.util.TimeZone default-object and original class-monitor C boundary.
#![allow(missing_docs)]
pub use native_block_guard_abi::Failure;
use std::ffi::c_void;
pub type Text = unsafe extern "C" fn(*mut c_void, *const u8, usize);
#[repr(C)]
pub struct View {
    /// 0 success; 1 original ZoneInfo/factory error; 2 supplier failure; 3 IoUtils error; 4 allocation.
    pub code: i32,
    pub detail: i32,
    pub zone: *const c_void,
    pub supplier: *const Failure,
    pub file: *const native_io_utils_abi::View,
    pub message: *const u8,
    pub message_length: usize,
}
extern "C" {
    pub fn native_time_zone_default() -> *mut c_void;
    pub fn native_time_zone_default_ref() -> *mut c_void;
    pub fn native_time_zone_default_view(result: *const c_void, view: *mut View);
    pub fn native_time_zone_default_take(result: *mut c_void) -> *const c_void;
    pub fn native_time_zone_default_take_zone_failure(result: *mut c_void) -> *const c_void;
    pub fn native_time_zone_default_release(result: *mut c_void);
    /// Borrows a TimeZone query object, or null; stores a defensive clone before ICU invalidation.
    pub fn native_time_zone_set_default(zone: *const c_void);
    /// Original class monitor; must unlock on the same thread. Used by ICU's lock ordering.
    pub fn native_time_zone_monitor_enter() -> *mut c_void;
    pub fn native_time_zone_monitor_exit(guard: *mut c_void);
    pub fn native_time_zone_release(zone: *const c_void);
    pub fn native_time_zone_id(zone: *const c_void, context: *mut c_void, value: Text);
}
