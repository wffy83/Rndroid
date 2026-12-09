// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/TimingsTraceLog.java
//   Copyright (C) 2016 The Android Open Source Project

//! frameworks/base/core/java/android/util/TimingsTraceLog.java, all declared members.
//! Each original receiver owns its own timing arrays and logical creating Thread.
#[cfg(native_framework_libcore)]
use crate::native_trace_client;
#[cfg(native_core_oj_image)]
#[cfg(native_framework_libcore)]
use crate::native_build_time;

use crate::native_core_oj;
pub use native_core_oj::native_java_lang_string::value::SharedUtf16;
use native_core_oj::native_string_builder::{Error as BuilderError, StringBuilder};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex};
mod sdk_owner;
mod timing_logger;
/// Original android.util.TimingLogger, sharing the Framework timing owner crate.
pub use timing_logger::{TimingLogger, TimingLoggerCalls};
const MAX_NESTED_CALLS: i32 = 10;

/// names / original array members / last names, including finished slots / overwrite or final drop.
/// times / original private primitive array / paired start times / final drop.
struct Fields {
    names: Option<Vec<Option<SharedUtf16>>>,
    times: Option<Vec<i64>>,
    level: i32,
}
/// Same original receiver, with short data locks rather than a lock across virtual logDuration.
/// - tag / original member / log tag, retaining nullable same Core String / final drop.
/// - fields / owned original arrays/depth / debug timing stack / final drop.
/// DEBUG_BOOT_TIME is derived from the same immutable process-shared Build.IS_USER;
/// this per-instance immutable value introduces no second Build snapshot.
pub struct TimingsTraceLog {
    tag: Option<SharedUtf16>,
    trace_tag: u64,
    thread_id: i64,
    debug_boot_time: bool,
    max_nested_calls: i32,
    fields: Mutex<Fields>,
}
/// Original overridable methods. A subclass composes the same base object and
/// traceEnd dispatches its actual logDuration after committing the depth change.
pub trait TimingCalls {
    /// Original superclass fields, never a second timing stack.
    fn timing_base(&self) -> &TimingsTraceLog;
    /// Original default Slog.v implementation.
    fn log_duration(
        &self,
        name: Option<&SharedUtf16>,
        time_ms: i64,
    ) -> Result<(), CallbackFailure> {
        self.timing_base().log_duration(name, time_ms)
    }
    /// Original traceBegin; a subclass override may perform its own prefix before calling the base.
    fn trace_begin(&self, name: Option<SharedUtf16>) -> Result<(), CallbackFailure> {
        self.timing_base().trace_begin(name)
    }
    /// Same base traceEnd, with this receiver's virtual logDuration.
    fn trace_end(&self) -> Result<(), CallbackFailure> {
        self.timing_base()
            .end_with(|name, duration| self.log_duration(name, duration))
    }
}
impl TimingCalls for TimingsTraceLog {
    fn timing_base(&self) -> &TimingsTraceLog {
        self
    }
}
impl TimingsTraceLog {
    /// Original two-argument constructor, including the class's non-user default limit.
    pub fn new(tag: Option<SharedUtf16>, trace_tag: u64) -> Result<Self, CallbackFailure> {
        let debug = !native_build_time::is_user().map_err(CallbackFailure::new)?;
        Self::construct(
            tag,
            trace_tag,
            if debug { MAX_NESTED_CALLS } else { -1 },
            debug,
        )
    }
    /// Original testing-visible three-argument constructor; a nonpositive limit allocates no arrays.
    pub fn with_max_nested_calls(
        tag: Option<SharedUtf16>,
        trace_tag: u64,
        maximum: i32,
    ) -> Result<Self, CallbackFailure> {
        let debug = !native_build_time::is_user().map_err(CallbackFailure::new)?;
        Self::construct(tag, trace_tag, maximum, debug)
    }
    fn construct(
        tag: Option<SharedUtf16>,
        trace_tag: u64,
        maximum: i32,
        debug: bool,
    ) -> Result<Self, CallbackFailure> {
        let thread_id = current_identity()?.id;
        let names = Self::create_names(maximum)?;
        let times = Self::create_times(maximum)?;
        Ok(Self {
            tag,
            trace_tag,
            thread_id,
            debug_boot_time: debug,
            max_nested_calls: maximum,
            fields: Mutex::new(Fields {
                names,
                times,
                level: -1,
            }),
        })
    }
    /// Original protected copy constructor: same tag/limit, current Thread, empty arrays, copied depth.
    pub fn copy_for_current_thread(&self) -> Result<Self, CallbackFailure> {
        let copy = Self::construct(
            self.tag.clone(),
            self.trace_tag,
            self.max_nested_calls,
            self.debug_boot_time,
        )?;
        copy.fields
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .level = self
            .fields
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .level;
        Ok(copy)
    }
    fn create_names(maximum: i32) -> Result<Option<Vec<Option<SharedUtf16>>>, CallbackFailure> {
        if maximum <= 0 {
            return Ok(None);
        }
        let mut names = Vec::new();
        names
            .try_reserve_exact(maximum as usize)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        names.resize_with(maximum as usize, || None);
        Ok(Some(names))
    }
    fn create_times(maximum: i32) -> Result<Option<Vec<i64>>, CallbackFailure> {
        if maximum <= 0 {
            return Ok(None);
        }
        let mut times = Vec::new();
        times
            .try_reserve_exact(maximum as usize)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        times.resize(maximum as usize, 0);
        Ok(Some(times))
    }
    /// Original thread assertion, actual Trace.begin, then bounded timing push.
    pub fn trace_begin(&self, name: Option<SharedUtf16>) -> Result<(), CallbackFailure> {
        self.assert_same_thread()?;
        native_trace_client::trace_begin_utf16(
            self.trace_tag,
            name.as_ref().map(|value| value.as_slice()),
        );
        if !self.debug_boot_time {
            return Ok(());
        }
        let level = self
            .fields
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .level;
        if level.wrapping_add(1) >= self.max_nested_calls {
            let message = message(&[
                Some(&u("not tracing duration of '")),
                name.as_ref().map(|value| value.as_slice()),
                Some(&u("' because already reached ")),
                Some(&native_core_oj::native_long_sdk_owner::decimal_string(
                    i64::from(self.max_nested_calls),
                )?),
                Some(&u(" levels")),
            ])?;
            return self.record(5, &message);
        }
        {
            let mut fields = self
                .fields
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.level = fields.level.wrapping_add(1);
            let index = fields.level as usize;
            fields
                .names
                .as_mut()
                .expect("positive original limit allocated the names array")[index] = name;
        }
        let now = native_handler_runtime::elapsed_realtime_millis() as i64;
        let mut fields = self
            .fields
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let index = fields.level as usize;
        fields
            .times
            .as_mut()
            .expect("positive original limit allocated the times array")[index] = now;
        Ok(())
    }
    /// Original explicit end on a base receiver.
    pub fn trace_end(&self) -> Result<(), CallbackFailure> {
        TimingCalls::trace_end(self)
    }
    fn end_with(
        &self,
        duration: impl FnOnce(Option<&SharedUtf16>, i64) -> Result<(), CallbackFailure>,
    ) -> Result<(), CallbackFailure> {
        self.assert_same_thread()?;
        native_trace_client::trace_end(self.trace_tag);
        if !self.debug_boot_time {
            return Ok(());
        }
        let selected = {
            let fields = self
                .fields
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.level < 0 {
                None
            } else {
                let index = fields.level as usize;
                Some((
                    fields.names.as_ref().expect("original active names array")[index].clone(),
                    fields.times.as_ref().expect("original active times array")[index],
                ))
            }
        };
        let Some((name, start)) = selected else {
            return self.record(5, &u("traceEnd called more times than traceBegin"));
        };
        let time = (native_handler_runtime::elapsed_realtime_millis() as i64).wrapping_sub(start);
        {
            let mut fields = self
                .fields
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.level = fields.level.wrapping_sub(1);
        }
        duration(name.as_ref(), time)
    }
    fn assert_same_thread(&self) -> Result<(), CallbackFailure> {
        let current = native_thread_client::Thread::current();
        let identity = current
            .identity_fields()
            .ok_or_else(thread_identity_failure)?;
        if identity.id == self.thread_id {
            return Ok(());
        }
        let (_, name) = current.identity().ok_or_else(thread_identity_failure)?;
        let text = message(&[Some(&u("Instance of TimingsTraceLog can only be called from the thread it was created on (tid: ")),
            Some(&native_core_oj::native_long_sdk_owner::decimal_string(self.thread_id)?), Some(&u("), but was from ")), Some(&name),
            Some(&u(" (tid: ")), Some(&native_core_oj::native_long_sdk_owner::decimal_string(identity.id)?), Some(&u(")"))])?;
        Err(native_throwable_sdk::illegal_state_message(Some(&text)))
    }
    /// Original virtual default, without a thread assertion.
    pub fn log_duration(
        &self,
        name: Option<&SharedUtf16>,
        time_ms: i64,
    ) -> Result<(), CallbackFailure> {
        let text = message(&[
            name.map(|value| value.as_slice()),
            Some(&u(" took to complete: ")),
            Some(&native_core_oj::native_long_sdk_owner::decimal_string(
                time_ms,
            )?),
            Some(&u("ms")),
        ])?;
        self.record(2, &text)
    }
    fn record(&self, priority: i32, text: &[u16]) -> Result<(), CallbackFailure> {
        crate::native_log_output::record_nullable(
            crate::native_log_output::SYSTEM,
            priority,
            self.tag.as_ref().map(|value| value.as_slice()),
            Some(text),
        )
        .map(|_| ())
    }
    /// Original final debug snapshot, retaining each same nullable String in order.
    /// Completed slots remain owned by this instance until overwritten or dropped.
    pub fn get_unfinished_traces_for_debug(
        &self,
    ) -> Result<Vec<Option<SharedUtf16>>, CallbackFailure> {
        let fields = self
            .fields
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if fields.times.is_none() || fields.level < 0 {
            return Ok(Vec::new());
        }
        let length = fields.level as usize + 1;
        let mut result = Vec::new();
        result
            .try_reserve_exact(length)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        result.extend_from_slice(
            &fields
                .names
                .as_ref()
                .expect("matching original names array")[..length],
        );
        Ok(result)
    }
}
fn current_identity() -> Result<native_thread_client::Identity, CallbackFailure> {
    native_thread_client::Thread::current()
        .identity_fields()
        .ok_or_else(thread_identity_failure)
}
fn thread_identity_failure() -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        "Core Thread.currentThread returned an invalid original Thread reference",
    ))
}
fn u(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}
fn message(parts: &[Option<&[u16]>]) -> Result<Arc<Vec<u16>>, CallbackFailure> {
    let builder = StringBuilder::new().map_err(builder_failure)?;
    for part in parts {
        builder.append_utf16(*part).map_err(builder_failure)?;
    }
    builder.string_value().map_err(builder_failure)
}
fn builder_failure(error: BuilderError) -> CallbackFailure {
    match error {
        BuilderError::Allocation(message) => {
            native_throwable_sdk::out_of_memory_message(message.as_deref().map(u).as_deref())
        }
        BuilderError::StringBounds(message) => {
            native_throwable_sdk::string_index_out_of_bounds_message(Some(&u(&message)))
        }
        BuilderError::Bounds(message) => {
            native_throwable_sdk::index_out_of_bounds_message(Some(&u(&message)))
        }
        BuilderError::NegativeSize(length) => {
            native_throwable_sdk::negative_array_size_message(Some(&u(&length.to_string())))
        }
        BuilderError::ArrayBounds { length, index } => {
            native_throwable_sdk::array_index_out_of_bounds_message(Some(&u(&format!(
                "length={length}; index={index}"
            ))))
        }
    }
}
