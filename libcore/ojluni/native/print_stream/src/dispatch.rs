// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Ordinary PrintStream dispatch: String.valueOf(Object) precedes this monitor.
use super::*;
use native_print_stream_dispatch_abi::{CallResult, Format, Output, Text};
struct Lease(Text);
impl Drop for Lease {
    fn drop(&mut self) {
        if let Some(release) = self.0.release {
            unsafe { release(self.0.context) }
        }
    }
}
unsafe extern "C" fn text(p: *const c_void, s: *const u16, n: usize, line: bool) -> CallResult {
    // Original Strings have signed 32-bit lengths; this is an internal ABI precondition.
    assert!(n <= i32::MAX as usize);
    CallResult::print(native_print_stream_text(p, s, n as i32, line))
}
unsafe extern "C" fn object(
    p: *const c_void,
    object: *const c_void,
    format: Format,
    line: bool,
) -> CallResult {
    let formatted = format(object);
    let lease = Lease(formatted.text);
    if !formatted.failure.payload.is_null() {
        return CallResult::Format(formatted.failure);
    }
    if formatted.code != native_print_stream_dispatch_abi::FormatCode::Complete {
        return CallResult::FormatCode(formatted.code);
    }
    if line {
        text(p, lease.0.units, lease.0.length, true)
    } else {
        assert!(lease.0.length <= i32::MAX as usize);
        CallResult::print((*p.cast::<Stream>()).write_text(
            lease.0.units,
            lease.0.length as i32,
            false,
        ))
    }
}
unsafe extern "C" fn close(p: *const c_void) -> CallResult {
    CallResult::print(native_print_stream_close(p))
}
unsafe extern "C" fn with_lock(p: *const c_void, context: *mut c_void,
    body: native_print_stream_dispatch_abi::LockedBody) {
    let _monitor = (*p.cast::<Stream>()).monitor.enter();
    body(context);
}
/// # Safety
/// stream is a live ordinary PrintStream; the returned reference must be released once.
#[cfg_attr(not(native_core_print_stream), no_mangle)]
pub unsafe extern "C" fn native_print_stream_dispatch(stream: *const c_void) -> Output {
    native_print_stream_retain(stream);
    Output {
        context: stream,
        release: native_print_stream_release,
        text,
        object,
        close,
        with_lock,
        bytes: native_print_stream_write,
        flush: native_print_stream_flush,
    }
}
