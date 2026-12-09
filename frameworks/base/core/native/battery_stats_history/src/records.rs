// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{parcel::Parcel, BatteryStatsHistory, Error, Result};
use std::collections::HashMap;

const UPDATE: i8 = 0;
const NULL: i8 = -1;
const START: i8 = 4;
const CURRENT_TIME: i8 = 5;
const RESET: i8 = 7;
const CPU_RUNNING: u32 = 1 << 31;
const TAG_FIRST: i32 = 0x8000;
const TAG_LIMIT: i32 = 0x7ffe;
const DELTA_ABS: i32 = 0x7fffd;
const DELTA_INT: i32 = 0x7fffe;
const DELTA_LONG: i32 = 0x7ffff;

#[derive(Clone, Debug)]
pub struct HistoryTag {
    pub name: Vec<u16>,
    pub uid: i32,
    pub pool_index: i32,
}
impl PartialEq for HistoryTag {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name && self.uid == other.uid
    }
}
impl Eq for HistoryTag {}
impl HistoryTag {
    pub fn new(name: Vec<u16>, uid: i32) -> Self {
        Self {
            name,
            uid,
            pool_index: -1,
        }
    }
    fn write(&self, parcel: &mut Parcel) -> Result<()> {
        parcel.string16(Some(&self.name))?;
        parcel.i32(self.uid)
    }
}

/// The original scalar battery inputs, supplied by BatteryStatsImpl, never inferred here.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct BatteryState {
    pub level: i8,
    pub status: i8,
    pub health: i8,
    pub plug_type: i8,
    pub temperature: i16,
    pub voltage: u16,
    pub charge_uah: i32,
}

#[derive(Clone, Debug)]
pub struct HistoryStepDetails {
    pub user_time: i32,
    pub system_time: i32,
    /// uid, user time and system time for the original top three entries, in that order.
    pub app_cpu: [[i32; 3]; 3],
    /// Original /proc/stat user, system, iowait, irq, softirq and idle deltas.
    pub stat_times: [i32; 6],
    pub subsystem_power_state: Option<Vec<u16>>,
}
impl Default for HistoryStepDetails {
    fn default() -> Self {
        Self {
            user_time: 0,
            system_time: 0,
            app_cpu: [[-1, 0, 0]; 3],
            stat_times: [0; 6],
            subsystem_power_state: None,
        }
    }
}
impl HistoryStepDetails {
    fn write(&self, parcel: &mut Parcel) -> Result<()> {
        parcel.i32(self.user_time)?;
        parcel.i32(self.system_time)?;
        for app in &self.app_cpu {
            for value in app {
                parcel.i32(*value)?;
            }
        }
        for value in &self.stat_times {
            parcel.i32(*value)?;
        }
        parcel.string16(self.subsystem_power_state.as_deref())
    }
}

/// State remains in BatteryStatsImpl's original calculator; no zero/null production fallback.
pub trait StepDetailsCalculator {
    fn get_history_step_details(&mut self) -> Result<Option<HistoryStepDetails>>;
    fn clear(&mut self);
}

