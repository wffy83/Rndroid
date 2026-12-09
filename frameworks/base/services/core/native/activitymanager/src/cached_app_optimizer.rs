// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/am/CachedAppOptimizer.java
// Copyright (C) 2018 The Android Open Source Project

//! Original AMS CachedAppOptimizer. Its phenotype and instance monitors, one
//! ServiceThread and ProcessCachedOptimizerRecord consumers retain their owners.
#[cfg(native_services_image)]
use native_framework::native_core_oj::native_decimal_parse;

#[cfg(target_os = "android")]
use native_framework::native_core_oj::native_file_input_stream as file_stream;
#[cfg(not(target_os = "android"))]
use native_file_input_stream_client as file_stream;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::process::{ProcessListAuthority, ProcessServiceReference};
use super::oom_adjuster::{
    OomAdjusterActivitySource, OomAdjusterApplicationThreadSource,
    OomAdjusterContentProviderPolicySource,
};
use native_device_config_read::{DeviceConfigInterface, HandlerListener, NativeDeviceConfigProperties};
use native_device_config_system_server::SystemServerDeviceConfig;
use native_framework::native_event_log_client::{write_event_array, EventItem};
use native_framework::native_handler_runtime::{
    uptime_millis, CallbackFailure, Handler, HandlerError, HandlerExecutor, MessageOptions,
    TypedEventDispatcher, TypedHandler,
};
use native_framework::native_log_output as log;
use native_framework::native_process_priority::{get_rss, set_process_frozen};
use native_framework::native_content_runtime::{allocate_content_observer_id, ContentObserverChange,
    ContentObserverRegistration, ContentObserverServiceEndpoint, NativeContentObserverTransport};
use crate::native_activity_manager_runtime::NativeActivityManagerSettingsClient;
use native_monitor_client::Monitor;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::sync::atomic::{AtomicBool, Ordering};

fn fields<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
fn status_failure(status: binder::Status) -> CallbackFailure {
    native_framework::native_binder_death::failure::status_to_callback_failure(status)
}
fn handler_failure(error: HandlerError) -> Result<(), CallbackFailure> {
    match error {
        // Handler.post/sendMessage's false result is ignored at these original void callers.
        HandlerError::QueueClosed => Ok(()),
        HandlerError::CallbackFailed(failure) => Err(failure),
        error => Err(CallbackFailure::new(error)),
    }
}
const TAG: &str = "ActivityManager";
const COMPACT_PROCESS: i32 = 1;
const SET_FROZEN_PROCESS: i32 = 3;
const REPORT_UNFREEZE: i32 = 4;
const DEADLOCK_WATCHDOG: i32 = 7;
const CACHED_MIN_ADJ: i32 = 900;
const PERCEPTIBLE_ADJ: i32 = 200;
const BINDER_SYNC_RECEIVED: i32 = 1;
const BINDER_PENDING: i32 = 4;

const NAMESPACE: &str = "activity_manager";
const NATIVE_BOOT: &str = "activity_manager_native_boot";
const THROTTLES: [&str; 8] = ["compact_throttle_1", "compact_throttle_2", "compact_throttle_3",
    "compact_throttle_4", "compact_throttle_5", "compact_throttle_6",
    "compact_throttle_min_oom_adj", "compact_throttle_max_oom_adj"];
const DEFAULT_THROTTLES: [i64; 8] = [5_000, 10_000, 500, 10_000, 600_000, 600_000, 900, 999];
static PID_COMPACTING: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);
struct Flags {
    throttles: [i64; 8],
    compact_sample: f32,
    freezer_sample: f32,
    full_rss: i64,
    delta_rss: i64,
    proc_states: BTreeSet<i32>,
    freezer_debounce: i64,
    exempt_inst_pkg: bool,
    binder_enabled: bool,
    binder_divisor: i64,
    binder_offset: i32,
    binder_threshold: i64,
}
struct OptimizerThread {
    // Original unstarted ServiceThread descriptor. The runtime thread is realized only by
    // the first original start() branch; both handlers share this exact queue thereafter.
    thread: Option<Arc<crate::native_service_thread::ServiceThread>>,
    compaction_handler: Option<TypedHandler<()>>,
    freeze_handler: Option<TypedHandler<FreezeEvent>>,
}
enum FreezeEvent {
    Freeze(ProcessServiceReference),
    ReportUnfreeze { pid: i32, name: String, reason: i32 },
    CheckFileLocks,
}

struct FreezeDispatcher(Weak<CachedAppOptimizer>);

impl TypedEventDispatcher<FreezeEvent> for FreezeDispatcher {
    fn dispatch(&self, _: FreezeEvent) {
        unreachable!("CachedAppOptimizer uses the fallible Handler dispatch");
    }

    fn try_dispatch(&self, event: FreezeEvent) -> Result<(), CallbackFailure> {
        match self.0.upgrade() {
            Some(owner) => owner.dispatch_freeze(event),
            None => Ok(()),
        }
    }
}

struct CompactionRequest {
    process: ProcessServiceReference,
    proc_state: i32,
}

