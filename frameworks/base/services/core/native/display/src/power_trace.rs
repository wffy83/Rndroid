// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! No private tracing owner: these original display calls use process-shared libcutils.
use std::ffi::{c_char, CString};
extern "C" {
    fn native_display_power_trace_enabled() -> bool;
    fn native_display_power_trace_begin(name: *const c_char);
    fn native_display_power_trace_end();
    fn native_display_power_trace_counter(name: *const c_char, value: i32);
    fn native_display_power_trace_track_begin(track: *const c_char, name: *const c_char, cookie: i32);
    fn native_display_power_trace_track_end(track: *const c_char, cookie: i32);
}
// All names are the original fixed labels plus formatted integer/float display values.
fn name(value: &str) -> CString { CString::new(value).expect("display trace label has no NUL") }
pub(in crate::display_service) fn enabled() -> bool { unsafe { native_display_power_trace_enabled() } }
pub(in crate::display_service) fn begin(value: &str) { unsafe { native_display_power_trace_begin(name(value).as_ptr()); } }
pub(in crate::display_service) fn end() { unsafe { native_display_power_trace_end(); } }
pub(in crate::display_service) struct Scope;
impl Scope { pub fn begin(value: &str) -> Self { unsafe { native_display_power_trace_begin(name(value).as_ptr()); } Self } }
impl Drop for Scope { fn drop(&mut self) { unsafe { native_display_power_trace_end(); } } }
pub(in crate::display_service) fn counter(label: &str, value: i32) { unsafe { native_display_power_trace_counter(name(label).as_ptr(), value); } }
pub(in crate::display_service) fn track_begin(track: &str, label: &str, cookie: i32) {
    unsafe { native_display_power_trace_track_begin(name(track).as_ptr(), name(label).as_ptr(), cookie); }
}
pub(in crate::display_service) fn track_end(track: &str, cookie: i32) { unsafe { native_display_power_trace_track_end(name(track).as_ptr(), cookie); } }
