// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AppStateTrackerImpl state shared by DeviceIdle and ActiveServices.

#![allow(missing_docs)]

#[cfg(native_services_image)]
use crate::native_activity_manager_service::ActivityManagerLocalServiceLease as ActivityManagerInternal;
#[cfg(not(native_services_image))]
use native_framework::native_activity_manager_internal_client::ActivityManagerInternal;
#[cfg(target_os = "android")]
use native_framework::native_activity_manager_framework_client;
#[cfg(target_os = "android")]
use native_framework::native_content_settings_client;
#[cfg(target_os = "android")]
use native_framework::native_intent;
#[cfg(target_os = "android")]
use native_framework::native_log_output;

mod listener;
pub(crate) use listener::{AlarmListener, BackgroundRestrictedAppListener, JobListener};

use crate::native_appops_service::{
    AppOpsRunAnyInBackgroundObserver, AppOpsRunAnyInBackgroundRegistration,
    NativeAppOpsAppStateTrackerProjection,
};
use native_handler_runtime::{CallbackFailure, Handler, HandlerError, MessageOptions, TypedEventDispatcher, TypedHandler};
use native_framework::native_activity_thread_runtime::{NativeApplicationContext, NativeSystemActivityThread};
use native_monitor_client::Monitor;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex, MutexGuard, RwLock, Weak},
};

pub(crate) const TAG: &str = "AppStateTracker";
const LOCAL_SERVICE_NAME: &str = "com.android.server.AppStateTracker";
const MODE_ALLOWED: i32 = 0;
const MSG_RUN_ANY_CHANGED: i32 = 3;
const MSG_ALL_UNEXEMPTED: i32 = 4;
const MSG_ALL_EXEMPTION_LIST_CHANGED: i32 = 5;
const MSG_TEMP_EXEMPTION_LIST_CHANGED: i32 = 6;
const PER_USER_RANGE: i32 = 100_000;

#[derive(Clone)]
enum Event {
    AllUnexempted,
    AllExemptionListChanged,
    TempExemptionListChanged,
    RunAnyAppOpsChanged {
        uid: i32,
        package_name: Option<String>,
    },
    UidChanged(i32),
    UidActive(i32),
    UidGone(i32, bool),
    UidIdle(i32, bool),
    UidCached(i32, bool),
    UserRemoved(i32),
    ForceAllChanged,
    ExemptedBucketChanged,
    AutoRestrictedBucketChanged(bool),
}

pub trait AppStateTrackerDeviceIdleListener: Send + Sync {
    fn on_power_save_unexempted(&self);
    fn on_power_save_exemption_list_changed(&self);
    fn on_temp_power_save_exemption_list_changed(&self);
}

#[derive(Clone, Eq, Ord, PartialEq, PartialOrd)]
struct UidPackage {
    uid: i32,
    package_name: Option<String>,
}

#[derive(Clone)]
enum ListenerEntry {
    DeviceIdle(Arc<dyn AppStateTrackerDeviceIdleListener>),
    Background(Arc<dyn BackgroundRestrictedAppListener>),
    Alarm(Arc<dyn AlarmListener>),
    Job(Arc<dyn JobListener>),
}

#[derive(Clone)]
struct ListenerRegistration {
    hash: i32,
    listener: ListenerEntry,
}

fn insert_listener(listeners: &mut Vec<ListenerRegistration>, listener: ListenerEntry) {
    // Object.hashCode identity is assigned once, not derived from a trait vtable or function.
    // ArraySet inserts after an existing equal-hash group; keep that collision order.
    extern "C" { fn arc4random() -> u32; }
    let hash = (unsafe { arc4random() } & 0x7fff_ffff) as i32;
    let index = listeners.iter().position(|entry| entry.hash > hash).unwrap_or(listeners.len());
    listeners.insert(index, ListenerRegistration { hash, listener });
}

#[derive(Default)]
struct State {
    started: bool,
    except_idle_app_ids: Vec<i32>,
    user_app_ids: Vec<i32>,
    temporary_app_ids: Vec<i32>,
    listeners: Vec<ListenerRegistration>,
    run_any_restricted_packages: BTreeSet<UidPackage>,
    run_any_registration: Option<AppOpsRunAnyInBackgroundRegistration>,
    active_uids: BTreeMap<i32, bool>,
    exempted_bucket_packages: BTreeSet<(i32, Option<String>)>,
    force_all_for_small_battery: bool,
    plugged_in: bool,
    battery_saver_enabled: bool,
    force_all_apps_standby: bool,
}

struct Inner {
    monitor: Monitor,
    stat_logger: native_framework::native_stat_logger::StatLogger<10>,
    state: Mutex<State>,
    background_restricted_snapshot: RwLock<Arc<BTreeSet<UidPackage>>>,
    handler: Mutex<Option<TypedHandler<Event>>>,
    context: NativeApplicationContext,
    system_thread: Arc<NativeSystemActivityThread>,
    settings: native_content_settings_client::NativeSettingsIntClient,
    activity_binder: Mutex<Option<binder::SpIBinder>>,
    activity: Mutex<Option<ActivityManagerInternal>>,
    power: Mutex<Option<Arc<crate::native_power::PowerManagerInternal>>>,
    standby: Mutex<Option<Arc<crate::native_appstandby_networkpolicy::NativeAppStandbyNetworkPolicyOwner>>>,
    app_ops_manager: Mutex<Option<native_framework::native_activity_thread_runtime::NativeContextAppOpsManager>>,
    raw_app_ops: Mutex<Option<binder::SpIBinder>>,
    uid_observer: Mutex<Option<native_activity_manager_framework_client::RawUidObserver>>,
    flag_observer: Mutex<Option<Arc<native_framework::native_content_runtime::NativeContentObserverTransport>>>,
    flag_registration: Mutex<Option<native_framework::native_content_runtime::ContentObserverRegistration>>,
    receivers: Mutex<Vec<Arc<native_framework::native_activity_thread_runtime::NativeRegisteredReceiver>>>,
}