struct FreezerState { disable_count: i32, override_enabled: bool }
struct SettingsObserver {
    _observer: Arc<NativeContentObserverTransport>,
    _registration: Option<ContentObserverRegistration>,
}
pub(crate) struct CachedAppOptimizer {
    phenotype: Monitor,
    instance: Monitor,
    freezer: Monitor,
    flags: Mutex<Flags>,
    use_compaction: AtomicBool,
    use_freezer: AtomicBool,
    freezer_state: Mutex<FreezerState>,
    thread: Mutex<OptimizerThread>,
    processes: ProcessListAuthority,
    am_handler: Handler,
    activity: Mutex<Option<Weak<dyn OomAdjusterActivitySource>>>,
    listeners: Mutex<[Option<Weak<HandlerListener>>; 2]>,
    settings_observer: Mutex<Option<SettingsObserver>>,
    pending_compactions: Mutex<VecDeque<CompactionRequest>>,
    application_threads: Arc<dyn OomAdjusterApplicationThreadSource>,
    constants: Arc<dyn OomAdjusterContentProviderPolicySource>,
    oom_improvement_cancellations: Mutex<Option<i32>>,
    screen_on_cancellations: Mutex<Option<i32>>,
    // Original mFrozenProcesses, serialized with Binder and cgroup freeze transitions.
    frozen_processes: Mutex<BTreeMap<i32, ProcessServiceReference>>,
    // mProcLocksReader / member / one rewindable proc input on the original FreezeHandler
    // thread / optimizer drop (original stream finalization becomes Core RAII).
    proc_locks_reader: Mutex<native_framework::native_proc_locks_reader::ProcLocksReader>,
}
impl CachedAppOptimizer {
    // FreezeHandler.DEADLOCK_WATCHDOG_MSG: synchronous on its existing queue. Only
    // IOException is logged/recovered; parse-number, policy and callback failures escape.
    fn check_blocking_file_locks(&self) -> Result<(), CallbackFailure> {
        let result = fields(&self.proc_locks_reader).handle_blocking_file_locks(
            &mut |pids| self.on_blocking_file_lock(pids));
        match result {
            Ok(()) => Ok(()),
            Err(error) if error.is_io() => {
                native_framework::native_log_output::warning_record(3, "ActivityManager",
                    "Unable to check file locks");
                Ok(())
            },
            Err(error) => Err(error.into_callback_failure()),
        }
    }
    fn on_blocking_file_lock(&self, pids: &[i32]) -> Result<(), CallbackFailure> {
        self.processes.with_activity_manager_monitor(|| self.processes.with_process_monitor(|| {
            // ProcLocksReader calls only for groups with a holder and blocked process.
            let pid = pids[0];
            let app = fields(&self.frozen_processes).get(&pid).cloned();
            let Some(app) = app else { return Ok(()); };
            for &blocked in &pids[1..] {
                let process = self.processes.file_lock_process_for_pid(blocked);
                if let Some(process) = process {
                    if process.current_oom_adjustment() < 900 {
                        native_framework::native_log_output::debug_record(3, "ActivityManager",
                            &format!("{} ({pid}) blocks {} ({blocked})",
                                app.report_reference().process_name(), process.process_name()));
                        self.unfreeze_app_with_reason(&app, 16)?;
                        break;
                    }
                }
            }
            Ok(())
        }))
    }
    pub(crate) fn unfreeze_process(&self, pid: i32, reason: i32) -> Result<(), CallbackFailure> {
        let _freezer = self.freezer.enter();
        let process = fields(&self.frozen_processes).get(&pid).cloned();
        if let Some(process) = process.filter(|process| pid > 0 && process.pid() == pid) {
            // ATMS's immediate thaw leaves the ProcessRecord for the subsequent OOM adjustment.
            self.thaw_kernel(&process, reason);
        }
        Ok(())
    }

