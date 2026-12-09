// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! JobSchedulerService.Constants: mutable values under the service's original mLock.
//! Each DeviceConfig getter precedes its field assignment; a later provider failure retains
//! the already applied prefix, exactly as the Java update methods do.

use crate::native_job_store::service::ServiceError;
use native_device_config_read::{DeviceConfigInterface, DeviceConfigPropertiesExt};
use native_device_config_system_server::SystemServerDeviceConfig;
use std::sync::Mutex;

const NS: &str = "job_scheduler";
const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;

#[allow(dead_code)] // Original service/Concurrency/JobServiceContext consumers attach in this batch.
#[derive(Clone, Copy)]
pub(crate) struct ConstantsValues {
    pub min_ready_non_active_jobs_count: i32,
    pub max_non_active_job_batch_delay_ms: i64,
    pub heavy_use_factor: f32,
    pub moderate_use_factor: f32,
    pub min_linear_backoff_time_ms: i64,
    pub min_exp_backoff_time_ms: i64,
    pub system_stop_to_failure_ratio: i32,
    pub conn_congestion_delay_frac: f32,
    pub conn_prefetch_relax_frac: f32,
    pub conn_use_cell_signal_strength: bool,
    pub conn_update_all_jobs_min_interval_ms: i64,
    pub conn_low_signal_strength_relax_frac: f32,
    pub prefetch_force_batch_relax_threshold_ms: i64,
    pub runtime_free_quota_max_limit_ms: i64,
    pub runtime_min_guarantee_ms: i64,
    pub runtime_min_ej_guarantee_ms: i64,
    pub runtime_min_ui_guarantee_ms: i64,
    pub runtime_ui_limit_ms: i64,
    pub runtime_min_ui_data_transfer_guarantee_buffer_factor: f32,
    pub runtime_min_ui_data_transfer_guarantee_ms: i64,
    pub runtime_cumulative_ui_limit_ms: i64,
    pub runtime_use_data_estimates_for_limits: bool,
    pub persist_in_split_files: bool,
    pub max_num_persisted_job_work_items: i32,
}
impl Default for ConstantsValues {
    fn default() -> Self {
        Self { min_ready_non_active_jobs_count: 5,
            max_non_active_job_batch_delay_ms: 31 * MINUTE,
            heavy_use_factor: 0.9, moderate_use_factor: 0.5,
            min_linear_backoff_time_ms: 10_000, min_exp_backoff_time_ms: 10_000,
            system_stop_to_failure_ratio: 3,
            conn_congestion_delay_frac: 0.5, conn_prefetch_relax_frac: 0.5,
            conn_use_cell_signal_strength: true,
            conn_update_all_jobs_min_interval_ms: MINUTE,
            conn_low_signal_strength_relax_frac: 0.5,
            prefetch_force_batch_relax_threshold_ms: HOUR,
            runtime_free_quota_max_limit_ms: 30 * MINUTE,
            runtime_min_guarantee_ms: 10 * MINUTE,
            runtime_min_ej_guarantee_ms: 3 * MINUTE,
            runtime_min_ui_guarantee_ms: 6 * HOUR,
            runtime_ui_limit_ms: 12 * HOUR,
            runtime_min_ui_data_transfer_guarantee_buffer_factor: 1.35,
            runtime_min_ui_data_transfer_guarantee_ms: 6 * HOUR,
            runtime_cumulative_ui_limit_ms: 24 * HOUR,
            runtime_use_data_estimates_for_limits: false,
            persist_in_split_files: true,
            max_num_persisted_job_work_items: 100_000 }
    }
}

pub(crate) struct JobConstants(Mutex<ConstantsValues>);
impl JobConstants {
    pub(crate) fn new() -> Self { Self(Mutex::new(ConstantsValues::default())) }