/// HistoryItem data used by the admitted event/time/battery-input path. Energy/CPU extensions
/// and their producers are not exposed as silently ignored inputs by this partial surface.
#[derive(Clone, Debug)]
pub struct HistoryItem {
    pub time: i64,
    pub command: i8,
    pub battery: BatteryState,
    pub modem_rail_charge_mah: f64,
    pub wifi_rail_charge_mah: f64,
    pub states: u32,
    pub states2: u32,
    pub wakelock: Option<HistoryTag>,
    pub wake_reason: Option<HistoryTag>,
    pub event_code: i32,
    pub event: Option<HistoryTag>,
    pub current_time: i64,
    pub tags_first_occurrence: bool,
    pub step_details: Option<HistoryStepDetails>,
}
impl Default for HistoryItem {
    fn default() -> Self {
        Self {
            time: 0,
            command: NULL,
            battery: BatteryState::default(),
            modem_rail_charge_mah: 0.0,
            wifi_rail_charge_mah: 0.0,
            states: 0,
            states2: 0,
            wakelock: None,
            wake_reason: None,
            event_code: 0,
            event: None,
            current_time: 0,
            tags_first_occurrence: false,
            step_details: None,
        }
    }
}
impl HistoryItem {
    fn clear(&mut self) {
        // HistoryItem.clear does not clear currentTime or stepDetails.
        let current_time = self.current_time;
        let step_details = self.step_details.take();
        *self = Self {
            current_time,
            step_details,
            ..Self::default()
        };
    }
    fn set_to(&mut self, other: &Self) {
        // setToCommon similarly leaves stepDetails belonging to the destination writer.
        let step_details = self.step_details.take();
        *self = other.clone();
        self.step_details = step_details;
    }
    fn absolute(&self, parcel: &mut Parcel) -> Result<()> {
        parcel.i64(self.time)?;
        let bat = (self.command as u8 as u32)
            | ((self.battery.level as i32 as u32) << 8 & 0xff00)
            | ((self.battery.status as i32 as u32) << 16 & 0xf0000)
            | ((self.battery.health as i32 as u32) << 20 & 0xf00000)
            | ((self.battery.plug_type as i32 as u32) << 24 & 0xf000000)
            | if self.wakelock.is_some() {
                0x10000000
            } else {
                0
            }
            | if self.wake_reason.is_some() {
                0x20000000
            } else {
                0
            }
            | if self.event_code != 0 { 0x40000000 } else { 0 };
        parcel.i32(bat as i32)?;
        parcel.i32(
            (self.battery.temperature as u16 as u32 | ((self.battery.voltage as u32) << 16)) as i32,
        )?;
        parcel.i32(self.battery.charge_uah)?;
        parcel.f64(self.modem_rail_charge_mah)?;
        parcel.f64(self.wifi_rail_charge_mah)?;
        parcel.i32(self.states as i32)?;
        parcel.i32(self.states2 as i32)?;
        if let Some(tag) = &self.wakelock {
            tag.write(parcel)?;
        }
        if let Some(tag) = &self.wake_reason {
            tag.write(parcel)?;
        }
        if self.event_code != 0 {
            parcel.i32(self.event_code)?;
            self.event
                .as_ref()
                .ok_or_else(|| Error::Format("Missing history event tag".into()))?
                .write(parcel)?;
        }
        if self.command == CURRENT_TIME || self.command == RESET {
            parcel.i64(self.current_time)?;
        }
        Ok(())
    }
}

#[derive(Default)]
pub(crate) struct RecordState {
    current: HistoryItem,
    last: HistoryItem,
    last_last: HistoryItem,
    running_tmp: HistoryItem,
    have_battery_level: bool,
    recording: bool,
    mutable: bool,
    initialized: bool,
    pub(crate) base_time: i64,
    pub(crate) last_elapsed: i64,
    track_elapsed: i64,
    track_uptime: i64,
    last_position: Option<usize>,
    tag_pool: HashMap<(Vec<u16>, i32), i32>,
    next_tag: i32,
    num_tag_chars: i32,
    last_step_level: i8,
    trace_states: u32,
    trace_states2: u32,
}
impl RecordState {
    pub(crate) fn reset_running_clocks(&mut self) {
        self.track_elapsed = 0;
        self.track_uptime = 0;
    }

    pub(crate) fn reset_buffer_state(&mut self) {
        if !self.initialized {
            self.mutable = true;
            self.initialized = true;
        }
        self.last.clear();
        self.last_last.clear();
        self.tag_pool.clear();
        self.next_tag = 0;
        self.num_tag_chars = 0;
        self.last_position = None;
        // Original initHistoryBuffer does not reset current/battery/recording/step-level state.
    }
}

impl BatteryStatsHistory {
    /// The normal BatteryStatsImpl AtomicFile summary stores history in its separate files.
    /// The checkin-only embedded-history form has a different producer and remains a gate.
    pub fn write_summary_to_parcel(&self, out: &mut Parcel) -> Result<()> {
        out.i32(0)?; // Parcel.writeBoolean(false): history remains in battery-history/*.bin.
        out.i32(self.records.tag_pool.len() as i32)?;
        for ((name, uid), index) in &self.records.tag_pool {
            out.i32(*index)?;
            out.string16(Some(name))?;
            out.i32(*uid)?;
        }
        Ok(())
    }

