// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/res/Resources.java
// Copyright (C) 2006 The Android Open Source Project

//! Original AssetManager XML-open exception, retained until Resources wraps its cause.
use std::ffi::c_void;
extern "C" {
    fn native_stack_trace_capture() -> *mut c_void;
    fn native_stack_trace_release(trace: *mut c_void);
}

/// FileNotFoundException data created at the native XML-open failure boundary, not by Log.
#[derive(Debug, Eq, PartialEq)]
pub struct XmlFileNotFound {
    /// Full original message; not reconstructed from a bounded bridge diagnostic buffer.
    pub message: String,
    /// ResourcesImpl's outer message, assigned only when its catch is actually reached.
    pub resources_message: Option<String>,
    trace: *mut c_void,
}
// The captured stack is immutable, uniquely retained, and released by its shared owner.
unsafe impl Send for XmlFileNotFound {}
unsafe impl Sync for XmlFileNotFound {}
impl XmlFileNotFound {
    pub(crate) fn new(message: String) -> Self {
        Self { message, resources_message: None, trace: unsafe { native_stack_trace_capture() } }
    }
    /// Adopts the original XML-open capture across the synchronous Resources C boundary.
    /// The producer must have transferred this trace exactly once with `take_trace`.
    pub(crate) fn from_transferred_trace(message: String, trace: *mut c_void) -> Self {
        Self { message, resources_message: None, trace }
    }
    /// Transfers the capture into the original shared Throwable fields exactly once.
    pub fn take_trace(&mut self) -> *mut c_void { std::mem::replace(&mut self.trace, std::ptr::null_mut()) }
}
impl Drop for XmlFileNotFound {
    fn drop(&mut self) { if !self.trace.is_null() { unsafe { native_stack_trace_release(self.trace) }; } }
}
