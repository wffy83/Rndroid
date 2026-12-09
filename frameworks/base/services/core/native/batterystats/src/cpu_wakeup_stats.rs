// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/power/stats/wakeups/CpuWakeupStats.java
// Copyright (C) 2022 The Android Open Source Project

//! CpuWakeupStats' original kernel wakeups, attribution and reached Alarm waking activity.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_framework::native_core_oj::native_regex_sdk_owner::CompiledPattern;
use native_utf16::EncodeUtf16 as _;
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerError,
    HandlerExecutor, MessageOptions, TypedEventDispatcher};
use native_settings_client::{
    NativeDeviceConfigProperties,
};
use native_device_config_read::{NativeDeviceConfigListenerRegistration};
use native_device_config_system_server::SystemServerDeviceConfig;
use once_cell::sync::OnceCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

mod ids {
    include!(concat!(env!("OUT_DIR"), "/battery_stats_resource_ids.rs"));
}

const NAMESPACE: &str = "battery_stats";
const KEYS: [&str; 3] = [
    "wakeup_stats_retention_ms",
    "wakeup_matching_window_ms",
    "waking_activity_retention_ms",
];
const DEFAULTS: [i64; 3] = [259_200_000, 1_000, 300_000];

extern "C" {
    fn native_battery_kernel_wakeup_attributed(kind: i32, subsystem: i32,
        uids: *const i32, uid_count: usize, elapsed_ms: i64,
        proc_states: *const i32, state_count: usize);
}

struct Wakeup {
    kind: i32,
    elapsed_ms: i64,
    uptime_ms: i64,
    devices: Vec<(i32, String)>,
    subsystems: BTreeSet<i32>,
}
fn subsystem_name(value: i32) -> &'static str {
    match value { 1 => "Alarm", 2 => "Wifi", 3 => "Sound_trigger", 4 => "Sensor",
        5 => "Cellular_data", -1 => "Unknown", _ => "N/A" }
}
fn known_subsystem(value: &str) -> i32 {
    match value { "Alarm" => 1, "Wifi" => 2, "Sound_trigger" => 3, "Sensor" => 4,
        "Cellular_data" => 5, _ => -1 }
}
impl Wakeup {
    fn parse(raw: &[u16], elapsed_ms: i64, uptime_ms: i64, devices: &IrqDeviceMap)
        -> Result<Option<Self>, CallbackFailure> {
        // Original Wakeup.sIrqPattern is shared and initialized before parseWakeup's body.
        // Android Pattern uses Unicode character classes even with flags=0.
        static IRQ_PATTERN: OnceCell<Arc<CompiledPattern>> = OnceCell::new();
        let pattern = IRQ_PATTERN.get_or_try_init(|| CompiledPattern::compile(
            Some(&"^(\\-?\\d+)\\s+(\\S+)".to_utf16_vec()))
            .map_err(|(_, failure)| failure))?;
        let mut components = raw.split(|unit| *unit == u16::from(b':')).collect::<Vec<_>>();
        // Java String.split discards trailing empty components except for the empty input.
        if !raw.is_empty() {
            while matches!(components.last(), Some(component) if component.is_empty()) { components.pop(); }
        }
        if components.is_empty() || components[0].starts_with(&[65, 98, 111, 114, 116]) {
            return Ok(None);
        }
        let mut result = Self { kind: 1, elapsed_ms, uptime_ms,
            devices: Vec::new(), subsystems: BTreeSet::new() };
        for component in components {
            let start = component.iter().position(|unit| *unit > 0x20).unwrap_or(component.len());
            let end = component.iter().rposition(|unit| *unit > 0x20).map_or(start, |index| index + 1);
            let trimmed = &component[start..end];
            let matcher = pattern.matcher(Some(trimmed))?;
            if !matcher.find() { continue; }
            let group = matcher.group(1)?;
            let line = match native_framework::native_integer::parse_int(group.as_deref()) {
                Ok(value) => value,
                Err(original) if native_framework::native_throwable_sdk::has_catch_membership(
                    &original, native_framework::native_throwable_sdk::CatchMembership::NumberFormat) => {
                    let mut message = "Exception while parsing device names from part: ".to_utf16_vec();
                    message.extend(component);
                    super::power_management::log_exception("CpuWakeupStats.Wakeup", &message, &original)?;
                    continue;
                }
                Err(original) => return Err(original),
            };
            let device = String::from_utf16_lossy(&matcher.group(2)?
                .expect("successful original IRQ pattern has its nonoptional device group"));
            if line < 0 { result.kind = 2; }
            let mut known = false;
            if let Some(subsystems) = devices.subsystems_for_device.get(&device) {
                for subsystem in subsystems {
                    let subsystem = known_subsystem(subsystem);
                    if subsystem != -1 { result.subsystems.insert(subsystem); known = true; }
                }
            }
            if !known { result.subsystems.insert(-1); }
            result.devices.push((line, device));
        }
        if result.devices.is_empty() || (result.subsystems.len() == 1 && result.subsystems.contains(&-1)) {
            Ok(None)
        } else { Ok(Some(result)) }
    }
    fn java_string(&self) -> String {
        let devices = self.devices.iter().map(|(line, device)|
            format!("IrqDevice{{mLine={line}, mDevice='{device}'}}")).collect::<Vec<_>>().join(", ");
        let subsystems = self.subsystems.iter().map(|subsystem| format!("{subsystem}=true"))
            .collect::<Vec<_>>().join(", ");
        format!("Wakeup{{mType={}, mElapsedMillis={}, mUptimeMillis={}, mDevices=[{devices}], mResponsibleSubsystems={{{subsystems}}}}}",
            self.kind, self.elapsed_ms, self.uptime_ms)
    }
}
struct LogWakeup;
impl TypedEventDispatcher<(Arc<CpuWakeupStats>, Arc<Wakeup>)> for LogWakeup {
    fn dispatch(&self, _: (Arc<CpuWakeupStats>, Arc<Wakeup>)) {
        unreachable!("CpuWakeupStats uses the fallible Handler dispatch boundary")
    }
    fn try_dispatch(&self, (stats, wakeup): (Arc<CpuWakeupStats>, Arc<Wakeup>)) -> Result<(), CallbackFailure> {
        stats.log_wakeup_attribution(&wakeup)
    }
}

