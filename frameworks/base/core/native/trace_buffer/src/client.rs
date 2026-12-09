// Copyright (C) 2019 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! APP-only SDK for the two reached custom TraceBuffer constructors. Platform
//! owners use native_trace_buffer_owner directly; no buffer algorithm is copied.

#[cfg(not(native_framework_libcore))]
extern crate self as native_trace_buffer_client;

use std::{ffi::c_void, ptr::NonNull};
use native_application_abi::Reference;
extern "C" {
    fn native_trace_buffer_create_custom(capacity: i32, provider: *const Reference,
        dequeued: *const Reference, code: *const Reference) -> *const c_void;
    fn native_trace_buffer_release(buffer: *const c_void);
}
/// - handle / owned shared Framework buffer / actual APP constructor state / drop.
/// The underlying Reference contracts already require thread-safe retain/release.
pub struct TraceBuffer(NonNull<c_void>);
unsafe impl Send for TraceBuffer {}
unsafe impl Sync for TraceBuffer {}
impl TraceBuffer {
    /// Constructs the same Framework buffer with the actual APP callback owners.
    pub fn with_provider(capacity: i32, provider: &Reference, dequeued: &Reference,
        code: &Reference) -> Self {
        Self(NonNull::new(unsafe { native_trace_buffer_create_custom(capacity, provider,
            dequeued, code) }.cast_mut()).expect("original TraceBuffer allocation"))
    }
}
impl Drop for TraceBuffer {
    fn drop(&mut self) { unsafe { native_trace_buffer_release(self.0.as_ptr()) } }
}
