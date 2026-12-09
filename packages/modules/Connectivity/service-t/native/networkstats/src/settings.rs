// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! NetworkStatsService.DefaultNetworkStatsSettings from this Android 14 tree.
//! Despite its Java comment, this production implementation does not read Settings.Global.
//! The separate combine-subtype observer still has to be registered by NetworkStatsService.

const MINUTE_MS: i64 = 60_000;
const HOUR_MS: i64 = 60 * MINUTE_MS;
const DAY_MS: i64 = 24 * HOUR_MS;

/// Original NetworkStatsSettings.Config, returned afresh for each recorder configuration query.
pub struct Config {
    /// Duration represented by one history bucket.
    pub bucket_duration: i64,
    /// Age in milliseconds at which FileRotator rotates the active file.
    pub rotate_age_millis: i64,
    /// Age in milliseconds at which FileRotator deletes old files.
    pub delete_age_millis: i64,
}

/// The production settings object constructed by NetworkStatsService.create().
/// No process-global settings state or substitute provider is introduced.
pub struct DefaultNetworkStatsSettings;

impl DefaultNetworkStatsSettings {
    /// Original periodic poll interval, in elapsed-realtime milliseconds.
    pub fn poll_interval(&self) -> i64 { 30 * MINUTE_MS }
    /// Original delayed-perform-poll interval, in milliseconds.
    pub fn poll_delay(&self) -> i64 { 1_000 }
    /// The service-supplied default is returned unchanged, including negative values.
    pub fn global_alert_bytes(&self, default: i64) -> i64 { default }
    /// Original event sampling setting.
    pub fn sample_enabled(&self) -> bool { true }
    /// Original subscription-plan augmentation setting.
    pub fn augment_enabled(&self) -> bool { true }
    /// Original production implementation always keeps RAT subtypes separate.
    pub fn combine_subtype_enabled(&self) -> bool { false }
    /// Interface/transport history configuration.
    pub fn xt_config(&self) -> Config {
        Config { bucket_duration: HOUR_MS, rotate_age_millis: 15 * DAY_MS,
            delete_age_millis: 90 * DAY_MS }
    }
    /// Untagged UID history configuration.
    pub fn uid_config(&self) -> Config {
        Config { bucket_duration: 2 * HOUR_MS, rotate_age_millis: 15 * DAY_MS,
            delete_age_millis: 90 * DAY_MS }
    }
    /// Tagged UID history configuration.
    pub fn uid_tag_config(&self) -> Config {
        Config { bucket_duration: 2 * HOUR_MS, rotate_age_millis: 5 * DAY_MS,
            delete_age_millis: 15 * DAY_MS }
    }
    /// Original interface recorder persistence threshold passthrough.
    pub fn xt_persist_bytes(&self, default: i64) -> i64 { default }
    /// Original UID recorder persistence threshold passthrough.
    pub fn uid_persist_bytes(&self, default: i64) -> i64 { default }
    /// Original tagged UID recorder persistence threshold passthrough.
    pub fn uid_tag_persist_bytes(&self, default: i64) -> i64 { default }
}
