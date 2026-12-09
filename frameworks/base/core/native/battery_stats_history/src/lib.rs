// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/os/BatteryStatsHistory.java
//   Copyright (C) 2018 The Android Open Source Project

//! Android 14 BatteryStatsHistory, in its original Framework owner.
//!
//! This is not a DeviceIdle history or a general event journal. The owning BatteryStatsImpl
//! must serialize access and supply its original clock, step calculator and diagnostics.
//! Service/Impl/health-input integration is still pending; this module is not a ready service.
#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_battery_stats_history;

mod parcel;
mod records;
mod storage;
mod event_tracker;

pub use event_tracker::{ActiveEventNames, HistoryEventTracker};
pub use parcel::Parcel as BatteryStatsParcel;

pub use records::{
    BatteryState, HistoryItem, HistoryStepDetails, HistoryTag, StepDetailsCalculator,
};
use std::{fmt, io};
pub use storage::BatteryStatsHistory;

pub type Result<T> = std::result::Result<T, Error>;
#[derive(Debug)]
pub enum Error {
    Parcel(i32),
    Format(String),
    Io(io::Error),
    ConcurrentModification,
    EventTypeOutOfBounds(i32),
    Dependency(Box<dyn std::error::Error + Send + Sync>),
}
impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Parcel(e) => write!(f, "Battery history Parcel status {e}"),
            Self::Format(e) => f.write_str(e),
            Self::Io(e) => e.fmt(f),
            Self::ConcurrentModification => f.write_str("Battery history is not writable"),
            Self::EventTypeOutOfBounds(code) => write!(f, "Battery history event index out of bounds: {code}"),
            Self::Dependency(e) => e.fmt(f),
        }
    }
}
impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            Self::Dependency(e) => Some(e.as_ref()),
            _ => None,
        }
    }
}

/// Original Clock, not a sampled/cached timestamp owned by this history.
pub trait Clock: Send + Sync {
    fn current_time_millis(&self) -> i64;
    fn elapsed_realtime_millis(&self) -> i64;
    fn uptime_millis(&self) -> i64;
}

/// Original Slog and COMMIT_SYS_CONFIG_FILE boundaries. Production must supply real reporting;
/// there is deliberately no no-op default that could swallow a WTF or commit event.
pub trait Diagnostics: Send + Sync {
    fn warning(&self, message: &str);
    fn error(&self, message: &str);
    fn wtf(&self, message: &str) -> Result<()>;
    fn commit_sys_config_file(&self, name: &str, duration_millis: i64);
}

/// Existing History TraceDelegate; state masks and names remain in History, not the service.
pub trait TraceDelegate: Send + Sync {
    fn tracing_enabled(&self) -> bool;
    fn counter(&self, name: &str, value: i32) -> Result<()>;
    fn instant_event(&self, track: &str, name: &str) -> Result<()>;
}

#[cfg(test)]
mod tests;
