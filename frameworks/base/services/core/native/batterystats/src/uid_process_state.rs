// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The reached BatteryStatsImpl.Uid multi-state counters retain the original libbattery
//! algorithm. Their backing C++ instances are owned by the same Uid and released with it.

use native_framework::native_handler_runtime::CallbackFailure;
fn dependency_failure(message: String) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData, message))
}

use native_framework::native_battery_stats_history::{BatteryStatsParcel, Clock};
use native_framework::native_long_multi_state_counter::LongMultiStateCounter;

use crate::native_battery_stats_device_idle::interactive::{OnBatteryTimeBase, StopwatchTimer};

// BatteryStats.Uid, not ActivityManager or BatteryConsumer states. NONEXISTENT is the
// out-of-range sentinel and must never index mProcessStateTimer.
pub(in crate::native_battery_stats_device_idle) const UID_PROCESS_STATE_NONEXISTENT: u16 = 7;
pub(in crate::native_battery_stats_device_idle) const UID_PROCESS_STATE_CACHED: u16 = 6;
const UID_PROCESS_STATE_COUNT: usize = 7;
pub(in crate::native_battery_stats_device_idle) const PROC_STATE_TIME_COUNTER_STATE_COUNT: u16 = 8;
pub(in crate::native_battery_stats_device_idle) const BATTERY_CONSUMER_PROCESS_STATE_COUNT: u16 = 5;

/// BatteryStatsImpl's frequency fields are independent of KernelCpuUidFreqTimeReader's
/// cache. In particular getCpuFreqs remembers a null read, while the two original CPU
/// update entries may retry that same null field without resetting mCpuFreqsInitialized.
/// frequencies / member and external loan / actual reader frequency array / Impl retirement
/// or replacement; the initialized/null flags are this consumer's own original state.
#[derive(Default)]
pub(in crate::native_battery_stats_device_idle) struct ImplCpuFrequencies {
    frequencies: Option<native_framework::native_kernel_cpu_readers::uid_bpf::Times>,
    initialized: bool,
    single_uid_reader_initialized: bool,
    // BatteryStatsImpl.mNumSingleUidCpuTimeReads belongs to the Impl reader, not
    // any Uid counter. Like Java, only an initialized reader increments it.
    number_single_uid_cpu_time_reads: i64,
}

impl ImplCpuFrequencies {
    pub(in crate::native_battery_stats_device_idle) fn refresh_if_absent(
        &mut self,
        cpu: &mut crate::native_battery_stats_device_idle::external_stats::CpuStatsCollector,
        profile: &native_framework::native_power_profile::PowerProfileCpuProjection,
    ) -> Result<(), CallbackFailure> {
        if self.frequencies.is_none() {
            self.frequencies = cpu.read_frequency_dimensions(profile)?;
        }
        Ok(())
    }

    pub(in crate::native_battery_stats_device_idle) fn init_single_uid_reader(
        &mut self,
        cpu: &mut crate::native_battery_stats_device_idle::external_stats::CpuStatsCollector,
        profile: Option<&native_framework::native_power_profile::PowerProfileCpuProjection>,
    ) -> Result<bool, CallbackFailure> {
        if !self.single_uid_reader_initialized {
            let Some(profile) = profile else { return Ok(false); };
            self.refresh_if_absent(cpu, profile)?;
            self.single_uid_reader_initialized = self.frequencies.is_some();
        }
        Ok(self.single_uid_reader_initialized)
    }

    pub(in crate::native_battery_stats_device_idle) fn count(
        &mut self,
        cpu: &mut crate::native_battery_stats_device_idle::external_stats::CpuStatsCollector,
        profile: Option<&native_framework::native_power_profile::PowerProfileCpuProjection>,
    ) -> Result<usize, CallbackFailure> {
        if !self.initialized {
            let profile = profile
                .ok_or_else(|| dependency_failure("BatteryStats PowerProfile is not installed".to_owned()))?;
            self.frequencies = cpu.read_frequency_dimensions(profile)?;
            self.initialized = true;
        }
        Ok(self.frequencies.as_ref().map_or(0, |values| values.lock().unwrap_or_else(|e| e.into_inner()).len()))
    }
}