#[derive(Clone)]
pub struct NativeAppStateTrackerDeviceIdleOwner {
    inner: Arc<Inner>,
}

struct Dispatcher {
    inner: Weak<Inner>,
}

struct RunAnyAppOpsWatcher {
    inner: Weak<Inner>,
    app_ops: NativeAppOpsAppStateTrackerProjection,
}

impl TypedEventDispatcher<Event> for Dispatcher {
    fn dispatch(&self, _: Event) {
        unreachable!("AppStateTracker uses fallible Handler dispatch")
    }

    fn try_dispatch(&self, event: Event) -> Result<(), native_handler_runtime::CallbackFailure> {
        let Some(inner) = self.inner.upgrade() else {
            return Ok(());
        };
        // USER_REMOVED is deliberately handled before the original started check.
        if let Event::UserRemoved(user) = event {
            let _monitor = inner.monitor.enter();
            let mut state = lock(&inner.state);
            state.run_any_restricted_packages.retain(|key| key.uid / PER_USER_RANGE != user);
            inner.replace_background_restricted_snapshot(&state);
            state.active_uids.retain(|uid, _| *uid / PER_USER_RANGE != user);
            state.exempted_bucket_packages.retain(|(entry_user, _)| *entry_user != user);
            return Ok(());
        }
        {
            let _monitor = inner.monitor.enter();
            let state = lock(&inner.state);
            if !state.started { return Ok(()); }
        }
        let start = native_framework::native_stat_logger::get_time();
        let statistic = match &event {
            Event::UidChanged(_) => Some(1), Event::RunAnyAppOpsChanged { .. } => Some(2),
            Event::AllUnexempted => Some(3), Event::AllExemptionListChanged => Some(4),
            Event::TempExemptionListChanged => Some(5), Event::ExemptedBucketChanged => Some(6),
            Event::ForceAllChanged => Some(7), _ => None,
        };
        match event {
            Event::UidActive(uid) => inner.change_uid_active(uid, true, false)?,
            Event::UidGone(uid, disabled) | Event::UidIdle(uid, disabled) => {
                inner.change_uid_active(uid, false, matches!(event, Event::UidGone(..)))?;
                if disabled {
                    for listener in inner.clone_listeners() {
                        if let ListenerEntry::Alarm(listener) = listener { listener.remove_alarms_for_uid(uid)?; }
                    }
                }
            }
            Event::UidCached(uid, cached) => {
                for listener in inner.clone_listeners() {
                    if let ListenerEntry::Alarm(listener) = listener { listener.handle_uid_cached_changed(uid, cached)?; }
                }
            }
            event => for listener in inner.clone_listeners() {
                match (&event, listener) {
                    (Event::RunAnyAppOpsChanged { uid, package_name }, ListenerEntry::Job(listener)) => {
                        listener.update_jobs_for_uid_package(*uid, package_name.as_deref(),
                            inner.is_uid_active(*uid))?;
                    }
                    (Event::RunAnyAppOpsChanged { uid, package_name }, ListenerEntry::Background(listener)) => {
                        listener.update_background_restricted_for_uid_package(*uid, package_name.as_deref(),
                            inner.is_background_restricted(*uid, package_name.as_deref()))?;
                    }
                    (Event::RunAnyAppOpsChanged { uid, package_name }, ListenerEntry::Alarm(listener)) => {
                        if !inner.are_alarms_restricted(*uid, package_name.as_deref(), false)? {
                            listener.unblock_alarms_for_uid_package(*uid, package_name.as_deref())?;
                        }
                    }
                    (Event::UidChanged(uid), ListenerEntry::Alarm(listener)) => {
                        listener.update_alarms_for_uid(*uid)?;
                        if inner.is_uid_active(*uid) { listener.unblock_alarms_for_uid(*uid)?; }
                    }
                    (Event::UidChanged(uid), ListenerEntry::Job(listener)) => {
                        listener.update_jobs_for_uid(*uid, inner.is_uid_active(*uid))?;
                    }
                    (Event::AllUnexempted, ListenerEntry::DeviceIdle(listener)) => listener.on_power_save_unexempted(),
                    (Event::AllExemptionListChanged, ListenerEntry::DeviceIdle(listener)) => listener.on_power_save_exemption_list_changed(),
                    (Event::TempExemptionListChanged, ListenerEntry::DeviceIdle(listener)) => listener.on_temp_power_save_exemption_list_changed(),
                    (Event::AllUnexempted | Event::AllExemptionListChanged | Event::TempExemptionListChanged
                        | Event::ForceAllChanged | Event::ExemptedBucketChanged
                        | Event::AutoRestrictedBucketChanged(_), ListenerEntry::Job(listener)) => {
                        listener.update_all_jobs()?;
                    }
                    (Event::AllUnexempted | Event::AllExemptionListChanged | Event::ForceAllChanged
                        | Event::ExemptedBucketChanged, ListenerEntry::Alarm(listener)) => {
                        listener.update_all_alarms()?;
                        if matches!(event, Event::AllExemptionListChanged) { listener.unblock_all_unrestricted_alarms()?; }
                    }
                    (Event::AutoRestrictedBucketChanged(true), ListenerEntry::Alarm(listener)) => listener.unblock_all_unrestricted_alarms()?,
                    _ => {}, // Original inherited Listener methods have no effects.
                }
            },
        }
        if let Some(statistic) = statistic { inner.stat_logger.log_duration_stat(statistic, start)?; }
        Ok(())
    }
}