    pub(crate) fn values(&self) -> ConstantsValues {
        *self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn update_batching(&self, config: &SystemServerDeviceConfig)
        -> Result<(), ServiceError> {
        let count = config.get_int(NS, "min_ready_non_active_jobs_count", 5)
            .map_err(ServiceError::Constants)?;
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .min_ready_non_active_jobs_count = count;
        let delay = config.get_long(NS, "max_non_active_job_batch_delay_ms", 31 * MINUTE)
            .map_err(ServiceError::Constants)?;
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .max_non_active_job_batch_delay_ms = delay;
        Ok(())
    }

    pub(crate) fn update_use_factors(&self, config: &SystemServerDeviceConfig)
        -> Result<(), ServiceError> {
        let heavy = config.get_float(NS, "heavy_use_factor", 0.9)
            .map_err(ServiceError::Constants)?;
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).heavy_use_factor = heavy;
        let moderate = config.get_float(NS, "moderate_use_factor", 0.5)
            .map_err(ServiceError::Constants)?;
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).moderate_use_factor = moderate;
        Ok(())
    }

    pub(crate) fn update_backoff(&self, config: &SystemServerDeviceConfig)
        -> Result<(), ServiceError> {
        let linear = config.get_long(NS, "min_linear_backoff_time_ms", 10_000)
            .map_err(ServiceError::Constants)?;
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .min_linear_backoff_time_ms = linear;
        let exp = config.get_long(NS, "min_exp_backoff_time_ms", 10_000)
            .map_err(ServiceError::Constants)?;
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .min_exp_backoff_time_ms = exp;
        let ratio = config.get_int(NS, "system_stop_to_failure_ratio", 3)
            .map_err(ServiceError::Constants)?;
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .system_stop_to_failure_ratio = ratio;
        Ok(())
    }

    pub(crate) fn update_connectivity(&self, config: &SystemServerDeviceConfig)
        -> Result<(), ServiceError> {
        let congestion = config.get_float(NS, "conn_congestion_delay_frac", 0.5)
            .map_err(ServiceError::Constants)?;
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .conn_congestion_delay_frac = congestion;
        let prefetch = config.get_float(NS, "conn_prefetch_relax_frac", 0.5)
            .map_err(ServiceError::Constants)?;
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .conn_prefetch_relax_frac = prefetch;
        let signal = config.get_boolean(NS, "conn_use_cell_signal_strength", true)
            .map_err(ServiceError::Constants)?;
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .conn_use_cell_signal_strength = signal;
        let interval = config.get_long(NS, "conn_update_all_jobs_min_interval_ms", MINUTE)
            .map_err(ServiceError::Constants)?;
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .conn_update_all_jobs_min_interval_ms = interval;
        let low_signal = config.get_float(NS, "conn_low_signal_strength_relax_frac", 0.5)
            .map_err(ServiceError::Constants)?;
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .conn_low_signal_strength_relax_frac = low_signal;
        Ok(())
    }

    pub(crate) fn update_prefetch(&self, config: &SystemServerDeviceConfig)
        -> Result<(), ServiceError> {
        let threshold = config.get_long(NS, "prefetch_force_batch_relax_threshold_ms", HOUR)
            .map_err(ServiceError::Constants)?;
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .prefetch_force_batch_relax_threshold_ms = threshold;
        Ok(())
    }

    /// The Runtime group differs from other groups: Java obtains one Properties snapshot for
    /// nine names, then uses the Properties typed accessors in assignment order. The shared
    /// extension preserves that single generation and original malformed-value defaults.
    pub(crate) fn update_runtime(&self, config: &SystemServerDeviceConfig)
        -> Result<(), ServiceError> {
        const NAMES: [&str; 9] = ["runtime_free_quota_max_limit_ms",
            "runtime_min_guarantee_ms", "runtime_min_ej_guarantee_ms",
            "runtime_min_ui_data_transfer_guarantee_buffer_factor",
            "runtime_min_ui_guarantee_ms", "runtime_ui_limit_ms",
            "runtime_min_ui_data_transfer_guarantee_ms",
            "runtime_cumulative_ui_limit_ms", "runtime_use_data_estimates_for_limits"];
        let properties = config.read_properties(NS, &NAMES).map_err(ServiceError::Constants)?;
        let mut values = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        values.runtime_min_guarantee_ms = (10 * MINUTE)
            .max(properties.get_long("runtime_min_guarantee_ms", 10 * MINUTE));
        values.runtime_min_ej_guarantee_ms = MINUTE
            .max(properties.get_long("runtime_min_ej_guarantee_ms", 3 * MINUTE));
        values.runtime_free_quota_max_limit_ms = values.runtime_min_guarantee_ms
            .max(properties.get_long("runtime_free_quota_max_limit_ms", 30 * MINUTE));
        values.runtime_min_ui_guarantee_ms = values.runtime_min_guarantee_ms
            .max(properties.get_long("runtime_min_ui_guarantee_ms", 6 * HOUR));
        values.runtime_ui_limit_ms = values.runtime_free_quota_max_limit_ms
            .max(values.runtime_min_ui_guarantee_ms.max(
                properties.get_long("runtime_ui_limit_ms", 12 * HOUR)));
        values.runtime_min_ui_data_transfer_guarantee_buffer_factor = 1.0_f32.max(
            properties.get_float("runtime_min_ui_data_transfer_guarantee_buffer_factor", 1.35));
        values.runtime_min_ui_data_transfer_guarantee_ms = values.runtime_min_ui_guarantee_ms
            .max(properties.get_long("runtime_min_ui_data_transfer_guarantee_ms", 6 * HOUR));
        values.runtime_cumulative_ui_limit_ms = values.runtime_ui_limit_ms
            .max(properties.get_long("runtime_cumulative_ui_limit_ms", 24 * HOUR));
        values.runtime_use_data_estimates_for_limits = properties.get_boolean(
            "runtime_use_data_estimates_for_limits", false);
        Ok(())
    }

    pub(crate) fn update_persisting(&self, config: &SystemServerDeviceConfig)
        -> Result<(), ServiceError> {
        let split = config.get_boolean(NS, "persist_in_split_files", true)
            .map_err(ServiceError::Constants)?;
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .persist_in_split_files = split;
        let max_items = config.get_int(NS, "max_num_persisted_job_work_items", 100_000)
            .map_err(ServiceError::Constants)?;
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .max_num_persisted_job_work_items = max_items;
        Ok(())
    }
}
