// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! JobSchedulerService.Constants' original CountQuotaTracker categorizer and ctor limits.
//! The tracker state itself remains in shared com.android.server.utils.quota.

#[cfg(target_os = "android")]
use native_framework::native_log_wtf;

use crate::native_count_quota_tracker::{Category, Categorizer, CountQuotaTracker, QuotaError};
use native_device_config_read::{DeviceConfigInterface};
use native_device_config_system_server::SystemServerDeviceConfig;
use crate::native_job_store::service::ServiceError;
use std::sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex};

const SCHEDULE_PERSISTED: &str = ".schedulePersisted()";
const SCHEDULE_LOGGED: &str = ".schedulePersisted out-of-quota logged";
const TIMEOUT_UIJ: &str = "timeout-uij";
const TIMEOUT_EJ: &str = "timeout-ej";
const TIMEOUT_REG: &str = "timeout-reg";
const TIMEOUT_TOTAL: &str = "timeout-total";
const ANR: &str = "anr";
const DISABLED: &str = "disabled";

/// The two live Constants flags read by JobSchedulerService's quota Categorizer.
pub(crate) struct JobQuotaPolicy {
    enable_api_quotas: AtomicBool,
    enable_execution_safeguards: AtomicBool,
    limits: Mutex<QuotaLimits>,
}

#[derive(Clone, Copy)]
struct QuotaLimits {
    schedule_count: i32,
    schedule_window_ms: i64,
    timeout_uij_count: i32,
    timeout_ej_count: i32,
    timeout_reg_count: i32,
    timeout_total_count: i32,
    timeout_window_ms: i64,
    anr_count: i32,
    anr_window_ms: i64,
    // Original Constants also stores these Binder schedule-result policy flags.
    #[allow(dead_code)] // Read by schedule() quota ingress, not reached by Sync migration.
    schedule_throw_exception: bool,
    #[allow(dead_code)] // Read by schedule() quota ingress, not reached by Sync migration.
    schedule_return_failure: bool,
}
impl Default for QuotaLimits {
    fn default() -> Self {
        Self { schedule_count: 250, schedule_window_ms: 60_000,
            timeout_uij_count: 2, timeout_ej_count: 5, timeout_reg_count: 3,
            timeout_total_count: 10, timeout_window_ms: 86_400_000,
            anr_count: 3, anr_window_ms: 21_600_000,
            schedule_throw_exception: true, schedule_return_failure: false }
    }
}

impl JobQuotaPolicy {
    pub(crate) fn original_defaults() -> Arc<Self> {
        Arc::new(Self { enable_api_quotas: AtomicBool::new(true),
            enable_execution_safeguards: AtomicBool::new(true),
            limits: Mutex::new(QuotaLimits::default()) })
    }

    pub(crate) fn categorizer(self: &Arc<Self>) -> Arc<dyn Categorizer> {
        let policy = Arc::clone(self);
        Arc::new(move |_user: i32, _package: &str, tag: Option<&str>| {
            let execution = policy.enable_execution_safeguards.load(Ordering::Relaxed);
            let scheduling = policy.enable_api_quotas.load(Ordering::Relaxed);
            let category = match tag {
                Some(TIMEOUT_UIJ) if execution => TIMEOUT_UIJ,
                Some(TIMEOUT_EJ) if execution => TIMEOUT_EJ,
                Some(TIMEOUT_REG) if execution => TIMEOUT_REG,
                Some(TIMEOUT_TOTAL) if execution => TIMEOUT_TOTAL,
                Some(ANR) if execution => ANR,
                Some(SCHEDULE_PERSISTED) if scheduling => SCHEDULE_PERSISTED,
                Some(SCHEDULE_LOGGED) if scheduling => SCHEDULE_LOGGED,
                Some(TIMEOUT_UIJ | TIMEOUT_EJ | TIMEOUT_REG | TIMEOUT_TOTAL | ANR
                    | SCHEDULE_PERSISTED | SCHEDULE_LOGGED) => DISABLED,
                _ => {
                    let _ = native_log_wtf::wtf_message(native_log_wtf::SYSTEM,
                        "JobScheduler", &format!("Unexpected category tag: {tag:?}"));
                    DISABLED
                },
            };
            Category::new(category)
        })
    }