impl AppOpsRunAnyInBackgroundObserver for RunAnyAppOpsWatcher {
    fn on_run_any_in_background_changed(&self, uid: i32, package_name: Option<&str>) -> Result<(), CallbackFailure> {
        let Some(inner) = self.inner.upgrade() else {
            return Ok(());
        };
        let restricted = match self.app_ops.check_run_any_in_background(uid, package_name) {
            Ok(mode) => mode != MODE_ALLOWED,
            // `AppOpsWatcher.opChanged` initializes this to false and catches its
            // `IAppOpsService.checkOperation` RemoteException. Preserve that original
            // allowed/unrestricted fallback rather than retaining an obsolete state.
            Err(error) if error.is_remote_exception() => false,
            Err(error) => return Err(error.into_callback_failure()),
        };
        if restricted {
            // Counter.logIncrementWithUid precedes the original mLock mutation. The shared
            // ExpressLog owner is not admitted by this startup/initial-query batch; do not
            // claim success or alter restriction state before that actual consumer exists.
            return Err(diagnostic("AppStateTracker restricted AppOps callback requires original ExpressLog Counter".to_owned()));
        }
        let package_name = package_name.map(str::to_owned);
        let _monitor = inner.monitor.enter();
        let changed = {
            let mut state = lock(&inner.state);
            let key = UidPackage {
                uid,
                package_name: package_name.clone(),
            };
            let was_restricted = state.run_any_restricted_packages.contains(&key);
            if was_restricted == restricted {
                false
            } else {
                if restricted {
                    state.run_any_restricted_packages.insert(key);
                } else {
                    state.run_any_restricted_packages.remove(&key);
                }
                inner.replace_background_restricted_snapshot(&state);
                true
            }
        };
        if !changed {
            return Ok(());
        }
        inner.post(Event::RunAnyAppOpsChanged { uid, package_name }, MSG_RUN_ANY_CHANGED, false)
    }
}

impl Inner {
    fn clone_listeners(&self) -> Vec<ListenerEntry> {
        let _monitor = self.monitor.enter();
        lock(&self.state).listeners.iter().map(|entry| entry.listener.clone()).collect()
    }

    fn post(&self, event: Event, what: i32, replace: bool) -> Result<(), CallbackFailure> {
        let handler = lock(&self.handler).clone().expect("AppStateTracker constructor Handler");
        if replace { handler.handler().remove_messages(what); }
        match handler.send(event, MessageOptions { what, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(error)) => Err(error),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    fn is_uid_active(&self, uid: i32) -> bool {
        if uid >= 0 && uid % PER_USER_RANGE < 10_000 { return true; }
        let _monitor = self.monitor.enter();
        lock(&self.state).active_uids.get(&uid).copied().unwrap_or(false)
    }

    fn change_uid_active(&self, uid: i32, active: bool, remove: bool) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        if uid >= 0 && uid % PER_USER_RANGE < 10_000 { return Ok(()); }
        let changed = {
            let mut state = lock(&self.state);
            let old = state.active_uids.get(&uid).copied().unwrap_or(false);
            if old == active { false } else {
                if remove { state.active_uids.remove(&uid); } else { state.active_uids.insert(uid, active); }
                true
            }
        };
        if changed { self.post(Event::UidChanged(uid), 0, false)?; }
        Ok(())
    }

    fn are_alarms_restricted(&self, uid: i32, package: Option<&str>, battery_saver: bool)
        -> Result<bool, CallbackFailure> {
        if self.is_uid_active(uid) { return Ok(false); }
        let _monitor = self.monitor.enter();
        if lock(&self.state).except_idle_app_ids.contains(&(uid % PER_USER_RANGE)) { return Ok(false); }
        if battery_saver {
            let standby = lock(&self.standby).clone()
                .ok_or_else(|| null_failure("AppStateTracker AppStandbyInternal is null"))?;
            if standby.is_app_idle_enabled() && !standby.is_in_parole()
                && lock(&self.state).exempted_bucket_packages.contains(&(uid / PER_USER_RANGE, package.map(str::to_owned))) {
                return Ok(false);
            }
            Ok(lock(&self.state).force_all_apps_standby)
        } else {
            let activity = lock(&self.activity).clone()
                .ok_or_else(|| null_failure("AppStateTracker ActivityManagerInternal is null"))?;
            Ok(!activity.is_bg_auto_restricted_bucket_feature_flag_enabled()
                && lock(&self.state).run_any_restricted_packages.contains(&UidPackage {
                    uid, package_name: package.map(str::to_owned) }))
        }
    }

    fn are_jobs_restricted(&self, uid: i32, package: &str, foreground_exemption: bool)
        -> Result<bool, CallbackFailure> {
        // Original isUidActive is a cached read, before entering the later mLock section.
        // Do not replace it with isUidActiveSynced or a live AMS query.
        if self.is_uid_active(uid) { return Ok(false); }
        let _monitor = self.monitor.enter();
        let app_id = uid % PER_USER_RANGE;
        {
            let state = lock(&self.state);
            if state.except_idle_app_ids.contains(&app_id)
                || state.temporary_app_ids.contains(&app_id) { return Ok(false); }
        }
        let activity = lock(&self.activity).clone()
            .ok_or_else(|| null_failure("AppStateTracker ActivityManagerInternal is null"))?;
        if !activity.is_bg_auto_restricted_bucket_feature_flag_enabled()
            && lock(&self.state).run_any_restricted_packages.contains(&UidPackage {
                uid, package_name: Some(package.to_owned()) }) {
            return Ok(true);
        }
        // Foreground exemption does not override the preceding run-any AppOp restriction.
        if foreground_exemption { return Ok(false); }
        let standby = lock(&self.standby).clone()
            .ok_or_else(|| null_failure("AppStateTracker AppStandbyInternal is null"))?;
        if standby.is_app_idle_enabled() && !standby.is_in_parole()
            && lock(&self.state).exempted_bucket_packages
                .contains(&(uid / PER_USER_RANGE, Some(package.to_owned()))) {
            return Ok(false);
        }
        Ok(lock(&self.state).force_all_apps_standby)
    }

    fn update_force_all(&self) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        let small = lock(&self.state).force_all_for_small_battery;
        let small = small && native_activity_manager_framework_client::is_small_battery_device()?;
        let changed = {
            let mut state = lock(&self.state);
            let enabled = if small { !state.plugged_in } else { state.battery_saver_enabled };
            if state.force_all_apps_standby == enabled { false }
            else { state.force_all_apps_standby = enabled; true }
        };
        if changed { self.post(Event::ForceAllChanged, 7, true)?; }
        Ok(())
    }