struct Config {
    // Original independent volatile longs, not an atomic snapshot or a Settings-side cache.
    values: [AtomicI64; 3],
}

impl Config {
    fn new() -> Self {
        Self {
            values: DEFAULTS.map(AtomicI64::new),
        }
    }

    fn on_properties_changed(&self, properties: NativeDeviceConfigProperties) {
        for name in properties.properties.keys() {
            if let Some(index) = KEYS.iter().position(|key| key == name) {
                let value = native_device_config_properties::get_long(
                    &properties.properties,
                    name,
                    DEFAULTS[index],
                );
                self.values[index].store(value, Ordering::SeqCst);
            }
        }
    }
}

struct IrqDeviceMap {
    subsystems_for_device: BTreeMap<String, Vec<String>>,
}

impl IrqDeviceMap {
    fn get_instance(
        context: &NativeApplicationContext,
        resource_id: u32,
    ) -> Result<Arc<Self>, String> {
        static INSTANCES: OnceCell<Mutex<BTreeMap<u32, Arc<IrqDeviceMap>>>> = OnceCell::new();
        let instances = INSTANCES.get_or_init(|| Mutex::new(BTreeMap::new()));
        if let Some(map) = super::lock(instances).get(&resource_id) {
            return Ok(map.clone());
        }
        // Match the original two synchronized blocks: resource parsing is outside the cache
        // monitor; racing misses may create distinct immutable maps, with the last put retained.
        let mut parser = context.context_xml(resource_id)?;
        let parsed = (|| {
            let mut event =
                native_framework::native_xml_utils_resource_cursor::begin_document(&mut parser, "irq-device-map")
                    .map_err(|e| e.to_string())?;
            let mut devices = BTreeMap::new();
            let mut current_device = None;
            let mut subsystems: Vec<String> = Vec::new();
            while event.event_type != 1 {
                if event.event_type == 2 && event.name.as_deref() == Some("device") {
                    current_device = parser.attribute_value(None, "name")?;
                }
                if current_device.is_some()
                    && event.event_type == 3
                    && event.name.as_deref() == Some("device")
                {
                    if !subsystems.is_empty() {
                        devices.insert(
                            current_device.take().unwrap(),
                            std::mem::take(&mut subsystems),
                        );
                    }
                    subsystems.clear();
                    current_device = None;
                }
                if current_device.is_some()
                    && event.event_type == 2
                    && event.name.as_deref() == Some("subsystem")
                {
                    event = parser.next_event().map_err(|e| e.to_string())?;
                    if event.event_type == 4 {
                        let text = event
                            .text
                            .ok_or_else(|| "XmlBlock TEXT has no text".to_owned())?;
                        if !subsystems.contains(&text) {
                            // ArraySet iteration: signed Java String hash, insertion after collisions.
                            let hash = |value: &str| {
                                value.encode_utf16().fold(0_i32, |hash, unit| {
                                    hash.wrapping_mul(31).wrapping_add(i32::from(unit))
                                })
                            };
                            let index =
                                subsystems.partition_point(|value| hash(value) <= hash(&text));
                            subsystems.insert(index, text);
                        }
                    }
                }
                event = parser.next_event().map_err(|e| e.to_string())?;
            }
            Ok::<_, String>(Arc::new(Self {
                subsystems_for_device: devices,
            }))
        })();
        // Original finally, including syntax/resource errors; cursor Drop also releases ownership.
        parser.close();
        let map = parsed?;
        super::lock(instances).insert(resource_id, map.clone());
        Ok(map)
    }
}

