// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original BinderCallsStatsService Lifecycle, authorization, Settings and Internal publication.

use native_framework::native_binder_calls_stats::{
    BinderCallsStats, CallStatsObserver, WorkSourceProvider,
    ENABLED_DEFAULT, DETAILED_TRACKING_DEFAULT, PERIODIC_SAMPLING_INTERVAL_DEFAULT,
    TRACK_SCREEN_INTERACTIVE_DEFAULT, TRACK_DIRECT_CALLING_UID_DEFAULT,
    IGNORE_BATTERY_STATUS_DEFAULT, COLLECT_LATENCY_DATA_DEFAULT,
    MAX_BINDER_CALL_STATS_COUNT_DEFAULT, SHARDING_MODULO_DEFAULT,
    LATENCY_SAMPLING_INTERVAL_DEFAULT, LATENCY_SHARDING_MODULO_DEFAULT,
    LATENCY_PUSH_INTERVAL_MINUTES_DEFAULT, LATENCY_BUCKET_COUNT_DEFAULT,
    LATENCY_FIRST_BUCKET_SIZE_DEFAULT, LATENCY_BUCKET_SCALE_FACTOR_DEFAULT,
};
use native_framework::native_binder_process::BinderProcess;
use native_framework::native_cached_device_state::CachedDeviceStateReadonly;
use native_framework::native_handler_runtime::{Handler, Looper};
use native_framework::native_local_services::{add_typed_service, DuplicateService};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard};

const TAG: &str = "BinderCallsStats";
const UNSET_WORK_SOURCE_UID: i32 = -1;
const PER_USER_RANGE: i32 = 100_000;

const INTERNAL_SERVICE: &str = "com.android.server.BinderCallsStatsService$Internal";

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn log_error(message: impl AsRef<str>) {
    native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, TAG, message.as_ref());
}

fn app_id(uid: i32) -> i32 {
    uid.rem_euclid(PER_USER_RANGE)
}

fn property_get_boolean(value: &str, fallback: bool) -> bool {
    if value.eq_ignore_ascii_case("1") || value.eq_ignore_ascii_case("y") ||
        value.eq_ignore_ascii_case("yes") || value.eq_ignore_ascii_case("true") ||
        value.eq_ignore_ascii_case("on") {
        true
    } else if value.eq_ignore_ascii_case("0") || value.eq_ignore_ascii_case("n") ||
        value.eq_ignore_ascii_case("no") || value.eq_ignore_ascii_case("false") ||
        value.eq_ignore_ascii_case("off") {
        false
    } else {
        fallback
    }
}

fn parse_bool(value: Option<&str>, fallback: bool) -> bool {
    value.map_or(false, |value| value.eq_ignore_ascii_case("true")) ||
        (value.is_none() && fallback)
}

fn parse_i32(value: Option<&str>, fallback: i32) -> i32 {
    value.and_then(|value| value.parse::<i32>().ok()).unwrap_or(fallback)
}

fn parse_f32(value: Option<&str>, fallback: f32) -> f32 {
    value.and_then(|value| value.parse::<f32>().ok()).unwrap_or(fallback)
}

fn parse_key_value_list(value: &str) -> Result<BTreeMap<String, String>, String> {
    let mut values = BTreeMap::new();
    // TextUtils.SimpleStringSplitter has no element for an empty input or a trailing delimiter.
    // Do not use str::split here: it manufactures a trailing empty pair and would turn the Java
    // parser's ordinary empty Settings.Global value into a malformed-settings error.
    let mut start = 0;
    while start < value.len() {
        let end = value[start..]
            .find(',')
            .map(|offset| start + offset)
            .unwrap_or(value.len());
        let item = &value[start..end];
        let Some((key, value)) = item.split_once('=') else {
            return Err(format!("missing '=' in {item:?}"));
        };
        let key = key.trim();
        if key.is_empty() {
            return Err("empty settings key".to_owned());
        }
        values.insert(key.to_owned(), value.trim().to_owned());
        // `end == len` is the final Java splitter element.  Otherwise skip exactly the ASCII
        // comma, preserving empty middle elements as malformed pairs.
        start = end.saturating_add(1);
    }
    Ok(values)
}

struct AuthorizationState {
    trusted_app_ids: BTreeSet<i32>,
    trustlist_ready: bool,
}