    fn register_flag_observer(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        use native_framework::native_content_runtime::{allocate_content_observer_id, ContentUri, NativeContentObserverTransport};
        const KEY: &str = "forced_app_standby_for_small_battery_enabled";
        let owner = Arc::clone(self);
        let observer = NativeContentObserverTransport::new_fallible_direct_original(
            allocate_content_observer_id(), Arc::new(move |change| {
                for uri in change.uris {
                    if uri.encoded() != format!("content://settings/global/{KEY}") {
                        native_log_output::warning(native_log_output::SYSTEM, TAG,
                            &format!("Unexpected feature flag uri encountered: {}", uri.encoded()));
                        continue;
                    }
                    let enabled = owner.settings.global(KEY, 0)? == 1;
                    let _monitor = owner.monitor.enter();
                    if lock(&owner.state).force_all_for_small_battery == enabled { continue; }
                    lock(&owner.state).force_all_for_small_battery = enabled;
                    owner.update_force_all()?;
                }
                Ok(())
            })).map_err(|error| error.into_callback_failure())?;
        *lock(&self.flag_observer) = Some(observer.clone());
        let uri = ContentUri::parse(format!("content://settings/global/{KEY}"))
            .map_err(|error| error.into_callback_failure())?;
        let resolver = self.context.content_resolver().map_err(diagnostic)?;
        let registration = resolver.register_content_observer(
            native_framework::native_content_adapter::framework_content_service().map_err(binder_failure)?,
            &uri, false, observer, self.context.user_id() as i32,
            self.context.application_target_sdk().map_err(diagnostic)?)
            .map_err(|error| error.into_callback_failure())?;
        *lock(&self.flag_registration) = registration;
        Ok(())
    }

    fn register_receivers(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        use native_framework::native_activity_thread_runtime::{NativeBroadcastReceiverObject, ReceiverRegistrationSpec};
        let object = NativeBroadcastReceiverObject::new(Box::new(TrackerReceiver(Arc::clone(self))));
        let id = native_framework::native_appops_framework_client::receiver_id_for_object(
            "com.android.server.AppStateTrackerImpl$1", object.identity_hash_code());
        let receiver = Arc::new(self.system_thread.broadcast_receiver_in_context(
            &self.context, &object, None).map_err(receiver_failure)?);
        lock(&self.receivers).push(receiver.clone());
        let mut filter = native_intent::IntentFilter::default();
        filter.add_action("android.intent.action.USER_REMOVED");
        filter.add_action("android.intent.action.BATTERY_CHANGED");
        receiver.register_filter(ReceiverRegistrationSpec { filter,
            package_name: self.context.package_name(), feature_id: None, receiver_id: Some(id.clone()),
            required_permission: None, user_id: self.context.user_id() as i32, flags: 0 })
            .map_err(receiver_failure)?;
        let mut filter = native_intent::IntentFilter::default();
        filter.add_action("android.intent.action.PACKAGE_REMOVED");
        filter.schemes.push("package".to_owned());
        receiver.register_filter(ReceiverRegistrationSpec { filter,
            package_name: self.context.package_name(), feature_id: None, receiver_id: Some(id),
            required_permission: None, user_id: self.context.user_id() as i32, flags: 0 })
            .map_err(receiver_failure)?;
        Ok(())
    }

    fn replace_background_restricted_snapshot(&self, state: &State) {
        *lock_write(&self.background_restricted_snapshot) =
            Arc::new(state.run_any_restricted_packages.clone());
    }

    fn is_background_restricted(&self, uid: i32, package_name: Option<&str>) -> bool {
        lock_read(&self.background_restricted_snapshot).contains(&UidPackage {
            uid,
            package_name: package_name.map(str::to_owned),
        })
    }
}

