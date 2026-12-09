// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Live Android 14 `ActivityManagerConstants` values consumed by AMS-owned paths.

#[cfg(native_services_image)]
use native_framework::native_core_oj::native_decimal_parse;

#[cfg(target_os = "android")]
use native_framework::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::ActivityManagerAttachPolicy;
use crate::native_activity_manager_runtime::SharedActivityManagerState;
use native_framework::native_content_runtime::{allocate_content_observer_id, ContentObserverChange,
    ContentObserverServiceEndpoint, NativeContentObserverTransport};
use crate::native_activity_manager_runtime::NativeActivityManagerSettingsClient;
use crate::native_activity_manager_runtime::oom_adjuster::OomAdjusterContentProviderPolicySource;
use native_device_config_read::{DeviceConfigInterface, NativeDeviceConfigProperties};
use native_device_config_system_server::SystemServerDeviceConfig;
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerError, HandlerExecutor,
    MessageOptions, TypedEventDispatcher, TypedHandler};
use native_framework::native_key_value_list_parser::Utf8Parser;
use native_framework::native_throwable_sdk;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

const DEFAULT_BOOT_TIME_TEMP_ALLOWLIST_DURATION_MILLIS: i64 = 20_000;
/// Original first three ActivityManagerConstants constructor fields. They are
/// captured at construction, never reread/faked by start or by the host.
pub struct AutomaticHeapDumpFields {
    pub(super) enabled: bool,
    #[allow(dead_code)] package_name: String,
    #[allow(dead_code)] threshold_bytes: i64,
    imperceptible:ImperceptibleKillExemptions,
}
/// The original constructor's two default Lists and two public SAME ArraySets.
/// The sets are instance fields, not a new process/global exemption registry.
struct ImperceptibleKillExemptions{
    default_packages:Option<Arc<Vec<Option<String>>>>,
    default_proc_states:Option<Vec<i32>>,
    packages:Arc<native_framework::native_array_set::nullable_string::NullableStringSet>,
    proc_states:Arc<native_framework::native_array_set::IntegerSet>,
}
impl ImperceptibleKillExemptions{
    fn new()->Self{Self{default_packages:None,default_proc_states:None,
        packages:native_framework::native_array_set::nullable_string::NullableStringSet::new(),
        proc_states:native_framework::native_array_set::IntegerSet::new()}}
    fn read_defaults(&mut self,context:&native_framework::native_context_impl::NativeApplicationContext,
        packages:u32,states:u32)->Result<(),CallbackFailure>{
        let resources=context.context_resources().map_err(|error|error.into_callback_failure())?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let values=resources.string_array_classified(packages).map_err(|error|error.into_callback_failure())?;
        self.default_packages=Some(Arc::new(values));
        let resources=context.context_resources().map_err(|error|error.into_callback_failure())?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.default_proc_states=Some(resources.int_array(states).map_err(|error|error.into_callback_failure())?);
        self.packages.add_all(self.default_packages.as_ref().expect("original default package List assigned"))?;
        self.proc_states.add_all(self.default_proc_states.as_ref().expect("original default process-state List assigned"))?;Ok(())
    }
}
impl AutomaticHeapDumpFields {
    /// The resource IDs are generated from the original framework R. IS_DEBUGGABLE
    /// preserves its Java short circuit before the actual Context resource read.
    pub fn read(context:&native_framework::native_context_impl::NativeApplicationContext,
        debuggable:bool,enabled_resource:u32,threshold_resource:u32,
        exempt_packages_resource:u32,exempt_states_resource:u32)->Result<Self,CallbackFailure>{
        // Original two ArraySet field initializers precede the ctor body reads.
        let mut imperceptible=ImperceptibleKillExemptions::new();
        let enabled=debuggable&&context.context_boolean_classified(enabled_resource)
            .map_err(|error|error.into_callback_failure())?;
        let package_name=context.package_name();
        let threshold=context.context_integer_classified(threshold_resource)
            .map_err(|error|error.into_callback_failure())?;
        let threshold_bytes=native_core_oj::native_java_math::native_java_math_max_long(100*1024,i64::from(threshold));
        // Both default Lists are read before either addAll, and both addAll
        // calls precede the caller's six Binder watcher resource reads.
        imperceptible.read_defaults(context,exempt_packages_resource,exempt_states_resource)?;
        Ok(Self{enabled,package_name,threshold_bytes,imperceptible})
    }
}
const DEFAULT_CONTENT_PROVIDER_RETAIN_TIME_MILLIS: i64 = 20_000;
const MAX_CACHED_PROCESSES: i32 = 1_024;
const KEY_MAX_CACHED_PROCESSES: &str = "max_cached_processes";
const KEY_USE_MODERN_TRIM: &str = "use_modern_trim";
const KEY_OOMADJ_UPDATE_POLICY: &str = "oomadj_update_policy";
const KEY_MAX_EMPTY_TIME_MILLIS: &str = "max_empty_time_millis";
const DEFAULT_MAX_EMPTY_TIME_MILLIS: i64 = 1_000 * 60 * 60 * 1_000;
const KEY_USE_TIERED_CACHED_ADJ: &str = "use_tiered_cached_adj";
const KEY_TIERED_CACHED_ADJ_DECAY_TIME: &str = "tiered_cached_adj_decay_time";
const KEY_NETWORK_ACCESS_TIMEOUT_MS: &str = "network_access_timeout_ms";
const KEY_TOP_TO_FGS_GRACE_DURATION: &str = "top_to_fgs_grace_duration";
const KEY_SERVICE_BIND_ALMOST_PERCEPTIBLE_TIMEOUT_MS: &str = "service_bind_almost_perceptible_timeout_ms";
const KEY_MAX_PREVIOUS_TIME: &str = "max_previous_time";
// ActivityManagerConstants.MAX_PREVIOUS_TIME is a static class field in services.jar.
// Keep that same class-wide value rather than reconstructing it per Constants instance.
static MAX_PREVIOUS_TIME_MILLIS: AtomicI64 = AtomicI64::new(60_000);
// Original ActivityManagerConstants class statics, shared by its observers and
// AppErrors rather than captured into an error-dialog policy snapshot.
static MIN_CRASH_INTERVAL: AtomicI32 = AtomicI32::new(120_000);
static PROCESS_CRASH_COUNT_RESET_INTERVAL: AtomicI64 = AtomicI64::new(43_200_000);
static PROCESS_CRASH_COUNT_LIMIT: AtomicI32 = AtomicI32::new(12);
static BOUND_SERVICE_MAX_CRASH_RETRY: AtomicI32 = AtomicI32::new(16);

const KEY_KILL_BG_RESTRICTED_CACHED_IDLE: &str = "kill_bg_restricted_cached_idle";
const KEY_PROACTIVE_KILLS_ENABLED: &str = "proactive_kills_enabled";
const KEY_LOW_SWAP_THRESHOLD_PERCENT: &str = "low_swap_threshold_percent";
#[allow(dead_code)] // Original DeviceConfig setter's decreased-delay H58 suffix is not paired yet.
const KEY_KILL_BG_RESTRICTED_CACHED_IDLE_SETTLE_TIME: &str =
    "kill_bg_restricted_cached_idle_settle_time";
const KEY_NO_KILL_CACHED_PROCESSES_UNTIL_BOOT_COMPLETED: &str =
    "no_kill_cached_processes_until_boot_completed";
const KEY_NO_KILL_CACHED_PROCESSES_POST_BOOT_COMPLETED_DURATION_MILLIS: &str =
    "no_kill_cached_processes_post_boot_completed_duration_millis";