struct AuthorizedWorkSourceProvider {
    state: Mutex<AuthorizationState>,
}

impl AuthorizedWorkSourceProvider {
    fn new() -> Arc<Self> {
        Arc::new(Self { state: Mutex::new(AuthorizationState {
            trusted_app_ids: BTreeSet::new(), trustlist_ready: false,
        }) })
    }

    fn set_trusted_app_ids(&self, own_process_uid: i32, app_ids: &[i32]) {
        let mut state = lock(&self.state);
        state.trusted_app_ids.clear();
        state.trusted_app_ids.insert(app_id(own_process_uid));
        state.trusted_app_ids.extend(app_ids.iter().copied().map(app_id));
        state.trustlist_ready = true;
    }
}

impl WorkSourceProvider for AuthorizedWorkSourceProvider {
    fn resolve_work_source_uid(&self, calling_uid: i32, untrusted_work_source_uid: i32) -> i32 {
        let state = lock(&self.state);
        if state.trusted_app_ids.contains(&app_id(calling_uid)) &&
            untrusted_work_source_uid != UNSET_WORK_SOURCE_UID {
            untrusted_work_source_uid
        } else {
            calling_uid
        }
    }
}

struct SettingsState {
    enabled: bool,
    persistent_detailed_tracking_override: bool,
}

pub(super) struct Lifecycle {
    stats: Arc<BinderCallsStats>,
    own_process_uid: i32,
    authorization: Arc<AuthorizedWorkSourceProvider>,
    settings: Mutex<SettingsState>,
}

impl Lifecycle {
    fn set_enabled(&self, enabled: bool) -> Result<(), String> {
        let current = lock(&self.settings).enabled;
        if current == enabled { return Ok(()); }
        if enabled {
            let trustlist_ready = lock(&self.authorization.state).trustlist_ready;
            self.stats.install_as_binder_observer(trustlist_ready)?;
            if let Err(error) = BinderProcess::set_work_source_propagation_enabled(true) {
                self.stats.remove_as_binder_observer();
                return Err(format!("unable to install work-source transact listener: {error}"));
            }
        } else {
            self.stats.remove_as_binder_observer();
            if let Err(error) = BinderProcess::set_work_source_propagation_enabled(false) {
                log_error(format!("unable to remove work-source transact listener: {error}"));
            }
        }
        lock(&self.settings).enabled = enabled;
        self.stats.reset_with_debug_entries(enabled);
        self.stats.latency_observer().reset();
        Ok(())
    }
    pub(super) fn settings_override_active(&self) -> bool {
        // SettingsObserver reads this property for every delivered change, rather than caching
        // the onStart value.  A nonempty value (including an explicit false) keeps the manually
        // selected BinderCallsStats defaults intact.
        match native_framework::native_system_properties::get("persist.sys.binder_calls_detailed_tracking") {
            Ok(value) => !value.is_empty(),
            Err(error) => {
                log_error(format!(
                    "Unable to read persist.sys.binder_calls_detailed_tracking while applying settings: {error}"
                ));
                lock(&self.settings).persistent_detailed_tracking_override
            }
        }
    }
    pub(super) fn apply_settings(&self, value: Option<&str>) -> Result<(), String> {
        if self.settings_override_active() {
            // BinderCallsStatsService.SettingsObserver explicitly leaves every setting untouched
            // when this persist property exists, even if its boolean value is false.
            return Ok(());
        }
        let parsed = parse_key_value_list(value.unwrap_or_default()).map_err(|error| {
            log_error(format!("Bad binder call stats settings: {error}"));
            error
        }).unwrap_or_default();
        let get = |key| parsed.get(key).map(String::as_str);
        self.stats.set_detailed_tracking(parse_bool(get("detailed_tracking"), DETAILED_TRACKING_DEFAULT));
        self.stats.set_sampling_interval(parse_i32(get("sampling_interval"), PERIODIC_SAMPLING_INTERVAL_DEFAULT));
        self.stats.set_max_binder_call_stats(parse_i32(get("max_call_stats_count"), MAX_BINDER_CALL_STATS_COUNT_DEFAULT as i32));
        self.stats.set_track_screen_interactive(parse_bool(get("track_screen_state"), TRACK_SCREEN_INTERACTIVE_DEFAULT));
        self.stats.set_track_direct_calling_uid(parse_bool(get("track_calling_uid"), TRACK_DIRECT_CALLING_UID_DEFAULT));
        self.stats.set_ignore_battery_status(parse_bool(get("ignore_battery_status"), IGNORE_BATTERY_STATUS_DEFAULT));
        self.stats.set_sharding_modulo(parse_i32(get("sharding_modulo"), SHARDING_MODULO_DEFAULT));
        self.stats.set_collect_latency_data(parse_bool(get("collect_latency_data"), COLLECT_LATENCY_DATA_DEFAULT));
        self.stats.latency_observer().configure(
            parse_i32(get("latency_observer_sampling_interval"), LATENCY_SAMPLING_INTERVAL_DEFAULT),
            parse_i32(get("latency_observer_sharding_modulo"), LATENCY_SHARDING_MODULO_DEFAULT),
            parse_i32(get("latency_histogram_bucket_count"), LATENCY_BUCKET_COUNT_DEFAULT),
            parse_i32(get("latency_histogram_first_bucket_size"), LATENCY_FIRST_BUCKET_SIZE_DEFAULT),
            parse_f32(get("latency_histogram_bucket_scale_factor"), LATENCY_BUCKET_SCALE_FACTOR_DEFAULT),
            parse_i32(get("latency_observer_push_interval_minutes"), LATENCY_PUSH_INTERVAL_MINUTES_DEFAULT),
        );
        let enabled = parse_bool(get("enabled"), ENABLED_DEFAULT);
        self.set_enabled(enabled)
    }
    pub(super) fn on_start(background_handler: Handler, own_process_uid: i32)
        -> Result<Arc<Self>, String> {
        if Looper::main_handler().is_none() {
            log_error("BinderCallsStats onStart requires main and BackgroundThread Handlers");
            return Err("BinderCallsStatsService onStart failed".to_owned());
        }
        let authorization = AuthorizedWorkSourceProvider::new();
        let stats = BinderCallsStats::new(background_handler, own_process_uid, authorization.clone());
        // The original LocalService owns its reference through process lifetime.
        if add_typed_service(INTERNAL_SERVICE, stats.clone()) != 0 {
            log_error(format!("publishing BinderCallsStats LocalService: {}", DuplicateService));
            return Err("BinderCallsStatsService onStart failed".to_owned());
        }
        Ok(Arc::new(Self { stats, own_process_uid, authorization,
            settings: Mutex::new(SettingsState { enabled: false,
                persistent_detailed_tracking_override: false }),
        }))
    }

