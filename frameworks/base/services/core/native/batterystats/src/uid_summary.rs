// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! BatteryStatsImpl.Uid v212 fixed timer and counter summary slots.
//! The value is embedded in the one Uid row, never indexed by a second UID map.

use crate::native_battery_stats_device_idle::duration_timer_summary::DualTimerSummary;
use crate::native_battery_stats_device_idle::interactive::{OnBatteryTimeBase, StopwatchTimer};
use crate::native_battery_stats_device_idle::sampling_counter::LongSamplingCounter;
use native_framework::native_battery_stats_history::{BatteryStatsParcel, Error, Result};
use native_framework::native_long_multi_state_counter::LongMultiStateCounter;

const WIFI_BATCHED_SCAN_BINS: usize = 5;
const USER_ACTIVITY_TYPES: usize = 7;
const NETWORK_ACTIVITY_TYPES: usize = 10;

#[derive(Default)]
#[allow(dead_code)] // The full v212 Uid reader/writer owns these original fields.
pub(in crate::native_battery_stats_device_idle) struct UidSummary {
    wifi_running: Option<StopwatchTimer>,
    full_wifi_lock: Option<StopwatchTimer>,
    wifi_scan: Option<DualTimerSummary>,
    wifi_batched_scan: [Option<StopwatchTimer>; WIFI_BATCHED_SCAN_BINS],
    wifi_multicast: Option<StopwatchTimer>,
    audio: Option<StopwatchTimer>,
    video: Option<StopwatchTimer>,
    flashlight: Option<StopwatchTimer>,
    camera: Option<StopwatchTimer>,
    foreground_activity: Option<StopwatchTimer>,
    foreground_service: Option<StopwatchTimer>,
    aggregated_partial_wakelock: Option<DualTimerSummary>,
    bluetooth_scan: Option<DualTimerSummary>,
    bluetooth_unoptimized_scan: Option<DualTimerSummary>,
    bluetooth_scan_result_count: Option<i32>,
    bluetooth_scan_result_bg_count: Option<i32>,
    user_activity: Option<[i32; USER_ACTIVITY_TYPES]>,
    network: Option<UidNetworkActivity>,
}

#[derive(Default)]
struct UidNetworkActivity {
    bytes: [LongSamplingCounter; NETWORK_ACTIVITY_TYPES],
    packets: [LongSamplingCounter; NETWORK_ACTIVITY_TYPES],
    mobile_radio_active_count: LongSamplingCounter,
}

#[allow(dead_code)] // The caller interleaves the existing Uid process-state and vibrator values.
impl UidSummary {
    pub(in crate::native_battery_stats_device_idle) fn note_user_activity(
        &mut self, event: i32, on_battery: &OnBatteryTimeBase,
    ) {
        let counters = self.user_activity.get_or_insert([0; USER_ACTIVITY_TYPES]);
        if let Some(count) = counters.get_mut(event as usize) {
            if on_battery.is_running() {
                *count = count.wrapping_add(1);
            }
        } else {
            use native_framework::native_log_output;
            native_log_output::warning(native_log_output::SYSTEM, "BatteryStatsImpl",
                &format!("Unknown user activity type {event} was specified."));
        }
    }

    pub(in crate::native_battery_stats_device_idle) fn reset_user_activity(&mut self) {
        if let Some(counters) = &mut self.user_activity {
            counters.fill(0);
        }
    }

    pub(in crate::native_battery_stats_device_idle) fn note_activity_usage(&mut self, resumed: bool, elapsed_ms: i64,
        on_battery: &OnBatteryTimeBase) {
        if resumed {
            // Original starts on every resumed PID, retaining the same timer's nesting.
            self.foreground_activity.get_or_insert_with(Default::default)
                .start(elapsed_ms, on_battery);
        } else if let Some(timer) = self.foreground_activity.as_mut() {
            timer.stop(elapsed_ms, on_battery);
        }
    }

    /// Original Uid foreground-service timer is distinct from foreground activities.
    /// updateUidProcessStateLocked calls this only after a change of mInForegroundService.
    pub(in crate::native_battery_stats_device_idle) fn note_foreground_service(&mut self, resumed: bool, elapsed_ms: i64,
        on_battery: &OnBatteryTimeBase) {
        if resumed {
            self.foreground_service.get_or_insert_with(Default::default)
                .start(elapsed_ms, on_battery);
        } else if let Some(timer) = self.foreground_service.as_mut() {
            timer.stop(elapsed_ms, on_battery);
        }
    }