const KEY_EXTRA_SERVICE_RESTART_DELAY: &str = "extra_delay_svc_restart_mem_pressure";
const KEY_ENABLE_EXTRA_SERVICE_RESTART_DELAY: &str = "enable_extra_delay_svc_restart_mem_pressure";
const DEFAULT_EXTRA_SERVICE_RESTART_DELAYS: [i64; 4] = [0, 10_000, 20_000, 30_000];
const DEFAULT_POWER_CHECK_INTERVAL_MILLIS: i64 = 5 * 60 * 1_000;
const CHECK_EXCESSIVE_POWER_USE_MSG: i32 = 27;

struct ExcessivePowerCheckDispatcher;
impl TypedEventDispatcher<()> for ExcessivePowerCheckDispatcher {
    fn dispatch(&self, event: ()) {
        if let Err(error) = self.try_dispatch(event) { panic!("{error}"); }
    }

    fn try_dispatch(&self, _: ()) -> Result<(), CallbackFailure> {
        // This is a later MainHandler consumer, not a prerequisite of Constants.start or
        // finishBooting. Fail at delivery until the original AppProfiler/CPU kill path lands.
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "AMS checkExcessivePowerUsage MainHandler consumer is unfinished")))
    }
}
const BINDER_HEAVYHITTER_AUTOSAMPLER_TIMEOUT_MSG: i32 = 72;
const BINDER_HEAVY_HITTER_KEYS: [&str; 6] = [
    "binder_heavy_hitter_watcher_enabled",
    "binder_heavy_hitter_watcher_batchsize",
    "binder_heavy_hitter_watcher_threshold",
    "binder_heavy_hitter_auto_sampler_enabled",
    "binder_heavy_hitter_auto_sampler_batchsize",
    "binder_heavy_hitter_auto_sampler_threshold",
];
const SETTINGS_NAMES: [&str; 3] = ["activity_manager_constants",
    "activity_starts_logging_enabled", "foreground_service_starts_logging_enabled"];

/// The six values read from the original application Context's Resources, in Java constructor
/// order, before Constants posts its first Binder watcher configuration update.
#[derive(Clone, Copy)]
pub struct BinderHeavyHitterResourceDefaults {
    /// Resource default for automatic Binder heavy-hitter watcher enablement.
    pub watcher_enabled: bool,
    /// Resource default for the watcher sampling batch size.
    pub watcher_batch_size: i32,
    /// Resource default for the watcher report threshold.
    pub watcher_threshold: f32,
    /// Resource default for the timeout-triggered sampler enablement.
    pub auto_sampler_enabled: bool,
    /// Resource default for the timeout-triggered sampler batch size.
    pub auto_sampler_batch_size: i32,
    /// Resource default for the timeout-triggered sampler report threshold.
    pub auto_sampler_threshold: f32,
}

/// The original Constants fields. The constructor's queued Runnable and later DeviceConfig
/// callbacks share these same live values, rather than capturing a one-time configuration.
pub(crate) struct BinderHeavyHitterState {
    defaults: BinderHeavyHitterResourceDefaults,
    watcher_enabled: AtomicBool,
    watcher_batch_size: AtomicI32,
    watcher_threshold: AtomicU32,
    auto_sampler_enabled: AtomicBool,
    auto_sampler_batch_size: AtomicI32,
    auto_sampler_threshold: AtomicU32,
    handler: Handler,
    process_lock: Arc<parking_lot::ReentrantMutex<()>>,
}

impl BinderHeavyHitterState {
    pub(crate) fn new(defaults: BinderHeavyHitterResourceDefaults,
        handler: Handler, process_lock: Arc<parking_lot::ReentrantMutex<()>>) -> Arc<Self> {
        Arc::new(Self {
            defaults,
            watcher_enabled: AtomicBool::new(defaults.watcher_enabled),
            watcher_batch_size: AtomicI32::new(defaults.watcher_batch_size),
            watcher_threshold: AtomicU32::new(defaults.watcher_threshold.to_bits()),
            auto_sampler_enabled: AtomicBool::new(defaults.auto_sampler_enabled),
            auto_sampler_batch_size: AtomicI32::new(defaults.auto_sampler_batch_size),
            auto_sampler_threshold: AtomicU32::new(defaults.auto_sampler_threshold.to_bits()),
            handler,
            process_lock,
        })
    }

    /// AMS.scheduleUpdateBinderHeavyHitterWatcherConfig: post to the real mHandler and ignore
    /// Handler.post's boolean. The Runnable acquires mProcLock only while selecting the live
    /// config, then calls the shared Binder owner outside that lock.
    pub(crate) fn schedule_update(self: &Arc<Self>) {
        let owner = Arc::clone(self);
        let _posted = HandlerExecutor::new(&self.handler).execute_fallible(move || {
            let selection = {
                let _process = owner.process_lock.lock();
                if owner.watcher_enabled.load(Ordering::Acquire) {
                    owner.handler.remove_messages(BINDER_HEAVYHITTER_AUTOSAMPLER_TIMEOUT_MSG);
                    Some((true,
                        owner.watcher_batch_size.load(Ordering::Acquire),
                        f32::from_bits(owner.watcher_threshold.load(Ordering::Acquire))))
                } else if owner.handler.has_messages(
                    BINDER_HEAVYHITTER_AUTOSAMPLER_TIMEOUT_MSG, None) {
                    Some((owner.auto_sampler_enabled.load(Ordering::Acquire),
                        owner.auto_sampler_batch_size.load(Ordering::Acquire),
                        f32::from_bits(owner.auto_sampler_threshold.load(Ordering::Acquire))))
                } else {
                    None
                }
            };
            if let Some((enabled, batch_size, threshold)) = selection {
                // The original enabled branch requires BinderCallHeavyHitterWatcher and its
                // listener; an active sampler also passes a non-null listener even when
                // auto-sampler-enabled is false. Neither may be replaced with disable(false).
                return Err(CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Unsupported,
                    format!("Binder heavy-hitter listener path unfinished: enabled={enabled}, batch={batch_size}, threshold={threshold}"))));
            }
            native_framework::native_framework_binder_client::disable_heavy_hitter_watcher();
            Ok(())
        });
    }

    /// Original updateBinderHeavyHitterWatcher reads each live DeviceConfig property in order.
    /// Earlier writes survive if a later read fails, and the Handler post occurs only after all
    /// reads return. Preserve the Android 14 source's final assignment to watcher threshold.
    fn update_from_device_config(&self, config: &SystemServerDeviceConfig) -> binder::Result<()> {
        let ns = "activity_manager";
        self.watcher_enabled.store(config.get_boolean(ns, BINDER_HEAVY_HITTER_KEYS[0],
            self.defaults.watcher_enabled)?, Ordering::Release);
        self.watcher_batch_size.store(config.get_int(ns, BINDER_HEAVY_HITTER_KEYS[1],
            self.defaults.watcher_batch_size)?, Ordering::Release);
        self.watcher_threshold.store(config.get_float(ns, BINDER_HEAVY_HITTER_KEYS[2],
            self.defaults.watcher_threshold)?.to_bits(), Ordering::Release);
        self.auto_sampler_enabled.store(config.get_boolean(ns, BINDER_HEAVY_HITTER_KEYS[3],
            self.defaults.auto_sampler_enabled)?, Ordering::Release);
        self.auto_sampler_batch_size.store(config.get_int(ns, BINDER_HEAVY_HITTER_KEYS[4],
            self.defaults.auto_sampler_batch_size)?, Ordering::Release);
        self.watcher_threshold.store(config.get_float(ns, BINDER_HEAVY_HITTER_KEYS[5],
            self.defaults.auto_sampler_threshold)?.to_bits(), Ordering::Release);
        Ok(())
    }
}

pub(crate) type ServiceRestartConfigConsumer = dyn Fn(&ActivityManagerConstantsAuthority,
    &SystemServerDeviceConfig, &str) -> Result<(), CallbackFailure> + Send + Sync;