    /// JobSchedulerService.updateQuotaTracker followed by the ctor's two fixed categories.
    pub(crate) fn configure_original_defaults(&self, tracker: &CountQuotaTracker)
        -> Result<(), QuotaError> {
        self.update_tracker(tracker)?;
        tracker.set_count_limit(Category::new(SCHEDULE_LOGGED), 1, 60_000)?;
        tracker.set_count_limit(Category::new(DISABLED), i32::MAX, 60_000)?;
        Ok(())
    }

    /// ConstantsObserver's grouped update rereads every value from the same process DeviceConfig
    /// client, even when only one key changed. Each field mutation follows its successful getter;
    /// a later exception preserves the already assigned prefix and skips updateQuotaTracker.
    pub(crate) fn update_from_device_config(&self, config: &SystemServerDeviceConfig,
        tracker: &CountQuotaTracker) -> Result<(), ServiceError> {
        const NS: &str = "job_scheduler";
        self.enable_api_quotas.store(config.get_boolean(NS, "enable_api_quotas", true)
            .map_err(ServiceError::Constants)?, Ordering::Relaxed);
        self.enable_execution_safeguards.store(config.get_boolean(NS,
            "enable_execution_safeguards_udc", true)
            .map_err(ServiceError::Constants)?, Ordering::Relaxed);
        let schedule_count = config.get_int(NS, "aq_schedule_count", 250)
            .map_err(ServiceError::Constants)?.max(250);
        self.limits.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .schedule_count = schedule_count;
        let schedule_window_ms = config.get_long(NS, "aq_schedule_window_ms", 60_000)
            .map_err(ServiceError::Constants)?;
        self.limits.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .schedule_window_ms = schedule_window_ms;
        let throw_exception = config.get_boolean(NS, "aq_schedule_throw_exception", true)
            .map_err(ServiceError::Constants)?;
        self.limits.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .schedule_throw_exception = throw_exception;
        let return_failure = config.get_boolean(NS, "aq_schedule_return_failure", false)
            .map_err(ServiceError::Constants)?;
        self.limits.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .schedule_return_failure = return_failure;
        let uij = config.get_int(NS, "es_u_timeout_uij_count", 2)
            .map_err(ServiceError::Constants)?.max(2);
        self.limits.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .timeout_uij_count = uij;
        let ej = config.get_int(NS, "es_u_timeout_ej_count", 5)
            .map_err(ServiceError::Constants)?.max(2);
        self.limits.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .timeout_ej_count = ej;
        let reg = config.get_int(NS, "es_u_timeout_reg_count", 3)
            .map_err(ServiceError::Constants)?.max(2);
        self.limits.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .timeout_reg_count = reg;
        let total = config.get_int(NS, "es_u_timeout_total_count", 10)
            .map_err(ServiceError::Constants)?.max(uij.max(ej).max(reg));
        self.limits.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .timeout_total_count = total;
        let timeout_window = config.get_long(NS, "es_u_timeout_window_ms", 86_400_000)
            .map_err(ServiceError::Constants)?;
        self.limits.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .timeout_window_ms = timeout_window;
        let anr = config.get_int(NS, "es_u_anr_count", 3)
            .map_err(ServiceError::Constants)?.max(1);
        self.limits.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .anr_count = anr;
        let anr_window = config.get_long(NS, "es_u_anr_window_ms", 21_600_000)
            .map_err(ServiceError::Constants)?;
        self.limits.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .anr_window_ms = anr_window;
        self.update_tracker(tracker).map_err(|error| ServiceError::Quota(error.to_string()))
    }

    fn update_tracker(&self, tracker: &CountQuotaTracker) -> Result<(), QuotaError> {
        let limits = *self.limits.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        tracker.set_enabled(self.enable_api_quotas.load(Ordering::Relaxed)
            || self.enable_execution_safeguards.load(Ordering::Relaxed))?;
        tracker.set_count_limit(Category::new(SCHEDULE_PERSISTED),
            limits.schedule_count, limits.schedule_window_ms)?;
        tracker.set_count_limit(Category::new(TIMEOUT_UIJ),
            limits.timeout_uij_count, limits.timeout_window_ms)?;
        tracker.set_count_limit(Category::new(TIMEOUT_EJ),
            limits.timeout_ej_count, limits.timeout_window_ms)?;
        tracker.set_count_limit(Category::new(TIMEOUT_REG),
            limits.timeout_reg_count, limits.timeout_window_ms)?;
        tracker.set_count_limit(Category::new(TIMEOUT_TOTAL),
            limits.timeout_total_count, limits.timeout_window_ms)?;
        tracker.set_count_limit(Category::new(ANR),
            limits.anr_count, limits.anr_window_ms)?;
        Ok(())
    }
}
