// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/StrictMode.java
//   Copyright (C) 2010 The Android Open Source Project

//! Stateless access to the original shared StrictMode span owner.
use std::ffi::c_void;

extern "C" {
    fn native_strictmode_span_enter(
        bytes: *const u8,
        length: usize,
        result: *mut *mut c_void,
        context: *mut c_void,
        error: unsafe extern "C" fn(*mut c_void, i32, *const u8, usize),
    ) -> bool;
    fn native_strictmode_span_finish(span: *const c_void);
    fn native_strictmode_span_release(span: *mut c_void);
    fn native_strictmode_span_tags(
        context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u8, usize),
    );
}

/// Original invalid-name or Build property failure, preserving its kind and diagnostic.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NativeStrictModeSpanError {
    /// 10: IllegalArgumentException for the name; 1/2: original Build property error.
    pub code: i32,
    /// Original error message.
    pub message: String,
}
impl std::fmt::Display for NativeStrictModeSpanError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for NativeStrictModeSpanError {}

/// An original Span reference. finish is explicit, idempotent until original free-list reuse.
/// Drop releases this reference only: it must not end an unfinished span.
pub struct NativeStrictModeSpan {
    owner: *mut c_void,
}
// AOSP permits finish from another thread; all node state uses its creating thread's mutex.
unsafe impl Send for NativeStrictModeSpan {}
unsafe impl Sync for NativeStrictModeSpan {}
impl NativeStrictModeSpan {
    pub(in crate::native_strictmode_runtime) fn enter(name: Option<&str>) -> Result<Self, NativeStrictModeSpanError> {
        unsafe extern "C" fn error(context: *mut c_void, code: i32, bytes: *const u8, len: usize) {
            *context.cast::<Option<NativeStrictModeSpanError>>() =
                Some(NativeStrictModeSpanError {
                    code,
                    message: std::str::from_utf8_unchecked(std::slice::from_raw_parts(bytes, len))
                        .to_owned(),
                });
        }
        let (bytes, length) =
            name.map_or((std::ptr::null(), 0), |name| (name.as_ptr(), name.len()));
        let mut owner = std::ptr::null_mut();
        let mut cause: Option<NativeStrictModeSpanError> = None;
        if unsafe {
            native_strictmode_span_enter(
                bytes,
                length,
                &mut owner,
                (&mut cause as *mut Option<NativeStrictModeSpanError>).cast(),
                error,
            )
        } {
            Ok(Self { owner })
        } else {
            Err(cause.expect("span error callback"))
        }
    }

    /// Removes this span under its original thread's lock; repeated finish is a no-op.
    pub fn finish(&self) {
        unsafe { native_strictmode_span_finish(self.owner) }
    }
}
impl Drop for NativeStrictModeSpan {
    fn drop(&mut self) {
        unsafe { native_strictmode_span_release(self.owner) }
    }
}

pub(in crate::native_strictmode_runtime) fn current_tags() -> Option<Vec<String>> {
    unsafe extern "C" fn receive(context: *mut c_void, bytes: *const u8, len: usize) {
        (*context.cast::<Vec<String>>())
            .push(std::str::from_utf8_unchecked(std::slice::from_raw_parts(bytes, len)).to_owned());
    }
    let mut tags: Vec<String> = Vec::new();
    unsafe {
        native_strictmode_span_tags((&mut tags as *mut Vec<String>).cast(), receive);
    }
    if tags.is_empty() {
        None
    } else {
        Some(tags)
    }
}