    pub(crate) fn new(
        processes: ProcessListAuthority,
        am_handler: &Handler,
        application_threads: Arc<dyn OomAdjusterApplicationThreadSource>,
        constants: Arc<dyn OomAdjusterContentProviderPolicySource>,
    ) -> Arc<Self> {
        Arc::new(Self {
            phenotype: Monitor::new(), instance: Monitor::new(), freezer: Monitor::new(),
            flags: Mutex::new(Flags { throttles: DEFAULT_THROTTLES, compact_sample: 0.1,
                freezer_sample: 0.1, full_rss: 12_000, delta_rss: 8_000,
                proc_states: BTreeSet::new(), freezer_debounce: 10_000, exempt_inst_pkg: true,
                binder_enabled: true, binder_divisor: 4, binder_offset: 500, binder_threshold: 1_000 }),
            use_compaction: AtomicBool::new(true), use_freezer: AtomicBool::new(false),
            freezer_state: Mutex::new(FreezerState { disable_count: 1, override_enabled: false }),
            thread: Mutex::new(OptimizerThread { thread: None, compaction_handler: None, freeze_handler: None }),
            processes, am_handler: am_handler.clone(), activity: Mutex::new(None),
            listeners: Mutex::new([None, None]), settings_observer: Mutex::new(None),
            pending_compactions: Mutex::new(VecDeque::new()), application_threads, constants,
            oom_improvement_cancellations: Mutex::new(None),
            screen_on_cancellations: Mutex::new(None),
            frozen_processes: Mutex::new(BTreeMap::new()),
            proc_locks_reader: Mutex::new(native_framework::native_proc_locks_reader::ProcLocksReader::new()),
        })
    }
    pub(crate) fn attach_activity_source(&self, source: Weak<dyn OomAdjusterActivitySource>) {
        let previous = fields(&self.activity).replace(source);
        assert!(previous.is_none(), "optimizer AMS source already attached");
    }
    pub(crate) fn init(self: &Arc<Self>, config: &SystemServerDeviceConfig,
        executor: HandlerExecutor, settings: NativeActivityManagerSettingsClient,
        service: Arc<dyn ContentObserverServiceEndpoint>, target_sdk: i32)
        -> Result<(), CallbackFailure> {
        for (index, namespace) in [NAMESPACE, NATIVE_BOOT].iter().enumerate() {
            let existing = fields(&self.listeners)[index].as_ref().and_then(Weak::upgrade);
            let listener = existing.unwrap_or_else(|| {
                let owner = self.clone();
                let source = config.clone();
                let settings = settings.clone();
                let listener: Arc<HandlerListener> = Arc::new(move |properties| {
                    owner.on_properties_changed(&source, &settings, index == 1, properties)
                });
                fields(&self.listeners)[index] = Some(Arc::downgrade(&listener));
                listener
            });
            config.register_handler_namespace_listener(namespace, executor.clone(), listener)
                .map_err(status_failure)?;
        }
        let owner = Arc::downgrade(self);
        let callback_config = config.clone();
        let callback_settings = settings.clone();
        let observer = NativeContentObserverTransport::new_fallible_handler(
            allocate_content_observer_id(), HandlerExecutor::with_original_class_name(
                &self.am_handler, "com.android.server.am.ActivityManagerService$MainHandler"),
            Arc::new(move |change: ContentObserverChange| {
                for uri in change.uris {
                    if uri.encoded() == "content://settings/global/cached_apps_freezer" {
                        let owner = owner.upgrade().expect("AMS retains optimizer Settings observer");
                        let _phenotype = owner.phenotype.enter();
                        owner.update_use_freezer(&callback_config, &callback_settings)?;
                    }
                }
                Ok(())
            })).map_err(|error| error.into_callback_failure())?;
        let registration = settings.register_cached_apps_freezer_observer(service,
            observer.clone(), target_sdk)?;
        *fields(&self.settings_observer) = Some(SettingsObserver { _observer: observer,
            _registration: registration });
        let _phenotype = self.phenotype.enter();
        self.update_use_compaction(config)?;
        self.update_compaction_throttles(config)?;
        for key in ["compact_statsd_sample_rate", "freeze_statsd_sample_rate",
            "compact_full_rss_throttle_kb", "compact_full_delta_rss_throttle_kb",
            "compact_proc_state_throttle"] { self.update_flag(config, key)?; }
        self.update_freezer_binder_state(config)?;
        self.update_use_freezer(config, &settings)?;
        self.update_flag(config, THROTTLES[6])?;
        self.update_flag(config, THROTTLES[7])
    }
    fn on_properties_changed(self: &Arc<Self>, config: &SystemServerDeviceConfig,
        _settings: &NativeActivityManagerSettingsClient, native_boot: bool,
        properties: NativeDeviceConfigProperties) -> Result<(), CallbackFailure> {
        let _phenotype = self.phenotype.enter();
        for key in properties.properties.keys() {
            if native_boot {
                match key.as_str() {
                    "freeze_debounce_timeout" | "freeze_exempt_inst_pkg" => self.update_flag(config, key)?,
                    "freeze_binder_enabled" | "freeze_binder_divisor" | "freeze_binder_offset"
                        | "freeze_binder_threshold" => self.update_freezer_binder_state(config)?,
                    _ => {}, // Original listener deliberately does not update use_freezer here.
                }
            } else if key == "use_compaction" { self.update_use_compaction(config)?; }
            else if THROTTLES[..6].contains(&key.as_str()) { self.update_compaction_throttles(config)?; }
            else { self.update_flag(config, key)?; }
        }
        Ok(())
    }
    fn ensure_handler(self: &Arc<Self>, compaction: bool) -> Result<i32, CallbackFailure> {
        let mut state = fields(&self.thread);
        let thread = match &state.thread {
            Some(thread) => Arc::clone(thread),
            None => {
                let thread = Arc::new(crate::native_service_thread::ServiceThread::start(
                    "CachedAppOptimizerThread", 2, true).map_err(
                        native_framework::native_handler_runtime::callback_failure_from_io)?);
                state.thread = Some(thread.clone());
                thread
            }
        };
        if compaction && state.compaction_handler.is_none() {
            let weak = Arc::downgrade(self);
            let handler = Handler::new_on_queue(Some(&thread.queue()))?;
            state.compaction_handler = Some(handler.typed(Arc::new(move |(): ()| {
                if let Some(owner) = weak.upgrade() { owner.perform_compaction(); }
            })));
        } else if !compaction && state.freeze_handler.is_none() {
            let handler = Handler::new_on_queue(Some(&thread.queue()))?;
            state.freeze_handler = Some(handler.typed(Arc::new(FreezeDispatcher(Arc::downgrade(self)))));
        }
        Ok(thread.thread_id())
    }