struct UidObserver(Arc<Inner>);
impl native_activity_manager_framework_client::RawUidObserverCallbacks for UidObserver {
    fn on_uid_state_changed(&self, _: i32, _: i32, _: i64, _: i32) -> binder::Result<()> { Ok(()) }
    fn on_uid_gone(&self, uid: i32, disabled: bool) -> binder::Result<()> {
        self.0.post(Event::UidGone(uid, disabled), 13, false)
            .map_err(native_framework::native_binder_death::failure::callback_failure_to_status)
    }
    fn on_uid_active(&self, uid: i32) -> binder::Result<()> {
        self.0.post(Event::UidActive(uid), 12, false)
            .map_err(native_framework::native_binder_death::failure::callback_failure_to_status)
    }
    fn on_uid_idle(&self, uid: i32, disabled: bool) -> binder::Result<()> {
        self.0.post(Event::UidIdle(uid, disabled), 14, false)
            .map_err(native_framework::native_binder_death::failure::callback_failure_to_status)
    }
    fn on_uid_cached_changed(&self, uid: i32, cached: bool) -> binder::Result<()> {
        self.0.post(Event::UidCached(uid, cached), 15, false)
            .map_err(native_framework::native_binder_death::failure::callback_failure_to_status)
    }
}

struct RestrictionListener(Arc<Inner>);
impl native_framework::native_activity_manager_internal_client::AppBackgroundRestrictionListener for RestrictionListener {
    fn on_auto_restricted_bucket_feature_flag_changed(&self, enabled: bool) -> Result<(), CallbackFailure> {
        self.0.post(Event::AutoRestrictedBucketChanged(enabled), 11, true)
    }
}

struct StandbyTracker(Arc<Inner>);
impl crate::native_appstandby_networkpolicy::AppIdleStateChangeListener for StandbyTracker {
    fn on_app_idle_state_changed(&self, package: &str, user: i32, _: bool, bucket: i32, _: i32)
        -> Result<(), CallbackFailure> {
        let _monitor = self.0.monitor.enter();
        let changed = {
            let mut state = lock(&self.0.state);
            let key = (user, Some(package.to_owned()));
            if bucket == 5 { state.exempted_bucket_packages.insert(key) }
            else { state.exempted_bucket_packages.remove(&key) }
        };
        if changed { self.0.post(Event::ExemptedBucketChanged, 10, true)?; }
        Ok(())
    }
}

struct LowPowerListener(Arc<Inner>);
impl crate::native_power::LowPowerModeListener for LowPowerListener {
    fn on_low_power_mode_changed(&self, state: crate::native_power::LowPowerState)
        -> Result<(), CallbackFailure> {
        let _monitor = self.0.monitor.enter();
        lock(&self.0.state).battery_saver_enabled = state.battery_saver_enabled;
        self.0.update_force_all()
    }
}

struct TrackerReceiver(Arc<Inner>);
impl native_framework::native_activity_thread_runtime::NativeBroadcastReceiver for TrackerReceiver {
    fn on_receive(&mut self, delivery: &native_framework::native_activity_thread_runtime::BroadcastDelivery,
        _: &mut native_framework::native_activity_thread_runtime::BroadcastPendingResult)
        -> Result<(), native_framework::native_activity_thread_runtime::ReceiverCallbackError> {
        let user = delivery.intent.extra_user_handle.unwrap_or(-1);
        match delivery.intent.action.as_deref() {
            Some("android.intent.action.USER_REMOVED") if user > 0 => self.0.post(Event::UserRemoved(user), 8, false)?,
            Some("android.intent.action.BATTERY_CHANGED") => {
                let plugged = if delivery.owner_payload.is_empty() { 0 } else {
                    native_framework::native_battery_broadcast_payload::BatteryChangedExtras::decode(&delivery.owner_payload)
                        .map_err(CallbackFailure::new)?.plugged
                };
                { let _monitor = self.0.monitor.enter(); lock(&self.0.state).plugged_in = plugged != 0; }
                self.0.update_force_all()?;
            }
            Some("android.intent.action.PACKAGE_REMOVED") if !delivery.intent.extra_replacing.unwrap_or(false) => {
                let data = delivery.intent.data_uri.as_deref().ok_or_else(|| null_failure("PACKAGE_REMOVED Intent data is null"))?;
                let package = native_intent::IntentData::from_uri_for_match(data).scheme_specific_part;
                let uid = delivery.intent.extra_uid.unwrap_or(-1);
                let _monitor = self.0.monitor.enter();
                let mut state = lock(&self.0.state);
                state.exempted_bucket_packages.remove(&(user, package.clone()));
                state.run_any_restricted_packages.remove(&UidPackage { uid, package_name: package });
                self.0.replace_background_restricted_snapshot(&state);
                state.active_uids.remove(&uid);
            }
            None => return Err(null_failure("AppStateTracker Intent action is null").into()),
            _ => {},
        }
        Ok(())
    }
}

