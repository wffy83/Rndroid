// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/apex/jobscheduler/service/java/com/android/server/tare/Analyst.java
// Copyright (C) 2022 The Android Open Source Project

//! Analyst's original constructor state; no battery polling or report is created here.
use crate::native_battery_stats_device_idle::BatteryStatsServiceClient;
use std::sync::{Arc, Mutex};
debug_flag!(debug_enabled, b"TARE-Analyst\0", crate::native_tare_service::service::debug_enabled());

#[derive(Default)]
pub(crate) struct Report {
    pub cumulative_battery_discharge: i32,
    pub current_battery_level: i32,
    pub cumulative_profit: i64,
    pub num_profitable_actions: i32,
    pub cumulative_loss: i64,
    pub num_unprofitable_actions: i32,
    pub cumulative_rewards: i64,
    pub num_rewards: i32,
    pub cumulative_positive_regulations: i64,
    pub num_positive_regulations: i32,
    pub cumulative_negative_regulations: i64,
    pub num_negative_regulations: i32,
    pub screen_off_duration_ms: i64,
    pub screen_off_discharge_mah: i64,
    pub bs_screen_off_realtime_base: i64,
    pub bs_screen_off_discharge_mah_base: i64,
}
pub(crate) struct Analyst {
    pub battery_stats: Option<Arc<BatteryStatsServiceClient>>,
    pub period_index: usize,
    // Original array contains nullable Report references, not eight eagerly sized report
    // values. Later getReports/loadReports must retain those same mutable report objects.
    pub reports: [Option<Arc<Mutex<Report>>>; 8],
}
impl Analyst {
    pub fn new() -> crate::native_tare_service::Result<Self> {
        let _ = debug_enabled();
        // Unlike VibratorManager's direct service lookup, Analyst uses the original
        // BatteryStatsService process cache. Preserve null; don't demand a ready battery.
        let battery_stats = BatteryStatsServiceClient::get_service()?;
        Ok(Self { battery_stats, period_index: 0,
            reports: [None, None, None, None, None, None, None, None] })
    }
}