/// BatteryStatsImpl.noteUidProcessStateLocked emits the atom before looking up or creating
/// the Uid. The Framework ActivityManager converter remains its one shared owner.
pub(in crate::native_battery_stats_device_idle) fn log_process_state_changed(uid: i32, am_state: i32) {
    let proto_state = native_framework::native_activity_manager_framework_client::process_state_am_to_proto(am_state);
    unsafe { native_battery_uid_process_state_changed(uid, proto_state) }
}

pub(in crate::native_battery_stats_device_idle) fn log_isolated_uid_removed(uid: i32) {
    extern "C" { fn native_battery_isolated_uid_removed(uid: i32); }
    unsafe { native_battery_isolated_uid_removed(uid) }
}

/// Original TimeMultiStateCounter constructor: the scalar remains owned by this same Uid;
/// its enablement is set from the original parent TimeBase, before the caller installs it.
fn time_multi_state_counter(states: u16, enabled: bool, timestamp_ms: i64)
    -> Result<LongMultiStateCounter, CallbackFailure> {
    let counter = LongMultiStateCounter::new(i32::from(states))?;
    counter.set_enabled(enabled, timestamp_ms);
    Ok(counter)
}

/// active / member / the original scalar counter / ChildUid retirement.
pub(in crate::native_battery_stats_device_idle) struct ChildUid {
    pub(in crate::native_battery_stats_device_idle) active: LongMultiStateCounter,
    pub(in crate::native_battery_stats_device_idle) frequencies: Option<ArrayCounter>,
}
impl ChildUid {
    pub(in crate::native_battery_stats_device_idle) fn new(enabled: bool, timestamp: i64, count: Option<usize>) -> Result<Self, String> {
        let active = time_multi_state_counter(1, enabled, timestamp).map_err(|error| error.to_string())?;
        active.set_state(0, timestamp).map_err(|error| error.to_string())?;
        let frequencies = if let Some(count) = count {
            let counter = ArrayCounter::new(1, count, true, timestamp)?;
            counter.update(&vec![0; count], timestamp).map_err(|_| "BatteryStats frequency counter update failed".to_owned())?;
            Some(counter)
        } else { None };
        Ok(Self { active, frequencies })
    }
}

/// BatteryStats.mapToInternalProcessState. The order is observable at the timer and
/// libbattery counter boundaries; CACHED_EMPTY (19) maps to CACHED (6), not NONEXISTENT.
pub(in crate::native_battery_stats_device_idle) fn internal_process_state(am_state: i32) -> u16 {
    match am_state {
        20 => UID_PROCESS_STATE_NONEXISTENT,
        2 => 0,                        // TOP
        3 => 3,                        // BOUND_TOP -> BACKGROUND
        4 | 5 => 1,                    // FOREGROUND_SERVICE / BOUND_FOREGROUND_SERVICE
        state if state <= 6 => 2,      // Persistent and other foreground states
        state if state <= 11 => 3,     // Through RECEIVER
        state if state <= 12 => 4,     // TOP_SLEEPING
        state if state <= 13 => 5,     // HEAVY_WEIGHT
        _ => UID_PROCESS_STATE_CACHED, // HOME through CACHED_EMPTY, including unknown values
    }
}

/// BatteryStats.mapUidProcessStateToBatteryConsumerProcessState.
pub(in crate::native_battery_stats_device_idle) fn battery_consumer_process_state(uid_state: u16) -> u16 {
    match uid_state {
        0 | 2 => 1, // FOREGROUND
        3 | 4 => 2, // BACKGROUND
        1 => 3,     // FOREGROUND_SERVICE
        6 => 4,     // CACHED
        _ => 0,     // HEAVY_WEIGHT and NONEXISTENT are UNSPECIFIED
    }
}

