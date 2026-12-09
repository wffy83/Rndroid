// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/hdmi/Constants.java
// Copyright (C) 2014 The Android Open Source Project

//! BatteryStatsImpl.Constants live Settings policy.

use std::collections::BTreeMap;

const DEFAULT_TRACK_CPU_ACTIVE_CLUSTER_TIME: bool = true;
const DEFAULT_KERNEL_UID_READERS_THROTTLE_TIME: i64 = 1_000;
const DEFAULT_UID_REMOVE_DELAY_MS: i64 = 5 * 60 * 1_000;
const DEFAULT_EXTERNAL_STATS_COLLECTION_RATE_LIMIT_MS: i64 = 600_000;
const DEFAULT_BATTERY_LEVEL_COLLECTION_DELAY_MS: i64 = 300_000;
const DEFAULT_PROC_STATE_CHANGE_COLLECTION_DELAY_MS: i64 = 60_000;
const DEFAULT_MAX_HISTORY_FILES: i32 = 32;
const DEFAULT_MAX_HISTORY_BUFFER_KB: i32 = 128;
const DEFAULT_MAX_HISTORY_FILES_LOW_RAM: i32 = 64;
const DEFAULT_MAX_HISTORY_BUFFER_KB_LOW_RAM: i32 = 64;
const DEFAULT_BATTERY_CHARGED_DELAY_MS: i32 = 900_000;
const DEFAULT_RECORD_USAGE_HISTORY: bool = false;
const DEFAULT_PER_UID_MODEM_MODEL: i32 = 1;
const DEFAULT_PHONE_ON_EXTERNAL_STATS_COLLECTION: bool = true;
const DEFAULT_RESET_WHILE_PLUGGED_IN_MINIMUM_DURATION_HOURS: i32 = 47;

#[derive(Clone, Debug)]
pub(in crate::native_battery_stats_device_idle) struct BatteryStatsConstants {
    pub(in crate::native_battery_stats_device_idle) track_cpu_active_cluster_time: bool,
    pub(in crate::native_battery_stats_device_idle) kernel_uid_readers_throttle_time_ms: i64,
    pub(in crate::native_battery_stats_device_idle) _uid_remove_delay_ms: i64,
    pub(in crate::native_battery_stats_device_idle) _external_stats_collection_rate_limit_ms: i64,
    pub(in crate::native_battery_stats_device_idle) battery_level_collection_delay_ms: i64,
    pub(in crate::native_battery_stats_device_idle) _proc_state_change_collection_delay_ms: i64,
    pub(in crate::native_battery_stats_device_idle) max_history_files: i32,
    pub(in crate::native_battery_stats_device_idle) max_history_buffer: i32,
    pub(in crate::native_battery_stats_device_idle) _battery_charged_delay_ms: i32,
    parsed_battery_charged_delay_ms: i32,
    pub(in crate::native_battery_stats_device_idle) record_usage_history: bool,
    pub(in crate::native_battery_stats_device_idle) _per_uid_modem_model: i32,
    pub(in crate::native_battery_stats_device_idle) _phone_on_external_stats_collection: bool,
    pub(in crate::native_battery_stats_device_idle) reset_while_plugged_in_minimum_duration_hours: i32,
    low_ram: bool,
}

impl BatteryStatsConstants {
    pub(in crate::native_battery_stats_device_idle) fn new(low_ram: bool) -> Self {
        Self {
            track_cpu_active_cluster_time: DEFAULT_TRACK_CPU_ACTIVE_CLUSTER_TIME,
            // Java intentionally begins at zero so the initial observer read updates readers.
            kernel_uid_readers_throttle_time_ms: 0,
            _uid_remove_delay_ms: DEFAULT_UID_REMOVE_DELAY_MS,
            _external_stats_collection_rate_limit_ms:
                DEFAULT_EXTERNAL_STATS_COLLECTION_RATE_LIMIT_MS,
            battery_level_collection_delay_ms: DEFAULT_BATTERY_LEVEL_COLLECTION_DELAY_MS,
            _proc_state_change_collection_delay_ms: DEFAULT_PROC_STATE_CHANGE_COLLECTION_DELAY_MS,
            max_history_files: if low_ram {
                DEFAULT_MAX_HISTORY_FILES_LOW_RAM
            } else {
                DEFAULT_MAX_HISTORY_FILES
            },
            max_history_buffer: if low_ram {
                DEFAULT_MAX_HISTORY_BUFFER_KB_LOW_RAM * 1_024
            } else {
                DEFAULT_MAX_HISTORY_BUFFER_KB * 1_024
            },
            _battery_charged_delay_ms: DEFAULT_BATTERY_CHARGED_DELAY_MS,
            parsed_battery_charged_delay_ms: DEFAULT_BATTERY_CHARGED_DELAY_MS,
            record_usage_history: DEFAULT_RECORD_USAGE_HISTORY,
            _per_uid_modem_model: DEFAULT_PER_UID_MODEM_MODEL,
            _phone_on_external_stats_collection: DEFAULT_PHONE_ON_EXTERNAL_STATS_COLLECTION,
            reset_while_plugged_in_minimum_duration_hours:
                DEFAULT_RESET_WHILE_PLUGGED_IN_MINIMUM_DURATION_HOURS,
            low_ram,
        }
    }