    pub(in crate::native_battery_stats_device_idle) fn foreground_activity_time_stopped(&mut self, battery_realtime_us: i64) {
        if let Some(timer) = self.foreground_activity.as_mut() {
            timer.on_time_stopped(battery_realtime_us);
        }
        if let Some(timer) = self.foreground_service.as_mut() {
            timer.on_time_stopped(battery_realtime_us);
        }
    }

    pub(in crate::native_battery_stats_device_idle) fn reset_foreground_activity(&mut self, elapsed_us: i64,
        on_battery: &OnBatteryTimeBase) -> bool {
        let activity = self.foreground_activity.as_mut().map_or(false, |timer| {
            let active = timer.is_running();
            timer.reset(elapsed_us, on_battery);
            // Original reset(false) keeps this timer object and its TimeBase relationship;
            // an active timer also prevents the enclosing Uid from being removed.
            active
        });
        let service = self.foreground_service.as_mut().map_or(false, |timer| {
            let active = timer.is_running();
            timer.reset(elapsed_us, on_battery);
            active
        });
        activity || service
    }

    pub(in crate::native_battery_stats_device_idle) fn start_aggregated_partial_wakelock(&mut self, elapsed_ms: i64,
        main: &OnBatteryTimeBase, background: &OnBatteryTimeBase) {
        self.aggregated_partial_wakelock.get_or_insert_with(Default::default)
            .start(elapsed_ms, main, background);
    }

    pub(in crate::native_battery_stats_device_idle) fn stop_aggregated_partial_wakelock(&mut self, elapsed_ms: i64,
        main: &OnBatteryTimeBase, background: &OnBatteryTimeBase) {
        if let Some(timer) = self.aggregated_partial_wakelock.as_mut() {
            timer.stop(elapsed_ms, main, background);
        }
    }

    pub(in crate::native_battery_stats_device_idle) fn on_wake_screen_off_time_changed(&mut self, running: bool,
        realtime_us: i64) {
        if let Some(timer) = self.aggregated_partial_wakelock.as_mut() {
            if running { timer.on_main_time_started(realtime_us); }
            else { timer.on_main_time_stopped(realtime_us); }
        }
    }

    pub(in crate::native_battery_stats_device_idle) fn on_wake_background_time_changed(&mut self, running: bool,
        realtime_us: i64) {
        if let Some(timer) = self.aggregated_partial_wakelock.as_mut() {
            if running { timer.on_sub_time_started(realtime_us); }
            else { timer.on_sub_time_stopped(realtime_us); }
        }
    }

    pub(in crate::native_battery_stats_device_idle) fn has_network_activity(&self) -> bool {
        self.network.is_some()
    }

    pub(in crate::native_battery_stats_device_idle) fn new() -> Self {
        Self {
            wifi_running: Some(StopwatchTimer::default()),
            full_wifi_lock: Some(StopwatchTimer::default()),
            wifi_scan: Some(DualTimerSummary::default()),
            wifi_multicast: Some(StopwatchTimer::default()),
            ..Self::default()
        }
    }

    pub(in crate::native_battery_stats_device_idle) fn read_before_process_state(&mut self, input: &mut BatteryStatsParcel) {
        read_existing_stopwatch(input, &mut self.wifi_running);
        read_existing_stopwatch(input, &mut self.full_wifi_lock);
        read_existing_dual(input, &mut self.wifi_scan);
        for timer in &mut self.wifi_batched_scan {
            read_stopwatch(input, timer);
        }
        read_existing_stopwatch(input, &mut self.wifi_multicast);
        read_stopwatch(input, &mut self.audio);
        read_stopwatch(input, &mut self.video);
        read_stopwatch(input, &mut self.flashlight);
        read_stopwatch(input, &mut self.camera);
        read_stopwatch(input, &mut self.foreground_activity);
        read_stopwatch(input, &mut self.foreground_service);
        read_dual(input, &mut self.aggregated_partial_wakelock);
        read_dual(input, &mut self.bluetooth_scan);
        read_dual(input, &mut self.bluetooth_unoptimized_scan);
        self.bluetooth_scan_result_count = read_optional_counter(input);
        self.bluetooth_scan_result_bg_count = read_optional_counter(input);
    }