/// Exact maybeScheduleExternalStatsSync early returns; BACKGROUND <-> UNSPECIFIED
/// does not warrant controller polling. CACHED is a different BatteryConsumer state.
pub(in crate::native_battery_stats_device_idle) fn requires_external_stats_sync(previous: u16, next: u16) -> bool {
    previous != next && !matches!((previous, next), (0, 2) | (2, 0))
}

/// The process-state portion of the SAME BatteryStatsImpl.Uid retained by mUidStats. The
/// array wrapper below and the shared Framework scalar owner hold the original libbattery
/// native objects; no parallel UID map is created for CPU time. The two background timebases
/// must be synchronized with their parent global timebases before this is a complete transition.
/// cpu_active_time / member / this Uid's original scalar / Uid retirement or replacement.
/// mobile_radio_active_time / member / this Uid's original scalar / Uid retirement or replacement.
pub(in crate::native_battery_stats_device_idle) struct UidProcessState {
    pub(in crate::native_battery_stats_device_idle) state: u16,
    pub(in crate::native_battery_stats_device_idle) foreground_service: bool,
    pub(in crate::native_battery_stats_device_idle) timers: [Option<StopwatchTimer>; UID_PROCESS_STATE_COUNT],
    pub(in crate::native_battery_stats_device_idle) background_time_base: OnBatteryTimeBase,
    pub(in crate::native_battery_stats_device_idle) screen_off_background_time_base: OnBatteryTimeBase,
    pub(in crate::native_battery_stats_device_idle) on_battery_frequency_times: Option<ArrayCounter>,
    pub(in crate::native_battery_stats_device_idle) screen_off_frequency_times: Option<ArrayCounter>,
    pub(in crate::native_battery_stats_device_idle) cpu_active_time: Option<LongMultiStateCounter>,
    pub(in crate::native_battery_stats_device_idle) mobile_radio_active_time: Option<LongMultiStateCounter>,
}

impl UidProcessState {
    pub(in crate::native_battery_stats_device_idle) fn new(elapsed_ms: i64, uptime_ms: i64) -> Self {
        let mut background_time_base = OnBatteryTimeBase::default();
        background_time_base.init(uptime_ms.wrapping_mul(1000), elapsed_ms.wrapping_mul(1000));
        let mut screen_off_background_time_base = OnBatteryTimeBase::default();
        screen_off_background_time_base.init(
            uptime_ms.wrapping_mul(1000), elapsed_ms.wrapping_mul(1000));
        Self {
            state: UID_PROCESS_STATE_NONEXISTENT,
            foreground_service: false,
            timers: std::array::from_fn(|_| None),
            background_time_base,
            screen_off_background_time_base,
            on_battery_frequency_times: None,
            screen_off_frequency_times: None,
            cpu_active_time: None,
            mobile_radio_active_time: None,
        }
    }

    /// Original Uid.getCpuActiveTimeCounter lazy construction. The counter belongs to
    /// this same Uid; each call samples the live clock only when the member is absent.
    pub(in crate::native_battery_stats_device_idle) fn cpu_active_counter(&mut self, global_battery_base: &OnBatteryTimeBase,
        clock: &dyn Clock) -> Result<&LongMultiStateCounter, CallbackFailure> {
        if self.cpu_active_time.is_none() {
            let timestamp = clock.elapsed_realtime_millis();
            self.cpu_active_time = Some(time_multi_state_counter(
                BATTERY_CONSUMER_PROCESS_STATE_COUNT, global_battery_base.is_running(), timestamp,
            )?);
            self.cpu_active_time.as_ref().expect("counter assigned above")
                .set_state(i32::from(battery_consumer_process_state(self.state)), timestamp)?;
        }
        Ok(self.cpu_active_time.as_ref().expect("counter initialized above or retained"))
    }

    #[allow(dead_code)] // Invoked at the exact process-state-timer slot by the full v212 reader.
    pub(in crate::native_battery_stats_device_idle) fn read_timer_summaries(&mut self, input: &mut BatteryStatsParcel) {
        self.state = UID_PROCESS_STATE_NONEXISTENT;
        for timer in &mut self.timers {
            if input.read_i32() != 0 {
                timer.get_or_insert_with(StopwatchTimer::default).read_summary(input);
            }
        }
    }

