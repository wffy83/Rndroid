// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Serialized DeviceIdleController authority and API-34 state machines.

use crate::native_device_idle::DeviceIdleError;
use crate::native_device_idle::model::{
    app_id_from_uid, sorted_ids, AlarmDelivery, AlarmKind, AlarmRequest, AllowlistSnapshot,
    AnyMotionResult, ConstraintMinimumState, DeepState, DeviceIdleConstants,
    DirectTemporaryAllowlistRequest, HandlerEvent, HandlerEventKind, IdleMode, IdleSnapshot,
    LightState, TemporaryAllowlistOutcome, TemporaryAllowlistRequest, WakeLockKind, REASON_DENIED,
    REASON_PUSH_MESSAGING_OVER_QUOTA, REASON_UNKNOWN, TEMPORARY_ALLOW_LIST_TYPE_NONE,
};
use crate::native_device_idle::persistence::{DeviceIdleConfigStore, PersistedDeviceIdleConfig};
use crate::native_device_idle::published_array::PublishedAppIdArray;
use crate::native_device_idle::system_server::{BinderCaller, NativeDeviceIdleDependencies,
    NativeDeviceIdlePhase500Dependencies};
use crate::native_device_idle::{same_temp_listener, TempAllowlistListener};
use native_monitor_client::Monitor;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};

const CONFIG_WRITE_DELAY_MILLIS: i64 = 5_000;
const INVALID_UID: i32 = -1;

#[derive(Clone, Debug)]
pub(in crate::native_device_idle) struct RuntimeConfiguration {
    pub(in crate::native_device_idle) config_file: PathBuf,
    pub(in crate::native_device_idle) constants: DeviceIdleConstants,
    pub(in crate::native_device_idle) light_enabled: bool,
    pub(in crate::native_device_idle) deep_enabled: bool,
    pub(in crate::native_device_idle) use_motion_sensor: bool,
    pub(in crate::native_device_idle) location_prefetch_enabled: bool,
}

#[derive(Clone, Debug)]
struct TempEntry {
    end_elapsed_millis: i64,
    initial_reason: Option<String>,
}

#[derive(Clone, Debug)]
struct Constraint {
    name: String,
    minimum_state: DeepState,
    monitoring: bool,
    active: bool,
}

struct PublishedAllowlists {
    all_app_ids: Vec<i32>,
    except_idle_app_ids: Vec<i32>,
    user_app_ids: Arc<PublishedAppIdArray>,
    temporary_app_ids: Arc<PublishedAppIdArray>,
}

impl PublishedAllowlists {
    fn from_snapshot(snapshot: AllowlistSnapshot) -> Self {
        Self { all_app_ids: snapshot.all_app_ids,
            except_idle_app_ids: snapshot.except_idle_app_ids,
            user_app_ids: PublishedAppIdArray::new(snapshot.user_app_ids),
            temporary_app_ids: PublishedAppIdArray::new(snapshot.temporary_app_ids) }
    }

    fn snapshot(&self) -> AllowlistSnapshot {
        AllowlistSnapshot { all_app_ids: self.all_app_ids.clone(),
            except_idle_app_ids: self.except_idle_app_ids.clone(),
            user_app_ids: self.user_app_ids.snapshot(),
            temporary_app_ids: self.temporary_app_ids.snapshot() }
    }
}

struct State {
    system_except_idle: BTreeMap<String, i32>,
    system_except_idle_order: BTreeMap<String, u64>,
    system_all: BTreeMap<String, i32>,
    system_all_order: BTreeMap<String, u64>,
    user_all: BTreeMap<String, i32>,
    user_all_order: BTreeMap<String, u64>,
    user_except_idle_additions: BTreeSet<String>,
    removed_system: BTreeMap<String, i32>,
    removed_system_order: BTreeMap<String, u64>,
    next_allowlist_insert: u64,
    temporary: BTreeMap<i32, TempEntry>,
    temp_allowlist_change_listeners: Vec<TempAllowlistListener>,
    /// API-34's four published app-id arrays are distinct from the mutable package maps.
    /// A permanent-change broadcast runs before these arrays are rebuilt.
    published_allowlists: PublishedAllowlists,

    deep_state: DeepState,
    light_state: LightState,
    light_enabled: bool,
    deep_enabled: bool,
    quick_doze: bool,
    quick_doze_while_idling: bool,
    force_idle: bool,
    network_connected: bool,
    screen_on: bool,
    screen_locked: bool,
    charging: bool,
    emergency_call: bool,
    not_moving: bool,
    locating: bool,
    located: bool,
    has_gps: bool,
    has_fused_location: bool,
    motion_monitoring_active: bool,
    motion_monitoring_activated_elapsed_millis: i64,
    last_motion_elapsed_millis: i64,

    inactive_timeout_millis: i64,
    next_deep_alarm_elapsed_millis: Option<i64>,
    next_idle_pending_delay_millis: i64,
    next_idle_delay_millis: i64,
    next_light_idle_delay_millis: i64,
    next_light_idle_flex_millis: i64,
    next_light_alarm_elapsed_millis: Option<i64>,
    next_sensing_alarm_elapsed_millis: Option<i64>,
    current_light_idle_budget_millis: i64,
    maintenance_start_elapsed_millis: Option<i64>,
    idle_start_elapsed_millis: Option<i64>,
    active_idle_operations: i32,
    jobs_active: bool,
    alarms_active: bool,

    constraints: BTreeMap<u64, Constraint>,
    blocking_constraints: i32,
    stationary_listeners: BTreeSet<u64>,
}

impl State {
    fn new(configuration: &RuntimeConfiguration) -> Self {
        Self {
            system_except_idle: BTreeMap::new(),
            system_except_idle_order: BTreeMap::new(),
            system_all: BTreeMap::new(),
            system_all_order: BTreeMap::new(),
            user_all: BTreeMap::new(),
            user_all_order: BTreeMap::new(),
            user_except_idle_additions: BTreeSet::new(),
            removed_system: BTreeMap::new(),
            removed_system_order: BTreeMap::new(),
            next_allowlist_insert: 0,
            temporary: BTreeMap::new(),
            temp_allowlist_change_listeners: Vec::new(),
            published_allowlists: PublishedAllowlists::from_snapshot(AllowlistSnapshot::default()),
            deep_state: DeepState::Active,
            light_state: LightState::Active,
            light_enabled: configuration.light_enabled,
            deep_enabled: configuration.deep_enabled,
            quick_doze: false,
            quick_doze_while_idling: false,
            force_idle: false,
            network_connected: true,
            screen_on: true,
            screen_locked: false,
            charging: true,
            emergency_call: false,
            not_moving: false,
            locating: false,
            located: false,
            has_gps: false,
            has_fused_location: false,
            motion_monitoring_active: false,
            motion_monitoring_activated_elapsed_millis: 0,
            last_motion_elapsed_millis: 0,
            inactive_timeout_millis: configuration.constants.inactive_timeout_millis,
            next_deep_alarm_elapsed_millis: None,
            next_idle_pending_delay_millis: 0,
            next_idle_delay_millis: 0,
            next_light_idle_delay_millis: configuration.constants.light_idle_timeout_millis,
            next_light_idle_flex_millis: configuration
                .constants
                .light_idle_timeout_initial_flex_millis,
            next_light_alarm_elapsed_millis: None,
            next_sensing_alarm_elapsed_millis: None,
            current_light_idle_budget_millis: configuration
                .constants
                .light_idle_maintenance_min_budget_millis,
            maintenance_start_elapsed_millis: None,
            idle_start_elapsed_millis: None,
            active_idle_operations: 0,
            jobs_active: false,
            alarms_active: false,
            constraints: BTreeMap::new(),
            blocking_constraints: 0,
            stationary_listeners: BTreeSet::new(),
        }
    }
}

pub(in crate::native_device_idle) struct DeviceIdleRuntime {
    dependencies: NativeDeviceIdleDependencies,
    /// Original nullable phase-500 fields, attached only after AlarmManager.onStart.
    phase500: RwLock<Option<Arc<NativeDeviceIdlePhase500Dependencies>>>,
    /// AOSP DeviceIdleController.this: retained across original owner callbacks. The short
    /// State mutex below must be released before any external call that can reenter this owner.
    monitor: Monitor,
    store: DeviceIdleConfigStore,
    constants: DeviceIdleConstants,
    use_motion_sensor: bool,
    location_prefetch_enabled: bool,
    ready: AtomicBool,
    state: Mutex<State>,
}

impl DeviceIdleRuntime {
    pub(in crate::native_device_idle) fn new(
        dependencies: NativeDeviceIdleDependencies,
        configuration: RuntimeConfiguration,
    ) -> Result<Self, String> {
        let store = DeviceIdleConfigStore::new(&configuration.config_file);
        let mut state = State::new(&configuration);

        let mut except_idle_packages = dependencies.system_config.allow_in_power_save_except_idle()?;
        // SystemConfig's ArraySet.valueAt order is signed String hash order, retaining the
        // declaration order inside hash-collision runs.
        except_idle_packages.sort_by_key(|name| java_string_hash(name));
        for package_name in except_idle_packages {
            if let Some(app_id) = dependencies.package.system_package_app_id(&package_name)? {
                ordered_insert(&mut state.system_except_idle,
                    &mut state.system_except_idle_order, &mut state.next_allowlist_insert,
                    package_name, app_id_from_uid(app_id)?);
            }
        }
        let mut full_packages = dependencies.system_config.allow_in_power_save()?;
        full_packages.sort_by_key(|name| java_string_hash(name));
        for package_name in full_packages {
            if let Some(app_id) = dependencies.package.system_package_app_id(&package_name)? {
                let app_id = app_id_from_uid(app_id)?;
                ordered_insert(&mut state.system_except_idle,
                    &mut state.system_except_idle_order, &mut state.next_allowlist_insert,
                    package_name.clone(), app_id);
                ordered_insert(&mut state.system_all, &mut state.system_all_order,
                    &mut state.next_allowlist_insert, package_name, app_id);
            }
        }

        let persisted = match store.read() {
            Ok(persisted) => persisted,
            Err(error) => {
                dependencies
                    .diagnostics
                    .diagnostic(&format!("read DeviceIdle config: {error}"));
                PersistedDeviceIdleConfig::default()
            }
        };
        for package_name in persisted.user_allowlisted_packages {
            if let Some(app_id) = dependencies
                .package
                .package_app_id_any_user(&package_name)?
            {
                ordered_insert(&mut state.user_all, &mut state.user_all_order,
                    &mut state.next_allowlist_insert, package_name,
                    app_id_from_uid(app_id)?);
            }
        }
        for package_name in persisted.removed_system_allowlisted_packages {
            if let Some(app_id) = ordered_remove(&mut state.system_all,
                &mut state.system_all_order, &package_name) {
                ordered_insert(&mut state.removed_system, &mut state.removed_system_order,
                    &mut state.next_allowlist_insert, package_name, app_id);
            }
        }
        state.published_allowlists = PublishedAllowlists::from_snapshot(snapshot_from_state(&state));

        Ok(Self {
            dependencies,
            phase500: RwLock::new(None),
            monitor: Monitor::new(),
            store,
            constants: configuration.constants,
            use_motion_sensor: configuration.use_motion_sensor,
            location_prefetch_enabled: configuration.location_prefetch_enabled,
            ready: AtomicBool::new(false),
            state: Mutex::new(state),
        })
    }