/// Original DeviceConfig restart-delay mutation applied under the AMS monitor.
pub(crate) enum ServiceRestartConfigChange {
    /// New/old arrays; AOSP's config callback passes them to the rescheduler in that order.
    Delays { new: [i64; 4], old: [i64; 4] },
    /// Previous/current enable gate.
    Enabled { old: bool, new: bool },
}

struct MemoryConfigObserver {
    _listener: Arc<dyn Fn(NativeDeviceConfigProperties) -> Result<(), CallbackFailure> + Send + Sync>,
    _registration: native_device_config_read::NativeDeviceConfigListenerRegistration,
}

struct SettingsObserver {
    // Original resident ContentObserver field. Its generation factory has only
    // inward edges; external Binder/Handler work holds the complete AMS source.
    _observer: Arc<NativeContentObserverTransport>,
}

/// Owner-local projection of the Native-consumed `ActivityManagerConstants` values.
///
/// Values start at AOSP's API-34 defaults. Their original Settings or DeviceConfig
/// observers update this same owner. Reads happen at the point of each effect;
/// callers must not cache the result in the SystemServer host.
pub struct ActivityManagerConstantsAuthority {
    automatic_heap_dump: AutomaticHeapDumpFields,
    enable_wait_for_finish_attach_application: AtomicBool,
    boot_time_temp_allowlist_duration_millis: AtomicI64,
    content_provider_retain_time_millis: AtomicI64,
    max_service_inactivity_millis: AtomicI64,
    pending_intent_warning_threshold: AtomicI32,
    parser: Mutex<Utf8Parser>,
    power_check_interval_millis: AtomicI64,
    // The original mService.mHandler exists before Constants construction.
    // Typed binding keeps that SAME identity/queue; Settings.start is not an
    // attachment/readiness prerequisite for boot or interval rescheduling.
    power_check_handler: TypedHandler<()>,
    // Native diagnostic selection only; not an Android policy/readiness flag.
    // Selected once by the existing core-recovery configuration before boot.
    defer_periodic_power_check_for_core_diagnostic: AtomicBool,
    activity_starts_logging_enabled: AtomicBool,
    foreground_service_starts_logging_enabled: AtomicBool,
    customized_max_cached_processes: i32,
    // The constructor's config_keep_warming_services ArraySet. Membership lives on the same
    // Constants owner; no ProcessList/ActiveServices copy is authoritative.
    keep_warming_services: Vec<Option<native_framework::native_intent::ComponentName>>,
    override_max_cached_processes: AtomicI32,
    cur_max_cached_processes: AtomicI32,
    cur_max_empty_processes: AtomicI32,
    cur_trim_cached_processes: AtomicI32,
    cur_trim_empty_processes: AtomicI32,
    use_modern_trim: AtomicBool,
    oomadj_update_quick: AtomicBool,
    process_kill_timeout_millis: AtomicI64,
    max_empty_time_millis: AtomicI64,
    use_tiered_cached_adj: AtomicBool,
    tiered_cached_adj_decay_time_millis: AtomicI64,
    network_access_timeout_millis: AtomicI64,
    top_to_fgs_grace_duration_millis: AtomicI64,
    top_to_almost_perceptible_grace_duration_millis: AtomicI64,
    service_bind_almost_perceptible_timeout_millis: AtomicI64,
    service_usage_interaction_time_pre_s_millis: AtomicI64,
    service_usage_interaction_time_post_s_millis: AtomicI64,
    usage_stats_interaction_interval_pre_s_millis: AtomicI64,
    usage_stats_interaction_interval_post_s_millis: AtomicI64,
    kill_bg_restricted_cached_idle: AtomicBool,
    kill_bg_restricted_cached_idle_settle_time_millis: AtomicI64,
    background_settle_time_millis: AtomicI64,
    proactive_kills_enabled: AtomicBool,
    low_swap_threshold_percent: AtomicU32,
    no_kill_cached_processes_until_boot_completed: AtomicBool,
    no_kill_cached_processes_post_boot_completed_duration_millis: AtomicI64,
    extra_service_restart_delays: Mutex<[i64; 4]>,
    enable_extra_service_restart_delay: AtomicBool,
    service_restart_config_consumer: Mutex<Option<Arc<ServiceRestartConfigConsumer>>>,
    binder_heavy_hitter: Arc<BinderHeavyHitterState>,
    memory_observers: Mutex<Vec<MemoryConfigObserver>>,
    settings_observer: Mutex<Option<SettingsObserver>>,
    enable_component_alias: AtomicBool,
    component_alias_overrides: Mutex<String>,
}

impl crate::native_activity_manager_runtime::services::ServiceKeepWarmConstants for ActivityManagerConstantsAuthority {
    fn minimum_crash_interval(&self)->i32 {ActivityManagerConstantsAuthority::minimum_crash_interval(self)}
    fn bound_service_max_crash_retry(&self)->i32 {ActivityManagerConstantsAuthority::bound_service_max_crash_retry(self)}
    fn keep_warming_services_contains(&self, service: &native_framework::native_intent::ComponentName) -> bool {
        ActivityManagerConstantsAuthority::keep_warming_services_contains(self, service)
    }
}

impl ActivityManagerConstantsAuthority {
    /// Original MIN_CRASH_INTERVAL class field at the current policy read point.
    pub fn minimum_crash_interval(&self)->i32 { MIN_CRASH_INTERVAL.load(Ordering::SeqCst) }
    /// Original PROCESS_CRASH_COUNT_RESET_INTERVAL class field in milliseconds.
    pub fn process_crash_count_reset_interval(&self)->i64 {
        PROCESS_CRASH_COUNT_RESET_INTERVAL.load(Ordering::SeqCst)
    }
    /// Original PROCESS_CRASH_COUNT_LIMIT class field at the current policy read point.
    pub fn process_crash_count_limit(&self)->i32 { PROCESS_CRASH_COUNT_LIMIT.load(Ordering::SeqCst) }
    /// Original BOUND_SERVICE_MAX_CRASH_RETRY class field shared with ActiveServices.
    pub fn bound_service_max_crash_retry(&self)->i32 { BOUND_SERVICE_MAX_CRASH_RETRY.load(Ordering::SeqCst) }

