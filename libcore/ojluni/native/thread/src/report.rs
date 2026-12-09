// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: GPL-2.0-only WITH Classpath-exception-2.0
//! Final native-thread uncaught fallback. System owns the actual stderr stream.
use std::ffi::c_void;
use native_thread_abi::{UncaughtFailure, DispatchResult};
use native_system_output_abi as output;

#[cfg(native_framework_libcore)]
use crate::{native_system_output::OutputLease as Receiver,
    native_throwable_text::native_throwable_print_stream_target as stream_target};
#[cfg(not(native_framework_libcore))]
use native_throwable_print_abi::native_throwable_print_stream_target as stream_target;

#[cfg(not(native_framework_libcore))]
struct Receiver(*const c_void);
#[cfg(not(native_framework_libcore))]
impl Receiver {
    fn acquire(stderr: bool) -> Self {
        Self(unsafe { output::native_system_output_acquire(stderr) })
    }

    fn as_raw(&self) -> *const c_void { self.0 }

    unsafe fn text(&self, text: *const u16, length: usize, newline: bool) -> output::CallResult {
        unsafe { output::native_system_output_text(self.0, text, length, newline) }
    }
}
#[cfg(not(native_framework_libcore))]
impl Drop for Receiver {
    fn drop(&mut self) { unsafe { output::native_system_output_release(self.0); } }
}
struct Prefix { units: Vec<u16>, allocation_failed: bool }
fn name(prefix: &mut Prefix, units: &[u16]) {
    let length = units.len();
    // One complete String is passed to print; do not split the prefix into independent writes.
    const BEFORE: &str = "Exception in thread \"";
    const AFTER: &str = "\" ";
    let count = match length.checked_add(BEFORE.len() + AFTER.len()) {
        Some(count) if count <= i32::MAX as usize => count,
        _ => { prefix.allocation_failed = true; return; }
    };
    if prefix.units.try_reserve_exact(count).is_err() {
        prefix.allocation_failed = true;
        return;
    }
    prefix.units.extend(BEFORE.encode_utf16());
    prefix.units.extend_from_slice(units);
    prefix.units.extend(AFTER.encode_utf16());
}

// ABI-INTEROP: Thread::HandleUncaughtExceptions
unsafe extern "C" fn opaque_text(raw: *const c_void) -> output::Formatted {
    let failure = &*raw.cast::<native_thread_abi::Failure>();
    const MARKER: &str = "[Native diagnostic; stack unavailable]";
    let text = match failure.describe {
        Some(describe) => native_throwable_text_abi::native_throwable_text_described(
            MARKER.as_ptr(), MARKER.len(), failure.payload.cast_const(), describe),
        None => native_throwable_text_abi::native_throwable_text_utf16(
            MARKER.as_ptr(), MARKER.len(), std::ptr::null(), 0, false),
    };
    native_throwable_print_abi::formatted_text(text)
}

pub(super) unsafe fn unhandled(thread: *const c_void, failure: *const UncaughtFailure) -> DispatchResult {
    // Java evaluates receiver before the concatenation/getName, including a null receiver.
    let first = Receiver::acquire(true);
    let mut prefix = Prefix { units: Vec::new(), allocation_failed: false };
    let metadata = (*thread.cast::<super::Thread>()).metadata.lock().unwrap().clone()
        .expect("native thread metadata");
    name(&mut prefix, &metadata.name);
    drop(metadata);
    if prefix.allocation_failed { return DispatchResult::PrefixAllocation; }
    let result = first.text(prefix.units.as_ptr(), prefix.units.len(), false);
    // A print failure prevents the second field read and printStackTrace entirely.
    if !matches!(result, output::CallResult::Complete) { return DispatchResult::Output(result); }
    drop(first);
    let second = Receiver::acquire(true);
    let target = stream_target(second.as_raw());
    // The producer implements printStackTrace (including the null argument/whole-print lock).
    // Do not null-check here, merge receivers, or synthesize a stack at the dispatch boundary.
    match (*failure).print_stack {
        Some(print) => DispatchResult::Output(print((*failure).error.payload.cast_const(), &target)),
        // Opaque errors still carry their original owned payload and Display. Absence of a
        // structured stack never means success or permission to omit that actual failure.
        None => DispatchResult::Output((target.object)(target.receiver,
            (&(*failure).error as *const native_thread_abi::Failure).cast(), opaque_text)),
    }
}