    #[allow(dead_code)] // Invoked at the matching slot by the full v212 writer.
    pub(in crate::native_battery_stats_device_idle) fn write_timer_summaries(
        &self,
        output: &mut BatteryStatsParcel,
        now_realtime_us: i64,
        global_base: &OnBatteryTimeBase,
    ) -> native_framework::native_battery_stats_history::Result<()> {
        for timer in &self.timers {
            if let Some(timer) = timer {
                output.i32(1)?;
                timer.write_summary(output, now_realtime_us, global_base)?;
            } else {
                output.i32(0)?;
            }
        }
        Ok(())
    }

    /// Uid.reset initializes the two background bases and resets, but does not detach,
    /// the reached process-state timers and multi-state counters. An active process state
    /// keeps the same Uid in mUidStats across the global reset.
    pub(in crate::native_battery_stats_device_idle) fn reset(&mut self, uptime_us: i64, elapsed_us: i64,
        global_base: &OnBatteryTimeBase) -> bool {
        self.background_time_base.init(uptime_us, elapsed_us);
        self.screen_off_background_time_base.init(uptime_us, elapsed_us);
        let mut active = self.state != UID_PROCESS_STATE_NONEXISTENT;
        for timer in self.timers.iter_mut().flatten() {
            active |= timer.is_running();
            timer.reset(elapsed_us, global_base);
        }
        if let Some(counter) = &self.on_battery_frequency_times {
            counter.reset();
        }
        if let Some(counter) = &self.screen_off_frequency_times {
            counter.reset();
        }
        if let Some(counter) = &self.cpu_active_time {
            counter.reset();
        }
        if let Some(counter) = &self.mobile_radio_active_time {
            counter.reset();
        }
        active
    }

    /// The global on-battery TimeBase observer enables the same counters and updates
    /// this Uid's background base. A process-state-only change must not re-enable them.
    pub(in crate::native_battery_stats_device_idle) fn update_on_battery_time_base(&mut self, on_battery: bool,
        uptime_ms: i64, elapsed_ms: i64) {
        if let Some(counter) = &self.on_battery_frequency_times {
            counter.set_enabled(on_battery, elapsed_ms);
        }
        if let Some(counter) = &self.cpu_active_time {
            counter.set_enabled(on_battery, elapsed_ms);
        }
        if let Some(counter) = &self.mobile_radio_active_time {
            counter.set_enabled(on_battery, elapsed_ms);
        }
        let background = self.state >= 3;
        self.background_time_base
            .set_running(on_battery && background, uptime_ms.wrapping_mul(1000),
                elapsed_ms.wrapping_mul(1000));
    }

    pub(in crate::native_battery_stats_device_idle) fn update_screen_off_time_base(
        &mut self,
        on_battery_screen_off: bool,
        uptime_ms: i64,
        elapsed_ms: i64,
    ) {
        if let Some(counter) = &self.screen_off_frequency_times {
            counter.set_enabled(on_battery_screen_off, elapsed_ms);
        }
        let background = self.state >= 3;
        self.screen_off_background_time_base.set_running(
            on_battery_screen_off && background,
            uptime_ms.wrapping_mul(1000),
            elapsed_ms.wrapping_mul(1000),
        );
    }

    pub(in crate::native_battery_stats_device_idle) fn on_battery_time_stopped(&mut self, battery_realtime_us: i64) {
        for timer in self.timers.iter_mut().flatten() {
            timer.on_time_stopped(battery_realtime_us);
        }
    }