    pub(in crate::native_device_idle) fn on_system_services_ready(
        &self, dependencies: NativeDeviceIdlePhase500Dependencies,
    ) -> Result<(), String> {
        let _monitor = self.monitor.enter();
        if self.ready.load(Ordering::Acquire) {
            return Err("DeviceIdle system-services-ready ran more than once".to_owned());
        }
        {
            let mut phase500 = self.phase500.write().map_err(|_| {
                "DeviceIdle phase-500 authority lock poisoned".to_owned()
            })?;
            if phase500.is_some() {
                return Err("DeviceIdle phase-500 authorities were already attached".to_owned());
            }
            *phase500 = Some(Arc::new(dependencies));
        }
        self.publish_permanent_snapshot()?;
        self.publish_temp_snapshot_only()?;
        self.ready.store(true, Ordering::Release);
        Ok(())
    }

    fn phase500(&self) -> Result<Arc<NativeDeviceIdlePhase500Dependencies>, String> {
        self.phase500.read().map_err(|_| {
            "DeviceIdle phase-500 authority lock poisoned".to_owned()
        })?.clone().ok_or_else(|| {
            "DeviceIdle phase-500 authorities are unavailable before AlarmManager.onStart"
                .to_owned()
        })
    }

    pub(in crate::native_device_idle) fn has_permission(
        &self,
        uid: i32,
        pid: i32,
        permission: &str,
    ) -> Result<bool, String> {
        self.dependencies
            .permission
            .has_permission(uid, pid, permission)
    }

    pub(in crate::native_device_idle) fn clear_calling_identity(&self) -> Result<i64, String> {
        self.dependencies.binder_identity.clear_calling_identity()
    }

    pub(in crate::native_device_idle) fn restore_calling_identity(&self, token: i64) -> Result<(), String> {
        self.dependencies
            .binder_identity
            .restore_calling_identity(token)
    }

    pub(in crate::native_device_idle) fn handle_incoming_user(
        &self,
        caller: BinderCaller,
        requested_user_id: i32,
        allow_all: bool,
        require_full: bool,
        operation: &str,
    ) -> Result<i32, String> {
        self.dependencies.permission.handle_incoming_user(
            caller.uid,
            caller.pid,
            requested_user_id,
            allow_all,
            require_full,
            operation,
        )
    }

    pub(in crate::native_device_idle) fn add_user_allowlisted_packages(
        &self,
        package_names: &[String],
    ) -> Result<usize, String> {
        self.require_ready()?;
        let _monitor = self.monitor.enter();
        let mut accepted = 0;
        let mut added = 0;
        // API-34 iterates the incoming List from the last element while holding `this`.
        // A Package callback may reenter and observe each earlier insertion.
        for package_name in package_names.iter().rev() {
            match self
                .dependencies
                .package
                .package_app_id_any_user(package_name)
            {
                Ok(Some(app_id)) => {
                    accepted += 1;
                    let mut state = self.lock_state();
                    let state = &mut *state;
                    if ordered_insert(&mut state.user_all, &mut state.user_all_order,
                        &mut state.next_allowlist_insert, package_name.clone(),
                        app_id_from_uid(app_id)?).is_none() {
                        added += 1;
                    }
                }
                Ok(None) => self.dependencies.diagnostics.diagnostic(&format!(
                    "Tried to add unknown package to power save allowlist: {package_name}"
                )),
                Err(error) => self.dependencies.diagnostics.diagnostic(&format!(
                    "resolve power save allowlist package {package_name}: {error}"
                )),
            }
        }
        if added > 0 {
            self.publish_permanent_changed()?;
            self.schedule_config_write()?;
        }
        Ok(accepted)
    }

    pub(in crate::native_device_idle) fn remove_user_allowlisted_package(
        &self,
        package_name: &str,
    ) -> Result<bool, String> {
        self.require_ready()?;
        let _monitor = self.monitor.enter();
        let changed = {
            let mut state = self.lock_state();
            let state = &mut *state;
            ordered_remove(&mut state.user_all, &mut state.user_all_order, package_name).is_some()
        };
        if changed {
            self.publish_permanent_changed()?;
            self.schedule_config_write()?;
        }
        Ok(changed)
    }

    pub(in crate::native_device_idle) fn add_allowlisted_package_except_idle(
        &self,
        package_name: &str,
    ) -> Result<bool, String> {
        self.require_ready()?;
        let _monitor = self.monitor.enter();
        let Some(app_id) = self
            .dependencies
            .package
            .package_app_id_any_user(package_name)?
        else {
            return Ok(false);
        };
        let changed = {
            let mut state = self.lock_state();
            let state = &mut *state;
            let changed = ordered_insert(&mut state.system_except_idle,
                &mut state.system_except_idle_order, &mut state.next_allowlist_insert,
                package_name.to_owned(), app_id_from_uid(app_id)?).is_none();
            if changed {
                state.user_except_idle_additions.insert(package_name.to_owned());
            }
            changed
        };
        if changed {
            self.publish_except_idle_changed()?;
        }
        Ok(true)
    }

    pub(in crate::native_device_idle) fn reset_allowlisted_packages_except_idle(&self) -> Result<(), String> {
        self.require_ready()?;
        let _monitor = self.monitor.enter();
        let changed = {
            let mut state = self.lock_state();
            let state = &mut *state;
            let additions = std::mem::take(&mut state.user_except_idle_additions);
            let mut changed = false;
            for package_name in additions {
                changed |= ordered_remove(&mut state.system_except_idle,
                    &mut state.system_except_idle_order, &package_name).is_some();
            }
            changed
        };
        if changed {
            self.publish_except_idle_changed()?;
        }
        Ok(())
    }

    pub(in crate::native_device_idle) fn remove_system_allowlisted_package(
        &self,
        package_name: &str,
    ) -> Result<bool, String> {
        self.require_ready()?;
        let _monitor = self.monitor.enter();
        let changed = {
            let mut state = self.lock_state();
            let state = &mut *state;
            if let Some(app_id) = ordered_remove(&mut state.system_all,
                &mut state.system_all_order, package_name) {
                ordered_insert(&mut state.removed_system, &mut state.removed_system_order,
                    &mut state.next_allowlist_insert, package_name.to_owned(), app_id);
                true
            } else {
                false
            }
        };
        if changed {
            self.publish_permanent_changed()?;
            self.schedule_config_write()?;
        }
        Ok(changed)
    }

    pub(in crate::native_device_idle) fn restore_system_allowlisted_package(
        &self,
        package_name: &str,
    ) -> Result<bool, String> {
        self.require_ready()?;
        let _monitor = self.monitor.enter();
        let changed = {
            let mut state = self.lock_state();
            let state = &mut *state;
            if let Some(app_id) = ordered_remove(&mut state.removed_system,
                &mut state.removed_system_order, package_name) {
                ordered_insert(&mut state.system_all, &mut state.system_all_order,
                    &mut state.next_allowlist_insert, package_name.to_owned(), app_id);
                true
            } else {
                false
            }
        };
        if changed {
            self.publish_permanent_changed()?;
            self.schedule_config_write()?;
        }
        Ok(changed)
    }

    pub(in crate::native_device_idle) fn is_system_allowlisted_except_idle(&self, package_name: &str) -> bool {
        let _monitor = self.monitor.enter();
        self.lock_state()
            .system_except_idle
            .contains_key(package_name)
    }

    pub(in crate::native_device_idle) fn allowlist_snapshot(&self) -> AllowlistSnapshot {
        let _monitor = self.monitor.enter();
        self.lock_state().published_allowlists.snapshot()
    }

    pub(in crate::native_device_idle) fn user_app_id_array(&self) -> Arc<PublishedAppIdArray> {
        let _monitor = self.monitor.enter();
        Arc::clone(&self.lock_state().published_allowlists.user_app_ids)
    }

    pub(in crate::native_device_idle) fn temporary_app_id_array(&self) -> Arc<PublishedAppIdArray> {
        let _monitor = self.monitor.enter();
        Arc::clone(&self.lock_state().published_allowlists.temporary_app_ids)
    }

    pub(in crate::native_device_idle) fn is_app_on_whitelist(&self, app_id: i32) -> bool {
        // API-34 LocalService reads the separately published full-idle array, not the maps
        // that may already have changed before reportPowerSaveWhitelistChangedLocked returns.
        self.allowlist_snapshot().all_app_ids.binary_search(&app_id).is_ok()
    }

    fn rebuild_permanent_allowlists(&self) {
        let mut state = self.lock_state();
        let current = snapshot_from_state(&state);
        state.published_allowlists.all_app_ids = current.all_app_ids;
        state.published_allowlists.except_idle_app_ids = current.except_idle_app_ids;
        state.published_allowlists.user_app_ids = PublishedAppIdArray::new(current.user_app_ids);
    }

    fn rebuild_except_idle_allowlist(&self) {
        let mut state = self.lock_state();
        let except_idle = snapshot_from_state(&state).except_idle_app_ids;
        state.published_allowlists.except_idle_app_ids = except_idle;
    }