    pub(in crate::native_battery_stats_device_idle) fn write_before_process_state(&self, output: &mut BatteryStatsParcel,
        now_realtime_us: i64, on_battery: &OnBatteryTimeBase,
        on_battery_screen_off: &OnBatteryTimeBase,
        on_battery_background: &OnBatteryTimeBase,
        on_battery_screen_off_background: &OnBatteryTimeBase) -> Result<()> {
        write_stopwatch(output, self.wifi_running.as_ref(), now_realtime_us, on_battery)?;
        write_stopwatch(output, self.full_wifi_lock.as_ref(), now_realtime_us, on_battery)?;
        write_dual(output, self.wifi_scan.as_ref(), now_realtime_us,
            on_battery, on_battery_background)?;
        for timer in &self.wifi_batched_scan {
            write_stopwatch(output, timer.as_ref(), now_realtime_us, on_battery)?;
        }
        for timer in [&self.wifi_multicast, &self.audio, &self.video, &self.flashlight,
            &self.camera, &self.foreground_activity, &self.foreground_service] {
            write_stopwatch(output, timer.as_ref(), now_realtime_us, on_battery)?;
        }
        write_dual(output, self.aggregated_partial_wakelock.as_ref(), now_realtime_us,
            on_battery_screen_off, on_battery_screen_off_background)?;
        write_dual(output, self.bluetooth_scan.as_ref(), now_realtime_us,
            on_battery, on_battery_background)?;
        write_dual(output, self.bluetooth_unoptimized_scan.as_ref(), now_realtime_us,
            on_battery, on_battery_background)?;
        write_optional_counter(output, self.bluetooth_scan_result_count)?;
        write_optional_counter(output, self.bluetooth_scan_result_bg_count)
    }

    pub(in crate::native_battery_stats_device_idle) fn read_after_vibrator(&mut self, input: &mut BatteryStatsParcel) {
        self.user_activity = if input.read_i32() != 0 {
            Some(std::array::from_fn(|_| input.read_i32()))
        } else {
            None
        };
        self.network = if input.read_i32() != 0 {
            let mut activity = UidNetworkActivity::default();
            for (bytes, packets) in activity.bytes.iter_mut().zip(&mut activity.packets) {
                bytes.read_summary(input);
                packets.read_summary(input);
            }
            Some(activity)
        } else {
            None
        };
    }

    pub(in crate::native_battery_stats_device_idle) fn read_mobile_radio_active_count(&mut self, input: &mut BatteryStatsParcel) {
        if let Some(network) = &mut self.network {
            network.mobile_radio_active_count.read_summary(input);
        }
    }

    pub(in crate::native_battery_stats_device_idle) fn write_after_vibrator_before_mobile_radio_time(
        &self, output: &mut BatteryStatsParcel) -> Result<()> {
        if let Some(activity) = &self.user_activity {
            output.i32(1)?;
            for count in activity { output.i32(*count)?; }
        } else {
            output.i32(0)?;
        }
        if let Some(network) = &self.network {
            output.i32(1)?;
            for (bytes, packets) in network.bytes.iter().zip(&network.packets) {
                bytes.write_summary(output)?;
                packets.write_summary(output)?;
            }
        } else {
            output.i32(0)?;
        }
        Ok(())
    }

    pub(in crate::native_battery_stats_device_idle) fn write_mobile_radio_active_count(
        &self, output: &mut BatteryStatsParcel) -> Result<()> {
        if let Some(network) = &self.network {
            network.mobile_radio_active_count.write_summary(output)?;
        }
        Ok(())
    }
}

fn read_stopwatch(input: &mut BatteryStatsParcel, slot: &mut Option<StopwatchTimer>) {
    if input.read_i32() != 0 {
        slot.get_or_insert_with(StopwatchTimer::default).read_summary(input);
    } else {
        *slot = None;
    }
}

fn read_existing_stopwatch(input: &mut BatteryStatsParcel,
    slot: &mut Option<StopwatchTimer>) {
    if input.read_i32() != 0 {
        slot.get_or_insert_with(StopwatchTimer::default).read_summary(input);
    }
}