    /// Uid.updateUidProcessStateLocked's state-changing prefix through the CPU-active and
    /// mobile-radio counter state setters. The Impl caller performs optional controller and
    /// energy consumers, external-sync scheduling and foreground-service handling afterward.
    // The separate event, two live TimeBases, CPU reader, shared profile and Clock are
    // distinct AOSP owners sampled at their original points; bundling them for a lint
    // threshold would hide their lock and partial-failure ordering.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::native_battery_stats_device_idle) fn change_state(
        &mut self,
        uid: i32,
        next: u16,
        uptime_ms: i64,
        elapsed_ms: i64,
        global_battery_base: &OnBatteryTimeBase,
        on_battery_screen_off: bool,
        cpu: &mut crate::native_battery_stats_device_idle::external_stats::CpuStatsCollector,
        frequencies: &mut ImplCpuFrequencies,
        profile: Option<&native_framework::native_power_profile::PowerProfileCpuProjection>,
        clock: &dyn Clock,
        usage_history_enabled: bool,
        background_time_changed: &mut dyn FnMut(bool, bool, i64),
    ) -> Result<(u16, u16), CallbackFailure> {
        if self.state != UID_PROCESS_STATE_NONEXISTENT {
            self.timers[usize::from(self.state)]
                .as_mut()
                .expect("current BatteryStats process-state timer")
                .stop(elapsed_ms, global_battery_base);
        }
        if next != UID_PROCESS_STATE_NONEXISTENT {
            self.timers[usize::from(next)]
                .get_or_insert_with(StopwatchTimer::default)
                .start(elapsed_ms, global_battery_base);
        }

        if cpu.is_fast_cpu_times_reader() {
            // This read belongs *after* the process-state timer stop/start. A malformed
            // frequency header throws there in Java, leaving that earlier timer mutation.
            let single_uid_reader_available = frequencies.init_single_uid_reader(cpu, profile)?;
            if single_uid_reader_available {
                frequencies.number_single_uid_cpu_time_reads = frequencies
                    .number_single_uid_cpu_time_reads.wrapping_add(1);
            }
            if self.on_battery_frequency_times.is_none() {
                self.on_battery_frequency_times = Some(ArrayCounter::new(
                    PROC_STATE_TIME_COUNTER_STATE_COUNT,
                    frequencies.count(cpu, profile)?,
                    global_battery_base.is_running(),
                    elapsed_ms,
                ).map_err(dependency_failure)?);
                self.screen_off_frequency_times = Some(ArrayCounter::new(
                    PROC_STATE_TIME_COUNTER_STATE_COUNT,
                    frequencies.count(cpu, profile)?,
                    on_battery_screen_off,
                    elapsed_ms,
                ).map_err(dependency_failure)?);
            }
            if single_uid_reader_available {
                // RECORD_USAGE_HISTORY is a live Settings value, initially false.
                // The existing History owner has not paired CpuUsageDetails yet;
                // do not silently record only the counter when that positive branch
                // is selected. The original count and counter-construction prefix
                // above remains committed, before the first addDelta call.
                if usage_history_enabled {
                    return Err(dependency_failure("BatteryStats CPU usage history producer is not yet wired".to_owned()));
                }
                // updateProcStateCpuTimesLocked calls KernelSingleUidTimeReader.addDelta twice,
                // not once with a cached sample. Either BPF read may be absent independently.
                if let Some(values) = read_single_uid_frequencies(uid as u32)? {
                    let _ = self
                        .on_battery_frequency_times
                        .as_ref()
                        .expect("frequency counter constructed")
                        .update(&values, elapsed_ms)?;
                }
                if let Some(values) = read_single_uid_frequencies(uid as u32)? {
                    let _ = self
                        .screen_off_frequency_times
                        .as_ref()
                        .expect("screen-off frequency counter constructed")
                        .update(&values, elapsed_ms)?;
                }
            }
            self.on_battery_frequency_times
                .as_ref()
                .expect("frequency counter constructed")
                .set_state(next, elapsed_ms).map_err(dependency_failure)?;
            self.screen_off_frequency_times
                .as_ref()
                .expect("screen-off frequency counter constructed")
                .set_state(next, elapsed_ms).map_err(dependency_failure)?;
        }

        let previous_consumer_state = battery_consumer_process_state(self.state);
        self.state = next;
        // These are the two Uid background bases, not the counters' parent bases.
        // Deliver each TimeBase observer notification before changing the second base
        // or calling getCpuActiveTimeCounter, exactly inside the original setRunning.
        let background = self.state >= 3;
        let elapsed_us = elapsed_ms.wrapping_mul(1000);
        if self.background_time_base.set_running(global_battery_base.is_running() && background,
            uptime_ms.wrapping_mul(1000), elapsed_us) {
            background_time_changed(false, self.background_time_base.is_running(),
                self.background_time_base.realtime(elapsed_us));
        }
        if self.screen_off_background_time_base.set_running(on_battery_screen_off && background,
            uptime_ms.wrapping_mul(1000), elapsed_us) {
            background_time_changed(true, self.screen_off_background_time_base.is_running(),
                self.screen_off_background_time_base.realtime(elapsed_us));
        }
        let next_consumer_state = battery_consumer_process_state(next);
        self.cpu_active_counter(global_battery_base, clock)?
            .set_state(i32::from(next_consumer_state), elapsed_ms)?;
        if self.mobile_radio_active_time.is_none() {
            let counter_timestamp_ms = clock.elapsed_realtime_millis();
            let counter = time_multi_state_counter(
                BATTERY_CONSUMER_PROCESS_STATE_COUNT,
                global_battery_base.is_running(),
                counter_timestamp_ms,
            )?;
            counter.set_state(i32::from(next_consumer_state), counter_timestamp_ms)?;
            counter.update_value(0, counter_timestamp_ms)?;
            self.mobile_radio_active_time = Some(counter);
        }
        self.mobile_radio_active_time
            .as_ref()
            .expect("mobile radio counter constructed")
            .set_state(i32::from(next_consumer_state), elapsed_ms)?;
        Ok((previous_consumer_state, next_consumer_state))
    }
}