    fn rebuild_temp_allowlist(&self) {
        let mut state = self.lock_state();
        let temporary = state.temporary.keys().copied().collect::<Vec<_>>();
        if !state.published_allowlists.temporary_app_ids.rewrite_if_same_len(&temporary) {
            state.published_allowlists.temporary_app_ids = PublishedAppIdArray::new(temporary);
        }
    }

    pub(in crate::native_device_idle) fn visible_system_allowlist(
        &self,
        caller: BinderCaller,
        including_idle: bool,
    ) -> Result<Vec<String>, String> {
        let packages = {
            let _monitor = self.monitor.enter();
            let state = self.lock_state();
            if including_idle {
                ordered_keys(&state.system_all, &state.system_all_order)
            } else {
                ordered_keys(&state.system_except_idle, &state.system_except_idle_order)
            }
        };
        self.filter_visible(packages, caller)
    }

    pub(in crate::native_device_idle) fn visible_user_allowlist(
        &self,
        caller: BinderCaller,
    ) -> Result<Vec<String>, String> {
        let packages = {
            let _monitor = self.monitor.enter();
            let state = self.lock_state();
            ordered_keys(&state.user_all, &state.user_all_order)
        };
        self.filter_visible(packages, caller)
    }

    pub(in crate::native_device_idle) fn visible_full_allowlist(
        &self, caller: BinderCaller, including_idle: bool,
    ) -> Result<Vec<String>, String> {
        // Both ArrayMap snapshots are copied while synchronized(this); Package visibility
        // filtering runs afterward and may reenter this owner.
        let packages = {
            let _monitor = self.monitor.enter();
            let state = self.lock_state();
            let mut names = if including_idle {
                ordered_keys(&state.system_all, &state.system_all_order)
            } else {
                ordered_keys(&state.system_except_idle, &state.system_except_idle_order)
            };
            names.extend(ordered_keys(&state.user_all, &state.user_all_order));
            names
        };
        self.filter_visible(packages, caller)
    }

    pub(in crate::native_device_idle) fn is_visible_allowlisted(
        &self,
        caller: BinderCaller,
        package_name: &str,
        including_idle: bool,
    ) -> Result<bool, String> {
        if self
            .dependencies
            .package
            .filter_app_access(package_name, caller.uid, caller.user_id)?
        {
            return Ok(false);
        }
        let state = self.lock_state();
        Ok(if including_idle {
            state.system_all.contains_key(package_name) || state.user_all.contains_key(package_name)
        } else {
            state.system_except_idle.contains_key(package_name)
                || state.user_all.contains_key(package_name)
        })
    }

    fn filter_visible(
        &self,
        packages: Vec<String>,
        caller: BinderCaller,
    ) -> Result<Vec<String>, String> {
        let mut visible = Vec::new();
        for package_name in packages {
            if !self.dependencies.package.filter_app_access(
                &package_name,
                caller.uid,
                caller.user_id,
            )? {
                visible.push(package_name);
            }
        }
        Ok(visible)
    }

    pub(in crate::native_device_idle) fn temp_allowlist_type(
        &self,
        reason_code: i32,
        default_type: i32,
    ) -> Result<i32, String> {
        match reason_code {
            REASON_PUSH_MESSAGING_OVER_QUOTA => self.phase500()?.activity_manager
                .push_messaging_over_quota_behavior(),
            REASON_DENIED => Ok(TEMPORARY_ALLOW_LIST_TYPE_NONE),
            _ => Ok(default_type),
        }
    }

    pub(in crate::native_device_idle) fn register_temp_allowlist_change_listener(
        &self, listener: &TempAllowlistListener,
    ) {
        let _monitor = self.monitor.enter();
        let mut state = self.lock_state();
        if !state.temp_allowlist_change_listeners.iter()
            .any(|registered| same_temp_listener(registered, listener))
        {
            state.temp_allowlist_change_listeners.push(listener.clone());
        }
    }

    pub(in crate::native_device_idle) fn unregister_temp_allowlist_change_listener(
        &self, listener: &TempAllowlistListener,
    ) {
        let _monitor = self.monitor.enter();
        let removed = {
            let mut state = self.lock_state();
            let (retained, removed): (Vec<_>, Vec<_>) = state
                .temp_allowlist_change_listeners
                .drain(..)
                .partition(|registered| !same_temp_listener(registered, listener));
            state.temp_allowlist_change_listeners = retained;
            removed
        };
        // A final cross-image reference can reenter DeviceIdle. Release it under the
        // original recursive monitor, never under the short non-recursive State lock.
        drop(removed);
    }

    fn report_temp_allowlist_changed(&self, uid: i32, added: bool)
        -> Result<(), DeviceIdleError> {
        // API-34 MSG_REPORT_TEMP_APP_WHITELIST_CHANGED snapshots under `this` and calls each
        // listener outside that monitor on DeviceIdle's existing Handler.
        let listeners = {
            let _monitor = self.monitor.enter();
            self.lock_state().temp_allowlist_change_listeners.clone()
        };
        for listener in listeners {
            let result = if added { listener.on_app_added(uid) }
                else { listener.on_app_removed(uid) };
            result.map_err(|error| -> DeviceIdleError { Box::new(error) })?;
        }
        Ok(())
    }

    pub(in crate::native_device_idle) fn add_temporary_allowlist(
        &self,
        request: TemporaryAllowlistRequest,
    ) -> Result<Option<TemporaryAllowlistOutcome>, DeviceIdleError> {
        self.require_ready()?;
        let Some(uid) = self
            .dependencies
            .package
            .package_uid(&request.package_name, request.user_id)?
        else {
            // API-34 catches `NameNotFoundException` and performs no mutation or callback.
            return Ok(None);
        };
        self.add_temporary_allowlist_direct(DirectTemporaryAllowlistRequest {
            calling_uid: request.calling_uid,
            uid,
            duration_millis: request.duration_millis,
            temp_allowlist_type: request.temp_allowlist_type,
            sync: request.sync,
            reason_code: request.reason_code,
            reason: request.reason,
        })
        .map(Some)
    }

    pub(in crate::native_device_idle) fn add_temporary_allowlist_direct(
        &self,
        request: DirectTemporaryAllowlistRequest,
    ) -> Result<TemporaryAllowlistOutcome, DeviceIdleError> {
        self.require_ready()?;
        let now = self.dependencies.clock.elapsed_realtime_millis();
        let app_id = app_id_from_uid(request.uid)?;
        let effective_duration_millis = request
            .duration_millis
            .min(self.constants.max_temp_app_allowlist_duration_millis);
        let end_elapsed_millis = now.wrapping_add(effective_duration_millis);
        let newly_added = {
            let _monitor = self.monitor.enter();
            let newly_added = {
                let mut state = self.lock_state();
                let newly_added = !state.temporary.contains_key(&app_id);
                if newly_added {
                    state.temporary.insert(
                        app_id,
                        TempEntry {
                            end_elapsed_millis,
                            initial_reason: request.reason.clone(),
                        },
                    );
                } else if let Some(entry) = state.temporary.get_mut(&app_id) {
                    entry.end_elapsed_millis = end_elapsed_millis;
                }
                newly_added
            };
            if newly_added {
                // Keep AOSP's recursive `this` monitor across owner callbacks, but release
                // the short Rust State borrow before they can reenter this service.
                crate::native_device_idle::errors::ignore_remote_exception(self.phase500()?.battery_stats.note_temp_allowlist_start(request.reason.as_deref(), request.uid))?;
                self.dependencies.handler.post(
                    HandlerEvent::TempAllowlistTimeout { uid: request.uid },
                    effective_duration_millis.max(0),
                )?;
                // A reentrant BatteryStats/Handler call may have changed DeviceIdle state.
                // AOSP rebuilds the array only now, in updateTempWhitelistAppIdsLocked.
                self.rebuild_temp_allowlist();
                let snapshot = self.allowlist_snapshot();
                self.phase500()?.activity_manager
                    .update_device_idle_temp_allowlist(
                        Some(&snapshot.temporary_app_ids),
                        request.uid,
                        true,
                        effective_duration_millis,
                        request.temp_allowlist_type,
                        request.reason_code,
                        request.reason.as_deref(),
                        request.calling_uid,
                    )?;
                let snapshot = self.allowlist_snapshot();
                self.phase500()?.power
                    .set_device_idle_temp_allowlist(&snapshot.temporary_app_ids)?;
                let snapshot = self.allowlist_snapshot();
                self.phase500()?.app_standby
                    .set_power_save_exemption_lists(
                        &snapshot.except_idle_app_ids,
                        &snapshot.user_app_ids,
                        &snapshot.temporary_app_ids,
                    )?;
                if !request.sync {
                    self.dependencies.handler.post(
                        HandlerEvent::ReportNetworkPolicyTempAdded {
                            app_id,
                            reason_code: request.reason_code,
                            reason: request.reason.clone(),
                        },
                        0,
                    )?;
                }
                self.dependencies.handler.post(
                    HandlerEvent::ReportTempAllowlistChanged {
                        uid: request.uid,
                        added: true,
                    },
                    0,
                )?;
                self.phase500()?.broadcasts
                    .power_save_temp_allowlist_changed()?;
            } else {
                // The complete array and Power/AppStandby views do not change on extension.
                self.phase500()?.activity_manager
                    .update_device_idle_temp_allowlist(
                        None,
                        request.uid,
                        true,
                        effective_duration_millis,
                        request.temp_allowlist_type,
                        request.reason_code,
                        request.reason.as_deref(),
                        request.calling_uid,
                    )?;
            }
            newly_added
        };
        if newly_added && request.sync {
            // This is the sole AOSP temp-add effect deliberately moved outside the owner lock.
            self.phase500()?.network_policy
                .on_temp_power_save_allowlist_change(
                    app_id,
                    true,
                    request.reason_code,
                    request.reason.as_deref(),
                )?;
        }

        Ok(TemporaryAllowlistOutcome {
            uid: request.uid,
            app_id,
            effective_duration_millis,
            end_elapsed_millis,
            newly_added,
        })
    }

