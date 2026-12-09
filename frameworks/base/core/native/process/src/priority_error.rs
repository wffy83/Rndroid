// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Thin owned Process error shared by its typed platform calls and public APP SDK.

#[cfg(not(native_framework_libcore))]
extern crate self as native_process_priority_error;

use native_throwable_print_abi::leaf;
use native_thread_abi::{Failure, UncaughtFailure};
use std::{ffi::c_void, ptr::NonNull};
/// Original Process exception, retained through the consumer's actual catch boundary.
/// Holding table: leaf / owned / original error payload + trace / transfer or last Drop.
pub struct PriorityError(NonNull<c_void>);
// The shared leaf is immutable and independently retained, with owner-managed destruction.
unsafe impl Send for PriorityError {}
unsafe impl Sync for PriorityError {}
impl PriorityError {
    /// Transfer this one owned Process Throwable leaf through a narrow owner ABI.
    pub fn into_owned_handle(self) -> *mut c_void {
        let payload = self.0.as_ptr();
        std::mem::forget(self);
        payload
    }

    /// Reconstitutes a Process Throwable leaf transferred by the same shared owner.
    ///
    /// # Safety
    /// `payload` must be a non-null, unconsumed owned leaf from Process priority's ABI.
    pub unsafe fn from_owned_handle(payload: *mut c_void) -> Self {
        Self(NonNull::new(payload).expect("non-null Process priority error"))
    }

    /// Transfer the original exception to an existing Thread/Future error boundary.
    pub fn into_uncaught(self) -> UncaughtFailure {
        let payload = self.0.as_ptr();
        let complete = unsafe { (*leaf::native_throwable_leaf_view(payload).description).code() == 0 };
        std::mem::forget(self);
        UncaughtFailure { error: Failure { payload,
            destroy: Some(leaf::native_throwable_leaf_release),
            describe: complete.then_some(leaf::native_throwable_leaf_describe_utf8) },
            thread_death: false, print_stack: Some(leaf::native_throwable_leaf_print),
            readout: native_thread_abi::BorrowedException { context: payload,
                operations: native_throwable_print_abi::LocalExceptionReadout { print_no_args: None,
                    describe: complete.then_some(leaf::native_throwable_leaf_describe_utf8),
                    print_stack: Some(leaf::native_throwable_leaf_print),
                    leaf_view: Some(leaf::native_throwable_leaf_view),
                    root_view: None, get_cause: None, unknown_host: false, dead_system: false,
                    java_error: false, thread_death: false, runtime_exception: true } } }
    }
}
impl std::fmt::Display for PriorityError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // API: M:android.os.Process#getThreadPriority(int)
        unsafe extern "C" fn append(context: *mut c_void, bytes: *const u8, length: usize) {
            let output = &mut *context.cast::<String>();
            output.push_str(std::str::from_utf8(std::slice::from_raw_parts(bytes, length))
                .expect("original Process UTF-8 description"));
        }
        let mut text = String::new();
        unsafe {
            if (*leaf::native_throwable_leaf_view(self.0.as_ptr()).description).code() != 0 {
                return f.write_str("Original Process exception: description unavailable");
            }
            leaf::native_throwable_leaf_describe_utf8(self.0.as_ptr(),
                (&mut text as *mut String).cast(), append);
        }
        f.write_str(&text)
    }
}
impl std::fmt::Debug for PriorityError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { std::fmt::Display::fmt(self, f) }
}
impl std::error::Error for PriorityError {}
impl Drop for PriorityError {
    fn drop(&mut self) { unsafe { leaf::native_throwable_leaf_release(self.0.as_ptr()); } }
}

