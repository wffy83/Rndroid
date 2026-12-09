// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/SystemConfigFileCommitEventLogger.java
//   Copyright (C) 2020 The Android Open Source Project

//! frameworks/base/core/java/android/util/SystemConfigFileCommitEventLogger.java.

#[cfg(native_framework_libcore)]
use crate::native_event_log_client;
#[cfg(native_framework_libcore)]
use crate::native_system_clock_client;
#[cfg(not(native_framework_libcore))]
extern crate self as native_system_config_file_commit_logger;

use native_event_log_client::{write_event_array, EventItem};
use native_system_clock_client::uptime_millis;
use std::sync::{Arc, atomic::{AtomicI64, Ordering}};

/// One original logger, shared by AtomicFile and independent caller aliases.
/// - state / shared original member / immutable name and same start timestamp / last holder.
#[derive(Clone)]
pub struct SystemConfigFileCommitEventLogger(Arc<State>);
/// - name / owned nullable UTF-16 value / original event payload / last logger holder.
struct State { name: Option<Vec<u16>>, start_time: AtomicI64 }
impl SystemConfigFileCommitEventLogger {
    /// Native String callers, retaining the original name's Unicode value.
    pub fn new(name: String) -> Self {
        Self::from_utf16(Some(name.encode_utf16().collect()))
    }
    /// Original constructor, including Java's accepted null despite @NonNull.
    pub fn from_utf16(name: Option<Vec<u16>>) -> Self {
        Self(Arc::new(State { name, start_time: AtomicI64::new(0) }))
    }
    /// Updates the same logger observed through every AtomicFile/external alias.
    pub fn set_start_time(&self, start_time: i64) {
        self.0.start_time.store(start_time, Ordering::Relaxed);
    }
    /// Original nonvolatile load/conditional store. No CAS serialization is added.
    pub fn on_start_write(&self) {
        if self.0.start_time.load(Ordering::Relaxed) == 0 {
            self.set_start_time(uptime_millis());
        }
    }
    /// Original generated EventLogTags call; liblog's negative result is ignored.
    /// mStartTime is not reset after a commit, including a failed rename attempt.
    pub fn on_finish_write(&self) {
        let duration = uptime_millis().wrapping_sub(self.0.start_time.load(Ordering::Relaxed));
        let name = self.0.name.as_deref().map_or(EventItem::Null, EventItem::StringUtf16);
        let _ = write_event_array(525_000, Some(&[name, EventItem::Int64(duration)]));
    }
}