    /// Same original public ArraySet fields. No private killer-owned duplicate.
    pub fn imperceptible_kill_exempt_packages(&self)->Arc<native_framework::native_array_set::nullable_string::NullableStringSet>{
        self.automatic_heap_dump.imperceptible.packages.clone()
    }
    /// Shares Constants' live process-state exemption ArraySet, including later updates.
    pub fn imperceptible_kill_exempt_proc_states(&self)->Arc<native_framework::native_array_set::IntegerSet>{
        self.automatic_heap_dump.imperceptible.proc_states.clone()
    }
    /// API-34 `DEFAULT_ENABLE_WAIT_FOR_FINISH_ATTACH_APPLICATION` is false.
    pub(crate) fn new(customized_max_cached_processes: i32,
        binder_heavy_hitter: Arc<BinderHeavyHitterState>,
        keep_warming_services: Vec<Option<native_framework::native_intent::ComponentName>>,
        main_handler: &Handler, automatic_heap_dump: AutomaticHeapDumpFields) -> Self {
        let (max_empty, trim_cached, trim_empty) =
            Self::cached_process_thresholds(customized_max_cached_processes);
        Self {
            automatic_heap_dump,
            enable_wait_for_finish_attach_application: AtomicBool::new(false),
            boot_time_temp_allowlist_duration_millis: AtomicI64::new(
                DEFAULT_BOOT_TIME_TEMP_ALLOWLIST_DURATION_MILLIS,
            ),
            content_provider_retain_time_millis: AtomicI64::new(
                DEFAULT_CONTENT_PROVIDER_RETAIN_TIME_MILLIS,
            ),
            max_service_inactivity_millis: AtomicI64::new(30 * 60_000),
            pending_intent_warning_threshold: AtomicI32::new(2_000),
            parser: Mutex::new(Utf8Parser::new(b',')),
            power_check_interval_millis: AtomicI64::new(DEFAULT_POWER_CHECK_INTERVAL_MILLIS),
            power_check_handler: main_handler.typed(Arc::new(ExcessivePowerCheckDispatcher)),
            defer_periodic_power_check_for_core_diagnostic: AtomicBool::new(false),
            activity_starts_logging_enabled: AtomicBool::new(false),
            foreground_service_starts_logging_enabled: AtomicBool::new(false),
            customized_max_cached_processes,
            keep_warming_services,
            override_max_cached_processes: AtomicI32::new(-1),
            cur_max_cached_processes: AtomicI32::new(customized_max_cached_processes),
            cur_max_empty_processes: AtomicI32::new(max_empty),
            cur_trim_cached_processes: AtomicI32::new(trim_cached),
            cur_trim_empty_processes: AtomicI32::new(trim_empty),
            use_modern_trim: AtomicBool::new(true),
            oomadj_update_quick: AtomicBool::new(true),
            process_kill_timeout_millis: AtomicI64::new(10_000),
            max_empty_time_millis: AtomicI64::new(DEFAULT_MAX_EMPTY_TIME_MILLIS),
            use_tiered_cached_adj: AtomicBool::new(false),
            tiered_cached_adj_decay_time_millis: AtomicI64::new(60_000),
            network_access_timeout_millis: AtomicI64::new(200),
            top_to_fgs_grace_duration_millis: AtomicI64::new(15_000),
            top_to_almost_perceptible_grace_duration_millis: AtomicI64::new(15_000),
            service_bind_almost_perceptible_timeout_millis: AtomicI64::new(15_000),
            service_usage_interaction_time_pre_s_millis: AtomicI64::new(1_800_000),
            service_usage_interaction_time_post_s_millis: AtomicI64::new(60_000),
            usage_stats_interaction_interval_pre_s_millis: AtomicI64::new(7_200_000),
            usage_stats_interaction_interval_post_s_millis: AtomicI64::new(600_000),
            kill_bg_restricted_cached_idle: AtomicBool::new(true),
            kill_bg_restricted_cached_idle_settle_time_millis: AtomicI64::new(60_000),
            background_settle_time_millis: AtomicI64::new(60_000),
            proactive_kills_enabled: AtomicBool::new(false),
            low_swap_threshold_percent: AtomicU32::new(0.10_f32.to_bits()),
            no_kill_cached_processes_until_boot_completed: AtomicBool::new(true),
            no_kill_cached_processes_post_boot_completed_duration_millis:
                AtomicI64::new(600_000),
            extra_service_restart_delays: Mutex::new(DEFAULT_EXTRA_SERVICE_RESTART_DELAYS),
            enable_extra_service_restart_delay: AtomicBool::new(true),
            service_restart_config_consumer: Mutex::new(None),
            binder_heavy_hitter,
            memory_observers: Mutex::new(Vec::new()),
            settings_observer: Mutex::new(None),
            enable_component_alias: AtomicBool::new(false),
            component_alias_overrides: Mutex::new(String::new()),
        }
    }

    /// Original constructor-owned ArraySet membership; invalid flattened entries are its
    /// nullable member, not silently dropped during resource parsing.
    pub fn keep_warming_services_contains(&self, component: &native_framework::native_intent::ComponentName)
        -> bool {
        self.keep_warming_services.iter().any(|entry| entry.as_ref() == Some(component))
    }

    /// OomAdjuster.initSettings installs its user-switch receiver only for a nonempty set.
    pub fn has_keep_warming_services(&self) -> bool {
        !self.keep_warming_services.is_empty()
    }

    fn cached_process_thresholds(cur_max_cached: i32) -> (i32, i32, i32) {
        let max_empty = cur_max_cached / 2;
        let raw_max_empty = cur_max_cached.min(MAX_CACHED_PROCESSES) / 2;
        let trim_empty = raw_max_empty / 2;
        let trim_cached = (cur_max_cached.min(MAX_CACHED_PROCESSES) - raw_max_empty) / 3;
        (max_empty, trim_cached, trim_empty)
    }

    /// Original constructor/resource value and later DeviceConfig changes affect the same
    /// ActivityManagerConstants instance retained by ProcessList, OomAdjuster and AppProfiler.
    pub fn cur_max_cached_processes(&self) -> i32 {
        self.cur_max_cached_processes.load(Ordering::Acquire)
    }
    /// The original empty-process kill limit, not the fallback memory-trim threshold.
    pub fn cur_max_empty_processes(&self) -> i32 {
        self.cur_max_empty_processes.load(Ordering::Acquire)
    }
    /// API-34 AppProfiler fallback threshold for cached processes.
    pub fn cur_trim_cached_processes(&self) -> i32 {
        self.cur_trim_cached_processes.load(Ordering::Acquire)
    }
    /// API-34 AppProfiler fallback threshold for empty processes.
    pub fn cur_trim_empty_processes(&self) -> i32 {
        self.cur_trim_empty_processes.load(Ordering::Acquire)
    }
    /// Live original ActivityManagerConstants.use_modern_trim branch selection.
    pub fn use_modern_trim(&self) -> bool {
        self.use_modern_trim.load(Ordering::Acquire)
    }

    /// Original OOMADJ_UPDATE_QUICK, read by each targeted update, not cached in AMS's host.
    pub fn oomadj_update_quick(&self) -> bool {
        self.oomadj_update_quick.load(Ordering::Acquire)
    }

    /// Existing core-recovery diagnostic's explicit deferral of the whole
    /// periodic CPU/phantom-policy launch. Normal construction does not call
    /// this; the original normal H27 receiver remains explicitly unfinished.
    /// No boot, charging, feature, readiness or Android policy field is changed.
    pub fn defer_periodic_power_checks_for_core_diagnostic(&self) {
        self.defer_periodic_power_check_for_core_diagnostic.store(true, Ordering::Release);
        log::warn!("core recovery diagnostic explicitly defers periodic AMS CPU/phantom power checks; normal H27 consumer is unfinished");
    }