#[derive(Debug)]
struct NativeDiagnostic(String);
impl std::fmt::Display for NativeDiagnostic {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { formatter.write_str(&self.0) }
}
impl std::error::Error for NativeDiagnostic {}
fn diagnostic(message: String) -> CallbackFailure { CallbackFailure::new(NativeDiagnostic(message)) }
fn binder_failure(status: binder::Status) -> CallbackFailure {
    native_framework::native_binder_death::failure::status_to_callback_failure(status)
}
fn null_failure(message: &str) -> CallbackFailure {
    binder_failure(binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER, Some(message)))
}
fn receiver_failure(error: native_framework::native_activity_thread_runtime::ContextReceiverError) -> CallbackFailure {
    match error {
        native_framework::native_activity_thread_runtime::ContextReceiverError::Original(original) => original,
        native_framework::native_activity_thread_runtime::ContextReceiverError::Framework(status) => binder_failure(status),
        native_framework::native_activity_thread_runtime::ContextReceiverError::Native(message) => diagnostic(message),
    }
}
fn remote_exception(status: &binder::Status) -> bool {
    status.local_exception().is_none() && status.is_remote_transport_failure()
}

impl NativeAppStateTrackerDeviceIdleOwner {
    /// Creates AppStateTracker's distinct Handler on DeviceIdle's existing Looper.
    pub fn new(handler: &Handler, context: NativeApplicationContext,
        system_thread: Arc<NativeSystemActivityThread>,
        settings: native_content_settings_client::NativeSettingsIntClient) -> Self {
        let inner = Arc::new(Inner {
            monitor: Monitor::new(),
            stat_logger: native_framework::native_stat_logger::StatLogger::new(&[
                "UID_FG_STATE_CHANGED", "UID_ACTIVE_STATE_CHANGED", "RUN_ANY_CHANGED",
                "ALL_UNEXEMPTED", "ALL_EXEMPTION_LIST_CHANGED", "TEMP_EXEMPTION_LIST_CHANGED",
                "EXEMPTED_BUCKET_CHANGED", "FORCE_ALL_CHANGED", "IS_UID_ACTIVE_CACHED", "IS_UID_ACTIVE_RAW",
            ]),
            state: Mutex::new(State::default()),
            background_restricted_snapshot: RwLock::new(Arc::new(BTreeSet::new())),
            handler: Mutex::new(None),
            context, system_thread, settings,
            activity_binder: Mutex::new(None), activity: Mutex::new(None),
            power: Mutex::new(None), standby: Mutex::new(None),
            app_ops_manager: Mutex::new(None), raw_app_ops: Mutex::new(None),
            uid_observer: Mutex::new(None), flag_observer: Mutex::new(None),
            flag_registration: Mutex::new(None), receivers: Mutex::new(Vec::new()),
        });
        // MyHandler(looper) owns a distinct Handler identity on the supplied same Looper.
        let tracker_handler = handler.queue().create_handler(false, false);
        *lock(&inner.handler) = Some(tracker_handler.typed(Arc::new(Dispatcher {
            inner: Arc::downgrade(&inner),
        })));
        Self { inner }
    }

    /// Starts the original phase-500 tracker at DeviceIdle's locked system-services-ready slot.
    ///
    /// The watcher registration is attempted before the initial package-op snapshot while this
    /// owner's state lock is held, matching `AppStateTrackerImpl.onSystemServicesReady`. An
    /// AppOps callback racing that interval waits for the snapshot instead of being lost or
    /// delivered as a second initial replay.
    pub fn on_system_services_ready(
        &self,
        app_ops: &NativeAppOpsAppStateTrackerProjection,
    ) -> Result<(), CallbackFailure> {
        let inner = &self.inner;
        let _monitor = inner.monitor.enter();
        if lock(&inner.state).started { return Ok(()); }
        // Assignment precedes every lookup and registration. Failure preserves all completed
        // fields and registrations; another call observes started rather than replaying them.
        lock(&inner.state).started = true;
        let activity_binder = native_activity_manager_framework_client::get_service()
            .map_err(binder_failure)?.ok_or_else(|| null_failure("AppStateTracker IActivityManager is null"))?;
        *lock(&inner.activity_binder) = Some(activity_binder.clone());
        let activity = ActivityManagerInternal::get()
            .ok_or_else(|| null_failure("AppStateTracker ActivityManagerInternal is null"))?;
        *lock(&inner.activity) = Some(activity.clone());
        let app_ops_manager = inner.context.appops_manager().map_err(|error| match error {
            native_framework::native_activity_thread_runtime::NativeAppOpsConstructionError::Framework(status) => binder_failure(status),
            error => CallbackFailure::new(error),
        })?.ok_or_else(|| null_failure("AppStateTracker AppOpsManager is null"))?;
        *lock(&inner.app_ops_manager) = Some(app_ops_manager);
        let raw_app_ops = native_framework::native_framework_service_manager::get_service("appops")
            .map_err(CallbackFailure::new)?.ok_or_else(|| null_failure("AppStateTracker IAppOpsService is null"))?;
        *lock(&inner.raw_app_ops) = Some(raw_app_ops);
        let power = Arc::new(crate::native_power::PowerManagerInternal::get()
            .ok_or_else(|| null_failure("AppStateTracker PowerManagerInternal is null"))?);
        *lock(&inner.power) = Some(Arc::clone(&power));
        let standby = crate::native_appstandby_networkpolicy::NativeAppStandbyNetworkPolicyOwner::get()
            .ok_or_else(|| null_failure("AppStateTracker AppStandbyInternal is null"))?;
        *lock(&inner.standby) = Some(Arc::clone(&standby));
        inner.register_flag_observer()?;
        let flag = inner.settings.global("forced_app_standby_for_small_battery_enabled", 0)? == 1;
        lock(&inner.state).force_all_for_small_battery = flag;
        standby.add_listener(Arc::new(StandbyTracker(Arc::clone(inner))));
        activity.add_app_background_restriction_listener(Arc::new(RestrictionListener(Arc::clone(inner))));
        let uid_observer = native_activity_manager_framework_client::RawUidObserver::new(
            Arc::new(UidObserver(Arc::clone(inner))));
        *lock(&inner.uid_observer) = Some(uid_observer.clone());
        let watcher: Arc<dyn AppOpsRunAnyInBackgroundObserver> = Arc::new(RunAnyAppOpsWatcher {
            inner: Arc::downgrade(inner),
            app_ops: app_ops.clone(),
        });
        // Both registrations are one original RemoteException catch. Native diagnostic
        // errors from the local AppOps projection are not a RemoteException and cannot be swallowed.
        match uid_observer.register_with_service(&activity_binder, 30, -1, None) {
            Ok(()) => {
                match app_ops.register_run_any_in_background_observer(watcher) {
                    Ok(registration) => lock(&inner.state).run_any_registration = Some(registration),
                    Err(error) if error.is_remote_exception() => {},
                    Err(error) => return Err(error.into_callback_failure()),
                }
            }
            Err(native_activity_manager_framework_client::RawUidObserverRegistrationError::Transaction(status))
                if remote_exception(&status) => {},
            Err(native_activity_manager_framework_client::RawUidObserverRegistrationError::Transaction(status)) => return Err(binder_failure(status)),
            Err(error) => return Err(CallbackFailure::new(error)),
        }
        inner.register_receivers()?;
        lock(&inner.state).run_any_restricted_packages.clear();
        if let Some(packages) = app_ops.get_run_any_in_background_packages().map_err(|error| error.into_callback_failure())? {
            let mut state = lock(&inner.state);
            for package in packages {
                if package.mode != MODE_ALLOWED {
                    state.run_any_restricted_packages.insert(UidPackage {
                        uid: package.uid,
                        package_name: Some(package.package_name),
                    });
                }
            }
        }
        inner.replace_background_restricted_snapshot(&lock(&inner.state));
        power.register_low_power_mode_observer(11, Arc::new(LowPowerListener(Arc::clone(inner))))?;
        let saver = power.get_low_power_state(11)?.battery_saver_enabled;
        lock(&inner.state).battery_saver_enabled = saver;
        inner.update_force_all()?;
        Ok(())
    }