    pub(in crate::native_device_idle) fn remove_temporary_allowlisted_package(
        &self,
        package_name: &str,
        user_id: i32,
    ) -> Result<bool, DeviceIdleError> {
        self.require_ready()?;
        let Some(uid) = self
            .dependencies
            .package
            .package_uid(package_name, user_id)?
        else {
            return Ok(false);
        };
        self.remove_temporary_allowlisted_uid(uid)
    }

    fn remove_temporary_allowlisted_uid(&self, uid: i32) -> Result<bool, DeviceIdleError> {
        let app_id = app_id_from_uid(uid)?;
        let _monitor = self.monitor.enter();
        let entry = {
            let mut state = self.lock_state();
            let Some(entry) = state.temporary.remove(&app_id) else {
                return Ok(false);
            };
            entry
        };
        self.rebuild_temp_allowlist();
        let snapshot = self.allowlist_snapshot();
        self.phase500()?.activity_manager
            .update_device_idle_temp_allowlist(
                Some(&snapshot.temporary_app_ids),
                uid,
                false,
                0,
                0,
                REASON_UNKNOWN,
                entry.initial_reason.as_deref(),
                INVALID_UID,
            )?;
        let snapshot = self.allowlist_snapshot();
        self.phase500()?.power
            .set_device_idle_temp_allowlist(&snapshot.temporary_app_ids)?;
        let snapshot = self.allowlist_snapshot();
        self.phase500()?.app_standby
            .set_power_save_exemption_lists(
                &snapshot.except_idle_app_ids,
                &snapshot.user_app_ids,
                &snapshot.temporary_app_ids,
            )?;
        self.dependencies
            .handler
            .post(HandlerEvent::ReportNetworkPolicyTempRemoved { app_id }, 0)?;
        self.dependencies.handler.post(
            HandlerEvent::ReportTempAllowlistChanged { uid, added: false },
            0,
        )?;
        self.phase500()?.broadcasts
            .power_save_temp_allowlist_changed()?;
        crate::native_device_idle::errors::ignore_remote_exception(self.phase500()?.battery_stats.note_temp_allowlist_finish(entry.initial_reason.as_deref(), app_id))?;
        Ok(true)
    }

    fn check_temp_timeout(&self, uid: i32) -> Result<(), DeviceIdleError> {
        let app_id = app_id_from_uid(uid)?;
        let now = self.dependencies.clock.elapsed_realtime_millis();
        let _monitor = self.monitor.enter();
        let end = self
            .lock_state()
            .temporary
            .get(&app_id)
            .map(|entry| entry.end_elapsed_millis);
        match end {
            None => Ok(()),
            Some(end) if now >= end => {
                self.remove_temporary_allowlisted_uid(uid)?;
                Ok(())
            }
            Some(end) => self.dependencies.handler.post(
                HandlerEvent::TempAllowlistTimeout { uid },
                end.saturating_sub(now),
            ).map_err(Into::into),
        }
    }

    pub(in crate::native_device_idle) fn notification_allowlist_duration_millis(&self) -> i64 {
        self.constants.notification_allowlist_duration_millis
    }

    pub(in crate::native_device_idle) fn temporary_allowlist_duration_millis(&self) -> i64 {
        (self.constants.max_temp_app_allowlist_duration_millis / 2).max(10_000)
    }

    pub(in crate::native_device_idle) fn mms_allowlist_duration_millis(&self) -> i64 {
        self.constants.mms_temp_app_allowlist_duration_millis
    }

    pub(in crate::native_device_idle) fn sms_allowlist_duration_millis(&self) -> i64 {
        self.constants.sms_temp_app_allowlist_duration_millis
    }

    pub(in crate::native_device_idle) fn dispatch_handler(&self, event: HandlerEvent) -> Result<(), DeviceIdleError> {
        self.require_ready()?;
        match event {
            HandlerEvent::WriteConfig => self.write_config().map_err(Into::into),
            HandlerEvent::TempAllowlistTimeout { uid } => self.check_temp_timeout(uid),
            HandlerEvent::ReportTempAllowlistChanged { uid, added } =>
                self.report_temp_allowlist_changed(uid, added),
            HandlerEvent::ReportNetworkPolicyTempAdded {
                app_id,
                reason_code,
                reason,
            } => self.phase500()?.network_policy
                .on_temp_power_save_allowlist_change(app_id, true, reason_code, reason.as_deref()).map_err(Into::into),
            HandlerEvent::ReportNetworkPolicyTempRemoved { app_id } => self.phase500()?.network_policy
                .on_temp_power_save_allowlist_change(app_id, false, REASON_UNKNOWN, None).map_err(Into::into),
            HandlerEvent::ReportIdleOn { mode } => self.report_idle_on(mode),
            HandlerEvent::ReportIdleOff => self.report_idle_off(),
            HandlerEvent::ReportActive { uid, reason } => self.report_active(uid, &reason),
            HandlerEvent::FinishIdleOperation => self.finish_idle_operation().map_err(Into::into),
            HandlerEvent::SetConstraintMonitoring { id, monitoring } => self.phase500()?.callbacks
                .constraint_monitoring_changed(id, monitoring).map_err(Into::into),
            HandlerEvent::ReportStationary { listener_id } => self.report_stationary(listener_id).map_err(Into::into),
        }
    }

    pub(in crate::native_device_idle) fn dispatch_alarm(&self, kind: AlarmKind) -> Result<(), String> {
        self.require_ready()?;
        match kind {
            AlarmKind::Deep => self.step_deep("s:alarm"),
            AlarmKind::Light => self.step_light("s:alarm"),
            AlarmKind::SensingTimeout => {
                let should_restart = self.lock_state().deep_state == DeepState::Sensing;
                if should_restart {
                    self.become_inactive_if_appropriate()
                } else {
                    Ok(())
                }
            }
            AlarmKind::MotionRegistration => {
                let should_start = !self.lock_state().stationary_listeners.is_empty();
                if should_start {
                    let mut state = self.lock_state();
                    self.start_monitoring_motion_locked(&mut state)?;
                    self.schedule_motion_timeout_locked(&state)
                } else {
                    Ok(())
                }
            }
            AlarmKind::MotionTimeout => {
                if self.is_stationary_locked(&self.lock_state()) {
                    self.dependencies
                        .handler
                        .post(HandlerEvent::ReportStationary { listener_id: None }, 0)
                } else {
                    self.dependencies
                        .diagnostics
                        .diagnostic("motion timeout fired while device was not stationary");
                    Ok(())
                }
            }
        }
    }

    pub(in crate::native_device_idle) fn idle_snapshot(&self) -> IdleSnapshot {
        let state = self.lock_state();
        IdleSnapshot {
            deep_state: state.deep_state,
            light_state: state.light_state,
            next_deep_alarm_elapsed_millis: state.next_deep_alarm_elapsed_millis,
            next_light_alarm_elapsed_millis: state.next_light_alarm_elapsed_millis,
            network_connected: state.network_connected,
            screen_on: state.screen_on,
            screen_locked: state.screen_locked,
            charging: state.charging,
            quick_doze: state.quick_doze,
            force_idle: state.force_idle,
            jobs_active: state.jobs_active,
            alarms_active: state.alarms_active,
        }
    }

    pub(in crate::native_device_idle) fn update_interactivity(&self, screen_on: bool) -> Result<(), String> {
        self.require_ready()?;
        let mut state = self.lock_state();
        if !screen_on && state.screen_on {
            state.screen_on = false;
            if !state.force_idle {
                self.become_inactive_locked(&mut state)?;
            }
        } else if screen_on {
            state.screen_on = true;
            if !state.force_idle && (!state.screen_locked || !self.constants.wait_for_unlock) {
                self.become_active_locked(&mut state, "screen", 1_000, None, true)?;
            }
        }
        Ok(())
    }

    pub(in crate::native_device_idle) fn update_keyguard(&self, showing: bool) -> Result<(), String> {
        self.require_ready()?;
        let mut state = self.lock_state();
        if state.screen_locked != showing {
            state.screen_locked = showing;
            if state.screen_on && !state.force_idle && !showing {
                self.become_active_locked(&mut state, "unlocked", 1_000, None, true)?;
            }
        }
        Ok(())
    }

    pub(in crate::native_device_idle) fn update_charging(&self, charging: bool) -> Result<(), String> {
        self.require_ready()?;
        let mut state = self.lock_state();
        if !charging && state.charging {
            state.charging = false;
            if !state.force_idle {
                self.become_inactive_locked(&mut state)?;
            }
        } else if charging {
            state.charging = true;
            if !state.force_idle {
                self.become_active_locked(&mut state, "charging", 1_000, None, true)?;
            }
        }
        Ok(())
    }

    pub(in crate::native_device_idle) fn update_connectivity(&self, connected: bool) -> Result<(), String> {
        self.require_ready()?;
        let should_step = {
            let mut state = self.lock_state();
            if state.network_connected == connected {
                false
            } else {
                state.network_connected = connected;
                connected && state.light_state == LightState::WaitingForNetwork
            }
        };
        if should_step {
            self.step_light("network")?;
        }
        Ok(())
    }

    pub(in crate::native_device_idle) fn update_quick_doze(&self, enabled: bool) -> Result<(), String> {
        self.require_ready()?;
        let mut state = self.lock_state();
        state.quick_doze = enabled;
        state.quick_doze_while_idling = enabled
            && matches!(
                state.deep_state,
                DeepState::Idle | DeepState::IdleMaintenance
            );
        if enabled {
            self.become_inactive_locked(&mut state)?;
        }
        Ok(())
    }

    pub(in crate::native_device_idle) fn update_emergency_call(&self, active: bool) -> Result<(), String> {
        self.require_ready()?;
        let mut state = self.lock_state();
        state.emergency_call = active;
        if active {
            self.become_active_locked(&mut state, "emergency call", 1_000, None, true)
        } else {
            self.become_inactive_locked(&mut state)
        }
    }

    pub(in crate::native_device_idle) fn exit_idle(&self, reason: String, uid: i32) -> Result<(), String> {
        self.require_ready()?;
        self.become_active_locked(&mut self.lock_state(), &reason, uid, None, true)
    }

    fn become_inactive_if_appropriate(&self) -> Result<(), String> {
        self.become_inactive_locked(&mut self.lock_state())
    }