/// counter / member / the single shared Framework LongArray owner / Uid retirement.
pub(in crate::native_battery_stats_device_idle) struct ArrayCounter(native_framework::native_long_array_multi_state_counter::LongArrayMultiStateCounter);
impl ArrayCounter {
    pub(in crate::native_battery_stats_device_idle) fn update_delta(&self, values: &[u64], timestamp_ms: i64,
        delta: &mut native_framework::native_long_array_multi_state_counter::LongArrayContainer) -> Result<bool, CallbackFailure> {
        native_framework::native_kernel_cpu_readers::single_uid::add_delta_ms(&self.0, timestamp_ms, Some(values), Some(delta))
    }
    pub(in crate::native_battery_stats_device_idle) fn add_counts(&self, delta: &native_framework::native_long_array_multi_state_counter::LongArrayContainer) -> Result<(), CallbackFailure> {
        self.0.add_counts(delta)
    }
    pub(in crate::native_battery_stats_device_idle) fn state_count(&self) -> u16 { self.0.get_state_count() as u16 }
    pub(in crate::native_battery_stats_device_idle) fn new(states: u16, frequencies: usize, enabled: bool, timestamp_ms: i64) -> Result<Self, String> {
        let count = i32::try_from(frequencies).map_err(|_| "BatteryStats frequency counter width exceeds native size".to_owned())?;
        let counter = native_framework::native_long_array_multi_state_counter::LongArrayMultiStateCounter::new(i32::from(states), count)
            .map_err(|_| "BatteryStats LongArrayMultiStateCounter allocation failed".to_owned())?;
        counter.set_enabled(enabled, timestamp_ms); Ok(Self(counter))
    }
    pub(in crate::native_battery_stats_device_idle) fn set_enabled(&self, enabled: bool, timestamp_ms: i64) { self.0.set_enabled(enabled, timestamp_ms); }
    pub(in crate::native_battery_stats_device_idle) fn reset(&self) { self.0.reset(); }
    pub(in crate::native_battery_stats_device_idle) fn set_state(&self, state: u16, timestamp_ms: i64) -> Result<(), String> {
        self.0.set_state(i32::from(state), timestamp_ms).map_err(|_| format!("BatteryStats invalid array counter state {state}"))
    }
    pub(in crate::native_battery_stats_device_idle) fn update(&self, values: &[u64], timestamp_ms: i64) -> Result<bool, CallbackFailure> {
        native_framework::native_kernel_cpu_readers::single_uid::add_delta_ms(&self.0, timestamp_ms, Some(values), None)
    }

