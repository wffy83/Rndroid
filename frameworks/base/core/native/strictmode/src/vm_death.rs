// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/StrictMode.java
//   Copyright (C) 2010 The Android Open Source Project

//! StrictMode.onVmPolicyViolation: System.err -> Process.killProcess -> System.exit.
//! Field/stream state, shutdown hooks and launcher cleanup remain in their original owners.
#[allow(unused_imports)] // Some consumers are feature/test gated.
#[cfg(native_core_oj_image)]
use crate::native_runtime_shutdown as runtime_shutdown;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_runtime_shutdown as runtime_shutdown;
#[cfg(not(target_os = "android"))]
use native_runtime_shutdown as runtime_shutdown;

use native_utf16::EncodeUtf16 as _;
use super::NativeStrictModeVmError;
#[cfg(not(native_framework_libcore))]
use native_system_output_abi as output;
use native_system_output_abi::{CallResult, Failure};
use std::{ffi::c_void, fmt, sync::Arc};

/// Retains the original PrintStream result, including both owned failure payloads.
/// A print failure interrupts the death sequence; it is not replaced by logcat or ignored.
pub struct VmDeathOutputError { result: CallResult }
impl VmDeathOutputError {
    pub fn result(&self) -> &CallResult { &self.result }
}
// The System/PrintStream ABI's Failure contract explicitly permits cross-thread retained
// diagnostics and final destruction. No borrowed receiver or text is kept in this result.
unsafe impl Send for VmDeathOutputError {}
unsafe impl Sync for VmDeathOutputError {}
impl PartialEq for VmDeathOutputError {
    fn eq(&self, other: &Self) -> bool { std::ptr::eq(self, other) }
}
impl Eq for VmDeathOutputError {}

unsafe fn release_failure(failure: &Failure) {
    if !failure.payload.is_null() {
        failure.destroy.expect("original System output failure owner")(failure.payload);
    }
}
impl Drop for VmDeathOutputError {
    fn drop(&mut self) {
        unsafe {
            match &self.result {
                CallResult::Format(failure) => release_failure(failure),
                CallResult::Print(result) => {
                    release_failure(&result.primary.output.failure);
                    release_failure(&result.suppressed.output.failure);
                }
                _ => {}
            }
        }
    }
}
fn failure_text(failure: &Failure) -> String {
    unsafe extern "C" fn append(context: *mut c_void, bytes: *const u8, length: usize) {
        if length != 0 {
            (*context.cast::<Vec<u8>>()).extend_from_slice(std::slice::from_raw_parts(bytes, length));
        }
    }
    let mut bytes = Vec::<u8>::new();
    if !failure.payload.is_null() {
        if let Some(describe) = failure.describe {
            unsafe { describe(failure.payload, (&mut bytes as *mut Vec<u8>).cast(), append); }
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}
impl fmt::Display for VmDeathOutputError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.result {
            CallResult::Complete => f.write_str("complete"),
            CallResult::NullReceiver => f.write_str("System.err is null"),
            CallResult::Bounds { start, end, length } => write!(f, "String bounds {start}..{end}/{length}"),
            CallResult::FormatCode(code) => write!(f, "String format result {}", *code as i32),
            CallResult::Format(error) => f.write_str(&failure_text(error)),
            CallResult::Print(result) => {
                for (label, error) in [("primary", &result.primary), ("suppressed", &result.suppressed)] {
                    if error.kind != 0 {
                        write!(f, "{label}: stream={} coder={}/{} output={}/{} {}; ",
                            error.kind, error.coder_kind, error.detail, error.output.kind,
                            error.output.errno, failure_text(&error.output.failure))?;
                    }
                }
                Ok(())
            }
        }
    }
}
impl fmt::Debug for VmDeathOutputError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { fmt::Display::fmt(self, f) }
}
impl std::error::Error for VmDeathOutputError {}

#[cfg(not(native_framework_libcore))]
struct Receiver(*const c_void);
#[cfg(not(native_framework_libcore))]
impl Drop for Receiver {
    fn drop(&mut self) { unsafe { output::native_system_output_release(self.0); } }
}

pub(super) fn penalty_death() -> Result<(), NativeStrictModeVmError> {
    // Preserve field acquisition before argument evaluation and keep that receiver alive
    // through reentrant concrete-stream callbacks (which may replace System.err).
    #[cfg(native_framework_libcore)]
    let receiver = crate::native_system_output::OutputLease::acquire(true);
    #[cfg(not(native_framework_libcore))]
    let receiver = Receiver(unsafe { output::native_system_output_acquire(true) });
    let text: Vec<u16> = "StrictMode VmPolicy violation with POLICY_DEATH; shutting down."
        .to_utf16_vec();
    #[cfg(native_framework_libcore)]
    let result = unsafe { receiver.text(text.as_ptr(), text.len(), true) };
    #[cfg(not(native_framework_libcore))]
    let result = unsafe { output::native_system_output_text(receiver.0, text.as_ptr(), text.len(), true) };
    if !matches!(result, CallResult::Complete) {
        return Err(NativeStrictModeVmError::DeathOutput(Arc::new(VmDeathOutputError { result })));
    }
    drop(receiver);
    unsafe {
        crate::native_process_signal_client::kill_process(libc::getpid());
        // Same native exit callback/terminal owner after the original kill.
        runtime_shutdown::exit(10)
    }
}