    /// The property-controlled onStart tail runs after Binder publication.
    pub(super) fn finish_on_start(&self) {
        let property = match native_framework::native_system_properties::get("persist.sys.binder_calls_detailed_tracking") {
            Ok(value) => value,
            Err(error) => {
                log_error(format!("Unable to read persist.sys.binder_calls_detailed_tracking: {error}"));
                String::new()
            }
        };
        if property_get_boolean(&property, false) {
            native_framework::native_log_output::info(
                native_framework::native_log_output::SYSTEM,
                TAG,
                "Enabled CPU usage tracking for binder calls. Controlled by persist.sys.binder_calls_detailed_tracking or dumpsys binder_calls_stats --enable-detailed-tracking",
            );
            self.stats.set_detailed_tracking(true);
        }
    }

    pub(super) fn set_dependencies(&self, device: CachedDeviceStateReadonly, observer: Arc<dyn CallStatsObserver>)
        -> Result<bool, native_framework::native_handler_runtime::CallbackFailure> {
        self.stats.set_dependencies(device, observer)
    }

    pub(super) fn set_trusted_app_ids(&self, app_ids: &[i32]) {
        self.authorization.set_trusted_app_ids(self.own_process_uid, app_ids);
    }

    fn shutdown(&self) {
        let enabled = lock(&self.settings).enabled;
        if enabled {
            self.stats.remove_as_binder_observer();
            if let Err(error) = BinderProcess::set_work_source_propagation_enabled(false) {
                log_error(format!("unable to remove work-source transact listener: {error}"));
            }
            lock(&self.settings).enabled = false;
        }
    }
}

impl Drop for Lifecycle {
    fn drop(&mut self) { self.shutdown(); }
}
