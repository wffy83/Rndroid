// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SettingsProvider-owned live DeviceConfig projection for Storage cache reserves.
//!
//! API-34 `StorageManager.computeStorageCacheBytes()` performs three independent
//! `DeviceConfig.getInt` calls in `storage_native_boot`. This adapter keeps that call order and
//! per-read namespace generation visible to the Storage owner; it owns neither a value cache nor
//! a listener, executor, or thread. The supplied client remains the existing process-shared
//! DeviceConfig transport and death/reconnection owner.

use binder::{ExceptionCode, StatusCode};
use native_settings_client::{
    NativeDeviceConfigClient, NativeDeviceConfigSnapshot, NativeDeviceConfigValue,
};

/// API-34 `DeviceConfig.NAMESPACE_STORAGE_NATIVE_BOOT`.
pub const DEVICE_CONFIG_NAMESPACE_STORAGE_NATIVE_BOOT: &str = "storage_native_boot";
/// API-34 `StorageManager.STORAGE_THRESHOLD_PERCENT_HIGH_KEY`.
pub const STORAGE_THRESHOLD_PERCENT_HIGH_KEY: &str = "storage_threshold_percent_high";
/// API-34 `StorageManager.CACHE_RESERVE_PERCENT_HIGH_KEY`.
pub const CACHE_RESERVE_PERCENT_HIGH_KEY: &str = "cache_reserve_percent_high";
/// API-34 `StorageManager.CACHE_RESERVE_PERCENT_LOW_KEY`.
pub const CACHE_RESERVE_PERCENT_LOW_KEY: &str = "cache_reserve_percent_low";

/// API-34 `StorageManager.DEFAULT_STORAGE_THRESHOLD_PERCENT_HIGH`.
pub const DEFAULT_STORAGE_THRESHOLD_PERCENT_HIGH: i32 = 20;
/// API-34 `StorageManager.DEFAULT_CACHE_RESERVE_PERCENT_HIGH`.
pub const DEFAULT_CACHE_RESERVE_PERCENT_HIGH: i32 = 10;
/// API-34 `StorageManager.DEFAULT_CACHE_RESERVE_PERCENT_LOW`.
pub const DEFAULT_CACHE_RESERVE_PERCENT_LOW: i32 = 2;

/// One live `DeviceConfig.getInt` result used by Storage cache-reserve arithmetic.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NativeStorageCacheReservePercentSnapshot {
    /// Exact `storage_native_boot` generation that produced this result.
    ///
    /// This is `None` only when the legacy API-34 `DeviceConfig` transport failed and the Java
    /// path consequently used its caller-supplied default without a SettingsProvider snapshot.
    /// It is deliberately not synthesized from a previous read.
    generation: Option<u64>,
    /// The parsed value, or the API-34 caller-supplied default for absent, null, malformed, or
    /// transport-unavailable data.
    value: i32,
}

impl NativeStorageCacheReservePercentSnapshot {
    /// Returns the exact namespace generation, if this call reached SettingsProvider.
    pub fn generation(&self) -> Option<u64> {
        self.generation
    }

    /// Returns the parsed signed 32-bit percent or API-34's supplied default.
    pub fn value(&self) -> i32 {
        self.value
    }
}

/// Narrow live projection of the three DeviceConfig inputs used by Storage cache reserves.
///
/// The caller supplies the existing process-shared Settings client. In particular, this adapter
/// does not make another ServiceManager connection cache and does not capture or clear Binder
/// identity; Storage retains the API-34 identity scope around its cache/free-space computation.
#[derive(Clone)]
pub struct NativeStorageCacheReserveDeviceConfigProjection {
    client: NativeDeviceConfigClient,
}

impl NativeStorageCacheReserveDeviceConfigProjection {
    /// Retains the existing process-shared DeviceConfig client.
    pub fn new(client: NativeDeviceConfigClient) -> Self {
        Self { client }
    }

    /// Reads `storage_threshold_percent_high` exactly as API-34 `DeviceConfig.getInt` does.
    pub fn storage_threshold_percent_high(
        &self,
    ) -> binder::Result<NativeStorageCacheReservePercentSnapshot> {
        self.read_percent(
            STORAGE_THRESHOLD_PERCENT_HIGH_KEY,
            DEFAULT_STORAGE_THRESHOLD_PERCENT_HIGH,
        )
    }

    /// Reads `cache_reserve_percent_high` exactly as API-34 `DeviceConfig.getInt` does.
    pub fn cache_reserve_percent_high(
        &self,
    ) -> binder::Result<NativeStorageCacheReservePercentSnapshot> {
        self.read_percent(
            CACHE_RESERVE_PERCENT_HIGH_KEY,
            DEFAULT_CACHE_RESERVE_PERCENT_HIGH,
        )
    }

    /// Reads `cache_reserve_percent_low` exactly as API-34 `DeviceConfig.getInt` does.
    pub fn cache_reserve_percent_low(
        &self,
    ) -> binder::Result<NativeStorageCacheReservePercentSnapshot> {
        self.read_percent(
            CACHE_RESERVE_PERCENT_LOW_KEY,
            DEFAULT_CACHE_RESERVE_PERCENT_LOW,
        )
    }

    fn read_percent(
        &self,
        name: &str,
        default_value: i32,
    ) -> binder::Result<NativeStorageCacheReservePercentSnapshot> {
        let snapshot = match self
            .client
            .read_property_snapshot(DEVICE_CONFIG_NAMESPACE_STORAGE_NATIVE_BOOT, name)
        {
            Ok(snapshot) => snapshot,
            // API-34 `DeviceConfig.getProperty()` converts a failed provider call to null, and
            // `getInt()` then returns its caller-supplied default. Do not replay the failed
            // transaction: the shared client evicts a dead endpoint for the next independent
            // request.
            Err(status) if defaults_after_transport_failure(&status) => {
                return Ok(NativeStorageCacheReservePercentSnapshot {
                    generation: None,
                    value: default_value,
                });
            }
            // SecurityException and SettingsProvider runtime failures remain observable, just as
            // they do through DeviceConfig's Java API.
            Err(status) => return Err(status),
        };

        Ok(NativeStorageCacheReservePercentSnapshot {
            generation: Some(snapshot.generation),
            value: project_device_config_int(snapshot, default_value),
        })
    }
}

fn project_device_config_int(snapshot: NativeDeviceConfigSnapshot, default_value: i32) -> i32 {
    match snapshot.value {
        // This matches `Integer.parseInt`: malformed and overflowing values use the default.
        NativeDeviceConfigValue::Present(Some(value)) => {
            value.parse::<i32>().unwrap_or(default_value)
        }
        NativeDeviceConfigValue::Absent | NativeDeviceConfigValue::Present(None) => default_value,
    }
}

fn defaults_after_transport_failure(status: &binder::Status) -> bool {
    status.exception_code() == ExceptionCode::TRANSACTION_FAILED
        && status.transaction_error() != StatusCode::PERMISSION_DENIED
}