    pub fn add_listener(&self, listener: Arc<dyn AppStateTrackerDeviceIdleListener>) {
        let _monitor = self.inner.monitor.enter();
        let mut state = lock(&self.inner.state);
        // Compare the retained object's data address, not dyn metadata's non-unique vtable.
        if !state.listeners.iter().any(|entry| matches!(&entry.listener, ListenerEntry::DeviceIdle(existing)
            if std::ptr::eq(Arc::as_ptr(existing) as *const (), Arc::as_ptr(&listener) as *const ()))) { insert_listener(&mut state.listeners, ListenerEntry::DeviceIdle(listener)); }
    }

    /// Adds ActiveServices' original background-restriction listener without an initial replay.
    pub fn add_background_restricted_app_listener(
        &self,
        listener: Arc<dyn BackgroundRestrictedAppListener>,
    ) {
        let _monitor = self.inner.monitor.enter();
        let mut state = lock(&self.inner.state);
        // The same Arc object remains the listener identity across trait-object coercions.
        if !state.listeners.iter().any(|entry| matches!(&entry.listener, ListenerEntry::Background(existing)
            if std::ptr::eq(Arc::as_ptr(existing) as *const (), Arc::as_ptr(&listener) as *const ()))) { insert_listener(&mut state.listeners, ListenerEntry::Background(listener)); }
    }

    pub(crate) fn add_alarm_listener(&self, listener: Arc<dyn AlarmListener>) {
        let _monitor = self.inner.monitor.enter();
        let mut state = lock(&self.inner.state);
        if !state.listeners.iter().any(|entry| matches!(&entry.listener, ListenerEntry::Alarm(existing)
            if Arc::ptr_eq(existing, &listener))) { insert_listener(&mut state.listeners, ListenerEntry::Alarm(listener)); }
    }

    pub(crate) fn add_job_listener(&self, listener: Arc<dyn JobListener>) {
        let _monitor = self.inner.monitor.enter();
        let mut state = lock(&self.inner.state);
        if !state.listeners.iter().any(|entry| matches!(&entry.listener, ListenerEntry::Job(existing)
            if Arc::ptr_eq(existing, &listener))) { insert_listener(&mut state.listeners, ListenerEntry::Job(listener)); }
    }

    pub(crate) fn is_uid_user_power_exempt(&self, uid: i32) -> bool {
        let _monitor = self.inner.monitor.enter();
        lock(&self.inner.state).user_app_ids.contains(&(uid % PER_USER_RANGE))
    }

    pub(crate) fn are_alarms_restricted(&self, uid: i32, package: Option<&str>, battery_saver: bool)
        -> Result<bool, CallbackFailure> { self.inner.are_alarms_restricted(uid, package, battery_saver) }

    pub(crate) fn are_jobs_restricted(&self, uid: i32, package: &str, foreground_exemption: bool)
        -> Result<bool, CallbackFailure> {
        self.inner.are_jobs_restricted(uid, package, foreground_exemption)
    }

    pub(crate) fn is_uid_active(&self, uid: i32) -> bool { self.inner.is_uid_active(uid) }

