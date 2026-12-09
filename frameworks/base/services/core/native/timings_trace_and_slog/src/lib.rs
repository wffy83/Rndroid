// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/utils/TimingsTraceAndSlog.java
// Copyright (C) 2019 The Android Open Source Project

//! services/core/java/com/android/server/utils/TimingsTraceAndSlog.java, all members.

#[cfg(not(native_services_image))]
extern crate self as native_timings_trace_and_slog;

use native_framework::{
    native_handler_runtime::CallbackFailure,
    native_timings_trace_log::{SharedUtf16, TimingCalls, TimingsTraceLog},
};
use std::sync::Arc;
/// Original main-thread tag.
pub const SYSTEM_SERVER_TIMING_TAG: &str = "SystemServerTiming";
const SYSTEM_SERVER_TIMING_ASYNC_TAG: &str = "SystemServerTimingAsync";
const BOTTLENECK_DURATION_MS: i64 = -1;
/// Same original subclass receiver, composing its one Framework base.
/// - trace_log / original base member / shared state of this same object / final alias drop.
/// - tag / original member / same immutable Core String as the base tag / final alias drop.
/// Clone is a same-object loan for Runnables; copy_for_current_thread is the explicit Java copy ctor.
#[derive(Clone)]
pub struct TimingsTraceAndSlog {
    trace_log: Arc<TimingsTraceLog>,
    tag: Option<SharedUtf16>,
}
impl TimingsTraceAndSlog {
    /// Original default constructor.
    pub fn new() -> Result<Self, CallbackFailure> {
        Self::with_tag(SYSTEM_SERVER_TIMING_TAG)
    }
    /// Original newAsyncLog factory.
    pub fn new_async() -> Result<Self, CallbackFailure> {
        Self::with_tag(SYSTEM_SERVER_TIMING_ASYNC_TAG)
    }
    /// Original tag constructor for the existing native class-name/literal consumers.
    pub fn with_tag(tag: &str) -> Result<Self, CallbackFailure> {
        Self::with_tag_and_trace_tag(tag, 1 << 19)
    }
    /// Original custom-tag/custom-trace-tag constructor.
    pub fn with_tag_and_trace_tag(tag: &str, trace_tag: u64) -> Result<Self, CallbackFailure> {
        Self::from_string(Some(string(tag)?), trace_tag)
    }
    /// Same original constructor with a nullable, arbitrary UTF-16 Core String.
    pub fn from_string(
        tag: Option<SharedUtf16>,
        trace_tag: u64,
    ) -> Result<Self, CallbackFailure> {
        let trace_log = Arc::new(TimingsTraceLog::new(tag.clone(), trace_tag)?);
        Ok(Self { trace_log, tag })
    }
    /// Original copy constructor, taking the calling Thread and empty base arrays.
    pub fn copy_for_current_thread(&self) -> Result<Self, CallbackFailure> {
        Ok(Self {
            trace_log: Arc::new(self.trace_log.copy_for_current_thread()?),
            tag: self.tag.clone(),
        })
    }
    /// Native String argument binding for the original traceBegin override.
    pub fn trace_begin(&self, name: &str) -> Result<(), CallbackFailure> {
        TimingCalls::trace_begin(self, Some(string(name)?))
    }
    /// Same original parent traceEnd, including this object's virtual logDuration.
    pub fn trace_end(&self) -> Result<(), CallbackFailure> {
        TimingCalls::trace_end(self)
    }
    /// Original explicit duration call for existing native String arguments.
    pub fn log_duration(&self, name: &str, time_ms: i64) -> Result<(), CallbackFailure> {
        TimingCalls::log_duration(self, Some(&string(name)?), time_ms)
    }
    /// Inherited final original debug snapshot.
    pub fn get_unfinished_traces_for_debug(
        &self,
    ) -> Result<Vec<Option<SharedUtf16>>, CallbackFailure> {
        self.trace_log.get_unfinished_traces_for_debug()
    }
    /// Original toString, including String concatenation's null spelling.
    pub fn to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        let mut text = Vec::new();
        let tag = self
            .tag
            .as_ref()
            .map(|value| value.as_slice())
            .unwrap_or(&[110, 117, 108, 108]);
        text.try_reserve_exact(21 + tag.len())
            .map_err(|_| native_framework::native_throwable_sdk::out_of_memory_failure())?;
        text.extend("TimingsTraceAndSlog[".encode_utf16());
        text.extend_from_slice(tag);
        text.push(93);
        Ok(text)
    }
}
impl TimingCalls for TimingsTraceAndSlog {
    fn timing_base(&self) -> &TimingsTraceLog {
        &self.trace_log
    }
    fn trace_begin(&self, name: Option<SharedUtf16>) -> Result<(), CallbackFailure> {
        // Original override's Slog.d happens before the superclass thread assertion.
        native_framework::native_log_output::record_nullable(
            native_framework::native_log_output::SYSTEM,
            3,
            self.tag.as_ref().map(|value| value.as_slice()),
            name.as_ref().map(|value| value.as_slice()),
        )?;
        self.trace_log.trace_begin(name)
    }
    fn log_duration(
        &self,
        name: Option<&SharedUtf16>,
        time_ms: i64,
    ) -> Result<(), CallbackFailure> {
        self.trace_log.log_duration(name, time_ms)?;
        if BOTTLENECK_DURATION_MS > 0 && time_ms >= BOTTLENECK_DURATION_MS {
            let mut text = "Slow duration for ".encode_utf16().collect::<Vec<_>>();
            text.extend_from_slice(
                name.map(|value| value.as_slice())
                    .unwrap_or(&[110, 117, 108, 108]),
            );
            text.extend(format!(": {time_ms}ms").encode_utf16());
            native_framework::native_log_output::record_nullable(
                native_framework::native_log_output::SYSTEM,
                5,
                self.tag.as_ref().map(|value| value.as_slice()),
                Some(&text),
            )?;
        }
        Ok(())
    }
}
fn string(text: &str) -> Result<SharedUtf16, CallbackFailure> {
    let mut units = Vec::new();
    units
        .try_reserve_exact(text.encode_utf16().count())
        .map_err(|_| native_framework::native_throwable_sdk::out_of_memory_failure())?;
    units.extend(text.encode_utf16());
    Ok(Arc::new(units))
}