    /// Reads the tag-pool portion of the original BatteryStatsHistory summary, at its current
    /// Parcel cursor. The normal persisted summary has no embedded history payload.
    pub fn read_summary_from_parcel(&mut self, input: &mut Parcel) -> Result<()> {
        if input.read_i32() != 0 {
            return Err(Error::Format(
                "Embedded BatteryStatsHistory summary is not implemented".into(),
            ));
        }
        self.records.tag_pool.clear();
        self.records.next_tag = 0;
        self.records.num_tag_chars = 0;
        let count = input.read_i32();
        for _ in 0..count {
            let index = input.read_i32();
            let name = input.read_string16()?.ok_or_else(|| {
                Error::Format("Null BatteryStatsHistory tag in persisted summary".into())
            })?;
            let uid = input.read_i32();
            if index >= self.records.next_tag {
                self.records.next_tag = index.wrapping_add(1);
            }
            self.records.num_tag_chars = self
                .records
                .num_tag_chars
                .wrapping_add(name.len() as i32)
                .wrapping_add(1);
            self.records.tag_pool.insert((name, uid), index);
        }
        Ok(())
    }

    pub fn set_history_recording_enabled(&mut self, enabled: bool) {
        self.records.recording = enabled;
    }
    pub fn is_recording_history(&self) -> bool {
        self.records.recording
    }
    pub fn set_battery_state(&mut self, state: BatteryState) {
        self.records.have_battery_level = true;
        self.records.current.battery = state;
    }
    pub fn set_plugged_in_state(&mut self, plugged: bool) {
        if plugged {
            self.records.current.states |= 1 << 19;
        } else {
            self.records.current.states &= !(1 << 19);
        }
    }
    pub fn set_charging_state(&mut self, charging: bool) {
        if charging {
            self.records.current.states2 |= 1 << 24;
        } else {
            self.records.current.states2 &= !(1 << 24);
        }
    }
    /// Original recordWakeupEvent commits its tag before writeHistoryItem.
    pub fn record_wakeup_event(&mut self, elapsed: i64, uptime: i64,
        reason: &[u16], calculator: &mut dyn StepDetailsCalculator) -> Result<()> {
        self.records.current.wake_reason = Some(HistoryTag::new(reason.to_vec(), 0));
        self.write_current(elapsed, uptime, calculator)
    }

    pub fn record_state2_start_event(
        &mut self,
        elapsed: i64,
        uptime: i64,
        state_flags: u32,
        calculator: &mut dyn StepDetailsCalculator,
    ) -> Result<()> {
        self.records.current.states2 |= state_flags;
        self.write_current(elapsed, uptime, calculator)
    }
    pub fn record_screen_brightness_event(&mut self, elapsed: i64, uptime: i64,
        bin: i32, calculator: &mut dyn StepDetailsCalculator) -> Result<()> {
        // HistoryItem.STATE_BRIGHTNESS_SHIFT=0, MASK=0x7; preserve every other state bit.
        self.records.current.states = (self.records.current.states & !0x7) | (bin as u32 & 0x7);
        self.write_current(elapsed, uptime, calculator)
    }
    pub fn record_state_change_event(&mut self, elapsed: i64, uptime: i64,
        start: u32, stop: u32, calculator: &mut dyn StepDetailsCalculator) -> Result<()> {
        self.records.current.states = (self.records.current.states | start) & !stop;
        self.write_current(elapsed, uptime, calculator)
    }
    pub fn record_wakelock_start_event(&mut self, elapsed: i64, uptime: i64,
        name: &str, uid: i32, calculator: &mut dyn StepDetailsCalculator) -> Result<()> {
        self.records.current.wakelock = Some(HistoryTag::new(name.to_utf16_vec(), uid));
        self.records.current.states |= 1 << 30;
        self.write_current(elapsed, uptime, calculator)
    }
    /// Original maybeUpdateWakelockTag: update only the previous CMD_UPDATE tag,
    /// retaining the usual history writer's merge, failure and recording semantics.
    pub fn maybe_update_wakelock_tag(&mut self, elapsed: i64, uptime: i64,
        name: &str, uid: i32, calculator: &mut dyn StepDetailsCalculator) -> Result<bool> {
        if self.records.last.command != UPDATE {
            return Ok(false);
        }
        if self.records.last.wakelock.is_some() {
            self.records.last.wakelock = None;
            self.records.current.wakelock =
                Some(HistoryTag::new(name.to_utf16_vec(), uid));
            self.write_current(elapsed, uptime, calculator)?;
        }
        Ok(true)
    }
    pub fn record_wakelock_stop_event(&mut self, elapsed: i64, uptime: i64,
        name: &str, uid: i32, calculator: &mut dyn StepDetailsCalculator) -> Result<()> {
        self.records.current.wakelock = Some(HistoryTag::new(name.to_utf16_vec(), uid));
        self.records.current.states &= !(1 << 30);
        self.write_current(elapsed, uptime, calculator)
    }
    pub fn record_state2_stop_event(
        &mut self,
        elapsed: i64,
        uptime: i64,
        state_flags: u32,
        calculator: &mut dyn StepDetailsCalculator,
    ) -> Result<()> {
        self.records.current.states2 &= !state_flags;
        self.write_current(elapsed, uptime, calculator)
    }
    pub fn commit_current_history_batch(&mut self) {
        self.records.last.command = NULL;
    }

