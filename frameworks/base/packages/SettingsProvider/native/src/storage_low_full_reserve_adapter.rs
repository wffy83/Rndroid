// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SettingsProvider-owned live Global projection for Storage low/full reserves.
//!
//! This is the only Storage-facing wrapper of the projection released by the one published
//! SettingsProvider endpoint. Each method enters that projection exactly once and returns its
//! generation-bound result unchanged. In particular, this adapter owns no setting/default cache,
//! endpoint retry, Binder identity transition, listener, or thread.

use native_settings_provider::NativeStorageLowFullReserveSettingsProjection;

/// One generation-bound signed-int Global result for Storage's low-space reserve calculation.
pub use native_settings_provider::NativeStorageGlobalIntSnapshot;
/// One generation-bound signed-long Global result for Storage's low/full reserve calculations.
pub use native_settings_provider::NativeStorageGlobalLongSnapshot;
/// The exact SettingsProvider read failures returned by this narrow Storage input.
///
/// Re-exporting the owner error rather than substituting a fallback keeps a detached endpoint,
/// unloaded system-user Global state, and persistence failure observable to Storage.
pub use native_settings_provider::SettingsReadError as NativeStorageLowFullReserveSettingsError;

/// Storage's narrow live view of API-34's three system-user Global reserve inputs.
///
/// `NativeStorageLowFullReserveSettingsProjection` remains the sole Settings authority: it reads
/// `sys_storage_threshold_percentage`, `sys_storage_threshold_max_bytes`, and
/// `sys_storage_full_threshold_bytes`, including each key's API-34 default and signed parsing
/// behavior. Its publication-bound endpoint check also remains authoritative, so every read is
/// current only for the generation returned with that read. Storage retains volume traversal,
/// reserve arithmetic, caller identity handling, and error-to-service translation.
#[derive(Clone)]
pub struct NativeSettingsProviderStorageLowFullReserveSource {
    projection: NativeStorageLowFullReserveSettingsProjection,
}

impl NativeSettingsProviderStorageLowFullReserveSource {
    /// Retains the exact projection released after real SettingsProvider publication.
    pub fn new(projection: NativeStorageLowFullReserveSettingsProjection) -> Self {
        Self { projection }
    }

    /// Verifies that the projection's exact published endpoint remains ready.
    ///
    /// This is only a readiness check. Every value method repeats the projection's endpoint and
    /// system-user Global-state check atomically with its own key read.
    pub fn ensure_ready(&self) -> Result<(), NativeStorageLowFullReserveSettingsError> {
        self.projection.ensure_ready()
    }

    /// Reads `Settings.Global.SYS_STORAGE_THRESHOLD_PERCENTAGE` once.
    pub fn storage_threshold_percentage(
        &self,
    ) -> Result<NativeStorageGlobalIntSnapshot, NativeStorageLowFullReserveSettingsError> {
        self.projection.storage_threshold_percentage()
    }

    /// Reads `Settings.Global.SYS_STORAGE_THRESHOLD_MAX_BYTES` once.
    pub fn storage_threshold_max_bytes(
        &self,
    ) -> Result<NativeStorageGlobalLongSnapshot, NativeStorageLowFullReserveSettingsError> {
        self.projection.storage_threshold_max_bytes()
    }

    /// Reads `Settings.Global.SYS_STORAGE_FULL_THRESHOLD_BYTES` once.
    pub fn storage_full_threshold_bytes(
        &self,
    ) -> Result<NativeStorageGlobalLongSnapshot, NativeStorageLowFullReserveSettingsError> {
        self.projection.storage_full_threshold_bytes()
    }
}