    /// Original LongArrayMultiStateCounter Parcel body: state count, array width, then one
    /// length-prefixed uint64 array per state. The same libbattery instance owns the values.
    #[allow(dead_code)] // Called by the complete v212 per-Uid restore path.
    pub(in crate::native_battery_stats_device_idle) fn read_from_parcel(
        input: &mut BatteryStatsParcel,
        expected_states: u16,
        expected_frequencies: usize,
        base_running: bool,
        elapsed_ms: i64,
    ) -> native_framework::native_battery_stats_history::Result<Option<Self>> {
        use native_framework::native_battery_stats_history::Error;
        let states = input.read_i32();
        let frequencies = input.read_i32();
        let states = usize::try_from(states).map_err(|_| Error::Format(
            "BatteryStats negative frequency counter state count".to_owned()))?;
        let frequencies = usize::try_from(frequencies).map_err(|_| Error::Format(
            "BatteryStats negative frequency counter array length".to_owned()))?;
        if states > input.size().saturating_sub(input.position()) / 4 {
            return Err(Error::Format(
                "BatteryStats frequency counter states exceed Parcel data".to_owned()));
        }
        let valid = states == usize::from(expected_states)
            && frequencies == expected_frequencies;
        let mut counter = if valid {
            Some(Self::new(expected_states, expected_frequencies, base_running, elapsed_ms)
                .map_err(Error::Format)?)
        } else {
            None
        };
        for state in 0..states {
            let count = input.read_i32();
            let count = usize::try_from(count).map_err(|_| Error::Format(
                "BatteryStats negative frequency counter vector length".to_owned()))?;
            if count > input.size().saturating_sub(input.position()) / 8 {
                return Err(Error::Format(
                    "BatteryStats frequency counter vector exceeds Parcel data".to_owned()));
            }
            let mut values = Vec::new();
            values.try_reserve_exact(count).map_err(|error|
                Error::Format(format!("BatteryStats frequency counter allocation: {error}")))?;
            for _ in 0..count {
                values.push(input.read_i64() as u64);
            }
            if let Some(counter) = &mut counter {
                if count != expected_frequencies || counter.0.restore_state(state as i32, &values).is_err() {
                    return Err(Error::Format(
                        "BatteryStats frequency counter dimensions changed in Parcel".to_owned()));
                }
            }
        }
        Ok(counter)
    }

    #[allow(dead_code)] // Called by the complete v212 per-Uid writer.
    pub(in crate::native_battery_stats_device_idle) fn write_to_parcel(&self, output: &mut BatteryStatsParcel)
        -> native_framework::native_battery_stats_history::Result<()> {
        use native_framework::native_battery_stats_history::Error;
        let frequencies = i32::try_from(self.0.get_array_length()).map_err(|_| Error::Format(
            "BatteryStats frequency counter width exceeds Parcel count".to_owned()))?;
        output.i32(self.0.get_state_count())?;
        output.i32(frequencies)?;
        for state in 0..self.0.get_state_count() {
            output.i32(frequencies)?;
            let mut values = vec![0_u64; self.0.get_array_length()];
            if self.0.copy_state(state, &mut values).is_err() {
                return Err(Error::Format(
                    "BatteryStats frequency counter state copy failed".to_owned()));
            }
            for value in values {
                output.i64(value as i64)?;
            }
        }
        Ok(())
    }
}

pub(in crate::native_battery_stats_device_idle) fn read_single_uid_frequencies(uid: u32) -> Result<Option<Vec<u64>>, CallbackFailure> {
    native_framework::native_kernel_cpu_readers::single_uid::read_bpf_sample_ms(uid as i32)
}
extern "C" { fn native_battery_uid_process_state_changed(uid: i32, proto_state: i32); }