    pub fn record_event(
        &mut self,
        elapsed: i64,
        uptime: i64,
        code: i32,
        name: Vec<u16>,
        uid: i32,
        calculator: &mut dyn StepDetailsCalculator,
    ) -> Result<()> {
        self.records.current.event_code = code;
        self.records.current.event = Some(HistoryTag::new(name, uid));
        self.write_current(elapsed, uptime, calculator)
    }
    pub fn record_current_time_change(
        &mut self,
        elapsed: i64,
        uptime: i64,
        current_time: i64,
        calculator: &mut dyn StepDetailsCalculator,
    ) -> Result<()> {
        if !self.records.recording {
            return Ok(());
        }
        self.records.current.current_time = current_time;
        self.write_current_command(elapsed, CURRENT_TIME, calculator)?;
        self.records.current.current_time = 0;
        let _ = uptime; // Original command overload accepts but does not consume uptime.
        Ok(())
    }
    pub fn start_recording_history(
        &mut self,
        elapsed: i64,
        uptime: i64,
        reset: bool,
        calculator: &mut dyn StepDetailsCalculator,
    ) -> Result<()> {
        self.records.recording = true;
        self.records.current.current_time = self.clock.current_time_millis();
        self.write_current_command(
            elapsed,
            if reset { RESET } else { CURRENT_TIME },
            calculator,
        )?;
        self.records.current.current_time = 0;
        let _ = uptime;
        Ok(())
    }

    /// Writes the current BatteryStatsImpl-owned state through the original merge, rotation and
    /// persistence path. The caller must hold the one BatteryStatsImpl lock and its calculator.
    pub fn write_history_item(
        &mut self,
        elapsed: i64,
        uptime: i64,
        calculator: &mut dyn StepDetailsCalculator,
    ) -> Result<()> {
        self.write_current(elapsed, uptime, calculator)
    }
    pub fn continue_recording_history(
        &mut self,
        calculator: &mut dyn StepDetailsCalculator,
    ) -> Result<()> {
        if !self.has_saved_history() {
            return Ok(());
        }
        self.records.recording = true;
        let elapsed = self.clock.elapsed_realtime_millis();
        let uptime = self.clock.uptime_millis();
        self.write_current_command(elapsed, START, calculator)?;
        self.start_recording_history(elapsed, uptime, false, calculator)
    }
    fn write_current_command(
        &mut self,
        elapsed: i64,
        command: i8,
        calculator: &mut dyn StepDetailsCalculator,
    ) -> Result<()> {
        let mut current = std::mem::take(&mut self.records.current);
        let result = self.write_command(elapsed, &mut current, command, calculator);
        self.records.current = current;
        result
    }
    fn write_current(
        &mut self,
        elapsed: i64,
        uptime: i64,
        calculator: &mut dyn StepDetailsCalculator,
    ) -> Result<()> {
        if self.records.track_elapsed != 0 {
            let diff_elapsed = elapsed.wrapping_sub(self.records.track_elapsed);
            let diff_uptime = uptime.wrapping_sub(self.records.track_uptime);
            if diff_uptime < diff_elapsed.wrapping_sub(20) {
                let wake_elapsed = elapsed.wrapping_sub(diff_elapsed.wrapping_sub(diff_uptime));
                let mut tmp = std::mem::take(&mut self.records.running_tmp);
                tmp.set_to(&self.records.last);
                tmp.wakelock = None;
                tmp.wake_reason = None;
                tmp.event_code = 0;
                tmp.states &= !CPU_RUNNING;
                let result = self.write_item(wake_elapsed, uptime, &mut tmp, false, calculator);
                self.records.running_tmp = tmp;
                result?;
            }
        }
        self.records.current.states |= CPU_RUNNING;
        self.records.track_elapsed = elapsed;
        self.records.track_uptime = uptime;
        let mut current = std::mem::take(&mut self.records.current);
        let result = self.write_item(elapsed, uptime, &mut current, true, calculator);
        self.records.current = current;
        result
    }

