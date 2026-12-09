// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/am/OomAdjProfiler.java
// Copyright (C) 2018 The Android Open Source Project

//! AMS's one API-34 OomAdjProfiler, constructed before BatteryStatsService.create.
//!
//! MSG_UPDATE_CPU_TIME is posted on the process-shared BackgroundThread Handler. The queued
//! payload retains this instance until dispatch or removal, as PooledLambda's Message does.

use native_framework::native_handler_runtime::{
    CallbackFailure, Handler, HandlerError, MessageOptions, TypedEventDispatcher, TypedHandler,
};
use native_monitor_client::Monitor;
use native_framework::native_process_cpu_tracker_client::ProcessCpuTracker;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};

const MSG_UPDATE_CPU_TIME: i32 = 42;
const HISTORY_CAPACITY: usize = 10;
const WAKEFULNESS_AWAKE: i32 = 1;

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

#[allow(clippy::unnecessary_cast)] // libc timespec fields are narrower on 32-bit Android.
fn current_thread_time_micro() -> i64 {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SystemClock.currentThreadTimeMicro uses systemTime(SYSTEM_TIME_THREAD). A failed kernel
    // clock read is represented as zero by this local primitive, never as wall/uptime time.
    if unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut time) } != 0 {
        return 0;
    }
    (time.tv_sec as i64)
        .wrapping_mul(1_000_000)
        .wrapping_add((time.tv_nsec as i64) / 1_000)
}

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
struct CpuTimes {
    on_battery_time_us: i64,
    on_battery_screen_off_time_us: i64,
}

impl CpuTimes {
    fn add_us(&mut self, elapsed: i64, on_battery: bool, screen_off: bool) {
        if on_battery {
            self.on_battery_time_us = self.on_battery_time_us.wrapping_add(elapsed);
            if screen_off {
                self.on_battery_screen_off_time_us =
                    self.on_battery_screen_off_time_us.wrapping_add(elapsed);
            }
        }
    }

    fn is_empty(self) -> bool {
        self.on_battery_time_us == 0 && self.on_battery_screen_off_time_us == 0
    }

    fn display_ms(self) -> String {
        format!(
            "[{},{}]",
            self.on_battery_time_us / 1_000,
            self.on_battery_screen_off_time_us / 1_000
        )
    }
}

#[derive(Default)]
struct State {
    on_battery: bool,
    screen_off: bool,
    last_scheduled_on_battery: bool,
    last_scheduled_screen_off: bool,
    oom_adj_start_time_us: i64,
    oom_adj_started: bool,
    oom_adj_run_time: CpuTimes,
    system_server_cpu_time: CpuTimes,
    last_system_server_cpu_time_ms: i64,
    system_server_cpu_time_update_scheduled: bool,
    oom_adj_run_times_hist: VecDeque<CpuTimes>,
    system_server_cpu_times_hist: VecDeque<CpuTimes>,
    total_oom_adj_run_time_us: i64,
    total_oom_adj_calls: i32,
}

struct UpdateEvent {
    owner: Arc<OomAdjProfiler>,
    on_battery: bool,
    screen_off: bool,
    only_if_scheduled: bool,
}

struct UpdateDispatcher;
impl TypedEventDispatcher<UpdateEvent> for UpdateDispatcher {
    fn dispatch(&self, event: UpdateEvent) {
        self.try_dispatch(event)
            .unwrap_or_else(|error| panic!("{error}"));
    }

    fn try_dispatch(&self, event: UpdateEvent) -> Result<(), CallbackFailure> {
        event.owner.update_system_server_cpu_time(
            event.on_battery,
            event.screen_off,
            event.only_if_scheduled,
        );
        Ok(())
    }
}

/// AMS-owned profiler. Its monitor is distinct from the AMS and ProcessList monitors.
pub struct OomAdjProfiler {
    monitor: Monitor,
    state: Mutex<State>,
    process_cpu_tracker: ProcessCpuTracker,
    background: Mutex<Option<TypedHandler<UpdateEvent>>>,
}