    fn set_optimizer_cpuset(tid: i32) -> Result<(), CallbackFailure> {
        native_framework::native_process_priority::set_thread_group_and_cpuset(tid, 2)
            .map_err(|error| unsafe { CallbackFailure::from_uncaught(error.into_uncaught()) })
    }
    fn update_use_compaction(self: &Arc<Self>, config: &SystemServerDeviceConfig)
        -> Result<(), CallbackFailure> {
        let value = config.get_boolean(NAMESPACE, "use_compaction", true).map_err(status_failure)?;
        self.use_compaction.store(value, Ordering::SeqCst);
        if value && fields(&self.thread).compaction_handler.is_none() {
            Self::set_optimizer_cpuset(self.ensure_handler(true)?)?;
        }
        Ok(())
    }
    fn update_compaction_throttles(&self, config: &SystemServerDeviceConfig)
        -> Result<(), CallbackFailure> {
        let mut values = Vec::with_capacity(8);
        for key in THROTTLES { values.push(config.get_string(NAMESPACE, key).map_err(status_failure)?); }
        let all = values.iter().all(|value| value.as_ref().map_or(false, |value| !value.is_empty()));
        let mut parsed = all;
        if all {
            // Original writes each successfully parsed field before catching a later NFE.
            for index in [0_usize, 1, 2, 3, 6, 7] {
                let text = values[index].as_ref().expect("all settings are present").to_utf16_vec();
                let value = if index < 4 { native_decimal_parse::i32_from_utf16(&text).map(i64::from) }
                    else { native_decimal_parse::i64_from_utf16(&text) };
                match value { Some(value) => fields(&self.flags).throttles[index] = value,
                    None => { parsed = false; break; } }
            }
        }
        if !parsed { fields(&self.flags).throttles = DEFAULT_THROTTLES; }
        Ok(())
    }
    fn update_flag(&self, config: &SystemServerDeviceConfig, key: &str) -> Result<(), CallbackFailure> {
        use native_framework::native_log_output as log;
        match key {
            "compact_statsd_sample_rate" | "freeze_statsd_sample_rate" => {
                let value = config.get_float(NAMESPACE, key, 0.1).map_err(status_failure)?;
                let value = if value.is_nan() { value } else { value.max(0.0).min(1.0) };
                if key == "compact_statsd_sample_rate" { fields(&self.flags).compact_sample = value; }
                else { fields(&self.flags).freezer_sample = value; }
            }
            "compact_full_rss_throttle_kb" | "compact_full_delta_rss_throttle_kb" => {
                let default = if key == "compact_full_rss_throttle_kb" { 12_000 } else { 8_000 };
                let value = config.get_long(NAMESPACE, key, default).map_err(status_failure)?;
                let value = if value < 0 { default } else { value };
                if key == "compact_full_rss_throttle_kb" { fields(&self.flags).full_rss = value; }
                else { fields(&self.flags).delta_rss = value; }
            }
            "compact_proc_state_throttle" => {
                let value = config.get_string(NAMESPACE, key).map_err(status_failure)?.unwrap_or_else(|| "11".into());
                if !self.parse_proc_state_throttle(&value) {
                    log::warning_record(log::SYSTEM, "ActivityManager", &format!(
                        "Unable to parse app compact proc state throttle \"{value}\" falling back to default."));
                    if !self.parse_proc_state_throttle("11") {
                        native_framework::native_log_wtf::wtf(log::SYSTEM, "ActivityManager",
                            "Unable to parse default app compact proc state throttle 11", None);
                    }
                }
            }
            "compact_throttle_min_oom_adj" | "compact_throttle_max_oom_adj" => {
                let index = if key == THROTTLES[6] { 6 } else { 7 };
                let value = config.get_long(NAMESPACE, key, DEFAULT_THROTTLES[index]).map_err(status_failure)?;
                let value = if (index == 6 && value < 900) || (index == 7 && value > 999) {
                    DEFAULT_THROTTLES[index] } else { value };
                fields(&self.flags).throttles[index] = value;
            }
            "freeze_debounce_timeout" => {
                let value = config.get_long(NATIVE_BOOT, key, 10_000).map_err(status_failure)?;
                let value = if value < 0 { 10_000 } else { value };
                fields(&self.flags).freezer_debounce = value;
                log::debug_record(log::SYSTEM, "ActivityManager", &format!("Freezer timeout set to {value}"));
            }
            "freeze_exempt_inst_pkg" => {
                let value = config.get_boolean(NATIVE_BOOT, key, true).map_err(status_failure)?;
                fields(&self.flags).exempt_inst_pkg = value;
                log::debug_record(log::SYSTEM, "ActivityManager", &format!("Freezer exemption set to {value}"));
            }
            _ => {},
        }
        Ok(())
    }
    fn parse_proc_state_throttle(&self, value: &str) -> bool {
        fields(&self.flags).proc_states.clear();
        if value.is_empty() { return true; } // TextUtils.split(empty, ",") has no elements.
        let mut parts = value.split(',').collect::<Vec<_>>();
        while parts.last() == Some(&"") { parts.pop(); } // String.split's trailing-empty rule.
        for part in parts {
            let text = part.to_utf16_vec();
            let Some(state) = native_decimal_parse::i32_from_utf16(&text) else {
                native_framework::native_log_output::error_record(3, "ActivityManager",
                    &format!("Failed to parse default app compaction proc state: {part}"));
                return false;
            };
            fields(&self.flags).proc_states.insert(state);
        }
        true
    }
    fn update_freezer_binder_state(&self, config: &SystemServerDeviceConfig) -> Result<(), CallbackFailure> {
        let value = config.get_boolean(NATIVE_BOOT, "freeze_binder_enabled", true).map_err(status_failure)?;
        fields(&self.flags).binder_enabled = value;
        let value = config.get_long(NATIVE_BOOT, "freeze_binder_divisor", 4).map_err(status_failure)?;
        fields(&self.flags).binder_divisor = value;
        let value = config.get_int(NATIVE_BOOT, "freeze_binder_offset", 500).map_err(status_failure)?;
        fields(&self.flags).binder_offset = value;
        let value = config.get_long(NATIVE_BOOT, "freeze_binder_threshold", 1_000).map_err(status_failure)?;
        fields(&self.flags).binder_threshold = value;
        let flags = fields(&self.flags);
        let message = format!("Freezer binder state set to enabled={}, divisor={}, offset={}, threshold={}",
            flags.binder_enabled, flags.binder_divisor, flags.binder_offset, flags.binder_threshold);
        drop(flags);
        native_framework::native_log_output::debug_record(3, "ActivityManager", &message);
        Ok(())
    }
    fn update_use_freezer(self: &Arc<Self>, config: &SystemServerDeviceConfig,
        settings: &NativeActivityManagerSettingsClient) -> Result<(), CallbackFailure> {
        let override_value = settings.cached_apps_freezer_enabled()?;
        let value = if override_value.as_deref() == Some("disabled") { false }
            else if override_value.as_deref() == Some("enabled")
                || config.get_boolean(NATIVE_BOOT, "use_freezer", true).map_err(status_failure)? {
                let value = is_freezer_supported()?;
                self.update_flag(config, "freeze_debounce_timeout")?;
                self.update_flag(config, "freeze_exempt_inst_pkg")?;
                value
            } else { false };
        let owner = self.clone();
        match HandlerExecutor::new(&self.am_handler).execute_fallible(move || {
            if value == owner.use_freezer.load(Ordering::SeqCst) { return Ok(()); }
            if value { Self::set_optimizer_cpuset(owner.ensure_handler(false)?)?; }
            owner.use_freezer.store(value, Ordering::SeqCst);
            log::debug_record(log::SYSTEM, TAG, if value { "Freezer enabled" } else { "Freezer disabled" });
            owner.enable_freezer(value)?;
            Ok(())
        }) { Ok(()) => Ok(()), Err(error) => handler_failure(error) }
    }
    pub(crate) fn use_compaction(&self) -> bool {
        let _phenotype = self.phenotype.enter();
        self.use_compaction.load(Ordering::SeqCst)
    }
    pub(crate) fn use_freezer(&self) -> bool {
        let _phenotype = self.phenotype.enter();
        self.use_freezer.load(Ordering::SeqCst)
    }
    fn enable_freezer(&self, enable: bool) -> Result<bool, CallbackFailure> {
        let _instance = self.instance.enter();
        let count = { let mut state = fields(&self.freezer_state);
            state.disable_count = if enable { state.disable_count.wrapping_sub(1) }
                else { state.disable_count.wrapping_add(1) }; state.disable_count };
        if enable {
            if count > 0 { return Ok(true); }
            if count < 0 {
                native_framework::native_log_output::error_record(3, "ActivityManager", "unbalanced call to enableFreezer, ignoring");
                fields(&self.freezer_state).disable_count = 0;
                return Ok(false);
            }
        } else if count > 1 { return Ok(true); }
        self.processes.with_activity_manager_monitor(|| self.processes.with_process_monitor(|| {
            fields(&self.freezer_state).override_enabled = !enable;
            native_framework::native_log_output::debug_record(3, "ActivityManager",
                &format!("freezer override set to {}", !enable));
            let mut index = 0;
            let count = self.processes.lru_record_count_for_oom();
            while index < count {
                let process = self.processes.lru_record_for_oom(index).retained_service_reference()?;
                if enable && process.oom_freezer_override() {
                    self.freeze_app_async(&process)?;
                    process.set_oom_freezer_override(false);
                }
                if !enable && (process.oom_frozen_for_optimizer() || process.oom_pending_freeze()) {
                    self.unfreeze_app_with_reason(&process, 19)?;
                    process.set_oom_freezer_override(true);
                }
                index += 1;
            }
            Ok(true)
        }))
    }
    pub(crate) fn on_oom_adjust_changed(&self, old_adj: i32, new_adj: i32,
        process: &ProcessServiceReference) {
        if !self.use_compaction() || new_adj >= old_adj || new_adj >= 900 { return; }
        self.cancel_compaction_for_process(process, &self.oom_improvement_cancellations);
    }