    fn write_item(
        &mut self,
        mut elapsed: i64,
        uptime: i64,
        cur: &mut HistoryItem,
        current_item: bool,
        calculator: &mut dyn StepDetailsCalculator,
    ) -> Result<()> {
        self.trace(cur)?;
        if !self.records.have_battery_level || !self.records.recording {
            return Ok(());
        }
        if !self.records.mutable {
            return Err(Error::ConcurrentModification);
        }
        let last = &self.records.last;
        let before = &self.records.last_last;
        let diff = last.states ^ cur.states;
        let diff2 = last.states2 ^ cur.states2;
        let time_diff = self
            .records
            .base_time
            .wrapping_add(elapsed)
            .wrapping_sub(last.time);
        if self.records.last_position.is_some()
            && last.command == UPDATE
            && time_diff < 1000
            && diff & (last.states ^ before.states) == 0
            && diff2 & (last.states2 ^ before.states2) == 0
            && !last.tags_first_occurrence
            && !cur.tags_first_occurrence
            && (last.wakelock.is_none() || cur.wakelock.is_none())
            && (last.wake_reason.is_none() || cur.wake_reason.is_none())
            && last.step_details.is_none()
            && (last.event_code == 0 || cur.event_code == 0)
            && last.battery.level == cur.battery.level
            && last.battery.status == cur.battery.status
            && last.battery.health == cur.battery.health
            && last.battery.plug_type == cur.battery.plug_type
            && last.battery.temperature == cur.battery.temperature
            && last.battery.voltage == cur.battery.voltage
        {
            let position = self.records.last_position.take().expect("merge position");
            self.buffer.resize(position)?;
            self.buffer.seek(position);
            elapsed = last.time.wrapping_sub(self.records.base_time);
            if last.wakelock.is_some() {
                cur.wakelock = last.wakelock.clone();
            }
            if last.wake_reason.is_some() {
                cur.wake_reason = last.wake_reason.clone();
            }
            if last.event_code != 0 {
                cur.event_code = last.event_code;
                cur.event = last.event.clone();
            }
            self.records.last.set_to(&self.records.last_last);
        }
        let size = self.buffer.size();
        if (size as i64) >= self.max_buffer_size as i64 {
            if self.max_buffer_size == 0 {
                self.diagnostics
                    .wtf("mMaxHistoryBufferSize should not be zero when writing history")?;
                self.max_buffer_size = 1024;
            }
            self.write_history()?;
            self.start_next_file()?;
            self.clear_parcel()?;
            self.records.last_position = None;
            self.records.last.clear();
            self.records.last_last.clear();
            for value in self.records.tag_pool.values_mut() {
                *value |= TAG_FIRST;
            }
            let mut copy = HistoryItem::default();
            copy.set_to(cur);
            // startRecordingHistory writes the original current item, even when cur is the
            // synthetic CPU-running item. Preserve that distinction while Rust borrows it.
            if current_item {
                cur.current_time = self.clock.current_time_millis();
                self.records.recording = true;
                self.write_command(elapsed, cur, CURRENT_TIME, calculator)?;
                cur.current_time = 0;
            } else {
                self.start_recording_history(elapsed, uptime, false, calculator)?;
            }
            return self.write_command(elapsed, &mut copy, UPDATE, calculator);
        }
        if size == 0 {
            let mut copy = HistoryItem::default();
            copy.set_to(cur);
            copy.current_time = self.clock.current_time_millis();
            copy.wakelock = None;
            copy.wake_reason = None;
            copy.event_code = 0;
            copy.event = None;
            copy.tags_first_occurrence = false;
            self.write_command(elapsed, &mut copy, RESET, calculator)?;
        }
        self.write_command(elapsed, cur, UPDATE, calculator)
    }

