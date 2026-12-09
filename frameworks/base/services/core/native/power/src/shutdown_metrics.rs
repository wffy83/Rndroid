// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ShutdownThread's process-wide TRON_METRICS and `/data/system/shutdown-metrics.txt` writer.

#[cfg(native_services_image)]
use native_framework::native_system_time;
#[cfg(not(native_services_image))]
use native_system_time_client as native_system_time;

#[cfg(native_services_image)]
use native_framework::native_core_oj::native_file_output_stream as file_output;
#[cfg(not(native_services_image))]
use native_file_output_stream_client as file_output;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_power::shutdown::{ShutdownRequest, SHUTDOWN_METRICS_PATH};
use file_output::{Error as StreamError, FileOutputStream};
use native_file_path_client::{FilePath, OperationError};
use std::sync::{Mutex, PoisonError};

pub(in crate::native_power) const SYSTEM_SERVER: &str = "shutdown_system_server";
pub(in crate::native_power) const SEND_BROADCAST: &str = "shutdown_send_shutdown_broadcast";
pub(in crate::native_power) const ACTIVITY_MANAGER: &str = "shutdown_activity_manager";
pub(in crate::native_power) const PACKAGE_MANAGER: &str = "shutdown_package_manager";
pub(in crate::native_power) const RADIOS: &str = "shutdown_radios";
const SHUTDOWN_START: &str = "begin_shutdown";

#[derive(Debug)]
pub(in crate::native_power) enum MetricsError {
    MissingStart(&'static str),
    File(OperationError),
    Open(StreamError),
    Write(StreamError),
    Close(StreamError),
}
impl std::fmt::Display for MetricsError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "ShutdownThread metrics failed: {self:?}")
    }
}
impl std::error::Error for MetricsError {}

impl MetricsError {
    pub(in crate::native_power) fn caught_io(&self) -> bool {
        matches!(self, Self::Open(error) | Self::Write(error) if error.is_io())
    }

    /// Retain a real BlockGuard/stream policy producer at ShutdownThread's uncaught boundary.
    /// Ordinary IOException stays available to the original saveMetrics catch.
    pub(in crate::native_power) fn into_policy_uncaught(
        self,
    ) -> Result<native_thread_client::UncaughtFailure, Self> {
        match self {
            Self::File(error) => error.into_policy_uncaught().map_err(Self::File),
            Self::Open(error) => error.into_policy_uncaught().map_err(Self::Open),
            Self::Write(error) => error.into_policy_uncaught().map_err(Self::Write),
            Self::Close(error) => error.into_policy_uncaught().map_err(Self::Close),
            other => Err(other),
        }
    }
}

/// ArrayMap's original hash-sorted iteration order is retained for the persisted text.
pub(in crate::native_power) struct ShutdownMetrics(Mutex<Vec<(&'static str, i64)>>);

impl ShutdownMetrics {
    pub(in crate::native_power) fn new() -> Self {
        Self(Mutex::new(Vec::new()))
    }

    pub(in crate::native_power) fn shutdown_start(&self) {
        self.put(
            SHUTDOWN_START,
            native_system_time::current_time_millis(),
        );
    }

    pub(in crate::native_power) fn started(&self, key: &'static str) {
        self.put(
            key,
            (native_framework::native_handler_runtime::elapsed_realtime_millis() as i64).wrapping_neg(),
        );
    }

    pub(in crate::native_power) fn ended(&self, key: &'static str) -> Result<(), MetricsError> {
        let mut metrics = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let Some((_, value)) = metrics.iter_mut().find(|(name, _)| *name == key) else {
            return Err(MetricsError::MissingStart(key));
        };
        *value = (native_framework::native_handler_runtime::elapsed_realtime_millis() as i64).wrapping_add(*value);
        Ok(())
    }

    fn put(&self, key: &'static str, value: i64) {
        let mut metrics = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, stored)) = metrics.iter_mut().find(|(name, _)| *name == key) {
            *stored = value;
        } else {
            metrics.push((key, value));
            metrics.sort_by_key(|(name, _)| java_hash(name));
        }
    }

    pub(in crate::native_power) fn save(&self, request: &ShutdownRequest) -> Result<(), MetricsError> {
        let metrics = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let mut content = format!(
            "reboot:{},reason:{}",
            if request.mode == crate::native_power::shutdown::ShutdownMode::Shutdown {
                "n"
            } else {
                "y"
            },
            request.reason.as_deref().unwrap_or("null")
        );
        for (name, value) in metrics {
            if value < 0 {
                native_framework::native_log_output::error(
                    native_framework::native_log_output::SYSTEM,
                    "ShutdownThread",
                    &format!("metricEnded wasn't called for {name}"),
                );
            } else {
                content.push_str(&format!(",{name}:{value}"));
            }
        }
        let temp = FilePath::new(Some(
            &format!("{SHUTDOWN_METRICS_PATH}.tmp")
                .to_utf16_vec(),
        ))
        .map_err(|error| MetricsError::File(error.into()))?;
        let final_path = FilePath::new(Some(
            &format!("{SHUTDOWN_METRICS_PATH}.txt")
                .to_utf16_vec(),
        ))
        .map_err(|error| MetricsError::File(error.into()))?;
        let file = FileOutputStream::open(temp.as_utf16(), false).map_err(MetricsError::Open)?;
        let written = file.write(content.as_bytes());
        let closed = file.close();
        if let Err(error) = written {
            return Err(MetricsError::Write(error));
        }
        // Java's `saved = true` precedes try-with-resources close; a close failure logs but does
        // not prevent the attempted rename of the completed temporary file.
        if let Err(error) = closed {
            if error.is_io() {
                native_framework::native_log_output::error(
                    native_framework::native_log_output::SYSTEM,
                    "ShutdownThread",
                    &format!("Cannot save shutdown metrics: {error}"),
                );
            } else {
                return Err(MetricsError::Close(error));
            }
        }
        let _ = temp
            .rename_to(&final_path)
            .map_err(|error| MetricsError::File(error.into()))?;
        Ok(())
    }
}

fn java_hash(value: &str) -> i32 {
    value.encode_utf16().fold(0_i32, |hash, unit| {
        hash.wrapping_mul(31).wrapping_add(i32::from(unit))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn array_map_order_uses_java_string_hashes() {
        let metrics = ShutdownMetrics::new();
        metrics.put(RADIOS, 2);
        metrics.put(SYSTEM_SERVER, 1);
        let values = metrics.0.lock().unwrap();
        assert!(values
            .windows(2)
            .all(|pair| java_hash(pair[0].0) <= java_hash(pair[1].0)));
    }
}