    pub(crate) fn on_wakefulness_changed(&self, wakefulness: i32) {
        if wakefulness != 1 { return; }
        native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM,
            "ActivityManager", "Cancel pending or running compactions as system is awake");
        self.processes.with_process_monitor(|| {
            loop {
                let pending = fields(&self.pending_compactions).front().map(|entry| entry.process.clone());
                let Some(pending) = pending else { break; };
                self.cancel_compaction_for_process(&pending, &self.screen_on_cancellations);
            }
        });
    }

    fn cancel_compaction_for_process(&self, process: &ProcessServiceReference,
        cancellations: &Mutex<Option<i32>>) {
        let mut pending = fields(&self.pending_compactions);
        let index = pending.iter().position(|entry| entry.process.same_record(process));
        let removed = index.and_then(|index| pending.remove(index));
        drop(pending);
        if removed.is_some() {
            process.set_oom_has_pending_compact(false);
        }
        let pid = process.pid();
        let running = pid > 0 && PID_COMPACTING.load(Ordering::SeqCst) == pid;
        if running {
            unsafe { native_cached_app_optimizer_cancel_compaction(); }
        }
        if running || removed.is_some() {
            let mut count = fields(cancellations);
            *count = Some(count.unwrap_or(0).wrapping_add(1));
        }
    }

    fn compact_app(&self, process: &ProcessServiceReference) -> Result<(), CallbackFailure> {
        if !self.use_compaction.load(Ordering::SeqCst) || process.optimizer_has_pending_compact() {
            return Ok(());
        }
        let handler = fields(&self.thread).compaction_handler.clone()
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        process.set_oom_has_pending_compact(true);
        fields(&self.pending_compactions).push_back(CompactionRequest {
            process: process.clone(), proc_state: process.oom_state().set_proc_state,
        });
        if let Err(error) = handler.send((), MessageOptions { what: COMPACT_PROCESS, ..Default::default() }) {
            self.cancel_compaction_for_process(process, &self.oom_improvement_cancellations);
            handler_failure(error)?;
        }
        Ok(())
    }

    fn perform_compaction(&self) {
        let request = self.processes.with_process_monitor(|| {
            let pending = fields(&self.pending_compactions).pop_front()?;
            pending.process.set_oom_has_pending_compact(false);
            let pid = pending.process.pid();
            let adjustment = pending.process.oom_state().set_adj;
            if pid <= 0 || adjustment <= PERCEPTIBLE_ADJ || !pending.process.oom_frozen_for_optimizer() {
                return None;
            }
            PID_COMPACTING.store(pid, Ordering::SeqCst);
            Some((pending, pid, adjustment))
        });
        let Some((request, pid, adjustment)) = request else { return; };
        let _running = RunningCompaction;
        let start = uptime_millis();
        let before = get_rss(pid);
        let last_compaction = request.process.optimizer_last_compaction();
        let skip = {
            let flags = fields(&self.flags);
            flags.proc_states.contains(&request.proc_state)
                || before.iter().all(|value| *value == 0)
                || before[2] < flags.full_rss
                || last_compaction.is_some_and(|(last_time, last_rss)| {
                    start.saturating_sub(last_time) < flags.throttles[3].max(0) as u64
                        || (flags.delta_rss > 0 && before[1..].iter().zip(&last_rss[1..])
                            .map(|(current, last)| current.abs_diff(*last)).sum::<u64>()
                            <= flags.delta_rss as u64)
                })
        };
        // API 34 resolves FULL to ANON. With low free swap, NONE is selected
        // because file-page compaction is disabled.
        if skip || get_free_swap_percent() < 0.2 { return; }

        let zram_before = unsafe { native_cached_app_optimizer_zram_kib() };
        unsafe { native_cached_app_optimizer_compact_anon(pid); }
        let after = get_rss(pid);
        let end = uptime_millis();
        let zram_after = unsafe { native_cached_app_optimizer_zram_kib() };
        request.process.set_optimizer_last_compaction(end, after);
        let report = request.process.report_reference();
        let _ = write_event_array(30_063, Some(&[
            EventItem::Int32(pid), EventItem::String(&report.key().process_name), EventItem::String("ANON"),
            EventItem::Int64(before[0]), EventItem::Int64(before[1]), EventItem::Int64(before[2]),
            EventItem::Int64(before[3]), EventItem::Int64(after[0] - before[0]),
            EventItem::Int64(after[1] - before[1]), EventItem::Int64(after[2] - before[2]),
            EventItem::Int64(after[3] - before[3]), EventItem::Int64(end.saturating_sub(start) as i64),
            EventItem::String(if last_compaction.is_some() { "FULL" } else { "SOME" }),
            EventItem::Int64(last_compaction.map_or(0, |(time, _)| time as i64)),
            EventItem::Int32(adjustment),
            EventItem::Int32(request.proc_state), EventItem::Int64(zram_before),
            EventItem::Int64(zram_before - zram_after),
        ]));
    }

    pub(crate) fn freeze_app_async(&self, process: &ProcessServiceReference) -> Result<(), CallbackFailure> {
        let debounce = fields(&self.flags).freezer_debounce as u64;
        let delay = process.update_optimizer_freeze_delay(uptime_millis(), debounce);
        self.schedule_freeze(process, delay)
    }

    pub(crate) fn unfreeze_temporarily(&self, process: &ProcessServiceReference, reason: i32)
        -> Result<(), CallbackFailure> {
        if !self.use_freezer.load(Ordering::SeqCst) { return Ok(()); }
        let debounce = fields(&self.flags).freezer_debounce as u64;
        let delay = process.update_optimizer_freeze_delay(uptime_millis(), debounce);
        if process.oom_pending_freeze() || process.oom_frozen_for_optimizer() {
            self.unfreeze_app_with_reason(process, reason)?;
            if !process.is_killed_by_am() { self.schedule_freeze(process, delay)?; }
        }
        Ok(())
    }

    fn schedule_freeze(&self, process: &ProcessServiceReference, delay: u64) -> Result<(), CallbackFailure> {
        if process.oom_pending_freeze() || process.oom_freeze_sticky() { return Ok(()); }
        let handler = self.freeze_handler()?;
        if self.constants.use_modern_trim() && process.oom_state().set_adj >= CACHED_MIN_ADJ {
            if let Some(thread) = process.application_thread_for_oom() {
                if let Err(status) = self.application_threads.schedule_trim_memory(&thread, 40) {
                    if status.local_exception().is_some() { return Err(status_failure(status)); }
                }
            }
        }
        process.set_optimizer_freeze_timeout(delay);
        process.set_oom_pending_freeze(true);
        let options = MessageOptions {
            what: SET_FROZEN_PROCESS, object_token: Some(process.oom_message_object_token()),
            ..Default::default()
        };
        if let Err(error) = handler.send_delayed(FreezeEvent::Freeze(process.clone()), delay, options) {
            process.set_oom_pending_freeze(false);
            return handler_failure(error);
        }
        self.report_freezable(process)
    }

    fn freeze_handler(&self) -> Result<TypedHandler<FreezeEvent>, CallbackFailure> {
        fields(&self.thread).freeze_handler.clone()
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)
    }

    fn report_freezable(&self, process: &ProcessServiceReference) -> Result<(), CallbackFailure> {
        let activity = fields(&self.activity).clone().and_then(|source| source.upgrade())
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        activity.on_process_freezable_changed(&process.report_reference())
    }

    fn dispatch_freeze(&self, event: FreezeEvent) -> Result<(), CallbackFailure> {
        match event {
            FreezeEvent::Freeze(process) => self.processes.with_activity_manager_monitor(|| {
                self.processes.with_process_monitor(|| {
                    if !self.freeze_process(&process)? { return Ok(()); }
                    self.compact_app(&process)?;
                    let handler = self.freeze_handler()?;
                    handler.handler().remove_messages_with_token(DEADLOCK_WATCHDOG, None)
                        .map(|_| ()).or_else(handler_failure)?;
                    handler.send_delayed(FreezeEvent::CheckFileLocks, 1_000,
                        MessageOptions { what: DEADLOCK_WATCHDOG, ..Default::default() })
                        .or_else(handler_failure)
                })
            }),
            FreezeEvent::ReportUnfreeze { pid, name, reason } => {
                let _ = write_event_array(30_069, Some(&[
                    EventItem::Int32(pid), EventItem::String(&name), EventItem::Int32(reason),
                ]));
                Ok(())
            }
            FreezeEvent::CheckFileLocks => self.check_blocking_file_locks(),
        }
    }

    fn freeze_process(&self, process: &ProcessServiceReference) -> Result<bool, CallbackFailure> {
        if !process.oom_pending_freeze() { return Ok(false); }
        process.set_oom_pending_freeze(false);
        if fields(&self.freezer_state).override_enabled || !self.use_freezer.load(Ordering::SeqCst) {
            process.set_oom_freezer_override(true);
            self.report_freezable(process)?;
            return Ok(false);
        }
        let _freezer = self.freezer.enter();
        let pid = process.pid();
        if pid <= 0 || process.oom_frozen_for_optimizer() { return Ok(false); }
        log::debug_record(log::SYSTEM, TAG, &format!("freezing {pid} {}", process.key().process_name));
        match self.processes.freeze_binder_for_optimizer(pid, true) {
            Ok(0) => {}
            Ok(_) => { self.retry_binder_freeze(process)?; return Ok(false); }
            Err(_) => {
                self.processes.kill_process_for_freezer(process, "Unable to freeze binder interface", 14, 19)?;
                return Ok(false);
            }
        }
        if set_process_frozen(pid, process.key().uid as i32, true).is_err() {
            log::warning_record(log::SYSTEM, TAG, &format!("Unable to freeze process {pid}"));
            if !matches!(self.processes.freeze_binder_for_optimizer(pid, false), Ok(0)) {
                self.processes.kill_process_for_freezer(process, "Unable to roll back binder freeze", 14, 19)?;
            }
            self.report_freezable(process)?;
            return Ok(false);
        }
        process.set_optimizer_frozen(true, uptime_millis());
        fields(&self.frozen_processes).insert(pid, process.clone());
        if let Some(uid) = process.uid_record_for_oom()? {
            if (0..uid.process_count_for_oom()).all(|i| uid.process_for_oom_at(i)
                .is_some_and(|candidate| candidate.frozen_for_cleanup())) {
                uid.set_frozen(true);
            }
        }
        let _ = write_event_array(30_068, Some(&[
            EventItem::Int32(pid), EventItem::String(&process.key().process_name),
        ]));
        match binder_freeze_info(pid) {
            Ok(info) if info & BINDER_PENDING != 0 => {
                self.retry_binder_freeze(process)?;
                return Ok(false);
            }
            Err(_) => {
                self.processes.kill_process_for_freezer(process, "Unable to query frozen binder", 14, 19)?;
                return Ok(false);
            }
            _ => {}
        }
        Ok(true)
    }

    fn retry_binder_freeze(&self, process: &ProcessServiceReference) -> Result<(), CallbackFailure> {
        let (enabled, threshold, divisor, offset, debounce) = {
            let flags = fields(&self.flags);
            (flags.binder_enabled, flags.binder_threshold.max(0) as u64,
             flags.binder_divisor.max(1) as u64, i64::from(flags.binder_offset.max(0)),
             flags.freezer_debounce as u64)
        };
        let timeout = process.optimizer_freeze_timeout();
        if enabled && timeout <= threshold {
            return self.processes.kill_process_for_freezer(process,
                "excessive binder traffic during cached", 9, 7);
        }
        self.unfreeze_app_with_reason(process, 18)?;
        let delay = if enabled {
            let jitter = if offset == 0 { 0 } else {
                let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default().subsec_nanos();
                i64::from(nanos) % (2 * offset) - offset
            };
            (timeout / divisor).saturating_add_signed(jitter).max(threshold)
        } else { debounce };
        if process.pid() > 0 && !process.is_killed_by_am() {
            self.schedule_freeze(process, delay)?;
        }
        Ok(())
    }

    fn cancel_pending_freeze(&self, process: &ProcessServiceReference) -> Result<(), CallbackFailure> {
        if process.oom_pending_freeze() {
            process.set_oom_pending_freeze(false);
            self.freeze_handler()?.handler().remove_messages_with_token(SET_FROZEN_PROCESS,
                Some(process.oom_message_object_token())).map(|_| ()).or_else(handler_failure)?;
        }
        Ok(())
    }

    pub(crate) fn on_cleanup_application_record(&self, process: &ProcessServiceReference)
        -> Result<(), CallbackFailure> {
        let _freezer = self.freezer.enter();
        let handler = fields(&self.thread).freeze_handler.clone();
        if let Some(handler) = handler {
            handler.handler().remove_messages_with_token(SET_FROZEN_PROCESS,
                Some(process.oom_message_object_token())).map(|_| ()).or_else(handler_failure)?;
        }
        process.set_oom_pending_freeze(false);
        self.cancel_compaction_for_process(process, &self.oom_improvement_cancellations);
        fields(&self.frozen_processes).retain(|_, frozen| !frozen.same_record(process));
        if let Some(uid) = process.uid_record_for_oom()? {
            let count = uid.process_count_for_oom();
            let frozen = count > 1 && (0..count).all(|index| uid.process_for_oom_at(index)
                .is_some_and(|candidate| candidate.same_record(&process.report_reference())
                    || candidate.frozen_for_cleanup()));
            uid.set_frozen(frozen);
        }
        Ok(())
    }

    pub(crate) fn unfreeze_app_with_reason(&self, process: &ProcessServiceReference, reason: i32)
        -> Result<(), CallbackFailure> {
        let _freezer = self.freezer.enter();
        if process.oom_freeze_sticky() { return Ok(()); }
        self.cancel_pending_freeze(process)?;
        if let Some(uid) = process.uid_record_for_oom()? { uid.set_frozen(false); }
        process.set_oom_freezer_override(false);
        let pid = process.pid();
        if pid <= 0 || !process.oom_frozen_for_optimizer() { return self.report_freezable(process); }
        match binder_freeze_info(pid) {
            Ok(info) if info & BINDER_SYNC_RECEIVED != 0 => {
                return self.processes.kill_process_for_freezer(process,
                    "Sync transaction while in frozen state", 14, 20);
            }
            Err(_) => return self.processes.kill_process_for_freezer(process,
                "Unable to query binder frozen stats", 14, 19),
            _ => {}
        }
        if !self.thaw_kernel(process, reason) {
            return self.processes.kill_process_for_freezer(process, "Unable to unfreeze", 14, 19);
        }
        process.set_optimizer_frozen(false, uptime_millis());
        fields(&self.frozen_processes).remove(&pid);
        self.report_freezable(process)?;
        self.freeze_handler()?.send(FreezeEvent::ReportUnfreeze {
            pid, name: process.key().process_name.clone(), reason,
        }, MessageOptions { what: REPORT_UNFREEZE, ..Default::default() }).or_else(handler_failure)
    }

    fn thaw_kernel(&self, process: &ProcessServiceReference, reason: i32) -> bool {
        let pid = process.pid();
        if !matches!(self.processes.freeze_binder_for_optimizer(pid, false), Ok(0)) {
            log::error_record(log::SYSTEM, TAG, &format!("Unable to unfreeze binder for {pid}"));
            return false;
        }
        if set_process_frozen(pid, process.key().uid as i32, false).is_err() {
            log::error_record(log::SYSTEM, TAG, &format!("Unable to unfreeze process {pid}"));
            return false;
        }
        log::debug_record(log::SYSTEM, TAG, &format!("unfroze {pid} for {reason}"));
        true
    }
}