    fn write_command(
        &mut self,
        elapsed: i64,
        cur: &mut HistoryItem,
        command: i8,
        calculator: &mut dyn StepDetailsCalculator,
    ) -> Result<()> {
        if !self.records.mutable {
            return Err(Error::ConcurrentModification);
        }
        self.records.last_position = Some(self.buffer.position());
        self.records.last_last.set_to(&self.records.last);
        let has_tags = self.records.last.tags_first_occurrence || cur.tags_first_occurrence;
        self.records.last.set_to(cur);
        self.records.last.time = self.records.base_time.wrapping_add(elapsed);
        self.records.last.command = command;
        if self.records.last.time < self.records.last_last.time.wrapping_sub(60000) {
            self.diagnostics.wtf(&format!(
                "Significantly earlier event written to battery history: time={} previous={}",
                self.records.last.time, self.records.last_last.time
            ))?;
        }
        self.records.last.tags_first_occurrence = has_tags;
        let mut last = std::mem::take(&mut self.records.last);
        let result = self.write_delta(&mut last, calculator);
        self.records.last = last;
        result?;
        self.records.last_elapsed = elapsed;
        cur.wakelock = None;
        cur.wake_reason = None;
        cur.event_code = 0;
        cur.event = None;
        cur.tags_first_occurrence = false;
        Ok(())
    }

    fn bit_field(&self, bits: i32, value: i32, shift: u32, mask: u32) -> Result<i32> {
        let mut shifted = (value as u32).wrapping_shl(shift);
        if shifted & !mask != 0 {
            self.diagnostics.wtf(&format!(
                "Value {value:x} does not fit in the bit field: {mask:x}"
            ))?;
            shifted &= mask;
        }
        Ok(((bits as u32 & !mask) | shifted) as i32)
    }
    fn battery_level_int(&self, h: &HistoryItem) -> Result<i32> {
        let bits = self.bit_field(0, h.battery.level as i32, 25, 0xfe000000)?;
        let bits = self.bit_field(bits, h.battery.temperature as i32, 15, 0x01ff8000)?;
        self.bit_field(bits, h.battery.voltage as i32, 1, 0x00007ffe)
    }
    fn state_int(h: &HistoryItem) -> i32 {
        let plug = if h.battery.plug_type & 1 != 0 {
            1
        } else if h.battery.plug_type & 2 != 0 {
            2
        } else if h.battery.plug_type & 4 != 0 {
            3
        } else {
            0
        };
        ((h.battery.status as i32 & 7) << 29)
            | ((h.battery.health as i32 & 7) << 26)
            | (plug << 24)
            | (h.states as i32 & !0xff000000u32 as i32)
    }
    fn write_tag(&mut self, tag: &mut HistoryTag) -> i32 {
        let length = tag.name.len();
        if length > 1024 {
            self.diagnostics.error(&format!(
                "Long battery history tag: {}",
                String::from_utf16_lossy(&tag.name)
            ));
            tag.name.truncate(1024);
        }
        let key = (tag.name.clone(), tag.uid);
        if let Some(index) = self.records.tag_pool.get_mut(&key) {
            let result = *index;
            *index &= !TAG_FIRST;
            result
        } else if self.records.next_tag < TAG_LIMIT {
            let index = self.records.next_tag;
            tag.pool_index = index;
            self.records.tag_pool.insert(key, index);
            self.records.next_tag += 1;
            self.records.num_tag_chars = self
                .records
                .num_tag_chars
                .wrapping_add(length as i32)
                .wrapping_add(1);
            index | TAG_FIRST
        } else {
            TAG_LIMIT | TAG_FIRST
        }
    }

