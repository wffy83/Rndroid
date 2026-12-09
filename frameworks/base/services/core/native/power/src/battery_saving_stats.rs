// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/power/batterysaver/BatterySavingStats.java
// Copyright (C) 2018 The Android Open Source Project

//! BatterySavingStats' original transition accounting under PowerManagerService.mLock.
use crate::battery_service::BatteryManagerInternal;
use native_monitor_client::Monitor;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

const NOT_INITIALIZED: i32 = -1;

#[derive(Default)]
struct Stat {
    start_time: i64,
    end_time: i64,
    start_charge: i32,
    end_charge: i32,
    start_percent: i32,
    end_percent: i32,
    total_time: i64,
    total_drain: i32,
    total_percent: i32,
}

struct State {
    current: i32,
    stats: BTreeMap<i32, Stat>,
    enabled_count: i32,
    last_enabled: i64,
    last_disabled: i64,
    adaptive_enabled_count: i32,
    last_adaptive_enabled: i64,
    last_adaptive_disabled: i64,
}

pub(in crate::native_power) struct BatterySavingStats {
    lock: Arc<Monitor>,
    // Original constructor gets this nullable LocalService. A missing service is re-queried
    // on each sample, and only an actually missing service yields the original zero reading.
    battery_manager: Mutex<Option<BatteryManagerInternal>>,
    state: Mutex<State>,
}

extern "C" {
    fn native_power_battery_saving_stats(saver: i32, interactive: i32, doze: i32,
        duration: i64, drain: i32, drain_percent: i32, total_duration: i64,
        total_drain: i32, total_drain_percent: i32);
}

impl BatterySavingStats {
    pub(in crate::native_power) fn new(lock: Arc<Monitor>) -> Arc<Self> {
        Arc::new(Self {
            lock,
            battery_manager: Mutex::new(BatteryManagerInternal::get()),
            state: Mutex::new(State { current: NOT_INITIALIZED, stats: BTreeMap::new(),
                enabled_count: 0, last_enabled: 0, last_disabled: 0,
                adaptive_enabled_count: 0, last_adaptive_enabled: 0,
                last_adaptive_disabled: 0 }),
        })
    }

    fn with_battery_manager(&self, read: impl FnOnce(&BatteryManagerInternal) -> i32) -> i32 {
        let mut manager = self.battery_manager.lock().unwrap_or_else(|error| error.into_inner());
        if manager.is_none() { *manager = BatteryManagerInternal::get(); }
        let Some(manager) = manager.as_ref() else {
            native_framework::native_log_wtf::wtf(native_framework::native_log_wtf::SYSTEM, "BatterySavingStats",
                "BatteryManagerInternal not initialized", None);
            return 0;
        };
        read(manager)
    }

    pub(in crate::native_power) fn transition_state(&self, saver: i32, interactive: i32, doze: i32, plug: i32) {
        let _lock = self.lock.enter();
        let next = (saver & 3) | ((interactive & 1) << 2) | ((doze & 3) << 3)
            | ((plug & 1) << 5);
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        if state.current == next { return; }
        let now = native_framework::native_handler_runtime::elapsed_realtime_millis() as i64;
        // The original injectBatteryLevel and injectBatteryPercent do independent nullable
        // LocalService lookups, so publication between these calls remains observable.
        let charge = self.with_battery_manager(|manager| manager.get_battery_charge_counter());
        let percent = self.with_battery_manager(|manager| manager.get_battery_level());
        let previous_saver = if state.current < 0 { 0 } else { state.current & 3 };
        if previous_saver != saver {
            match saver {
                1 => {
                    state.enabled_count += 1;
                    state.last_enabled = now;
                    if previous_saver == 2 { state.last_adaptive_disabled = now; }
                }
                0 => {
                    if previous_saver == 1 { state.last_disabled = now; }
                    else { state.last_adaptive_disabled = now; }
                }
                2 => {
                    state.adaptive_enabled_count += 1;
                    state.last_adaptive_enabled = now;
                    if previous_saver == 1 { state.last_disabled = now; }
                }
                _ => {}
            }
        }
        if state.current >= 0 {
            let old = state.current;
            let stat = state.stats.entry(old).or_default();
            stat.end_time = now;
            stat.end_charge = charge;
            stat.end_percent = percent;
            let duration = stat.end_time - stat.start_time;
            let drain = stat.start_charge - stat.end_charge;
            let drain_percent = stat.start_percent - stat.end_percent;
            stat.total_time += duration;
            stat.total_drain += drain;
            stat.total_percent += drain_percent;
            unsafe { native_power_battery_saving_stats(old & 3, (old >> 2) & 1,
                (old >> 3) & 3, duration, drain, drain_percent, stat.total_time,
                stat.total_drain, stat.total_percent); }
        }
        state.current = next;
        let stat = state.stats.entry(next).or_default();
        stat.start_charge = charge;
        stat.start_percent = percent;
        stat.start_time = now;
        stat.end_time = 0;
    }
}
