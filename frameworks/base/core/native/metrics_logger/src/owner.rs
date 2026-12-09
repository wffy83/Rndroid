// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/logging/MetricsLogger.java
// Copyright (C) 2015 The Android Open Source Project

//! Process-shared Framework MetricsLogger constructor and its reached LogMaker.write path.

#[cfg(native_framework_libcore)]
use crate::native_event_log_client;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod log_maker;
pub use log_maker::{LogMaker, LogValue};

use native_event_log_client::write_event_array;
use native_throwable_print_abi::{leaf, BorrowedException, LocalExceptionReadout};
use once_cell::sync::OnceCell;
use std::{ffi::c_void, fmt, ptr::NonNull, sync::Arc};

const SYSUI_MULTI_ACTION: i32 = 524292;
const ACTION_DISPLAY_FOLD: i32 = 1594;
const ACTION_PHONE_ORIENTATION_CHANGED: i32 = 1659;
const FIELD_DISPLAY_ID: i32 = 1660;
const COUNTER_CATEGORY: i32 = 803;
const COUNTER_NAME: i32 = 799;
const COUNTER_BUCKET: i32 = 801;
const COUNTER_VALUE: i32 = 802;
const HISTOGRAM_CATEGORY: i32 = 804;
const TYPE_ACTION: i32 = 4;

/// Original LogMaker.serialize RuntimeException, retaining null message and captured stack.
pub struct MetricsLogError {
    exception: NonNull<c_void>,
    has_description: bool,
}
// The shared immutable Throwable leaf and its suppression monitor support concurrent readout.
unsafe impl Send for MetricsLogError {}
unsafe impl Sync for MetricsLogError {}

impl MetricsLogError {
    fn serialized_line_too_long() -> Self {
        extern "C" { fn native_stack_trace_capture() -> *mut c_void; }
        // Throwable construction captures before assigning its default null detailMessage.
        let trace = unsafe { native_stack_trace_capture() };
        let description = native_throwable_text_abi::Description::utf8(
            "java.lang.RuntimeException", None);
        let has_description = description.code() == 0;
        Self { exception: NonNull::new(unsafe {
            leaf::native_throwable_leaf_create(description, trace)
        }).expect("shared Throwable construction"), has_description }
    }

    /// Transfers the same exception through Throwable's existing owned-reference contract.
    /// The reference is the original leaf itself; this does not add a cause node or recapture.
    /// Its consumer must transfer or release the owned context using the supplied operation.
    pub fn into_throwable(self) -> native_throwable_print_abi::Cause {
        let owner = std::mem::ManuallyDrop::new(self);
        let payload = owner.exception.as_ptr();
        native_throwable_print_abi::Cause {
            context: payload,
            release: Some(leaf::native_throwable_leaf_release),
            describe: owner.has_description.then_some(leaf::native_throwable_leaf_describe_utf8),
            print_stack: Some(leaf::native_throwable_leaf_print),
            readout: BorrowedException { context: payload, operations: LocalExceptionReadout { print_no_args: None,
                describe: owner.has_description.then_some(leaf::native_throwable_leaf_describe_utf8),
                print_stack: Some(leaf::native_throwable_leaf_print),
                leaf_view: Some(leaf::native_throwable_leaf_view),
                runtime_exception: true, java_error: false, thread_death: false,
                root_view: None, get_cause: None, unknown_host: false, dead_system: false,
            } },
        }
    }
}
impl Drop for MetricsLogError {
    fn drop(&mut self) { unsafe { leaf::native_throwable_leaf_release(self.exception.as_ptr()); } }
}
impl fmt::Display for MetricsLogError {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output.write_str("java.lang.RuntimeException")
    }
}
impl fmt::Debug for MetricsLogError {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, output)
    }
}
impl std::error::Error for MetricsLogError {}

/// One original MetricsLogger instance, independent of the lazily allocated class logger.
pub struct MetricsLogger {
    _identity: Arc<()>,
}

// The empty original constructor has no observable raced-initialization side effects. This
// cell only protects Native reference publication; its lock is released before saveLog.
static CLASS_LOGGER: OnceCell<MetricsLogger> = OnceCell::new();

impl MetricsLogger {
    /// Original empty constructor; no logging, dependency lookup or new thread.
    pub fn new() -> Self { Self { _identity: Arc::new(()) } }

    fn get_logger() -> &'static Self { CLASS_LOGGER.get_or_init(Self::new) }

    fn save_log(&self, content: &LogMaker) -> Result<(), MetricsLogError> {
        let items = content.serialize()?;
        // Generated EventLogTags.writeSysuiMultiAction is void; liblog status is ignored.
        let _ = write_event_array(SYSUI_MULTI_ACTION, Some(&items));
        Ok(())
    }

    /// Original write(LogMaker); supplies TYPE_ACTION only when getType is TYPE_UNKNOWN.
    pub fn write(&self, content: &mut LogMaker) -> Result<(), MetricsLogError> {
        if content.get_type() == 0 { content.set_type(TYPE_ACTION); }
        self.save_log(content)
    }

    /// Original static action(LogMaker), evaluated after the caller constructs its argument.
    pub fn action(content: &mut LogMaker) -> Result<(), MetricsLogError> {
        Self::get_logger().write(content)
    }

    /// Original static count(Context,name,value); Context is not read by either method.
    pub fn count(name: &str, value: i32) -> Result<(), MetricsLogError> {
        let logger = Self::get_logger();
        let mut log = LogMaker::new(COUNTER_CATEGORY);
        log.put(COUNTER_NAME, LogValue::Text(name.to_utf16_vec()));
        log.put(COUNTER_VALUE, LogValue::Int32(value));
        logger.save_log(&log)
    }

    /// Original static histogram(Context,name,bucket); Context is not read.
    pub fn histogram(name: &str, bucket: i32) -> Result<(), MetricsLogError> {
        let logger = Self::get_logger();
        let mut log = LogMaker::new(HISTOGRAM_CATEGORY);
        log.put(COUNTER_NAME, LogValue::Text(name.to_utf16_vec()));
        log.put(COUNTER_BUCKET, LogValue::Int32(bucket));
        log.put(COUNTER_VALUE, LogValue::Int32(1));
        logger.save_log(&log)
    }

    /// Original retained DisplayFoldDurationLogger instance's LogMaker.write path.
    pub fn write_display_fold(&self, subtype: i32, package: Option<&str>, latency: Option<i64>)
        -> Result<(), MetricsLogError> {
        let mut log = LogMaker::new(ACTION_DISPLAY_FOLD);
        log.set_type(TYPE_ACTION).set_subtype(subtype);
        if let Some(latency) = latency { log.set_latency(latency); }
        else { log.set_package_name(package); }
        self.write(&mut log)
    }

    /// Original DisplayContent orientation-only write using that display's retained instance.
    pub fn write_phone_orientation(&self, orientation: i32, display_id: i32)
        -> Result<(), MetricsLogError> {
        let mut log = LogMaker::new(ACTION_PHONE_ORIENTATION_CHANGED);
        log.set_subtype(orientation).add_tagged_data(FIELD_DISPLAY_ID,
            Some(LogValue::Int32(display_id)));
        self.write(&mut log)
    }
}
impl Default for MetricsLogger {
    fn default() -> Self { Self::new() }
}
