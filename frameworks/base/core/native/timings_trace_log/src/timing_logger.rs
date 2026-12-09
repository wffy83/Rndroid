// Copyright (C) 2007 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! android/util/TimingLogger.java, all declared members. The private split lists
//! use native vectors and unboxed times; none of their elements escapes the class.
#[cfg(native_framework_libcore)]
use crate::log_println as native_log_println;
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
use super::{u, SharedUtf16};
use native_handler_runtime::CallbackFailure;
use std::sync::Mutex;

/// Original five fields. These short storage guards are not an added operation
/// monitor: no clock, logging, virtual call, or Throwable construction holds one.
/// - tag / original String member / filtering and record tag / reset or final drop.
/// - label / original String member / record prefix / reset or final drop.
/// - splits / owned original list contents / elapsed times / clear or final drop.
/// - split_labels / original String list members / per-split text / clear or final drop.
struct Fields {
    tag: Option<SharedUtf16>,
    label: Option<SharedUtf16>,
    disabled: bool,
    splits: Option<Vec<i64>>,
    split_labels: Option<Vec<Option<SharedUtf16>>>,
}

/// Original deprecated split timer, embedded in the same Framework artifact as
/// TimingsTraceLog. Its instance owns only the five original fields above.
/// - fields / owned member storage / original tag, label and two lists / final drop.
pub struct TimingLogger {
    fields: Mutex<Fields>,
}

/// Original overridable methods. Calls between reset overloads and addSplit
/// retain dispatch on the same actual receiver, without a second timer state.
pub trait TimingLoggerCalls {
    /// Original receiver fields, composed by a concrete subclass if required.
    fn timing_logger_base(&self) -> &TimingLogger;

    /// Original reset(String,String): store both Strings, then call virtual reset().
    fn reset(
        &self,
        tag: Option<SharedUtf16>,
        label: Option<SharedUtf16>,
    ) -> Result<(), CallbackFailure> {
        self.timing_logger_base().set_tag_and_label(tag, label);
        self.reset_current()
    }

    /// Original reset(): sample verbosity and call virtual addSplit(null).
    fn reset_current(&self) -> Result<(), CallbackFailure> {
        self.timing_logger_base()
            .reset_with(|| self.add_split(None))
    }

    /// Original addSplit(String); disabled timers sample neither clock nor label.
    fn add_split(&self, label: Option<SharedUtf16>) -> Result<(), CallbackFailure> {
        self.timing_logger_base().add_split_base(label)
    }

    /// Original dumpToLog(): one main-buffer Log.d record for each original call.
    fn dump_to_log(&self) -> Result<(), CallbackFailure> {
        self.timing_logger_base().dump_to_log_base()
    }
}

impl TimingLoggerCalls for TimingLogger {
    fn timing_logger_base(&self) -> &TimingLogger {
        self
    }
}

impl TimingLogger {
    fn fields(&self) -> std::sync::MutexGuard<'_, Fields> {
        self.fields
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
    /// Original constructor. Native subclass construction may assemble its
    /// receiver around the zeroed base before the constructor's virtual reset.
    pub fn new(
        tag: Option<SharedUtf16>,
        label: Option<SharedUtf16>,
    ) -> Result<Self, CallbackFailure> {
        Self::construct(tag, label, |base| base)
    }

    /// Native construction facet for the original constructor's virtual call;
    /// this allocates no parallel base and invokes reset on the actual receiver.
    pub fn construct<T: TimingLoggerCalls>(
        tag: Option<SharedUtf16>,
        label: Option<SharedUtf16>,
        assemble: impl FnOnce(Self) -> T,
    ) -> Result<T, CallbackFailure> {
        let receiver = assemble(Self {
            fields: Mutex::new(Fields {
                tag: None,
                label: None,
                disabled: false,
                splits: None,
                split_labels: None,
            }),
        });
        receiver.reset(tag, label)?;
        Ok(receiver)
    }

    /// Original two-argument reset, on a base receiver.
    pub fn reset(
        &self,
        tag: Option<SharedUtf16>,
        label: Option<SharedUtf16>,
    ) -> Result<(), CallbackFailure> {
        TimingLoggerCalls::reset(self, tag, label)
    }

    /// Original no-argument reset, retaining the last tag and label.
    pub fn reset_current(&self) -> Result<(), CallbackFailure> {
        TimingLoggerCalls::reset_current(self)
    }

    /// Original split append, retaining the nullable same Core String.
    pub fn add_split(&self, label: Option<SharedUtf16>) -> Result<(), CallbackFailure> {
        TimingLoggerCalls::add_split(self, label)
    }

    /// Original log dump, without clearing either split list.
    pub fn dump_to_log(&self) -> Result<(), CallbackFailure> {
        TimingLoggerCalls::dump_to_log(self)
    }

    fn set_tag_and_label(&self, tag: Option<SharedUtf16>, label: Option<SharedUtf16>) {
        let retired = {
            let mut fields = self.fields();
            (
                std::mem::replace(&mut fields.tag, tag),
                std::mem::replace(&mut fields.label, label),
            )
        };
        drop(retired);
    }

    fn disabled(&self) -> bool {
        self.fields().disabled
    }