    /// Uses AMS's original MainHandler message 27 and current interval. The
    /// one diagnostic selection covers BOTH boot and Settings rescheduling;
    /// it does not turn an actually delivered H27 into a successful callback.
    /// A quit queue's false send is ignored, but owned CF is never stringified.
    pub(crate) fn schedule_excessive_power_check(&self) -> Result<(), CallbackFailure> {
        if self.defer_periodic_power_check_for_core_diagnostic.load(Ordering::Acquire) {
            return Ok(());
        }
        let delay = self.power_check_interval_millis.load(Ordering::Acquire).max(0) as u64;
        match self.power_check_handler.send_delayed((), delay,
            MessageOptions { what: CHECK_EXCESSIVE_POWER_USE_MSG, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    /// Live Settings.Global activity-start logging flag after Constants.start's suffix read.
    pub fn activity_starts_logging_enabled(&self) -> bool {
        self.activity_starts_logging_enabled.load(Ordering::Acquire)
    }

    /// Live Settings.Global foreground-service start logging flag.
    pub fn foreground_service_starts_logging_enabled(&self) -> bool {
        self.foreground_service_starts_logging_enabled.load(Ordering::Acquire)
    }

    /// Original mEnableExtraServiceRestartDelayOnMemPressure under the AMS monitor.
    pub fn enable_extra_service_restart_delay(&self) -> bool {
        self.enable_extra_service_restart_delay.load(Ordering::Acquire)
    }

    /// Original four memory-factor delays, including live DeviceConfig updates.
    pub fn extra_service_restart_delays(&self) -> [i64; 4] {
        *self.extra_service_restart_delays.lock()
            .unwrap_or_else(|error| error.into_inner())
    }

    /// Installs the single ActiveServices callback before Constants.start registers its listener.
    pub(crate) fn attach_service_restart_config_consumer(&self,
        consumer: Arc<ServiceRestartConfigConsumer>) -> Result<(), String> {
        let mut slot = self.service_restart_config_consumer.lock()
            .unwrap_or_else(|error| error.into_inner());
        if slot.is_some() { return Err("AMS service-restart config consumer already attached".into()); }
        *slot = Some(consumer);
        Ok(())
    }

    /// Called only with the same AMS monitor held by the ActiveServices callback. DeviceConfig
    /// is read at the original callback point, not from a stale delivered Properties snapshot.
    pub(crate) fn update_service_restart_property_locked(&self, config: &SystemServerDeviceConfig,
        key: &str) -> Result<Option<ServiceRestartConfigChange>, String> {
        match key {
            KEY_EXTRA_SERVICE_RESTART_DELAY => {
                let raw = config.get_string("activity_manager", key)
                    .map_err(|error| error.to_string())?;
                let next = raw.as_deref().filter(|value| !value.is_empty())
                    .and_then(|value| {
                        let mut pieces = value.split(',').collect::<Vec<_>>();
                        while pieces.last() == Some(&"") { pieces.pop(); }
                        if pieces.len() != 4 { return None; }
                        let parsed = pieces.into_iter().map(|piece| {
                            native_decimal_parse::i64_from_utf16(
                                &piece.to_utf16_vec())
                        }).collect::<Option<Vec<_>>>()?;
                        Some([parsed[0], parsed[1], parsed[2], parsed[3]])
                    }).unwrap_or(DEFAULT_EXTRA_SERVICE_RESTART_DELAYS);
                let mut delays = self.extra_service_restart_delays.lock()
                    .unwrap_or_else(|error| error.into_inner());
                let old = *delays;
                *delays = next;
                Ok(Some(ServiceRestartConfigChange::Delays { new: next, old }))
            }
            KEY_ENABLE_EXTRA_SERVICE_RESTART_DELAY => {
                let next = config.get_boolean("activity_manager", key, true)
                    .map_err(|error| error.to_string())?;
                let old = self.enable_extra_service_restart_delay.swap(next, Ordering::AcqRel);
                if old == next { return Ok(None); }
                Ok(Some(ServiceRestartConfigChange::Enabled { old, new: next }))
            }
            _ => Ok(None),
        }
    }

    fn update_max_cached_processes(&self, config: &SystemServerDeviceConfig)
        -> binder::Result<()> {
        // DeviceConfig.getProperty is read afresh, even if the listener supplied a snapshot.
        let property = config.get_string("activity_manager", KEY_MAX_CACHED_PROCESSES)?;
        let override_value = self.override_max_cached_processes.load(Ordering::Acquire);
        let cur_max = if override_value >= 0 {
            override_value
        } else if let Some(value) = property.filter(|value| !value.is_empty()) {
            match native_decimal_parse::i32_from_utf16(&value.to_utf16_vec()) {
                Some(parsed) => parsed,
                None => {
                    native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM,
                        "ActivityManagerConstants",
                        &format!("Unable to parse flag for max_cached_processes: {value}"));
                    self.customized_max_cached_processes
                }
            }
        } else {
            self.customized_max_cached_processes
        };
        let (max_empty, trim_cached, trim_empty) = Self::cached_process_thresholds(cur_max);
        self.cur_max_cached_processes.store(cur_max, Ordering::Release);
        self.cur_max_empty_processes.store(max_empty, Ordering::Release);
        self.cur_trim_empty_processes.store(trim_empty, Ordering::Release);
        self.cur_trim_cached_processes.store(trim_cached, Ordering::Release);
        Ok(())
    }

    fn update_use_modern_trim(&self, config: &SystemServerDeviceConfig)
        -> binder::Result<()> {
        let modern = config.get_boolean("activity_manager", KEY_USE_MODERN_TRIM, true)?;
        self.use_modern_trim.store(modern, Ordering::Release);
        Ok(())
    }

    fn update_process_kill_timeout(&self, config: &SystemServerDeviceConfig) -> binder::Result<()> {
        self.process_kill_timeout_millis.store(config.get_long("activity_manager",
            "process_kill_timeout", 10_000)?, Ordering::Release);
        Ok(())
    }

    fn update_oomadj_update_policy(&self, config: &SystemServerDeviceConfig)
        -> binder::Result<()> {
        let policy = config.get_int("activity_manager", KEY_OOMADJ_UPDATE_POLICY, 1)?;
        self.oomadj_update_quick.store(policy == 1, Ordering::Release);
        Ok(())
    }

    fn update_max_empty_time_millis(&self, config: &SystemServerDeviceConfig)
        -> binder::Result<()> {
        self.max_empty_time_millis.store(config.get_long("activity_manager",
            KEY_MAX_EMPTY_TIME_MILLIS, DEFAULT_MAX_EMPTY_TIME_MILLIS)?, Ordering::Release);
        Ok(())
    }

    fn update_use_tiered_cached_adj(&self, config: &SystemServerDeviceConfig)
        -> binder::Result<()> {
        self.use_tiered_cached_adj.store(config.get_boolean("activity_manager",
            KEY_USE_TIERED_CACHED_ADJ, false)?, Ordering::Release);
        self.tiered_cached_adj_decay_time_millis.store(config.get_long("activity_manager",
            KEY_TIERED_CACHED_ADJ_DECAY_TIME, 60_000)?, Ordering::Release);
        Ok(())
    }

    fn update_network_access_timeout(&self, config: &SystemServerDeviceConfig)
        -> binder::Result<()> {
        self.network_access_timeout_millis.store(config.get_long("activity_manager",
            KEY_NETWORK_ACCESS_TIMEOUT_MS, 200)?, Ordering::Release);
        Ok(())
    }

    fn update_top_to_fgs_grace_duration(&self, config: &SystemServerDeviceConfig)
        -> binder::Result<()> {
        self.top_to_fgs_grace_duration_millis.store(config.get_long("activity_manager",
            KEY_TOP_TO_FGS_GRACE_DURATION, 15_000)?, Ordering::SeqCst);
        Ok(())
    }

    fn update_service_bind_almost_perceptible_timeout(&self, config: &SystemServerDeviceConfig)
        -> binder::Result<()> {
        self.service_bind_almost_perceptible_timeout_millis.store(config.get_long(
            "activity_manager", KEY_SERVICE_BIND_ALMOST_PERCEPTIBLE_TIMEOUT_MS, 15_000)?,
            Ordering::SeqCst);
        Ok(())
    }

    fn update_max_previous_time(&self, config: &SystemServerDeviceConfig)
        -> binder::Result<()> {
        MAX_PREVIOUS_TIME_MILLIS.store(config.get_long("activity_manager",
            KEY_MAX_PREVIOUS_TIME, 60_000)?, Ordering::SeqCst);
        Ok(())
    }

    fn update_kill_bg_restricted_cached_idle(&self, config: &SystemServerDeviceConfig)
        -> binder::Result<()> {
        self.kill_bg_restricted_cached_idle.store(config.get_boolean("activity_manager",
            KEY_KILL_BG_RESTRICTED_CACHED_IDLE, true)?, Ordering::Release);
        Ok(())
    }

    fn update_proactive_kills_enabled(&self, config: &SystemServerDeviceConfig)
        -> binder::Result<()> {
        self.proactive_kills_enabled.store(config.get_boolean("activity_manager",
            KEY_PROACTIVE_KILLS_ENABLED, false)?, Ordering::Release);
        Ok(())
    }

    fn update_low_swap_threshold_percent(&self, config: &SystemServerDeviceConfig)
        -> binder::Result<()> {
        self.low_swap_threshold_percent.store(config.get_float("activity_manager",
            KEY_LOW_SWAP_THRESHOLD_PERCENT, 0.10)?.to_bits(), Ordering::Release);
        Ok(())
    }

    fn update_no_kill_until_boot_completed(&self, config: &SystemServerDeviceConfig)
        -> binder::Result<()> {
        self.no_kill_cached_processes_until_boot_completed.store(config.get_boolean(
            "activity_manager", KEY_NO_KILL_CACHED_PROCESSES_UNTIL_BOOT_COMPLETED, true)?,
            Ordering::Release);
        Ok(())
    }

    fn update_no_kill_post_boot_duration(&self, config: &SystemServerDeviceConfig)
        -> binder::Result<()> {
        self.no_kill_cached_processes_post_boot_completed_duration_millis.store(
            config.get_long("activity_manager",
                KEY_NO_KILL_CACHED_PROCESSES_POST_BOOT_COMPLETED_DURATION_MILLIS, 600_000)?,
            Ordering::Release);
        Ok(())
    }

    fn refresh_settings_constants(&self, settings: &NativeActivityManagerSettingsClient,
        state: &SharedActivityManagerState) -> Result<(), CallbackFailure> {
        // Settings.Global.getString is outside synchronized(mService) in the original.
        let raw = settings.constants_raw()?;
        let _ams = state.lock_owner();
        let parser = self.parser.lock().unwrap_or_else(|error| error.into_inner());
        if let Err(error) = parser.set_string(raw.as_deref()) {
            if !native_throwable_sdk::has_catch_membership(&error,
                native_throwable_sdk::CatchMembership::IllegalArgument) {
                return Err(error);
            }
            let Some(readout) = native_throwable_sdk::borrowed_readout(&error) else {
                return Err(error);
            };
            unsafe { native_framework::native_log_output::write_exception_utf16(
                native_framework::native_log_output::SYSTEM, 6,
                &"ActivityManagerConstants".to_utf16_vec(),
                &"Bad activity manager config settings".to_utf16_vec(), readout) }
                .map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)?;
        }
        let previous = self.power_check_interval_millis.load(Ordering::Acquire);
        // Preserve the order of every currently represented original assignment.
        // In particular a later getter failure retains every earlier field commit;
        // getInt/Long may fail outside their NumberFormat catch (e.g. constructor OOME).
        self.background_settle_time_millis.store(
            parser.get_long("background_settle_time", 60_000)?, Ordering::Release);
        self.content_provider_retain_time_millis.store(parser.get_long(
            "content_provider_retain_time", DEFAULT_CONTENT_PROVIDER_RETAIN_TIME_MILLIS)?, Ordering::Release);
        let power = parser.get_long("power_check_interval", DEFAULT_POWER_CHECK_INTERVAL_MILLIS)?;
        self.power_check_interval_millis.store(power, Ordering::Release);
        self.service_usage_interaction_time_pre_s_millis.store(
            parser.get_long("service_usage_interaction_time", 1_800_000)?, Ordering::Release);
        self.service_usage_interaction_time_post_s_millis.store(
            parser.get_long("service_usage_interaction_time_post_s", 60_000)?, Ordering::Release);
        self.usage_stats_interaction_interval_pre_s_millis.store(
            parser.get_long("usage_stats_interaction_interval", 7_200_000)?, Ordering::Release);
        self.usage_stats_interaction_interval_post_s_millis.store(
            parser.get_long("usage_stats_interaction_interval_post_s", 600_000)?, Ordering::Release);
        self.max_service_inactivity_millis.store(
            parser.get_long("service_max_inactivity", 30 * 60_000)?, Ordering::Release);
        BOUND_SERVICE_MAX_CRASH_RETRY.store(
            parser.get_int("service_crash_max_retry", 16)?, Ordering::SeqCst);
        self.top_to_almost_perceptible_grace_duration_millis.store(parser.get_duration_millis(
            "top_to_almost_perceptible_grace_duration", 15_000)?, Ordering::Release);
        MIN_CRASH_INTERVAL.store(parser.get_int("min_crash_interval", 120_000)?, Ordering::SeqCst);
        self.pending_intent_warning_threshold.store(
            parser.get_int("pendingintent_warning_threshold", 2_000)?, Ordering::Release);
        PROCESS_CRASH_COUNT_RESET_INTERVAL.store(i64::from(parser.get_int(
            "process_crash_count_reset_interval", 43_200_000)?), Ordering::SeqCst);
        PROCESS_CRASH_COUNT_LIMIT.store(
            parser.get_int("process_crash_count_limit", 12)?, Ordering::SeqCst);
        drop(parser);
        if previous != power {
            self.power_check_handler.handler().remove_messages(CHECK_EXCESSIVE_POWER_USE_MSG);
            self.schedule_excessive_power_check()?;
        }
        Ok(())
    }

    fn refresh_logging_setting(&self, settings: &NativeActivityManagerSettingsClient,
        name: &str) -> Result<(), CallbackFailure> {
        let enabled = settings.constants_global_int(name, 1)? == 1;
        match name {
            "activity_starts_logging_enabled" =>
                self.activity_starts_logging_enabled.store(enabled, Ordering::Release),
            "foreground_service_starts_logging_enabled" =>
                self.foreground_service_starts_logging_enabled.store(enabled, Ordering::Release),
            _ => return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidInput,
                format!("unknown ActivityManagerConstants logging setting: {name}")))),
        }
        Ok(())
    }

    /// Original Constants.start Settings prefix: one ContentObserver Binder, three mandatory
    /// Global URIs and the fourth only under the actual Build/resource heap-dump gate. Each
    /// successful registration remains installed if a later registration or read fails.
    pub(crate) fn start_settings_prefix(self: &Arc<Self>,
        settings: NativeActivityManagerSettingsClient,
        service: Arc<dyn ContentObserverServiceEndpoint>,
        state: SharedActivityManagerState, handler: &Handler,
        target_sdk: i32) -> Result<(), CallbackFailure> {
        let owner = Arc::downgrade(self);
        let callback_settings = settings.clone();
        let callback_state = state.clone();
        let inward:Arc<native_framework::native_content_runtime::FallibleContentObserverCallback>=
            Arc::new(move |change: ContentObserverChange| {
                let owner = owner.upgrade().ok_or_else(|| CallbackFailure::new(
                    std::io::Error::new(std::io::ErrorKind::Other,
                        "ActivityManagerConstants released with pending Settings callback")))?;
                for uri in change.uris {
                    match uri.encoded() {
                        "content://settings/global/activity_manager_constants" => owner
                            .refresh_settings_constants(&callback_settings, &callback_state)?,
                        "content://settings/global/activity_starts_logging_enabled" => owner
                            .refresh_logging_setting(&callback_settings,
                                "activity_starts_logging_enabled")?,
                        "content://settings/global/foreground_service_starts_logging_enabled" => owner
                            .refresh_logging_setting(&callback_settings,
                                "foreground_service_starts_logging_enabled")?,
                        "content://settings/global/enable_automatic_system_server_heap_dumps" =>
                            return Err(CallbackFailure::new(std::io::Error::new(
                                std::io::ErrorKind::Unsupported,
                                "automatic system_server heap-dump limit is unfinished"))),
                        _ => {}, // Original onChange ignores unrelated/nonmatching URI values.
                    }
                }
                Ok(())
            });
        let factory=Arc::new(move||{
            let callback=inward.clone();
            let outward:Arc<native_framework::native_content_runtime::FallibleContentObserverCallback>=Arc::new(move|change|
                callback(change));
            Ok(outward)
        });
        let observer=NativeContentObserverTransport::new_fallible_handler_rooted(
            allocate_content_observer_id(),HandlerExecutor::new(handler),factory)
            .map_err(|error|error.into_callback_failure())?;
        {
            let mut slot = self.settings_observer.lock()
                .unwrap_or_else(|error| error.into_inner());
            if slot.is_some() {
                return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                    "ActivityManagerConstants Settings observer already started")));
            }
            *slot = Some(SettingsObserver { _observer: observer.clone() });
        }
        for name in SETTINGS_NAMES.iter().copied().chain(
            self.automatic_heap_dump.enabled.then_some(
                "enable_automatic_system_server_heap_dumps")) {
            settings.register_constants_observer(service.clone(),observer.clone(),name,target_sdk)?;
        }
        self.refresh_settings_constants(&settings, &state)?;
        if self.automatic_heap_dump.enabled {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "automatic system_server heap-dump limit is unfinished")));
        }
        Ok(())
    }

    /// Original Constants.start suffix, after both DeviceConfig listener replays.
    pub(crate) fn start_settings_suffix(&self,
        settings: &NativeActivityManagerSettingsClient) -> Result<(), CallbackFailure> {
        self.refresh_logging_setting(settings, "activity_starts_logging_enabled")?;
        self.refresh_logging_setting(settings, "foreground_service_starts_logging_enabled")
    }

    /// The memory subset of ActivityManagerConstants.start: register the original ActivityThread
    /// main-executor listener, replay the namespace, then refresh max-cached even when its key
    /// was absent. `ActivityManagerComponentOwner::start_constants` enforces the Settings prefix.
    pub(crate) fn start_memory_properties(self: &Arc<Self>, config: &SystemServerDeviceConfig,
        main: &Handler)
        -> Result<Arc<native_device_config_read::HandlerListener>, CallbackFailure> {
        let owner = Arc::downgrade(self);
        let config_for_callback = config.clone();
        let listener: Arc<dyn Fn(NativeDeviceConfigProperties)
            -> Result<(), CallbackFailure> + Send + Sync> = Arc::new(move |properties| {
            let owner = owner.upgrade().ok_or_else(|| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other,
                    "ActivityManagerConstants was released with a queued DeviceConfig callback")))?;
            for key in properties.properties.keys() {
                if key == KEY_USE_MODERN_TRIM {
                    owner.update_use_modern_trim(&config_for_callback)
                        .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
                } else if key == "process_kill_timeout" {
                    owner.update_process_kill_timeout(&config_for_callback)
                        .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
                } else if key == KEY_OOMADJ_UPDATE_POLICY {
                    owner.update_oomadj_update_policy(&config_for_callback)
                        .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
                } else if key == KEY_MAX_EMPTY_TIME_MILLIS {
                    owner.update_max_empty_time_millis(&config_for_callback)
                        .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
                } else if key == KEY_USE_TIERED_CACHED_ADJ || key == KEY_TIERED_CACHED_ADJ_DECAY_TIME {
                    owner.update_use_tiered_cached_adj(&config_for_callback)
                        .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
                } else if key == KEY_NETWORK_ACCESS_TIMEOUT_MS {
                    owner.update_network_access_timeout(&config_for_callback)
                        .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
                } else if key == KEY_TOP_TO_FGS_GRACE_DURATION {
                    owner.update_top_to_fgs_grace_duration(&config_for_callback)
                        .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
                } else if key == KEY_MAX_PREVIOUS_TIME {
                    owner.update_max_previous_time(&config_for_callback)
                        .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
                } else if key == KEY_SERVICE_BIND_ALMOST_PERCEPTIBLE_TIMEOUT_MS {
                    owner.update_service_bind_almost_perceptible_timeout(&config_for_callback)
                        .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
                } else if key == KEY_KILL_BG_RESTRICTED_CACHED_IDLE {
                    owner.update_kill_bg_restricted_cached_idle(&config_for_callback)
                        .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
                } else if key == KEY_PROACTIVE_KILLS_ENABLED {
                    owner.update_proactive_kills_enabled(&config_for_callback)
                        .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
                } else if key == KEY_LOW_SWAP_THRESHOLD_PERCENT {
                    owner.update_low_swap_threshold_percent(&config_for_callback)
                        .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
                } else if key == KEY_NO_KILL_CACHED_PROCESSES_UNTIL_BOOT_COMPLETED {
                    owner.update_no_kill_until_boot_completed(&config_for_callback)
                        .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
                } else if key == KEY_NO_KILL_CACHED_PROCESSES_POST_BOOT_COMPLETED_DURATION_MILLIS {
                    owner.update_no_kill_post_boot_duration(&config_for_callback)
                        .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
                } else if key == KEY_MAX_CACHED_PROCESSES {
                    owner.update_max_cached_processes(&config_for_callback)
                        .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
                } else if key == KEY_EXTRA_SERVICE_RESTART_DELAY
                    || key == KEY_ENABLE_EXTRA_SERVICE_RESTART_DELAY {
                    let consumer = owner.service_restart_config_consumer.lock()
                        .unwrap_or_else(|error| error.into_inner()).clone()
                        .ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                            std::io::ErrorKind::Unsupported,
                            "AMS ActiveServices restart config consumer missing")))?;
                    consumer(owner.as_ref(), &config_for_callback, key)?;
                } else if BINDER_HEAVY_HITTER_KEYS.contains(&key.as_str()) {
                    owner.binder_heavy_hitter.update_from_device_config(&config_for_callback)
                        .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
                    owner.binder_heavy_hitter.schedule_update();
                }
            }
            Ok(())
        });
        let outward=self.outward_listener(listener.clone());
        let registration = config.register_handler_namespace_listener_with_outward("activity_manager",
            HandlerExecutor::new(main), listener.clone(),outward.clone())
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        self.memory_observers.lock().unwrap_or_else(|error| error.into_inner())
            .push(MemoryConfigObserver { _listener: listener, _registration:registration });
        Ok(outward)
    }

    /// Original ComponentAlias DeviceConfig registration/replay, before final Settings reads.
    pub(crate) fn start_component_alias_properties(self: &Arc<Self>,
        config: &SystemServerDeviceConfig, main: &Handler,
        resolver: &Arc<super::owner::component_alias::ComponentAliasResolver>)
        -> Result<Arc<native_device_config_read::HandlerListener>, CallbackFailure> {
        let owner = Arc::downgrade(self);
        let resolver_for_callback = Arc::clone(resolver);
        let config_for_callback = config.clone();
        let listener: Arc<dyn Fn(NativeDeviceConfigProperties)
            -> Result<(), CallbackFailure> + Send + Sync> = Arc::new(move |properties| {
            let owner = owner.upgrade().ok_or_else(|| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other,
                    "ActivityManagerConstants component alias callback lost its owner")))?;
            for key in properties.properties.keys() {
                if key == "enable_experimental_component_alias" || key == "component_alias_overrides" {
                    owner.update_component_aliases(&config_for_callback, &resolver_for_callback)?;
                }
            }
            Ok(())
        });
        let outward=self.outward_listener(listener.clone());
        let registration = config.register_handler_namespace_listener_with_outward(
            "activity_manager_component_alias", HandlerExecutor::new(main), listener.clone(),outward.clone())
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        self.memory_observers.lock().unwrap_or_else(|error| error.into_inner())
            .push(MemoryConfigObserver { _listener: listener, _registration:registration });
        Ok(outward)
    }

    fn outward_listener(self:&Arc<Self>,
        callback:Arc<native_device_config_read::HandlerListener>)->Arc<native_device_config_read::HandlerListener>{
        
        Arc::new(move|properties|callback(properties))
    }

    fn update_component_aliases(&self, config: &SystemServerDeviceConfig,
        resolver: &super::owner::component_alias::ComponentAliasResolver)
        -> Result<(), CallbackFailure> {
        let enabled = config.get_boolean("activity_manager_component_alias",
            "enable_experimental_component_alias", false)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        self.enable_component_alias.store(enabled, Ordering::Release);
        let overrides = config.get_string("activity_manager_component_alias",
            "component_alias_overrides")
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?
            .unwrap_or_default();
        *self.component_alias_overrides.lock().unwrap_or_else(|error| error.into_inner()) =
            overrides.clone();
        resolver.update(enabled, overrides);
        Ok(())
    }

    pub(crate) fn component_alias_enabled_by_config(&self) -> bool {
        self.enable_component_alias.load(Ordering::Acquire)
    }
    pub(crate) fn component_alias_overrides(&self) -> String {
        self.component_alias_overrides.lock().unwrap_or_else(|error| error.into_inner()).clone()
    }

    /// Applies the value delivered by the `activity_manager` DeviceConfig listener.
    pub fn update_enable_wait_for_finish_attach_application(&self, enabled: bool) {
        self.enable_wait_for_finish_attach_application
            .store(enabled, Ordering::Release);
    }

    /// Applies the original signed Java long without clamping. Negative values are retained;
    /// each BroadcastOptions setter, not Constants, decides whether an allowlist is active.
    /// The real ContentProviderHelper.installSystemProviders -> Constants.start DeviceConfig
    /// listener is still required; a default value is not evidence of that lifecycle edge.
    pub fn update_boot_time_temp_allowlist_duration_millis(&self, duration_millis: i64) {
        self.boot_time_temp_allowlist_duration_millis
            .store(duration_millis, Ordering::Release);
    }

    /// Live `ActivityManagerInternal.getBootTimeTempAllowListDuration()` value.
    pub fn boot_time_temp_allowlist_duration_millis(&self) -> i64 {
        self.boot_time_temp_allowlist_duration_millis
            .load(Ordering::Acquire)
    }

    /// Applies the signed `activity_manager_constants/content_provider_retain_time` setting.
    pub fn update_content_provider_retain_time_millis(&self, duration_millis: i64) {
        self.content_provider_retain_time_millis
            .store(duration_millis, Ordering::Release);
    }

    /// Live API-34 `ActivityManagerConstants.CONTENT_PROVIDER_RETAIN_TIME` value.
    pub fn content_provider_retain_time_millis(&self) -> i64 {
        self.content_provider_retain_time_millis
            .load(Ordering::Acquire)
    }

    /// Settings' activity_manager_constants parser supplies this signed int (not DeviceConfig).
    /// Observer registration and the rest of updateConstants remain a separate lifecycle path.
    pub fn update_pending_intent_warning_threshold(&self, threshold: i32) {
        self.pending_intent_warning_threshold.store(threshold, Ordering::Release);
    }
}