    fn write_delta(
        &mut self,
        cur: &mut HistoryItem,
        calculator: &mut dyn StepDetailsCalculator,
    ) -> Result<()> {
        if cur.command != UPDATE {
            self.buffer.i32(DELTA_ABS)?;
            return cur.absolute(&mut self.buffer);
        }
        let last = &self.records.last_last;
        let delta = cur.time.wrapping_sub(last.time);
        let last_level = self.battery_level_int(last)?;
        let last_state = Self::state_int(last);
        let last_states2 = last.states2;
        let last_charge = last.battery.charge_uah;
        let token = if delta < 0 || delta > i32::MAX as i64 {
            DELTA_LONG
        } else if delta >= DELTA_ABS as i64 {
            DELTA_INT
        } else {
            delta as i32
        };
        let mut first = token | (cur.states & 0xfe000000) as i32;
        let mut level = self.battery_level_int(cur)?;
        if cur.battery.level < self.records.last_step_level || self.records.last_step_level == 0 {
            cur.step_details = calculator.get_history_step_details()?;
            if cur.step_details.is_some() {
                level |= 1;
                self.records.last_step_level = cur.battery.level;
            }
        } else {
            cur.step_details = None;
            self.records.last_step_level = cur.battery.level;
        }
        let state = Self::state_int(cur);
        // No admitted producer supplies EnergyConsumerDetails/CpuUsageDetails yet. The original
        // absence branch clears EXTENSIONS; accepting those inputs requires their full codec.
        cur.states2 &= !(1 << 17);
        if level != last_level {
            first |= 0x00080000;
        }
        if state != last_state {
            first |= 0x00100000;
        }
        if cur.states2 != last_states2 {
            first |= 0x00200000;
        }
        if cur.wakelock.is_some() || cur.wake_reason.is_some() {
            first |= 0x00400000;
        }
        if cur.event_code != 0 {
            first |= 0x00800000;
        }
        if cur.battery.charge_uah != last_charge {
            first |= 0x01000000;
        }
        self.buffer.i32(first)?;
        if token == DELTA_INT {
            self.buffer.i32(delta as i32)?;
        } else if token == DELTA_LONG {
            self.buffer.i64(delta)?;
        }
        if level != last_level {
            self.buffer.i32(level)?;
        }
        if state != last_state {
            self.buffer.i32(state)?;
        }
        if cur.states2 != last_states2 {
            self.buffer.i32(cur.states2 as i32)?;
        }
        if cur.wakelock.is_some() || cur.wake_reason.is_some() {
            let wake = cur
                .wakelock
                .as_mut()
                .map_or(0xffff, |tag| self.write_tag(tag));
            let reason = cur
                .wake_reason
                .as_mut()
                .map_or(0xffff, |tag| self.write_tag(tag));
            self.buffer.i32((reason << 16) | wake)?;
            if wake & TAG_FIRST != 0 {
                if let Some(tag) = &cur.wakelock {
                    tag.write(&mut self.buffer)?;
                    cur.tags_first_occurrence = true;
                }
            }
            if reason & TAG_FIRST != 0 {
                if let Some(tag) = &cur.wake_reason {
                    tag.write(&mut self.buffer)?;
                    cur.tags_first_occurrence = true;
                }
            }
        }
        if cur.event_code != 0 {
            let tag = cur
                .event
                .as_mut()
                .ok_or_else(|| Error::Format("Missing history event tag".into()))?;
            let index = self.write_tag(tag);
            let code = self.bit_field(cur.event_code & 0xffff, index, 16, 0xffff0000)?;
            self.buffer.i32(code)?;
            if index & TAG_FIRST != 0 {
                tag.write(&mut self.buffer)?;
                cur.tags_first_occurrence = true;
            }
        }
        if let Some(details) = &cur.step_details {
            details.write(&mut self.buffer)?;
        }
        if cur.battery.charge_uah != last_charge {
            self.buffer.i32(cur.battery.charge_uah)?;
        }
        self.buffer.f64(cur.modem_rail_charge_mah)?;
        self.buffer.f64(cur.wifi_rail_charge_mah)
    }

