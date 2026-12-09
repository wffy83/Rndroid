// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless selected Android SDK operations on the one Framework receiver.
#![deny(missing_docs)]
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
extern "C" {
    fn native_timings_trace_log_sdk_new(
        tag: *const u16,
        length: usize,
        present: bool,
        trace_tag: u64,
        output: *mut Reference,
    ) -> *mut c_void;
    fn native_timings_trace_log_sdk_trace_begin(
        instance: *const c_void,
        name: *const u16,
        length: usize,
        present: bool,
    ) -> *mut c_void;
    fn native_timings_trace_log_sdk_trace_end(instance: *const c_void) -> *mut c_void;
}
fn span(value: Option<&[u16]>) -> (*const u16, usize, bool) {
    value.map_or((std::ptr::null(), 0, false), |value| {
        (value.as_ptr(), value.len(), true)
    })
}
fn result(error: *mut c_void) -> Result<(), CallbackFailure> {
    if error.is_null() {
        Ok(())
    } else {
        Err(unsafe { CallbackFailure::from_owned_handle(error) })
    }
}
/// original / owned same Framework reference / one timer's arrays/Thread fields / final drop.
pub struct TimingsTraceLog(Reference);
impl TimingsTraceLog {
    /// Original constructor, preserving null and arbitrary UTF-16 tag values.
    pub fn new(tag: Option<&[u16]>, trace_tag: u64) -> Result<Self, CallbackFailure> {
        let (data, length, present) = span(tag);
        let mut output = std::mem::MaybeUninit::uninit();
        result(unsafe {
            native_timings_trace_log_sdk_new(data, length, present, trace_tag, output.as_mut_ptr())
        })?;
        Ok(Self(unsafe { output.assume_init() }))
    }
    /// Original explicit begin; a null name is passed to the original Trace/log path unchanged.
    pub fn trace_begin(&self, name: Option<&[u16]>) -> Result<(), CallbackFailure> {
        let (data, length, present) = span(name);
        result(unsafe {
            native_timings_trace_log_sdk_trace_begin(self.0.as_ptr(), data, length, present)
        })
    }
    /// Original explicit end, with the same failure and creating-thread check.
    pub fn trace_end(&self) -> Result<(), CallbackFailure> {
        result(unsafe { native_timings_trace_log_sdk_trace_end(self.0.as_ptr()) })
    }
}