    pub(crate) fn is_uid_active_synced(&self, uid: i32) -> Result<bool, CallbackFailure> {
        if self.inner.is_uid_active(uid) { return Ok(true); }
        let start = native_framework::native_stat_logger::get_time();
        let activity = lock(&self.inner.activity).clone()
            .ok_or_else(|| null_failure("AppStateTracker ActivityManagerInternal is null"))?;
        let active = activity.is_uid_active(uid);
        self.inner.stat_logger.log_duration_stat(9, start)?;
        Ok(active)
    }

    pub(crate) fn is_run_any_in_background_app_ops_allowed(&self, uid: i32, package: &str) -> bool {
        let _monitor = self.inner.monitor.enter();
        !lock(&self.inner.state).run_any_restricted_packages.contains(&UidPackage {
            uid, package_name: Some(package.to_owned()) })
    }

    pub(crate) fn is_force_all_apps_standby_enabled(&self) -> bool {
        let _monitor = self.inner.monitor.enter();
        lock(&self.inner.state).force_all_apps_standby
    }

    /// Reads the package-specific background-restricted snapshot published by this same owner.
    pub fn is_app_background_restricted(&self, uid: i32, package_name: &str) -> bool {
        self.inner.is_background_restricted(uid, Some(package_name))
    }

    /// Publishes `AppStateTracker` at DeviceIdle construction, matching the original
    /// `LocalServices.addService(AppStateTracker.class, mAppStateTracker)` edge.
    pub fn publish(&self) -> Result<(), String> {
        use native_framework::native_local_services::{add_typed_service, DuplicateService};
        match add_typed_service(LOCAL_SERVICE_NAME, Arc::new(self.clone())) {
            0 => Ok(()),
            _ => Err(DuplicateService.to_string()),
        }
    }

    pub(crate) fn get() -> Option<Arc<Self>> {
        native_framework::native_local_services::get_typed_service(LOCAL_SERVICE_NAME)
            .map(|owner| owner.downcast().expect("AppStateTracker provider type"))
    }

    /// Releases this Native-only lifecycle's AppOps observer without constructing another tracker.
    ///
    /// Java retains the tracker until process exit.  Native teardown drops the same watcher
    /// registration only after marking queued Handler work inactive, so no callback survives a
    /// releasing owner image.
    pub fn shutdown(&self) {
        let _monitor = self.inner.monitor.enter();
        let registration = {
            let mut state = lock(&self.inner.state);
            state.started = false;
            state.run_any_registration.take()
        };
        drop(registration);
    }

    pub fn set_power_save_exemption_list_app_ids(
        &self,
        except_idle_app_ids: &[i32],
        user_app_ids: &[i32],
        temporary_app_ids: &[i32],
    ) -> Result<(), String> {
        let _monitor = self.inner.monitor.enter();
        validate(except_idle_app_ids)?;
        validate(user_app_ids)?;
        validate(temporary_app_ids)?;
        let (all_changed, all_unexempted, temp_changed) = {
            let mut state = lock(&self.inner.state);
            let all_changed = state.except_idle_app_ids != except_idle_app_ids;
            let all_unexempted =
                is_any_app_id_unexempted(&state.except_idle_app_ids, except_idle_app_ids);
            let temp_changed = state.temporary_app_ids != temporary_app_ids;
            state.except_idle_app_ids = except_idle_app_ids.to_vec();
            state.user_app_ids = user_app_ids.to_vec();
            state.temporary_app_ids = temporary_app_ids.to_vec();
            (all_changed, all_unexempted, temp_changed)
        };
        let handler = lock(&self.inner.handler)
            .clone()
            .ok_or_else(|| "AppStateTracker Handler is unavailable".to_owned())?;
        if all_unexempted {
            replace(&handler, MSG_ALL_UNEXEMPTED, Event::AllUnexempted)?;
        } else if all_changed {
            replace(
                &handler,
                MSG_ALL_EXEMPTION_LIST_CHANGED,
                Event::AllExemptionListChanged,
            )?;
        }
        if temp_changed {
            replace(
                &handler,
                MSG_TEMP_EXEMPTION_LIST_CHANGED,
                Event::TempExemptionListChanged,
            )?;
        }
        Ok(())
    }
}

fn replace(handler: &TypedHandler<Event>, what: i32, event: Event) -> Result<(), String> {
    handler.handler().remove_messages(what);
    match handler.send(
            event,
            MessageOptions {
                what,
                ..MessageOptions::default()
            },
        ) {
        Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
        Err(error) => Err(format!("AppStateTracker Handler rejected message {what}: {error}")),
    }
}

fn is_any_app_id_unexempted(previous: &[i32], current: &[i32]) -> bool {
    let mut current_index = 0;
    for previous_app_id in previous {
        while current_index < current.len() && current[current_index] < *previous_app_id {
            current_index += 1;
        }
        if current_index >= current.len() || current[current_index] != *previous_app_id {
            return true;
        }
    }
    false
}

fn validate(app_ids: &[i32]) -> Result<(), String> {
    if app_ids
        .iter()
        .any(|app_id| *app_id < 0 || *app_id >= PER_USER_RANGE)
        || app_ids.windows(2).any(|pair| pair[0] >= pair[1])
    {
        return Err("AppStateTracker received an invalid sorted appId array".to_owned());
    }
    Ok(())
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn lock_read<T>(lock: &RwLock<T>) -> std::sync::RwLockReadGuard<'_, T> {
    lock.read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn lock_write<T>(lock: &RwLock<T>) -> std::sync::RwLockWriteGuard<'_, T> {
    lock.write()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