#[derive(Default)]
struct CpuWakeupState {
    // CpuWakeupStats' one synchronized monitor protects both the process-state map and the
    // timestamped activity, so a process-state callback cannot interleave with one note.
    recent_alarm_activity: BTreeMap<i64, BTreeMap<i32, i32>>,
    uid_proc_states: BTreeMap<i32, i32>,
    wakeup_events: BTreeMap<i64, Arc<Wakeup>>,
    wakeup_attribution: BTreeMap<i64, BTreeMap<i32, Option<BTreeMap<i32, i32>>>>,
}

pub(in crate::native_battery_stats_device_idle) struct CpuWakeupStats {
    irq_device_map: Arc<IrqDeviceMap>,
    monitor: parking_lot::ReentrantMutex<()>,
    config: Arc<Config>,
    handler: Handler,
    registration: Mutex<Option<NativeDeviceConfigListenerRegistration>>,
    state: Mutex<CpuWakeupState>,
}

impl CpuWakeupStats {
    pub(in crate::native_battery_stats_device_idle) fn note_wakeup_time_and_reason(self: &Arc<Self>, elapsed_ms: i64,
        uptime_ms: i64, raw: &[u16]) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.lock();
        let Some(wakeup) = Wakeup::parse(raw, elapsed_ms, uptime_ms, &self.irq_device_map)? else {
            return Ok(());
        };
        let wakeup = Arc::new(wakeup);
        {
            let mut state = super::lock(&self.state);
            state.wakeup_events.insert(elapsed_ms, wakeup.clone());
            let window = self.config.values[1].load(Ordering::SeqCst);
            let start = elapsed_ms.wrapping_sub(window);
            let end = elapsed_ms.wrapping_add(window);
            for subsystem in &wakeup.subsystems {
                let mut uids = BTreeMap::new();
                if *subsystem == 1 {
                    let times = state.recent_alarm_activity.keys()
                        .filter(|time| **time >= start && **time <= end).copied().collect::<Vec<_>>();
                    // Original removeBetween visits newest→oldest and SparseIntArray.put
                    // overwrites repeated uid states with the older event's state.
                    for time in times.iter().rev() {
                        uids.extend(state.recent_alarm_activity.remove(time).unwrap());
                    }
                }
                state.wakeup_attribution.entry(elapsed_ms).or_default().insert(*subsystem,
                    (!uids.is_empty()).then_some(uids));
            }
            let cutoff = elapsed_ms.wrapping_sub(self.config.values[0].load(Ordering::SeqCst));
            state.wakeup_events.retain(|time, _| *time > cutoff);
            state.wakeup_attribution.retain(|time, _| *time > cutoff);
        }
        // Original Handler.postDelayed return false is ignored, not inline execution.
        match self.handler.typed(Arc::new(LogWakeup)).send_delayed(
            (self.clone(), wakeup), 30_000, MessageOptions::default()) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(original)) => Err(original),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    fn log_wakeup_attribution(&self, wakeup: &Wakeup) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.lock();
        let state = super::lock(&self.state);
        let Some(attribution) = state.wakeup_attribution.get(&wakeup.elapsed_ms) else {
            // Same original WTF endpoint/callback; it may synchronously call other owners,
            // so the short data borrow is already released, while the monitor is retained.
            drop(state);
            native_framework::native_log_wtf::wtf_message(
                native_framework::native_log_output::SYSTEM, "CpuWakeupStats",
                &format!("Unexpected null attribution found for {}", wakeup.java_string()))
                .map_err(|error| error.into_callback_failure())?;
            return Ok(());
        };
        let tracing = unsafe { super::atrace_get_enabled_tags() } & super::TRACE_TAG_POWER != 0;
        let mut trace = String::new();
        for (index, (subsystem, uid_states)) in attribution.iter().enumerate() {
            let mut uids = Vec::new();
            let mut states = Vec::new();
            if let Some(uid_states) = uid_states {
                for (uid, state) in uid_states {
                    uids.push(*uid);
                    states.push(native_framework::native_activity_manager_framework_client::
                        process_state_am_to_proto(*state));
                }
            }
            unsafe { native_battery_kernel_wakeup_attributed(wakeup.kind, *subsystem,
                uids.as_ptr(), uids.len(), wakeup.elapsed_ms, states.as_ptr(), states.len()); }
            if tracing {
                if index == 0 { trace.push_str(&format!("{} ", wakeup.elapsed_ms)); }
                trace.push_str(subsystem_name(*subsystem));
                trace.push(':');
                trace.push_str(&format!("{uids:?} "));
            }
        }
        super::power_management::trace(std::ffi::CStr::from_bytes_with_nul(
            b"wakeup_attribution\0").unwrap(), trace.trim());
        Ok(())
    }

    /// Original synchronized `noteUidProcessState`: the Handler calls this before Impl.mStats.
    pub(in crate::native_battery_stats_device_idle) fn note_uid_process_state(&self, uid: i32, process_state: i32) {
        let _monitor = self.monitor.lock();
        super::lock(&self.state).uid_proc_states.insert(uid, process_state);
    }

    pub fn new(context: &NativeApplicationContext, handler: Handler) -> Result<Self, String> {
        Ok(Self {
            irq_device_map: IrqDeviceMap::get_instance(context, ids::IRQ_DEVICE_MAP)?,
            monitor: parking_lot::ReentrantMutex::new(()),
            config: Arc::new(Config::new()),
            handler,
            registration: Mutex::new(None),
            state: Mutex::new(CpuWakeupState::default()),
        })
    }

    /// Reached BatteryStatsInternal.noteWakingAlarmBatch -> noteWakingActivity(ALARM) branch.
    pub(in crate::native_battery_stats_device_idle) fn note_waking_alarm_batch(&self, elapsed_millis: i64, uids: &[i32]) {
        const PROCESS_STATE_UNKNOWN: i32 = -1;
        const SUBSYSTEM_ALARM: i32 = 1;
        let _monitor = self.monitor.lock();
        let mut state = super::lock(&self.state);
        let snapshot = uids.iter().map(|uid| (*uid,
            state.uid_proc_states.get(uid).copied().unwrap_or(PROCESS_STATE_UNKNOWN)))
            .collect::<BTreeMap<_, _>>();
        let window = self.config.values[1].load(Ordering::SeqCst);
        let start = elapsed_millis.wrapping_sub(window);
        let end = elapsed_millis.wrapping_add(window);
        // TimeSparseArray walks ascending timestamps and attributes only the first match.
        let wakeup_time = state.wakeup_events.iter().find_map(|(time, wakeup)| {
            (*time >= start && *time <= end && wakeup.subsystems.contains(&SUBSYSTEM_ALARM))
                .then_some(*time)
        });
        if let Some(time) = wakeup_time {
            let blamed = state.wakeup_attribution.entry(time).or_default()
                .entry(SUBSYSTEM_ALARM).or_default().get_or_insert_with(BTreeMap::new);
            blamed.extend(snapshot);
            return;
        }
        let at_time = state.recent_alarm_activity.entry(elapsed_millis).or_default();
        for (uid, state) in snapshot {
            at_time.entry(uid).or_insert(state);
        }
        // WakingActivityHistory trims every event at/before the live retention threshold.
        // The current event remains present for the normal positive retention configuration.
        let retention = self.config.values[2].load(Ordering::SeqCst);
        let cutoff = elapsed_millis.wrapping_sub(retention);
        state.recent_alarm_activity.retain(|time, _| *time > cutoff);
    }

    pub fn system_services_ready(&self, client: &SystemServerDeviceConfig) -> Result<(), String> {
        let _monitor = self.monitor.lock();
        let mut registration = super::lock(&self.registration);
        let config = self.config.clone();
        *registration = Some(
            client
                .register_namespace_listener(
                    NAMESPACE,
                    Arc::new(HandlerExecutor::new(&self.handler)),
                    Arc::new(move |properties| config.on_properties_changed(properties)),
                )
                .map_err(|e| format!("CpuWakeupStats Config registration: {e}"))?,
        );
        // Register before initial getProperties; callback and initial read share the same Config.
        self.config.on_properties_changed(
            client
                .read_properties(NAMESPACE, &KEYS)
                .map_err(|e| format!("CpuWakeupStats Config initial read: {e}"))?,
        );
        Ok(())
    }
}