struct RunningCompaction;
impl Drop for RunningCompaction {
    fn drop(&mut self) { PID_COMPACTING.store(0, Ordering::SeqCst); }
}

fn binder_freeze_info(pid: i32) -> Result<i32, ()> {
    // ABI-INTEROP: com_android_server_am_CachedAppOptimizer_getBinderFreezeInfo
    unsafe extern "C" fn record_error(context: *mut std::ffi::c_void, _: *const std::ffi::c_char) {
        unsafe { *context.cast::<bool>() = true; }
    }
    let mut failed = false;
    let result = unsafe {
        native_cached_app_optimizer_get_binder_freeze_info(pid, (&mut failed as *mut bool).cast(), record_error)
    };
    if failed { Err(()) } else { Ok(result) }
}

extern "C" {
    fn native_cached_app_optimizer_cancel_compaction();
    fn native_cached_app_optimizer_compact_anon(pid: i32);
    fn native_cached_app_optimizer_zram_kib() -> i64;
    fn native_cached_app_optimizer_get_free_swap_percent() -> f64;
    fn native_cached_app_optimizer_get_freezer_check_path(context: *mut std::ffi::c_void,
        receive: unsafe extern "C" fn(*mut std::ffi::c_void, *const std::ffi::c_char, usize));
    fn native_cached_app_optimizer_is_freezer_profile_valid() -> bool;
    fn native_cached_app_optimizer_get_binder_freeze_info(pid: i32, context: *mut std::ffi::c_void,
        throw_runtime: unsafe extern "C" fn(*mut std::ffi::c_void, *const std::ffi::c_char)) -> i32;
}