    fn become_inactive_locked(&self, state: &mut State) -> Result<(), String> {
        self.verify_alarm_state_locked(state)?;
        let screen_blocks =
            state.screen_on && (!self.constants.wait_for_unlock || !state.screen_locked);
        if !state.force_idle && (state.charging || screen_blocks || state.emergency_call) {
            return Ok(());
        }
        if state.deep_enabled {
            if state.quick_doze {
                if matches!(
                    state.deep_state,
                    DeepState::QuickDozeDelay | DeepState::Idle | DeepState::IdleMaintenance
                ) {
                    return Ok(());
                }
                state.deep_state = DeepState::QuickDozeDelay;
                self.reset_deep_locked(state)?;
                let delay = self
                    .delay_after_upcoming_alarm(self.constants.quick_doze_delay_timeout_millis)?;
                self.schedule_deep_alarm_locked(state, delay)?;
            } else if state.deep_state == DeepState::Active {
                state.deep_state = DeepState::Inactive;
                self.reset_deep_locked(state)?;
                let delay = self.delay_after_upcoming_alarm(state.inactive_timeout_millis)?;
                self.schedule_deep_alarm_locked(state, delay)?;
            }
        }
        if state.light_state == LightState::Active && state.light_enabled {
            state.light_state = LightState::Inactive;
            self.reset_light_locked(state)?;
            self.schedule_light_alarm_locked(
                state,
                self.constants.light_idle_after_inactive_timeout_millis,
                self.constants.flex_time_short_millis,
                true,
            )?;
        }
        Ok(())
    }

    fn become_active_locked(
        &self,
        state: &mut State,
        reason: &str,
        uid: i32,
        inactive_timeout_millis: Option<i64>,
        change_light: bool,
    ) -> Result<(), String> {
        if state.deep_state == DeepState::Active && state.light_state == LightState::Active {
            return Ok(());
        }
        state.deep_state = DeepState::Active;
        state.inactive_timeout_millis =
            inactive_timeout_millis.unwrap_or(self.constants.inactive_timeout_millis);
        self.reset_deep_locked(state)?;
        if state.light_state != LightState::IdleMaintenance {
            state.maintenance_start_elapsed_millis = None;
        }
        if change_light {
            state.light_state = LightState::Active;
            self.reset_light_locked(state)?;
            self.dependencies.handler.post(
                HandlerEvent::ReportActive {
                    uid,
                    reason: reason.to_owned(),
                },
                0,
            )?;
        }
        Ok(())
    }