    /// KeyValueListParser.setString followed by the original typed/default reads. A malformed
    /// pair clears the complete parser before defaults are applied.
    pub(in crate::native_battery_stats_device_idle) fn update(
        &mut self,
        raw: Option<&str>,
        charging_delay_override: i32,
    ) -> (bool, Option<String>) {
        let (values, malformed) = match parse(raw) {
            Ok(values) => (values, false),
            Err(()) => (BTreeMap::new(), true),
        };
        self.track_cpu_active_cluster_time = boolean(
            &values,
            "track_cpu_active_cluster_time",
            DEFAULT_TRACK_CPU_ACTIVE_CLUSTER_TIME,
        );
        self.kernel_uid_readers_throttle_time_ms = long(
            &values,
            "kernel_uid_readers_throttle_time",
            DEFAULT_KERNEL_UID_READERS_THROTTLE_TIME,
        );
        self._uid_remove_delay_ms =
            long(&values, "uid_remove_delay_ms", DEFAULT_UID_REMOVE_DELAY_MS);
        self._external_stats_collection_rate_limit_ms = long(
            &values,
            "external_stats_collection_rate_limit_ms",
            DEFAULT_EXTERNAL_STATS_COLLECTION_RATE_LIMIT_MS,
        );
        self.battery_level_collection_delay_ms = long(
            &values,
            "battery_level_collection_delay_ms",
            DEFAULT_BATTERY_LEVEL_COLLECTION_DELAY_MS,
        );
        self._proc_state_change_collection_delay_ms = long(
            &values,
            "procstate_change_collection_delay_ms",
            DEFAULT_PROC_STATE_CHANGE_COLLECTION_DELAY_MS,
        );
        self.max_history_files = integer(
            &values,
            "max_history_files",
            if self.low_ram {
                DEFAULT_MAX_HISTORY_FILES_LOW_RAM
            } else {
                DEFAULT_MAX_HISTORY_FILES
            },
        );
        self.max_history_buffer = integer(
            &values,
            "max_history_buffer_kb",
            if self.low_ram {
                DEFAULT_MAX_HISTORY_BUFFER_KB_LOW_RAM
            } else {
                DEFAULT_MAX_HISTORY_BUFFER_KB
            },
        )
        .wrapping_mul(1_024);
        self.record_usage_history = boolean(
            &values,
            "record_usage_history",
            DEFAULT_RECORD_USAGE_HISTORY,
        );
        let per_uid_modem_model = values
            .get("per_uid_modem_power_model")
            .map(String::as_str)
            .unwrap_or("");
        self._per_uid_modem_model = match per_uid_modem_model {
            "mobile_radio_active_time" => 0,
            "modem_activity_info_rx_tx" => 1,
            _ => DEFAULT_PER_UID_MODEM_MODEL,
        };
        self._phone_on_external_stats_collection = boolean(
            &values,
            "phone_on_external_stats_collection",
            DEFAULT_PHONE_ON_EXTERNAL_STATS_COLLECTION,
        );
        self.reset_while_plugged_in_minimum_duration_hours = integer(
            &values,
            "reset_while_plugged_in_minimum_duration_hours",
            DEFAULT_RESET_WHILE_PLUGGED_IN_MINIMUM_DURATION_HOURS,
        );
        self.parsed_battery_charged_delay_ms = integer(
            &values,
            "battery_charged_delay_ms",
            DEFAULT_BATTERY_CHARGED_DELAY_MS,
        );
        self._battery_charged_delay_ms = if charging_delay_override >= 0 {
            charging_delay_override
        } else {
            self.parsed_battery_charged_delay_ms
        };
        (
            malformed,
            (per_uid_modem_model != "mobile_radio_active_time"
                && per_uid_modem_model != "modem_activity_info_rx_tx")
                .then(|| per_uid_modem_model.to_owned()),
        )
    }

    pub(in crate::native_battery_stats_device_idle) fn update_charging_delay(&mut self, charging_delay_override: i32) {
        self._battery_charged_delay_ms = if charging_delay_override >= 0 {
            charging_delay_override
        } else {
            self.parsed_battery_charged_delay_ms
        };
    }
}

fn parse(raw: Option<&str>) -> Result<BTreeMap<String, String>, ()> {
    let mut values = BTreeMap::new();
    let Some(raw) = raw else { return Ok(values) };
    for pair in raw.split_terminator(',') {
        let Some(separator) = pair.find('=') else { return Err(()) };
        values.insert(
            pair[..separator].trim().to_owned(),
            pair[separator + 1..].trim().to_owned(),
        );
    }
    Ok(values)
}

fn integer(values: &BTreeMap<String, String>, key: &str, default: i32) -> i32 {
    values
        .get(key)
        .and_then(|value| value.parse().ok())
        .unwrap_or(default)
}

fn long(values: &BTreeMap<String, String>, key: &str, default: i64) -> i64 {
    values
        .get(key)
        .and_then(|value| value.parse().ok())
        .unwrap_or(default)
}

fn boolean(values: &BTreeMap<String, String>, key: &str, default: bool) -> bool {
    values
        .get(key)
        .map(|value| value.eq_ignore_ascii_case("true"))
        .unwrap_or(default)
}