impl OomAdjProfiler {
    /// AMS field initializer: ProcessCpuTracker samples kernel clock resolution here, before
    /// the constructor body starts ServiceThread or obtains BackgroundThread.
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            monitor: Monitor::new(),
            state: Mutex::new(State::default()),
            process_cpu_tracker: ProcessCpuTracker::new(false),
            background: Mutex::new(None),
        })
    }

    /// Retains BackgroundThread.getHandler() once that original shared instance exists.
    pub fn attach_background_handler(&self, handler: &Handler) {
        let mut background = lock_unpoisoned(&self.background);
        assert!(
            background.is_none(),
            "OomAdjProfiler BackgroundThread Handler attached twice"
        );
        *background = Some(handler.typed(Arc::new(UpdateDispatcher)));
    }

    fn background_handler(&self) -> TypedHandler<UpdateEvent> {
        lock_unpoisoned(&self.background)
            .as_ref()
            .expect("OomAdjProfiler BackgroundThread Handler not attached")
            .clone()
    }

    fn schedule_system_server_cpu_time_update(self: &Arc<Self>, state: &mut State) {
        if state.system_server_cpu_time_update_scheduled {
            return;
        }
        state.last_scheduled_on_battery = state.on_battery;
        state.last_scheduled_screen_off = state.screen_off;
        state.system_server_cpu_time_update_scheduled = true;
        let event = UpdateEvent {
            owner: Arc::clone(self),
            on_battery: state.last_scheduled_on_battery,
            screen_off: state.last_scheduled_screen_off,
            only_if_scheduled: true,
        };
        // Handler.sendMessage(false) is ignored by AOSP; the scheduled bit remains set even
        // when the queue is already quitting. No new readiness/error gate belongs here.
        match self.background_handler().send(
            event,
            MessageOptions {
                what: MSG_UPDATE_CPU_TIME,
                ..MessageOptions::default()
            },
        ) {
            Ok(()) | Err(HandlerError::QueueClosed) => {}
            Err(error) => panic!("OomAdjProfiler MSG42 enqueue failed: {error}"),
        }
    }

    /// AMS constructor calls this after BatteryStatsService.create and getIsOnBattery.
    pub fn battery_power_changed(self: &Arc<Self>, on_battery: bool) {
        let _monitor = self.monitor.enter();
        let mut state = lock_unpoisoned(&self.state);
        self.schedule_system_server_cpu_time_update(&mut state);
        state.on_battery = on_battery;
    }

    /// AMS's later Power wakefulness callback; schedules the previous state before mutation.
    pub fn on_wakefulness_changed(self: &Arc<Self>, wakefulness: i32) {
        let _monitor = self.monitor.enter();
        let mut state = lock_unpoisoned(&self.state);
        self.schedule_system_server_cpu_time_update(&mut state);
        state.screen_off = wakefulness != WAKEFULNESS_AWAKE;
    }

    /// Called at OomAdjuster's original profiling start sites under its existing AMS locks.
    pub fn oom_adj_started(&self) {
        let _monitor = self.monitor.enter();
        let mut state = lock_unpoisoned(&self.state);
        state.oom_adj_start_time_us = current_thread_time_micro();
        state.oom_adj_started = true;
    }

    /// AOSP deliberately leaves mOomAdjStarted set after ending a sample.
    pub fn oom_adj_ended(&self) {
        let _monitor = self.monitor.enter();
        let mut state = lock_unpoisoned(&self.state);
        if !state.oom_adj_started {
            return;
        }
        let elapsed = current_thread_time_micro().wrapping_sub(state.oom_adj_start_time_us);
        let on_battery = state.on_battery;
        let screen_off = state.screen_off;
        state
            .oom_adj_run_time
            .add_us(elapsed, on_battery, screen_off);
        state.total_oom_adj_run_time_us = state.total_oom_adj_run_time_us.wrapping_add(elapsed);
        state.total_oom_adj_calls = state.total_oom_adj_calls.wrapping_add(1);
    }

    fn update_system_server_cpu_time(
        &self,
        on_battery: bool,
        screen_off: bool,
        only_if_scheduled: bool,
    ) {
        // ProcessCpuTracker.getCpuTimeForPid does the /proc read before acquiring this monitor.
        let cpu_time_ms = self
            .process_cpu_tracker
            .cpu_time_for_pid(std::process::id() as i32);
        let _monitor = self.monitor.enter();
        let mut state = lock_unpoisoned(&self.state);
        if only_if_scheduled && !state.system_server_cpu_time_update_scheduled {
            return;
        }
        let delta = cpu_time_ms.wrapping_sub(state.last_system_server_cpu_time_ms);
        state
            .system_server_cpu_time
            .add_us(delta.wrapping_mul(1_000), on_battery, screen_off);
        state.last_system_server_cpu_time_ms = cpu_time_ms;
        state.system_server_cpu_time_update_scheduled = false;
    }

    /// The exact synchronous AMS callback consumed by BatteryStats MyHandler MSG4.
    pub fn battery_stats_reset(&self) {
        let _monitor = self.monitor.enter();
        let mut state = lock_unpoisoned(&self.state);
        if state.system_server_cpu_time.is_empty() {
            return;
        }
        let oom = state.oom_adj_run_time;
        let system = state.system_server_cpu_time;
        if state.oom_adj_run_times_hist.len() == HISTORY_CAPACITY {
            state.oom_adj_run_times_hist.pop_front();
            state.system_server_cpu_times_hist.pop_front();
        }
        state.oom_adj_run_times_hist.push_back(oom);
        state.system_server_cpu_times_hist.push_back(system);
        state.oom_adj_run_time = CpuTimes::default();
        state.system_server_cpu_time = CpuTimes::default();
    }

    /// AMS dumpsys activity's profiler section. The caller retains its outer AMS locks.
    pub fn dump(&self) -> String {
        let _monitor = self.monitor.enter();
        let (scheduled, on_battery, screen_off) = {
            let state = lock_unpoisoned(&self.state);
            if state.system_server_cpu_time_update_scheduled {
                (
                    true,
                    state.last_scheduled_on_battery,
                    state.last_scheduled_screen_off,
                )
            } else {
                (false, state.on_battery, state.screen_off)
            }
        };
        if scheduled {
            self.background_handler()
                .handler()
                .remove_messages(MSG_UPDATE_CPU_TIME);
        }
        self.update_system_server_cpu_time(on_battery, screen_off, false);
        let state = lock_unpoisoned(&self.state);
        let mut out = String::from("System server and oomAdj runtimes (ms) in recent battery sessions (most recent first):\n");
        if !state.system_server_cpu_time.is_empty() {
            out.push_str(&format!(
                "  system_server={}  oom_adj={}\n",
                state.system_server_cpu_time.display_ms(),
                state.oom_adj_run_time.display_ms()
            ));
        }
        for (system, oom) in state
            .system_server_cpu_times_hist
            .iter()
            .rev()
            .zip(state.oom_adj_run_times_hist.iter().rev())
        {
            out.push_str(&format!(
                "  system_server={}  oom_adj={}\n",
                system.display_ms(),
                oom.display_ms()
            ));
        }
        if state.total_oom_adj_calls != 0 {
            out.push_str(&format!("System server total oomAdj runtimes (us) since boot:\n  cpu time spent={}\n  number of calls={}\n  average={}\n",
                state.total_oom_adj_run_time_us, state.total_oom_adj_calls,
                state.total_oom_adj_run_time_us / i64::from(state.total_oom_adj_calls)));
        }
        out
    }
}
