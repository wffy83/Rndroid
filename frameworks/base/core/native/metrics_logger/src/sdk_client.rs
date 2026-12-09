// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/logging/MetricsLogger.java
// Copyright (C) 2015 The Android Open Source Project

//! Narrow SDK for the same Framework MetricsLogger instance.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::MaybeUninit};

/// Owned original Framework MetricsLogger, without dependencies on its Rust state.
#[derive(Clone)]
pub struct MetricsLogger(Reference);

impl MetricsLogger {
    /// Original implicit MetricsLogger constructor.
    pub fn new() -> Self {
        extern "C" { fn native_metrics_logger_sdk_new(output: *mut Reference); }
        let mut output = MaybeUninit::uninit();
        unsafe {
            native_metrics_logger_sdk_new(output.as_mut_ptr());
            Self(output.assume_init())
        }
    }

    /// Writes one original LogMaker event with Integer tagged data. The
    /// Framework owner constructs and writes the data at this synchronous call.
    pub fn write_integer_tags(&self, category: i32, event_type: i32, subtype: i32,
        tags: &[[i32; 2]]) -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_metrics_logger_sdk_write_integer_tags(logger: *const Reference, category: i32,
                event_type: i32, subtype: i32, tags: *const [i32; 2], length: usize) -> *mut c_void;
        }
        let failure = unsafe {
            native_metrics_logger_sdk_write_integer_tags(&self.0, category, event_type, subtype,
                tags.as_ptr(), tags.len())
        };
        if failure.is_null() { Ok(()) } else {
            Err(unsafe { CallbackFailure::from_owned_handle(failure) })
        }
    }
}