    fn reset_with(
        &self,
        add: impl FnOnce() -> Result<(), CallbackFailure>,
    ) -> Result<(), CallbackFailure> {
        let tag = self.fields().tag.clone();
        let disabled = !native_log_println::is_loggable_checked(
            tag.as_ref().map(|value| value.as_slice()),
            native_log_println::VERBOSE,
        )?;
        {
            let mut fields = self.fields();
            fields.disabled = disabled;
        }
        if disabled {
            return Ok(());
        }
        let existing = self.fields().splits.is_some();
        if !existing {
            // ArrayList()'s empty storage allocates on the first actual add.
            self.fields().splits = Some(Vec::new());
            self.fields().split_labels = Some(Vec::new());
        } else {
            self.fields()
                .splits
                .as_mut()
                .expect("original initialized splits")
                .clear();
            // Retire each original String outside storage guards, in clear's order.
            let length = self
                .fields()
                .split_labels
                .as_ref()
                .expect("paired original labels")
                .len();
            for index in 0..length {
                let retired = self
                    .fields()
                    .split_labels
                    .as_mut()
                    .expect("paired original labels")[index]
                    .take();
                drop(retired);
            }
            self.fields()
                .split_labels
                .as_mut()
                .expect("paired original labels")
                .clear();
        }
        add()
    }

    fn add_split_base(&self, label: Option<SharedUtf16>) -> Result<(), CallbackFailure> {
        if self.disabled() {
            return Ok(());
        }
        let now = native_handler_runtime::elapsed_realtime_millis() as i64;
        let reserved = {
            let mut fields = self.fields();
            fields.splits.as_mut().map(|splits| splits.try_reserve(1))
        };
        reserved
            .ok_or_else(null_splits)?
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        self.fields()
            .splits
            .as_mut()
            .expect("original allocated split list")
            .push(now);
        let reserved = {
            let mut fields = self.fields();
            fields
                .split_labels
                .as_mut()
                .map(|labels| labels.try_reserve(1))
        };
        reserved
            .ok_or_else(null_labels)?
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        self.fields()
            .split_labels
            .as_mut()
            .expect("original allocated labels list")
            .push(label);
        Ok(())
    }

    fn split(&self, index: i32) -> Result<i64, CallbackFailure> {
        let value = {
            let fields = self.fields();
            fields
                .splits
                .as_ref()
                .map(|splits| (splits.get(index as usize).copied(), splits.len()))
        };
        let (value, length) = value.ok_or_else(null_splits)?;
        value.ok_or_else(|| index_failure(index, length))
    }

    fn split_label(&self, index: i32) -> Result<Option<SharedUtf16>, CallbackFailure> {
        let value = {
            let fields = self.fields();
            fields
                .split_labels
                .as_ref()
                .map(|labels| (labels.get(index as usize).cloned(), labels.len()))
        };
        let (value, length) = value.ok_or_else(null_labels)?;
        value.ok_or_else(|| index_failure(index, length))
    }

    fn split_count(&self) -> Result<usize, CallbackFailure> {
        let count = self.fields().splits.as_ref().map(Vec::len);
        count.ok_or_else(null_splits)
    }

    fn record(&self, suffix: &[Option<&[u16]>]) -> Result<(), CallbackFailure> {
        // Java evaluates mTag, then mLabel, before StringBuilder and Log.d.
        let (tag, label) = {
            let fields = self.fields();
            (fields.tag.clone(), fields.label.clone())
        };
        let builder = native_core_oj::native_string_builder::StringBuilder::new()
            .map_err(super::builder_failure)?;
        builder
            .append_utf16(label.as_ref().map(|value| value.as_slice()))
            .map_err(super::builder_failure)?;
        for part in suffix {
            builder
                .append_utf16(*part)
                .map_err(super::builder_failure)?;
        }
        let text = builder.string_value().map_err(super::builder_failure)?;
        crate::native_log_output::debug_nullable(
            crate::native_log_output::MAIN,
            tag.as_ref().map(|value| value.as_slice()),
            Some(&text),
        )
        .map(|_| ())
    }

    fn dump_to_log_base(&self) -> Result<(), CallbackFailure> {
        if self.disabled() {
            return Ok(());
        }
        self.record(&[Some(&u(": begin"))])?;
        let first = self.split(0)?;
        let mut now = first;
        let mut index = 1i32;
        while (index as usize) < self.split_count()? {
            now = self.split(index)?;
            let label = self.split_label(index)?;
            let previous = self.split(index.wrapping_sub(1))?;
            let duration =
                native_core_oj::native_long_sdk_owner::decimal_string(now.wrapping_sub(previous))?;
            self.record(&[
                Some(&u(":      ")),
                Some(&duration),
                Some(&u(" ms, ")),
                label.as_ref().map(|value| value.as_slice()),
            ])?;
            index = index.wrapping_add(1);
        }
        let duration =
            native_core_oj::native_long_sdk_owner::decimal_string(now.wrapping_sub(first))?;
        self.record(&[Some(&u(": end, ")), Some(&duration), Some(&u(" ms"))])
    }
}

fn index_failure(index: i32, length: usize) -> CallbackFailure {
    native_throwable_sdk::index_out_of_bounds_message(Some(&u(&format!(
        "Index {index} out of bounds for length {length}"
    ))))
}
fn null_splits() -> CallbackFailure {
    native_throwable_sdk::null_pointer_failure()
}
fn null_labels() -> CallbackFailure {
    native_throwable_sdk::null_pointer_failure()
}
