// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! BatteryUsageStatsStore/Provider constructor and systemReady state. Snapshot calculation
//! remains an explicit missing consumer; construction must not eagerly create calculators.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_battery_stats_device_idle::battery_state::{BatteryStatsResult, BatteryStatsState};
use native_framework::native_atomic_file::AtomicFile;
use native_framework::native_context_impl::NativeApplicationContext;
use native_file_path_client::FilePath;
use native_framework::native_handler_runtime::Handler;
use native_framework::native_power_profile::PowerProfileCpuProjection;
use once_cell::sync::OnceCell;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub(in crate::native_battery_stats_device_idle) const RESET_REASON_CORRUPT_FILE: i32 = 1;
pub(in crate::native_battery_stats_device_idle) const RESET_REASON_PLUGGED_IN_FOR_LONG_DURATION: i32 = 5;

#[allow(dead_code)] // Retained original fields for later snapshot/config consumers.
pub(in crate::native_battery_stats_device_idle) struct BatteryUsageStatsStore {
    context: NativeApplicationContext,
    system_ready: AtomicBool,
    store_dir: FilePath,
    lock_file: FilePath,
    file_lock: parking_lot::ReentrantMutex<()>,
    config_file: AtomicFile,
    max_storage_bytes: u64,
    handler: Handler,
    provider: OnceCell<BatteryUsageStatsProvider>,
}

impl BatteryUsageStatsStore {
    pub(in crate::native_battery_stats_device_idle) fn new(context: NativeApplicationContext, system_dir: &Path, handler: Handler)
        -> Result<Self, String> {
        // File and AtomicFile constructors only retain paths. Directory creation and the
        // cross-process FileLock belong to lockSnapshotDirectory, not startup or readiness.
        fn path(path: &Path) -> Result<FilePath, String> {
            let text = path.to_str().ok_or("BatteryUsageStatsStore path is not UTF-8")?;
            FilePath::new(Some(&text.to_utf16_vec()))
                .map_err(|error| error.to_string())
        }
        let directory = system_dir.join("battery-usage-stats");
        Ok(Self {
            context,
            system_ready: AtomicBool::new(false),
            store_dir: path(&directory)?,
            lock_file: path(&directory.join(".lock"))?,
            file_lock: parking_lot::ReentrantMutex::new(()),
            config_file: AtomicFile::with_logger(path(&directory.join("config"))?, None)
                .map_err(|error| error.to_string())?,
            max_storage_bytes: 100 * 1024,
            handler,
            provider: OnceCell::new(),
        })
    }

    pub(in crate::native_battery_stats_device_idle) fn initialize_provider(&self, profile: Arc<PowerProfileCpuProjection>) {
        assert!(self.provider.set(BatteryUsageStatsProvider::new(
            self.context.clone(), profile, None)).is_ok());
    }

    pub(in crate::native_battery_stats_device_idle) fn on_system_ready(&self) {
        self.system_ready.store(true, Ordering::Relaxed);
    }

    pub(in crate::native_battery_stats_device_idle) fn prepare_for_battery_stats_reset(&self, stats: &BatteryStatsState, reason: i32)
        -> BatteryStatsResult<()> {
        if reason == RESET_REASON_CORRUPT_FILE || !self.system_ready.load(Ordering::Relaxed) {
            return Ok(());
        }
        self.provider.get().expect("BatteryUsageStatsStore provider constructed")
            .snapshot_before_reset(stats)
    }
}

#[allow(dead_code)] // Query/calculator consumers are outside the startup constructor path.
pub(in crate::native_battery_stats_device_idle) struct BatteryUsageStatsProvider {
    context: NativeApplicationContext,
    profile: Arc<PowerProfileCpuProjection>,
    store: Option<Arc<BatteryUsageStatsStore>>,
    lock: parking_lot::ReentrantMutex<()>,
}

impl BatteryUsageStatsProvider {
    pub(in crate::native_battery_stats_device_idle) fn new(context: NativeApplicationContext, profile: Arc<PowerProfileCpuProjection>,
        store: Option<Arc<BatteryUsageStatsStore>>) -> Self {
        Self { context, profile, store, lock: parking_lot::ReentrantMutex::new(()) }
    }

    fn snapshot_before_reset(&self, _stats: &BatteryStatsState) -> BatteryStatsResult<()> {
        // The owning Impl supplies its same locked state to this private provider. No
        // copied stats or strong reference cycle is introduced for Java's internal GC loop.
        // AOSP next queries maxAge=0, power models and process-state data, then posts storage
        // to the retained service Handler. Do not erase existing stats without that snapshot.
        Err("BatteryUsageStatsProvider snapshot before reset is not implemented".into())
    }
}