    pub(in crate::native_device_idle) fn step_deep(&self, reason: &str) -> Result<(), String> {
        self.require_ready()?;
        let mut state = self.lock_state();
        if state.emergency_call {
            return self.become_active_locked(&mut state, "emergency", 1_000, None, true);
        }
        if self.is_upcoming_alarm()? {
            if state.deep_state != DeepState::Active {
                self.become_active_locked(&mut state, "alarm", 1_000, None, true)?;
                self.become_inactive_locked(&mut state)?;
            }
            return Ok(());
        }
        if state.blocking_constraints != 0 && !state.force_idle {
            let names = state
                .constraints
                .values()
                .filter(|constraint| constraint.monitoring && constraint.active)
                .map(|constraint| constraint.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            self.dependencies
                .diagnostics
                .diagnostic(&format!("deep-idle step blocked by constraints: {names}"));
            return Ok(());
        }

        match state.deep_state {
            DeepState::Active => Ok(()),
            DeepState::Inactive => {
                self.start_monitoring_motion_locked(&mut state)?;
                self.schedule_deep_alarm_locked(
                    &mut state,
                    self.constants.idle_after_inactive_timeout_millis,
                )?;
                state.deep_state = DeepState::IdlePending;
                self.update_constraints_locked(&mut state)
            }
            DeepState::IdlePending => {
                self.cancel_location_locked(&mut state)?;
                state.located = false;
                state.deep_state = DeepState::Sensing;
                self.update_constraints_locked(&mut state)?;
                let has_motion = self.use_motion_sensor
                    && self.phase500()?.sensor_location
                        .motion_sensor_available()?;
                if has_motion {
                    self.schedule_sensing_alarm_locked(
                        &mut state,
                        self.constants.sensing_timeout_millis,
                    )?;
                    state.not_moving = false;
                    self.phase500()?.sensor_location.start_any_motion_check()?;
                    return Ok(());
                }
                if state.blocking_constraints != 0 {
                    self.cancel_deep_alarm_locked(&mut state)?;
                    return Ok(());
                }
                state.not_moving = true;
                self.advance_sensing_locked(&mut state, reason)
            }
            DeepState::Sensing => self.advance_sensing_locked(&mut state, reason),
            DeepState::Locating => self.enter_idle_locked(&mut state, reason, false),
            DeepState::QuickDozeDelay => self.enter_idle_locked(&mut state, reason, true),
            DeepState::IdleMaintenance => self.enter_idle_locked(&mut state, reason, false),
            DeepState::Idle => {
                state.active_idle_operations = 1;
                self.phase500()?.wake_locks
                    .acquire(WakeLockKind::ActiveIdle)?;
                state.deep_state = DeepState::IdleMaintenance;
                self.update_constraints_locked(&mut state)?;
                let delay = state.next_idle_pending_delay_millis;
                self.schedule_deep_alarm_locked(&mut state, delay)?;
                state.maintenance_start_elapsed_millis =
                    Some(self.dependencies.clock.elapsed_realtime_millis());
                state.next_idle_pending_delay_millis = scaled_delay(
                    state.next_idle_pending_delay_millis,
                    self.constants.idle_pending_factor,
                    self.constants.idle_pending_timeout_millis,
                    self.constants.max_idle_pending_timeout_millis,
                );
                self.dependencies
                    .handler
                    .post(HandlerEvent::ReportIdleOff, 0)
            }
        }
    }

    fn advance_sensing_locked(&self, state: &mut State, reason: &str) -> Result<(), String> {
        self.cancel_sensing_alarm_locked(state)?;
        state.deep_state = DeepState::Locating;
        self.update_constraints_locked(state)?;
        if self.location_prefetch_enabled {
            self.schedule_deep_alarm_locked(state, self.constants.locating_timeout_millis)?;
            let providers = self.phase500()?.sensor_location
                .start_location_monitoring()?;
            state.has_fused_location = providers.fused;
            state.has_gps = providers.gps;
            state.locating = providers.fused || providers.gps;
            if state.locating {
                return Ok(());
            }
        }
        self.enter_idle_locked(state, reason, false)
    }

    fn enter_idle_locked(
        &self,
        state: &mut State,
        reason: &str,
        reset_delays: bool,
    ) -> Result<(), String> {
        self.cancel_deep_alarm_locked(state)?;
        self.cancel_location_locked(state)?;
        self.phase500()?.sensor_location.stop_any_motion_check()?;
        if reset_delays
            || matches!(
                state.deep_state,
                DeepState::Locating | DeepState::QuickDozeDelay
            )
        {
            state.next_idle_pending_delay_millis = self.constants.idle_pending_timeout_millis;
            state.next_idle_delay_millis = self.constants.idle_timeout_millis;
        }
        state.deep_state = DeepState::Idle;
        self.update_constraints_locked(state)?;
        let delay = state.next_idle_delay_millis;
        self.schedule_deep_alarm_locked(state, delay)?;
        state.next_idle_delay_millis = scaled_delay(
            state.next_idle_delay_millis,
            self.constants.idle_factor,
            self.constants.idle_timeout_millis,
            self.constants.max_idle_timeout_millis,
        );
        state.idle_start_elapsed_millis = Some(self.dependencies.clock.elapsed_realtime_millis());
        if state.light_state != LightState::Override {
            state.light_state = LightState::Override;
            self.cancel_light_alarm_locked(state)?;
        }
        let _ = reason;
        self.phase500()?.wake_locks
            .acquire(WakeLockKind::GoingIdle)?;
        self.dependencies.handler.post(
            HandlerEvent::ReportIdleOn {
                mode: IdleMode::Deep,
            },
            0,
        )
    }

    pub(in crate::native_device_idle) fn step_light(&self, _reason: &str) -> Result<(), String> {
        self.require_ready()?;
        let mut state = self.lock_state();
        if matches!(state.light_state, LightState::Active | LightState::Override) {
            return Ok(());
        }
        if state.emergency_call {
            return self.become_active_locked(&mut state, "emergency", 1_000, None, true);
        }
        match state.light_state {
            LightState::Inactive | LightState::IdleMaintenance => {
                if state.light_state == LightState::Inactive {
                    state.current_light_idle_budget_millis =
                        self.constants.light_idle_maintenance_min_budget_millis;
                    state.next_light_idle_delay_millis = self.constants.light_idle_timeout_millis;
                    state.next_light_idle_flex_millis =
                        self.constants.light_idle_timeout_initial_flex_millis;
                    state.maintenance_start_elapsed_millis = None;
                } else if let Some(start) = state.maintenance_start_elapsed_millis {
                    let duration = self
                        .dependencies
                        .clock
                        .elapsed_realtime_millis()
                        .saturating_sub(start);
                    adjust_light_budget(
                        &mut state.current_light_idle_budget_millis,
                        duration,
                        self.constants.light_idle_maintenance_min_budget_millis,
                    );
                }
                state.maintenance_start_elapsed_millis = None;
                let delay = state.next_light_idle_delay_millis;
                let flex = state.next_light_idle_flex_millis;
                self.schedule_light_alarm_locked(&mut state, delay, flex, true)?;
                state.next_light_idle_delay_millis = scaled_delay(
                    state.next_light_idle_delay_millis,
                    self.constants.light_idle_factor,
                    0,
                    self.constants.light_max_idle_timeout_millis,
                );
                state.next_light_idle_flex_millis = scaled_delay(
                    state.next_light_idle_flex_millis,
                    self.constants.light_idle_factor,
                    0,
                    self.constants.light_idle_timeout_max_flex_millis,
                );
                state.light_state = LightState::Idle;
                self.phase500()?.wake_locks
                    .acquire(WakeLockKind::GoingIdle)?;
                self.dependencies.handler.post(
                    HandlerEvent::ReportIdleOn {
                        mode: IdleMode::Light,
                    },
                    0,
                )
            }
            LightState::Idle | LightState::WaitingForNetwork => {
                if state.network_connected || state.light_state == LightState::WaitingForNetwork {
                    state.active_idle_operations = 1;
                    self.phase500()?.wake_locks
                        .acquire(WakeLockKind::ActiveIdle)?;
                    state.maintenance_start_elapsed_millis =
                        Some(self.dependencies.clock.elapsed_realtime_millis());
                    state.current_light_idle_budget_millis =
                        state.current_light_idle_budget_millis.clamp(
                            self.constants.light_idle_maintenance_min_budget_millis,
                            self.constants.light_idle_maintenance_max_budget_millis,
                        );
                    let budget = state.current_light_idle_budget_millis;
                    self.schedule_light_alarm_locked(
                        &mut state,
                        budget,
                        self.constants.flex_time_short_millis,
                        true,
                    )?;
                    state.light_state = LightState::IdleMaintenance;
                    self.dependencies
                        .handler
                        .post(HandlerEvent::ReportIdleOff, 0)
                } else {
                    let delay = state.next_light_idle_delay_millis;
                    let flex = state.next_light_idle_flex_millis / 2;
                    self.schedule_light_alarm_locked(&mut state, delay, flex, true)?;
                    state.light_state = LightState::WaitingForNetwork;
                    Ok(())
                }
            }
            LightState::Active | LightState::Override => Ok(()),
        }
    }

    pub(in crate::native_device_idle) fn set_jobs_active(&self, active: bool) -> Result<(), String> {
        self.require_ready()?;
        let mut state = self.lock_state();
        state.jobs_active = active;
        if !active {
            self.exit_maintenance_early_locked(&mut state)?;
        }
        Ok(())
    }

    pub(in crate::native_device_idle) fn set_alarms_active(&self, active: bool) -> Result<(), String> {
        self.require_ready()?;
        let mut state = self.lock_state();
        state.alarms_active = active;
        if !active {
            self.exit_maintenance_early_locked(&mut state)?;
        }
        Ok(())
    }

    fn finish_idle_operation(&self) -> Result<(), String> {
        let mut state = self.lock_state();
        state.active_idle_operations = state.active_idle_operations.saturating_sub(1);
        if state.active_idle_operations <= 0 {
            self.exit_maintenance_early_locked(&mut state)?;
            self.phase500()?.wake_locks
                .release(WakeLockKind::ActiveIdle)?;
        }
        Ok(())
    }

    pub(in crate::native_device_idle) fn on_idle_broadcast_complete(&self, mode: IdleMode) -> Result<(), String> {
        let delay = match mode {
            IdleMode::Deep => self.constants.min_deep_maintenance_time_millis,
            IdleMode::Light => self.constants.min_light_maintenance_time_millis,
            IdleMode::Off => return Err("idle-off is not a broadcast completion mode".to_owned()),
        };
        self.dependencies
            .handler
            .post(HandlerEvent::FinishIdleOperation, delay)
    }

    fn exit_maintenance_early_locked(&self, state: &mut State) -> Result<(), String> {
        if state.active_idle_operations <= 0 && !state.jobs_active && !state.alarms_active {
            if state.deep_state == DeepState::IdleMaintenance {
                drop_state_and_step(self, state, true)
            } else if state.light_state == LightState::IdleMaintenance {
                drop_state_and_step(self, state, false)
            } else {
                Ok(())
            }
        } else {
            Ok(())
        }
    }

    pub(in crate::native_device_idle) fn on_motion(&self) -> Result<(), String> {
        self.require_ready()?;
        self.handle_motion_detected(
            self.constants.motion_inactive_timeout_millis,
            "motion",
            true,
        )
    }

    fn handle_motion_detected(
        &self,
        inactive_timeout_millis: i64,
        reason: &str,
        record_significant_motion_time: bool,
    ) -> Result<(), String> {
        let now = self.dependencies.clock.elapsed_realtime_millis();
        let mut state = self.lock_state();
        if record_significant_motion_time {
            state.last_motion_elapsed_millis = now;
        }
        if !state.stationary_listeners.is_empty() {
            self.dependencies
                .handler
                .post(HandlerEvent::ReportStationary { listener_id: None }, 0)?;
            self.phase500()?.alarms.cancel(AlarmKind::MotionTimeout)?;
            self.schedule_motion_registration_locked()?;
        }
        if state.quick_doze && !state.quick_doze_while_idling {
            return Ok(());
        }
        self.maybe_stop_monitoring_motion_locked(&mut state)?;
        let become_inactive =
            state.deep_state != DeepState::Active || state.light_state == LightState::Override;
        let change_light = state.light_state == LightState::Override;
        self.become_active_locked(
            &mut state,
            reason,
            1_000,
            Some(inactive_timeout_millis),
            change_light,
        )?;
        if become_inactive {
            self.become_inactive_locked(&mut state)?;
        }
        Ok(())
    }

    pub(in crate::native_device_idle) fn on_any_motion(&self, result: AnyMotionResult) -> Result<(), String> {
        self.require_ready()?;
        if result != AnyMotionResult::Unknown {
            self.cancel_sensing_alarm_locked(&mut self.lock_state())?;
        }
        match result {
            AnyMotionResult::Moved | AnyMotionResult::Unknown => self.handle_motion_detected(
                self.constants.inactive_timeout_millis,
                "non_stationary",
                false,
            ),
            AnyMotionResult::Stationary => {
                let should_step = {
                    let mut state = self.lock_state();
                    if matches!(state.deep_state, DeepState::Sensing | DeepState::Locating) {
                        state.not_moving = true;
                    }
                    state.deep_state == DeepState::Sensing
                        || (state.deep_state == DeepState::Locating && state.located)
                };
                if should_step {
                    self.step_deep("s:stationary")?;
                }
                Ok(())
            }
        }
    }

    pub(in crate::native_device_idle) fn on_location(&self, gps: bool, accuracy_meters: f32) -> Result<(), String> {
        self.require_ready()?;
        let should_step = {
            let mut state = self.lock_state();
            if state.deep_state != DeepState::Locating {
                self.cancel_location_locked(&mut state)?;
                return Ok(());
            }
            if accuracy_meters > self.constants.location_accuracy_meters && (gps || state.has_gps) {
                false
            } else {
                state.located = true;
                state.not_moving
            }
        };
        if should_step {
            self.step_deep(if gps { "s:gps" } else { "s:location" })?;
        }
        Ok(())
    }

    pub(in crate::native_device_idle) fn register_constraint(
        &self,
        id: u64,
        name: String,
        minimum_state: ConstraintMinimumState,
    ) -> Result<(), String> {
        self.require_ready()?;
        let mut state = self.lock_state();
        if state.constraints.contains_key(&id) {
            return Err(format!("DeviceIdle constraint {id} registered twice"));
        }
        state.constraints.insert(
            id,
            Constraint {
                name,
                minimum_state: match minimum_state {
                    ConstraintMinimumState::Active => DeepState::Active,
                    ConstraintMinimumState::SensingOrAbove => DeepState::Sensing,
                },
                monitoring: false,
                active: false,
            },
        );
        self.update_constraints_locked(&mut state)
    }

    pub(in crate::native_device_idle) fn unregister_constraint(&self, id: u64) -> Result<(), String> {
        self.require_ready()?;
        let mut state = self.lock_state();
        let Some(constraint) = state.constraints.remove(&id) else {
            return Ok(());
        };
        if constraint.monitoring {
            self.dependencies.handler.post(
                HandlerEvent::SetConstraintMonitoring {
                    id,
                    monitoring: false,
                },
                0,
            )?;
        }
        self.update_constraints_locked(&mut state)
    }

    pub(in crate::native_device_idle) fn on_constraint_state_changed(&self, id: u64, active: bool) -> Result<(), String> {
        self.require_ready()?;
        let should_progress = {
            let mut state = self.lock_state();
            let Some(constraint) = state.constraints.get_mut(&id) else {
                return Err(format!("unknown DeviceIdle constraint {id}"));
            };
            if constraint.monitoring && constraint.active != active {
                constraint.active = active;
                state.blocking_constraints += if active { 1 } else { -1 };
            }
            state.blocking_constraints == 0
                && (state.deep_state == DeepState::Active
                    || state
                        .next_deep_alarm_elapsed_millis
                        .map_or(true, |deadline| {
                            deadline < self.dependencies.clock.elapsed_realtime_millis()
                        }))
        };
        if should_progress {
            if self.lock_state().deep_state == DeepState::Active {
                self.become_inactive_if_appropriate()
            } else {
                self.step_deep("s:constraint")
            }
        } else {
            Ok(())
        }
    }

    pub(in crate::native_device_idle) fn register_stationary_listener(&self, id: u64) -> Result<(), String> {
        self.require_ready()?;
        let mut state = self.lock_state();
        if !state.stationary_listeners.insert(id) {
            return Ok(());
        }
        self.dependencies.handler.post(
            HandlerEvent::ReportStationary {
                listener_id: Some(id),
            },
            0,
        )?;
        if !state.motion_monitoring_active {
            self.start_monitoring_motion_locked(&mut state)?;
            self.schedule_motion_timeout_locked(&state)?;
        } else if !self.is_stationary_locked(&state) && state.stationary_listeners.len() == 1 {
            self.schedule_motion_timeout_locked(&state)?;
        }
        Ok(())
    }

    pub(in crate::native_device_idle) fn unregister_stationary_listener(&self, id: u64) -> Result<(), String> {
        self.require_ready()?;
        let mut state = self.lock_state();
        if state.stationary_listeners.remove(&id)
            && state.stationary_listeners.is_empty()
            && (matches!(state.deep_state, DeepState::Active | DeepState::Inactive)
                || state.quick_doze)
        {
            self.maybe_stop_monitoring_motion_locked(&mut state)?;
        }
        Ok(())
    }

    fn report_stationary(&self, listener_id: Option<u64>) -> Result<(), String> {
        let (stationary, listeners) = {
            let state = self.lock_state();
            let stationary = self.is_stationary_locked(&state);
            let listeners = listener_id
                .map(|id| vec![id])
                .unwrap_or_else(|| state.stationary_listeners.iter().copied().collect());
            (stationary, listeners)
        };
        for id in listeners {
            self.phase500()?.callbacks
                .stationary_changed(id, stationary)?;
        }
        Ok(())
    }

    fn is_stationary_locked(&self, state: &State) -> bool {
        state.motion_monitoring_active
            && self
                .dependencies
                .clock
                .elapsed_realtime_millis()
                .saturating_sub(
                    state
                        .motion_monitoring_activated_elapsed_millis
                        .max(state.last_motion_elapsed_millis),
                )
                >= self.constants.motion_inactive_timeout_millis
    }

    fn report_idle_on(&self, mode: IdleMode) -> Result<(), DeviceIdleError> {
        let (deep_changed, light_changed) = match mode {
            IdleMode::Deep => (
                self.phase500()?.power.set_device_idle_mode(true)?,
                self.phase500()?.power.set_light_device_idle_mode(false)?,
            ),
            IdleMode::Light => (
                self.phase500()?.power.set_device_idle_mode(false)?,
                self.phase500()?.power.set_light_device_idle_mode(true)?,
            ),
            IdleMode::Off => return Err("cannot report idle-on with off mode".to_owned().into()),
        };
        self.phase500()?.network_policy
            .set_device_idle_mode(true)?;
        if let Err(error) = self.phase500()?.battery_stats
            .note_device_idle_mode(mode, None, 1_000)
        {
            self.dependencies
                .diagnostics
                .diagnostic(&format!("BatteryStats idle-on: {error}"));
        }
        if deep_changed {
            self.phase500()?.broadcasts
                .idle_mode_changed(IdleMode::Deep, false)?;
        }
        if light_changed {
            self.phase500()?.broadcasts
                .idle_mode_changed(IdleMode::Light, false)?;
        }
        self.phase500()?.wake_locks
            .release(WakeLockKind::GoingIdle)?;
        Ok(())
    }

    fn report_idle_off(&self) -> Result<(), DeviceIdleError> {
        let deep_changed = self.phase500()?.power.set_device_idle_mode(false)?;
        let light_changed = self.phase500()?.power.set_light_device_idle_mode(false)?;
        self.phase500()?.network_policy
            .set_device_idle_mode(false)?;
        if let Err(error) =
            self.phase500()?.battery_stats
                .note_device_idle_mode(IdleMode::Off, None, 1_000)
        {
            self.dependencies
                .diagnostics
                .diagnostic(&format!("BatteryStats idle-off: {error}"));
        }
        if deep_changed {
            self.lock_state().active_idle_operations += 1;
            self.phase500()?.broadcasts
                .idle_mode_changed(IdleMode::Deep, true)?;
        }
        if light_changed {
            self.lock_state().active_idle_operations += 1;
            self.phase500()?.broadcasts
                .idle_mode_changed(IdleMode::Light, true)?;
        }
        self.finish_idle_operation()?;
        Ok(())
    }

    fn report_active(&self, uid: i32, reason: &str) -> Result<(), DeviceIdleError> {
        let deep_changed = self.phase500()?.power.set_device_idle_mode(false)?;
        let light_changed = self.phase500()?.power.set_light_device_idle_mode(false)?;
        self.phase500()?.network_policy
            .set_device_idle_mode(false)?;
        if let Err(error) =
            self.phase500()?.battery_stats
                .note_device_idle_mode(IdleMode::Off, Some(reason), uid)
        {
            self.dependencies
                .diagnostics
                .diagnostic(&format!("BatteryStats active: {error}"));
        }
        if deep_changed {
            self.phase500()?.broadcasts
                .idle_mode_changed(IdleMode::Deep, false)?;
        }
        if light_changed {
            self.phase500()?.broadcasts
                .idle_mode_changed(IdleMode::Light, false)?;
        }
        Ok(())
    }

    fn publish_permanent_changed(&self) -> Result<(), String> {
        // DeviceIdleController.reportPowerSaveWhitelistChangedLocked runs before
        // updateWhitelistAppIdsLocked; both retain the owner monitor, not a Rust State borrow.
        self.phase500()?.broadcasts.power_save_allowlist_changed()?;
        self.rebuild_permanent_allowlists();
        self.publish_permanent_snapshot()
    }

    fn publish_permanent_snapshot(&self) -> Result<(), String> {
        let snapshot = self.allowlist_snapshot();
        self.phase500()?.activity_manager
            .set_device_idle_allowlist(&snapshot.all_app_ids, &snapshot.except_idle_app_ids)?;
        let snapshot = self.allowlist_snapshot();
        self.phase500()?.power
            .set_device_idle_allowlist(&snapshot.all_app_ids)?;
        let snapshot = self.allowlist_snapshot();
        self.phase500()?.app_standby
            .set_power_save_exemption_lists(
                &snapshot.except_idle_app_ids,
                &snapshot.user_app_ids,
                &snapshot.temporary_app_ids,
            )
    }

    fn publish_except_idle_changed(&self) -> Result<(), String> {
        self.phase500()?.broadcasts
            .power_save_allowlist_changed()?;
        self.rebuild_except_idle_allowlist();
        let snapshot = self.allowlist_snapshot();
        self.phase500()?.app_standby
            .set_power_save_exemption_lists(
                &snapshot.except_idle_app_ids,
                &snapshot.user_app_ids,
                &snapshot.temporary_app_ids,
            )
    }

    fn publish_temp_snapshot_only(&self) -> Result<(), String> {
        let snapshot = self.allowlist_snapshot();
        self.phase500()?.power
            .set_device_idle_temp_allowlist(&snapshot.temporary_app_ids)?;
        let snapshot = self.allowlist_snapshot();
        self.phase500()?.app_standby
            .set_power_save_exemption_lists(
                &snapshot.except_idle_app_ids,
                &snapshot.user_app_ids,
                &snapshot.temporary_app_ids,
            )
    }

    fn schedule_config_write(&self) -> Result<(), String> {
        self.dependencies
            .handler
            .remove(HandlerEventKind::WriteConfig)?;
        self.dependencies
            .handler
            .post(HandlerEvent::WriteConfig, CONFIG_WRITE_DELAY_MILLIS)
    }

    fn write_config(&self) -> Result<(), String> {
        let persisted = {
            let _monitor = self.monitor.enter();
            let state = self.lock_state();
            PersistedDeviceIdleConfig {
                user_allowlisted_packages: ordered_keys(&state.user_all, &state.user_all_order),
                removed_system_allowlisted_packages: ordered_keys(&state.removed_system,
                    &state.removed_system_order),
            }
        };
        self.store.write(&persisted)
    }

    fn delay_after_upcoming_alarm(&self, normal_delay: i64) -> Result<i64, String> {
        let now = self.dependencies.clock.elapsed_realtime_millis();
        let next = self.phase500()?.alarms
            .next_wake_from_idle_elapsed_millis()?;
        if now.wrapping_add(self.constants.min_time_to_alarm_millis) >= next {
            Ok(next.wrapping_sub(now).wrapping_add(normal_delay))
        } else {
            Ok(normal_delay)
        }
    }

    fn is_upcoming_alarm(&self) -> Result<bool, String> {
        Ok(self
            .dependencies
            .clock
            .elapsed_realtime_millis()
            .wrapping_add(self.constants.min_time_to_alarm_millis)
            >= self.phase500()?.alarms
                .next_wake_from_idle_elapsed_millis()?)
    }

    fn schedule_deep_alarm_locked(&self, state: &mut State, delay: i64) -> Result<(), String> {
        let motion_available = self.phase500()?.sensor_location
            .motion_sensor_available()?;
        if self.use_motion_sensor
            && !motion_available
            && !matches!(
                state.deep_state,
                DeepState::QuickDozeDelay | DeepState::Idle | DeepState::IdleMaintenance
            )
        {
            return Ok(());
        }
        let trigger = self
            .dependencies
            .clock
            .elapsed_realtime_millis()
            .wrapping_add(delay);
        let delivery = match state.deep_state {
            DeepState::Idle => AlarmDelivery::IdleUntil,
            DeepState::Locating => AlarmDelivery::Exact,
            _ if self.constants.use_window_alarms => AlarmDelivery::Window {
                flex_millis: self.constants.flex_time_short_millis,
            },
            _ => AlarmDelivery::Normal,
        };
        self.phase500()?.alarms.set(AlarmRequest {
            kind: AlarmKind::Deep,
            trigger_elapsed_millis: trigger,
            wakeup: true,
            delivery,
        })?;
        state.next_deep_alarm_elapsed_millis = Some(trigger);
        Ok(())
    }

    fn schedule_light_alarm_locked(
        &self,
        state: &mut State,
        delay: i64,
        flex: i64,
        wakeup: bool,
    ) -> Result<(), String> {
        let trigger = self
            .dependencies
            .clock
            .elapsed_realtime_millis()
            .wrapping_add(delay);
        self.phase500()?.alarms.set(AlarmRequest {
            kind: AlarmKind::Light,
            trigger_elapsed_millis: trigger,
            wakeup,
            delivery: if self.constants.use_window_alarms {
                AlarmDelivery::Window { flex_millis: flex }
            } else {
                AlarmDelivery::Normal
            },
        })?;
        state.next_light_alarm_elapsed_millis = Some(trigger);
        Ok(())
    }

    fn schedule_sensing_alarm_locked(&self, state: &mut State, delay: i64) -> Result<(), String> {
        let trigger = self
            .dependencies
            .clock
            .elapsed_realtime_millis()
            .wrapping_add(delay);
        self.phase500()?.alarms.set(AlarmRequest {
            kind: AlarmKind::SensingTimeout,
            trigger_elapsed_millis: trigger,
            wakeup: true,
            delivery: if self.constants.use_window_alarms {
                AlarmDelivery::Window {
                    flex_millis: self.constants.flex_time_short_millis,
                }
            } else {
                AlarmDelivery::Normal
            },
        })?;
        state.next_sensing_alarm_elapsed_millis = Some(trigger);
        Ok(())
    }

    fn schedule_motion_timeout_locked(&self, _state: &State) -> Result<(), String> {
        self.phase500()?.alarms.set(AlarmRequest {
            kind: AlarmKind::MotionTimeout,
            trigger_elapsed_millis: self
                .dependencies
                .clock
                .elapsed_realtime_millis()
                .wrapping_add(self.constants.motion_inactive_timeout_millis),
            wakeup: true,
            delivery: if self.constants.use_window_alarms {
                AlarmDelivery::Window {
                    flex_millis: self.constants.motion_inactive_timeout_flex_millis,
                }
            } else {
                AlarmDelivery::Normal
            },
        })
    }

    fn schedule_motion_registration_locked(&self) -> Result<(), String> {
        self.phase500()?.alarms.set(AlarmRequest {
            kind: AlarmKind::MotionRegistration,
            trigger_elapsed_millis: self
                .dependencies
                .clock
                .elapsed_realtime_millis()
                .wrapping_add(self.constants.motion_inactive_timeout_millis / 2),
            wakeup: true,
            delivery: if self.constants.use_window_alarms {
                AlarmDelivery::Window {
                    flex_millis: self.constants.motion_inactive_timeout_flex_millis,
                }
            } else {
                AlarmDelivery::Normal
            },
        })
    }

    fn cancel_deep_alarm_locked(&self, state: &mut State) -> Result<(), String> {
        if state.next_deep_alarm_elapsed_millis.take().is_some() {
            self.phase500()?.alarms.cancel(AlarmKind::Deep)?;
        }
        Ok(())
    }

    fn cancel_light_alarm_locked(&self, state: &mut State) -> Result<(), String> {
        if state.next_light_alarm_elapsed_millis.take().is_some() {
            self.phase500()?.alarms.cancel(AlarmKind::Light)?;
        }
        Ok(())
    }

    fn cancel_sensing_alarm_locked(&self, state: &mut State) -> Result<(), String> {
        if state.next_sensing_alarm_elapsed_millis.take().is_some() {
            self.phase500()?.alarms.cancel(AlarmKind::SensingTimeout)?;
        }
        Ok(())
    }

    fn cancel_location_locked(&self, state: &mut State) -> Result<(), String> {
        if state.locating {
            self.phase500()?.sensor_location
                .stop_location_monitoring()?;
            state.locating = false;
        }
        Ok(())
    }

    fn reset_deep_locked(&self, state: &mut State) -> Result<(), String> {
        state.next_idle_pending_delay_millis = 0;
        state.next_idle_delay_millis = 0;
        state.idle_start_elapsed_millis = None;
        state.quick_doze_while_idling = false;
        self.cancel_deep_alarm_locked(state)?;
        self.cancel_sensing_alarm_locked(state)?;
        self.cancel_location_locked(state)?;
        self.maybe_stop_monitoring_motion_locked(state)?;
        self.phase500()?.sensor_location.stop_any_motion_check()?;
        self.update_constraints_locked(state)
    }

    fn reset_light_locked(&self, state: &mut State) -> Result<(), String> {
        state.next_light_idle_delay_millis = self.constants.light_idle_timeout_millis;
        state.maintenance_start_elapsed_millis = None;
        state.next_light_idle_flex_millis = self.constants.light_idle_timeout_initial_flex_millis;
        state.current_light_idle_budget_millis =
            self.constants.light_idle_maintenance_min_budget_millis;
        self.cancel_light_alarm_locked(state)
    }

    fn start_monitoring_motion_locked(&self, state: &mut State) -> Result<(), String> {
        if !state.motion_monitoring_active
            && self.phase500()?.sensor_location
                .motion_sensor_available()?
            && self.phase500()?.sensor_location
                .start_significant_motion()?
        {
            state.motion_monitoring_active = true;
            state.motion_monitoring_activated_elapsed_millis =
                self.dependencies.clock.elapsed_realtime_millis();
        }
        Ok(())
    }

    fn maybe_stop_monitoring_motion_locked(&self, state: &mut State) -> Result<(), String> {
        if state.stationary_listeners.is_empty() && state.motion_monitoring_active {
            self.phase500()?.sensor_location
                .stop_significant_motion()?;
            self.phase500()?.alarms.cancel(AlarmKind::MotionTimeout)?;
            self.phase500()?.alarms
                .cancel(AlarmKind::MotionRegistration)?;
            state.motion_monitoring_active = false;
        }
        Ok(())
    }

    fn update_constraints_locked(&self, state: &mut State) -> Result<(), String> {
        let mut blocking = 0;
        let mut changes = Vec::new();
        for (id, constraint) in &mut state.constraints {
            let monitoring = constraint.minimum_state == state.deep_state;
            if monitoring != constraint.monitoring {
                constraint.monitoring = monitoring;
                constraint.active = monitoring;
                changes.push((*id, monitoring));
            }
            if constraint.monitoring && constraint.active {
                blocking += 1;
            }
        }
        state.blocking_constraints = blocking;
        for (id, monitoring) in changes {
            self.dependencies
                .handler
                .post(HandlerEvent::SetConstraintMonitoring { id, monitoring }, 0)?;
        }
        Ok(())
    }

    fn verify_alarm_state_locked(&self, state: &State) -> Result<(), String> {
        if state.deep_state == DeepState::Active && state.next_deep_alarm_elapsed_millis.is_some() {
            self.dependencies
                .diagnostics
                .diagnostic("DeviceIdle ACTIVE state retained a deep alarm");
        }
        match self.phase500()?.alarms.is_idling() {
            Ok(true) if state.deep_state != DeepState::Idle => self
                .dependencies
                .diagnostics
                .diagnostic("AlarmManager is idling outside DeviceIdle deep IDLE"),
            Ok(false) if state.deep_state == DeepState::Idle => self
                .dependencies
                .diagnostics
                .diagnostic("AlarmManager is not idling in DeviceIdle deep IDLE"),
            Ok(_) => {}
            Err(error) => self
                .dependencies
                .diagnostics
                .diagnostic(&format!("verify AlarmManager DeviceIdle state: {error}")),
        }
        Ok(())
    }

    fn require_ready(&self) -> Result<(), String> {
        if self.ready.load(Ordering::Acquire) {
            Ok(())
        } else {
            Err("DeviceIdle real downstream owners are not system-services-ready".to_owned())
        }
    }

    fn lock_state(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

fn snapshot_from_state(state: &State) -> AllowlistSnapshot {
    let all_app_ids = sorted_ids(
        state
            .system_all
            .values()
            .chain(state.user_all.values())
            .copied(),
    );
    let except_idle_app_ids = sorted_ids(
        state
            .system_except_idle
            .values()
            .chain(state.user_all.values())
            .copied(),
    );
    let user_app_ids = sorted_ids(state.user_all.values().copied());
    let temporary_app_ids = state.temporary.keys().copied().collect();
    AllowlistSnapshot {
        all_app_ids,
        except_idle_app_ids,
        user_app_ids,
        temporary_app_ids,
    }
}

fn ordered_insert(entries: &mut BTreeMap<String, i32>,
    order: &mut BTreeMap<String, u64>, next: &mut u64, name: String, app_id: i32,
) -> Option<i32> {
    let previous = entries.insert(name.clone(), app_id);
    if previous.is_none() {
        order.insert(name, *next);
        *next = next.checked_add(1).expect("DeviceIdle ArrayMap insertion sequence exhausted");
    }
    previous
}

fn ordered_remove(entries: &mut BTreeMap<String, i32>,
    order: &mut BTreeMap<String, u64>, name: &str,
) -> Option<i32> {
    let removed = entries.remove(name);
    if removed.is_some() { order.remove(name); }
    removed
}

fn ordered_keys(entries: &BTreeMap<String, i32>, order: &BTreeMap<String, u64>)
    -> Vec<String> {
    // ArrayMap.keyAt is signed Java String.hashCode order; colliding hash runs retain their
    // insertion order. Lexicographic BTreeMap iteration would change Binder array order.
    let mut names: Vec<_> = entries.keys().cloned().collect();
    names.sort_by_key(|name| (java_string_hash(name), order[name]));
    names
}

pub(in crate::native_device_idle) fn java_string_hash(value: &str) -> i32 {
    value.encode_utf16().fold(0_i32, |hash, unit| {
        hash.wrapping_mul(31).wrapping_add(i32::from(unit))
    })
}

fn scaled_delay(value: i64, factor: f64, minimum: i64, maximum: i64) -> i64 {
    ((value as f64 * factor) as i64).clamp(minimum, maximum)
}

/// `exitMaintenanceEarlyIfNeededLocked` is invoked with the owner lock held in AOSP. Rust cannot
/// recursively acquire the mutex through the public step method, so this helper performs the same
/// next transition directly against the borrowed state.
fn drop_state_and_step(
    runtime: &DeviceIdleRuntime,
    state: &mut State,
    deep: bool,
) -> Result<(), String> {
    if deep {
        runtime.enter_idle_locked(state, "s:early", false)
    } else {
        // Light maintenance -> light idle is the first branch of stepLightIdleStateLocked.
        if let Some(start) = state.maintenance_start_elapsed_millis {
            let duration = runtime
                .dependencies
                .clock
                .elapsed_realtime_millis()
                .saturating_sub(start);
            adjust_light_budget(
                &mut state.current_light_idle_budget_millis,
                duration,
                runtime.constants.light_idle_maintenance_min_budget_millis,
            );
        }
        state.maintenance_start_elapsed_millis = None;
        let delay = state.next_light_idle_delay_millis;
        let flex = state.next_light_idle_flex_millis;
        runtime.schedule_light_alarm_locked(state, delay, flex, true)?;
        state.next_light_idle_delay_millis = scaled_delay(
            state.next_light_idle_delay_millis,
            runtime.constants.light_idle_factor,
            0,
            runtime.constants.light_max_idle_timeout_millis,
        );
        state.next_light_idle_flex_millis = scaled_delay(
            state.next_light_idle_flex_millis,
            runtime.constants.light_idle_factor,
            0,
            runtime.constants.light_idle_timeout_max_flex_millis,
        );
        state.light_state = LightState::Idle;
        runtime.phase500()?.wake_locks
            .acquire(WakeLockKind::GoingIdle)?;
        runtime.dependencies.handler.post(
            HandlerEvent::ReportIdleOn {
                mode: IdleMode::Light,
            },
            0,
        )
    }
}

fn adjust_light_budget(budget: &mut i64, duration: i64, minimum_budget: i64) {
    if duration < minimum_budget {
        *budget = budget.saturating_add(minimum_budget - duration);
    } else {
        *budget = budget.saturating_sub(duration - minimum_budget);
    }
}