pub(crate) fn get_free_swap_percent() -> f64 {
    unsafe { native_cached_app_optimizer_get_free_swap_percent() }
}

/// Original native path and Binder ioctl, then FileReader's selected first-char
/// test. The private cgroup file is ASCII; the reader has no escaped fd/offset
/// consumer, so one byte preserves this 0/1 predicate without a copied I/O owner.
pub(crate) fn is_freezer_supported()
    -> Result<bool, native_framework::native_handler_runtime::CallbackFailure> {
    use native_framework::{native_log_output as log, native_throwable_sdk as throwable};
    use file_stream::{Error, FileInputStream};
    use std::ffi::{c_char, c_void, CStr};
    const TAG: &str = "ActivityManager";
    // ABI-INTEROP: com_android_server_am_CachedAppOptimizer_getFreezerCheckPath
    unsafe extern "C" fn receive(context: *mut c_void, bytes: *const c_char, length: usize) {
        *context.cast::<String>() = std::str::from_utf8(std::slice::from_raw_parts(
            bytes.cast::<u8>(), length)).expect("task_profiles cgroup path UTF-8").to_owned();
    }
    // ABI-INTEROP: com_android_server_am_CachedAppOptimizer_getBinderFreezeInfo
    unsafe extern "C" fn throw_runtime(context: *mut c_void, message: *const c_char) {
        let message = CStr::from_ptr(message).to_string_lossy().to_utf16_vec();
        *context.cast::<Option<CallbackFailure>>() = Some(throwable::runtime_exception_message(Some(&message)));
    }
    fn stream_failure(error: Error) -> CallbackFailure {
        match error.into_policy_uncaught() {
            Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
            Err(error) => CallbackFailure::new(error),
        }
    }
    let mut path = String::new();
    unsafe { native_cached_app_optimizer_get_freezer_check_path(
        (&mut path as *mut String).cast(), receive); }
    log::debug_record(log::SYSTEM, TAG, &format!("Checking cgroup freezer: {path}"));
    let mut reader = None;
    let mut supported = false;
    let read = (|| -> Result<(), CallbackFailure> {
        match FileInputStream::open(&path.to_utf16_vec()) {
            Ok(value) => reader = Some(value),
            Err(error) if error.is_file_not_found() => {
                log::warning_record(log::SYSTEM, TAG, "File cgroup.freeze not present");
                return Ok(());
            },
            Err(error) if error.is_runtime_exception() => {
                log::warning_record(log::SYSTEM, TAG, "Unable to read freezer info");
                return Ok(());
            },
            Err(error) if error.is_io() => {
                log::warning_record(log::SYSTEM, TAG, &format!("Unable to read cgroup.freeze: {error}"));
                return Ok(());
            },
            Err(error) => return Err(stream_failure(error)),
        }
        let mut byte = [0_u8];
        let count = match reader.as_mut().expect("opened FileReader").read(&mut byte) {
            Ok(count) => count,
            Err(error) if error.is_runtime_exception() => {
                log::warning_record(log::SYSTEM, TAG, "Unable to read freezer info");
                return Ok(());
            },
            Err(error) if error.is_io() => {
                log::warning_record(log::SYSTEM, TAG, &format!("Unable to read cgroup.freeze: {error}"));
                return Ok(());
            },
            Err(error) => return Err(stream_failure(error)),
        };
        if count > 0 && matches!(byte[0], b'0' | b'1') {
            log::debug_record(log::SYSTEM, TAG, "Checking binder freezer ioctl");
            let mut failure = None;
            unsafe { native_cached_app_optimizer_get_binder_freeze_info(std::process::id() as i32,
                (&mut failure as *mut Option<CallbackFailure>).cast(), throw_runtime); }
            if let Some(failure) = failure {
                if throwable::borrowed_readout(&failure).map_or(false,
                    |readout| readout.operations.runtime_exception && !readout.operations.java_error) {
                    log::warning_record(log::SYSTEM, TAG, "Unable to read freezer info");
                    return Ok(());
                }
                return Err(failure);
            }
            log::debug_record(log::SYSTEM, TAG, "Checking freezer profiles");
            supported = unsafe { native_cached_app_optimizer_is_freezer_profile_valid() };
        } else { log::error_record(log::SYSTEM, TAG, "Unexpected value in cgroup.freeze"); }
        Ok(())
    })();
    // This is not finally: Java Error skips the close block just as in the original.
    read?;
    if let Some(reader) = reader {
        match reader.close() {
            Ok(()) => {},
            Err(error) if error.is_io() => {
                log::error_record(log::SYSTEM, TAG,
                    &format!("Exception closing cgroup.freeze: {error}"));
            }
            Err(error) => return Err(stream_failure(error)),
        }
    }
    log::debug_record(log::SYSTEM, TAG, &format!("Freezer supported: {supported}"));
    Ok(supported)
}