impl crate::native_activity_manager_runtime::pending_intent::PendingIntentConstants
    for ActivityManagerConstantsAuthority
{
    fn pending_intent_warning_threshold(&self) -> i32 {
        self.pending_intent_warning_threshold.load(Ordering::Acquire)
    }
}

impl ActivityManagerAttachPolicy for ActivityManagerConstantsAuthority {
    fn wait_for_finish_attach_application(&self) -> bool {
        self.enable_wait_for_finish_attach_application
            .load(Ordering::Acquire)
    }
}

impl OomAdjusterContentProviderPolicySource for ActivityManagerConstantsAuthority {
    fn content_provider_retain_time_millis(&self) -> i64 {
        ActivityManagerConstantsAuthority::content_provider_retain_time_millis(self)
    }
    fn cur_max_cached_processes(&self) -> i32 {
        ActivityManagerConstantsAuthority::cur_max_cached_processes(self)
    }
    fn cur_max_empty_processes(&self) -> i32 {
        ActivityManagerConstantsAuthority::cur_max_empty_processes(self)
    }
    fn cur_trim_empty_processes(&self) -> i32 {
        ActivityManagerConstantsAuthority::cur_trim_empty_processes(self)
    }
    fn cur_trim_cached_processes(&self) -> i32 {
        ActivityManagerConstantsAuthority::cur_trim_cached_processes(self)
    }
    fn use_modern_trim(&self) -> bool {
        ActivityManagerConstantsAuthority::use_modern_trim(self)
    }
    fn oomadj_update_quick(&self) -> bool {
        ActivityManagerConstantsAuthority::oomadj_update_quick(self)
    }
    fn max_empty_time_millis(&self) -> i64 {
        self.max_empty_time_millis.load(Ordering::Acquire)
    }
    fn use_tiered_cached_adj(&self) -> bool {
        self.use_tiered_cached_adj.load(Ordering::Acquire)
    }
    fn tiered_cached_adj_decay_time_millis(&self) -> i64 {
        self.tiered_cached_adj_decay_time_millis.load(Ordering::Acquire)
    }
    fn network_access_timeout_millis(&self) -> i64 {
        self.network_access_timeout_millis.load(Ordering::Acquire)
    }
    fn top_to_fgs_grace_duration_millis(&self) -> i64 {
        self.top_to_fgs_grace_duration_millis.load(Ordering::SeqCst)
    }
    fn top_to_almost_perceptible_grace_duration_millis(&self) -> i64 {
        self.top_to_almost_perceptible_grace_duration_millis.load(Ordering::Acquire)
    }
    fn service_bind_almost_perceptible_timeout_millis(&self) -> i64 {
        self.service_bind_almost_perceptible_timeout_millis.load(Ordering::SeqCst)
    }
    fn max_previous_time_millis(&self) -> i64 {
        MAX_PREVIOUS_TIME_MILLIS.load(Ordering::SeqCst)
    }
    fn max_service_inactivity_millis(&self) -> i64 {
        self.max_service_inactivity_millis.load(Ordering::Acquire)
    }
    fn service_usage_interaction_time_millis(&self, post_s: bool) -> i64 {
        if post_s { self.service_usage_interaction_time_post_s_millis.load(Ordering::Acquire) }
        else { self.service_usage_interaction_time_pre_s_millis.load(Ordering::Acquire) }
    }
    fn usage_stats_interaction_interval_millis(&self, post_s: bool) -> i64 {
        if post_s { self.usage_stats_interaction_interval_post_s_millis.load(Ordering::Acquire) }
        else { self.usage_stats_interaction_interval_pre_s_millis.load(Ordering::Acquire) }
    }
    fn no_kill_cached_processes_until_boot_completed(&self) -> bool {
        self.no_kill_cached_processes_until_boot_completed.load(Ordering::Acquire)
    }
    fn no_kill_cached_processes_post_boot_completed_duration_millis(&self) -> i64 {
        self.no_kill_cached_processes_post_boot_completed_duration_millis.load(Ordering::Acquire)
    }
    fn kill_bg_restricted_cached_idle(&self) -> bool {
        self.kill_bg_restricted_cached_idle.load(Ordering::Acquire)
    }
    fn kill_bg_restricted_cached_idle_settle_time_millis(&self) -> i64 {
        self.kill_bg_restricted_cached_idle_settle_time_millis.load(Ordering::Acquire)
    }
    fn background_settle_time_millis(&self) -> i64 {
        self.background_settle_time_millis.load(Ordering::Acquire)
    }
    fn proactive_kills_enabled(&self) -> bool {
        self.proactive_kills_enabled.load(Ordering::Acquire)
    }
    fn low_swap_threshold_percent(&self) -> f32 {
        f32::from_bits(self.low_swap_threshold_percent.load(Ordering::Acquire))
    }
}

impl crate::native_activity_manager_runtime::process::ProcessKillTimeoutSource for ActivityManagerConstantsAuthority {
    fn process_kill_timeout_millis(&self) -> i64 {
        self.process_kill_timeout_millis.load(Ordering::Acquire)
    }
}