fn write_stopwatch(output: &mut BatteryStatsParcel, timer: Option<&StopwatchTimer>,
    now_realtime_us: i64, base: &OnBatteryTimeBase) -> Result<()> {
    if let Some(timer) = timer {
        output.i32(1)?;
        timer.write_summary(output, now_realtime_us, base)
    } else {
        output.i32(0)
    }
}

fn read_dual(input: &mut BatteryStatsParcel, slot: &mut Option<DualTimerSummary>) {
    if input.read_i32() != 0 {
        slot.get_or_insert_with(DualTimerSummary::default).read(input);
    } else {
        *slot = None;
    }
}

fn read_existing_dual(input: &mut BatteryStatsParcel, slot: &mut Option<DualTimerSummary>) {
    if input.read_i32() != 0 {
        slot.get_or_insert_with(DualTimerSummary::default).read(input);
    }
}

fn write_dual(output: &mut BatteryStatsParcel, timer: Option<&DualTimerSummary>,
    now_realtime_us: i64, main_base: &OnBatteryTimeBase,
    sub_base: &OnBatteryTimeBase) -> Result<()> {
    if let Some(timer) = timer {
        output.i32(1)?;
        timer.write(output, now_realtime_us, main_base, sub_base)
    } else {
        output.i32(0)
    }
}

fn read_optional_counter(input: &mut BatteryStatsParcel) -> Option<i32> {
    (input.read_i32() != 0).then(|| input.read_i32())
}

fn write_optional_counter(output: &mut BatteryStatsParcel, counter: Option<i32>) -> Result<()> {
    if let Some(counter) = counter {
        output.i32(1)?;
        output.i32(counter)
    } else {
        output.i32(0)
    }
}

/// Existing UidProcessState owns this same TimeMultiStateCounter; the network summary only
/// controls its presence and Parcel slot, not a second counter instance.
#[allow(dead_code)] // Complete Uid reader calls this between network totals and active count.
pub(in crate::native_battery_stats_device_idle) fn read_mobile_radio_active_time(
    input: &mut BatteryStatsParcel,
    base_running: bool,
    elapsed_realtime_ms: i64,
) -> Result<Option<LongMultiStateCounter>> {
    if input.read_i32() == 0 {
        return Ok(None);
    }
    read_multi_state_body(input, 5, base_running, elapsed_realtime_ms)
}

/// TimeMultiStateCounter.readFromParcel first constructs the shared native counter, then
/// rejects a changed process-state dimension without retaining it in its Uid field.
#[allow(dead_code)] // The v212 CPU-active slot uses the same value body.
pub(in crate::native_battery_stats_device_idle) fn read_multi_state_body(
    input: &mut BatteryStatsParcel,
    expected_states: usize,
    base_running: bool,
    elapsed_realtime_ms: i64,
) -> Result<Option<LongMultiStateCounter>> {
    let count = input.read_i32();
    let count = usize::try_from(count).map_err(|_| Error::Format(
        "BatteryStats negative mobile-radio process-state count".to_owned()))?;
    if count > input.size().saturating_sub(input.position()) / 8 {
        return Err(Error::Format(
            "BatteryStats mobile-radio process-state counts exceed Parcel data".to_owned()));
    }
    let mut values = Vec::new();
    values.try_reserve_exact(count).map_err(|error|
        Error::Format(format!("BatteryStats mobile-radio state allocation: {error}")))?;
    for _ in 0..count {
        values.push(input.read_i64());
    }
    if count != expected_states {
        return Ok(None);
    }
    let counter = LongMultiStateCounter::from_counts(&values).map_err(|error| Error::Format(error.to_string()))?;
    counter.set_enabled(base_running, elapsed_realtime_ms);
    Ok(Some(counter))
}

#[allow(dead_code)] // Complete Uid writer uses the same UidProcessState field.
pub(in crate::native_battery_stats_device_idle) fn write_mobile_radio_active_time(
    output: &mut BatteryStatsParcel,
    counter: Option<&LongMultiStateCounter>,
) -> Result<()> {
    if let Some(counter) = counter {
        output.i32(1)?;
        let values = counter.counts().map_err(|error| Error::Format(error.to_string()))?;
        output.i32(values.len() as i32)?;
        for value in values { output.i64(value)?; }
        Ok(())
    } else {
        output.i32(0)
    }
}