    fn trace(&mut self, cur: &HistoryItem) -> Result<()> {
        let Some(tracer) = self.tracer.as_ref().filter(|t| t.tracing_enabled()) else { return Ok(()); };
        const EVENTS: &[&str] = &[
            "null",
            "proc",
            "fg",
            "top",
            "sync",
            "wake_lock_in",
            "job",
            "user",
            "userfg",
            "conn",
            "active",
            "pkginst",
            "pkgunin",
            "alarm",
            "stats",
            "pkginactive",
            "pkgactive",
            "tmpwhitelist",
            "screenwake",
            "wakeupap",
            "longwake",
            "est_capacity",
        ];
        if cur.event_code != 0 {
            if let Some(name) = EVENTS.get((cur.event_code & 0x3fff) as usize) {
                let tag = cur
                    .event
                    .as_ref()
                    .ok_or_else(|| Error::Format("Missing history trace tag".into()))?;
                let prefix = if cur.event_code & 0x8000 != 0 {
                    "+"
                } else if cur.event_code & 0x4000 != 0 {
                    "-"
                } else {
                    ""
                };
                tracer.instant_event(
                    &format!("battery_stats.{name}"),
                    &format!(
                        "{prefix}{name}={}:\"{}\"",
                        tag.uid,
                        String::from_utf16_lossy(&tag.name)
                    ),
                )?;
            }
        }
        const STATE1: &[(u32, i32, &str)] = &[
            (1 << 31, -1, "running"),
            (1 << 30, -1, "wake_lock"),
            (1 << 23, -1, "sensor"),
            (1 << 29, -1, "gps"),
            (1 << 28, -1, "wifi_full_lock"),
            (1 << 27, -1, "wifi_scan"),
            (1 << 16, -1, "wifi_multicast"),
            (1 << 26, -1, "wifi_radio"),
            (1 << 25, -1, "mobile_radio"),
            (1 << 21, -1, "phone_scanning"),
            (1 << 22, -1, "audio"),
            (1 << 20, -1, "screen"),
            (1 << 19, -1, "plugged"),
            (1 << 18, -1, "screen_doze"),
            (0x1f << 9, 9, "data_conn"),
            (7 << 6, 6, "phone_state"),
            (7 << 3, 3, "phone_signal_strength"),
            (7, 0, "brightness"),
        ];
        const STATE2: &[(u32, i32, &str)] = &[
            (1 << 31, -1, "power_save"),
            (1 << 30, -1, "video"),
            (1 << 29, -1, "wifi_running"),
            (1 << 28, -1, "wifi"),
            (1 << 27, -1, "flashlight"),
            (3 << 25, 25, "device_idle"),
            (1 << 24, -1, "charging"),
            (1 << 18, -1, "usb_data"),
            (1 << 23, -1, "phone_in_call"),
            (1 << 22, -1, "bluetooth"),
            (7 << 4, 4, "wifi_signal_strength"),
            (15, 0, "wifi_suppl"),
            (1 << 21, -1, "camera"),
            (1 << 20, -1, "ble_scan"),
            (1 << 19, -1, "cellular_high_tx_power"),
            (1 << 7, 7, "gps_signal_quality"),
        ];
        for (old, new, descriptions) in [
            (self.records.trace_states, cur.states, STATE1),
            (self.records.trace_states2, cur.states2, STATE2),
        ] {
            for (mask, shift, name) in descriptions {
                if (old ^ new) & mask == 0 {
                    continue;
                }
                let value = if *shift < 0 {
                    i32::from(new & mask != 0)
                } else {
                    ((new & mask) as i32) >> shift
                };
                tracer.counter(&format!("battery_stats.{name}"), value)?;
            }
        }
        self.records.trace_states = cur.states;
        self.records.trace_states2 = cur.states2;
        Ok(())
    }
}
