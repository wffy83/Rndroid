// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Values constructed synchronously by UsageStatsService.onStart before receiver registration.
//!
//! Neither value is exposed through a Binder method until that method's real consumer/state is
//! attached. This module implements their original constructors, not an alternate authority.

#[cfg(native_services_image)]
use native_framework::native_system_clock_client;
#[cfg(target_os = "android")]
use native_framework::native_activity_manager_framework_client;
#[cfg(target_os = "android")]
use native_framework::native_log_output;
#[cfg(target_os = "android")]
use native_framework::native_role_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_usage_stats_service::UsageStatsService;
use native_framework::native_activity_thread_runtime::NativeApplicationContext;
use native_framework::native_activity_thread_runtime::NativeContextRoleManager;
use crate::native_appstandby_networkpolicy::{AppIdleStateChangeListener,
    NativeAppStandbyNetworkPolicyOwner};
#[cfg(target_os = "android")]
use native_framework::native_background_thread::BackgroundThread;
#[cfg(not(target_os = "android"))]
use native_background_thread::BackgroundThread;
use native_handler_runtime::Handler;
use native_handler_runtime::CallbackFailure;
use native_role_client::RoleHoldersChangedListener;
use std::collections::BTreeMap;
use std::io;
use std::sync::{Arc, Mutex, Weak};

#[path = "broadcast_response_notifications.rs"]
mod notification_events;

pub(in crate::native_usage_stats_service) struct BroadcastResponseStatsTracker {
    // The original tracker keeps the exact AppStandby object built in the prior onStart slot.
    _app_standby: Arc<NativeAppStandbyNetworkPolicyOwner>,
    logger: BroadcastResponseStatsLogger,
    // Its response/event/role maps have a separate mLock from UsageStatsService.mLock.
    // Producers are not yet admitted; cleanup enters this original monitor before its first
    // missing map operation instead of treating the maps as permanently empty.
    state_lock: Mutex<ResponseState>,
    state_monitor: crate::native_usage_stats_service::ReentrantMonitor,
    role_manager: Mutex<Option<NativeContextRoleManager>>,
    role_listener: Mutex<Option<Arc<dyn RoleHoldersChangedListener>>>,
}

#[derive(Default)]
struct ResponseState {
    broadcast_maps: notification_events::ResponseMaps,
    // The original SparseArray<ArrayMap<roleName,List<packageName>>> is filled lazily by
    // response-event consumers; phase 500 only registers its invalidating role listener.
    exempted_role_holders: BTreeMap<i32, BTreeMap<String, Vec<String>>>,
}

struct ResponseRoleListener(Weak<BroadcastResponseStatsTracker>);
impl RoleHoldersChangedListener for ResponseRoleListener {
    fn on_role_holders_changed(&self, role_name: &str, user_id: i32) {
        let Some(owner) = self.0.upgrade() else { return; };
        let _monitor = owner.state_monitor.enter();
        let mut state = owner.state_lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(roles) = state.exempted_role_holders.get_mut(&user_id) {
            roles.remove(role_name);
        }
    }
}

struct BroadcastResponseStatsLogger {
    monitor: crate::native_usage_stats_service::ReentrantMonitor,
    state: Mutex<BroadcastResponseStatsLogState>,
}

struct BroadcastResponseStatsLogState {
    // RingBuffer allocates two arrays of null slots; entries are instantiated on first log.
    // Broadcast dispatch still lacks its real consumer; no guessed event payload is admitted.
    _broadcast_events: Box<[Option<()>]>,
    notification_events: Box<[Option<NotificationLogEvent>]>,
    notification_cursor: i64,
}

#[derive(Default)]
struct NotificationLogEvent {
    event_type: i32,
    package: Option<String>,
    user: i32,
    timestamp_ms: i64,
}

impl BroadcastResponseStatsLogger {
    fn log_notification_event(&self, event_type: i32, package: &str, user: i32, timestamp_ms: i64) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        if crate::native_usage_stats_service::debug_response_stats() {
            let mut duration = Vec::new();
            native_framework::native_time_utils::append_duration(timestamp_ms, &mut duration)?;
            let duration = String::from_utf16(&duration).expect("TimeUtils duration is ASCII");
            let event = match event_type {
                0 => "posted".to_owned(), 1 => "updated".to_owned(),
                2 => "cancelled".to_owned(), other => other.to_string(),
            };
            // Slog.d emits one record without printlns' newline. Do not hold a Native state
            // borrow across it: the original Java logger monitor permits same-thread reentry.
            native_log_output::debug_record(native_log_output::SYSTEM, "ResponseStatsTracker",
                &format!("notification:{duration}; event=<{event}>, pkg={package}, usr={user}"));
        }
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        // RingBuffer.getNextSlot advances BEFORE constructing the previously-null slot.
        // Java's signed-long cursor wraps; indexOf uses abs(cursor % capacity).
        let index = (state.notification_cursor % state.notification_events.len() as i64)
            .unsigned_abs() as usize;
        state.notification_cursor = state.notification_cursor.wrapping_add(1);
        let event = state.notification_events[index].get_or_insert_with(NotificationLogEvent::default);
        event.package = None; // NotificationEvent.reset releases only the old package reference.
        event.event_type = event_type;
        event.package = Some(package.to_owned());
        event.user = user;
        event.timestamp_ms = timestamp_ms;
        Ok(())
    }
}

impl BroadcastResponseStatsTracker {
    pub(in crate::native_usage_stats_service) fn new(app_standby: Arc<NativeAppStandbyNetworkPolicyOwner>)
        -> Result<Self, io::Error> {
        // API-34 BroadcastResponseStatsLogger.MAX_LOG_SIZE is initialized at first use from
        // ActivityManager.isLowRamDeviceStatic, before either RingBuffer allocation.
        let low_ram = native_activity_manager_framework_client::is_low_ram_device_static()
            .map_err(|error| io::Error::new(io::ErrorKind::Other, error))?;
        let capacity = if low_ram { 20 } else { 50 };
        // The VM component class and its fields are not instantiated for null slots. Its
        // event payload path remains an explicit gate, so no typed event can be discarded here.
        let broadcast_events: Box<[Option<()>]> =
            (0..capacity).map(|_| None).collect();
        let notification_events: Box<[Option<NotificationLogEvent>]> =
            (0..capacity).map(|_| None).collect();
        Ok(Self { _app_standby: app_standby,
            state_lock: Mutex::new(ResponseState {
                broadcast_maps: notification_events::ResponseMaps::new(),
                ..ResponseState::default()
            }),
            state_monitor: crate::native_usage_stats_service::ReentrantMonitor::new(),
            role_manager: Mutex::new(None), role_listener: Mutex::new(None),
            logger: BroadcastResponseStatsLogger {
            monitor: crate::native_usage_stats_service::ReentrantMonitor::new(),
            state: Mutex::new(BroadcastResponseStatsLogState {
                _broadcast_events: broadcast_events, notification_events, notification_cursor: 0,
            }),
        } })
    }

    pub(in crate::native_usage_stats_service) fn report_notification_removed(&self, package: &str, user: i32, timestamp_ms: i64)
        -> Result<(), CallbackFailure> {
        self.report_notification_event(2, package, user, timestamp_ms)
    }

    pub(in crate::native_usage_stats_service) fn report_notification_posted(&self, package: &str, user: i32, timestamp_ms: i64)
        -> Result<(), CallbackFailure> {
        self.report_notification_event(0, package, user, timestamp_ms)
    }

    pub(in crate::native_usage_stats_service) fn report_notification_updated(&self, package: &str, user: i32, timestamp_ms: i64)
        -> Result<(), CallbackFailure> {
        self.report_notification_event(1, package, user, timestamp_ms)
    }

    /// API-34 onSystemServicesReady obtains the same Context-cached RoleManager and registers
    /// this tracker's listener on the process-shared BackgroundThread executor for USER_ALL.
    /// A failed registration leaves the already-assigned manager/listener visible.
    pub(in crate::native_usage_stats_service) fn on_system_services_ready(self: &Arc<Self>, context: &NativeApplicationContext)
        -> Result<(), String> {
        let role = context.role_manager().map_err(|error| error.to_string())?
            .ok_or("BroadcastResponseStatsTracker Context RoleManager is null")?;
        let listener: Arc<dyn RoleHoldersChangedListener> =
            Arc::new(ResponseRoleListener(Arc::downgrade(self)));
        *self.role_manager.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(role);
        *self.role_listener.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(Arc::clone(&listener));
        let background = BackgroundThread::process_shared().map_err(|error| error.to_string())?;
        self.role_manager.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().expect("RoleManager retained before listener registration")
            .add_holders_changed_listener_on_handler(background.executor(), listener, -1)
            .map_err(|error| error.to_string())
    }

    pub(in crate::native_usage_stats_service) fn on_user_removed(&self, user: i32) -> crate::native_usage_stats_service::Result<()> {
        let _state = self.state_lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Err(crate::native_usage_stats_service::unfinished(&format!("ResponseStats.onUserRemoved({user}) three live maps")))
    }

    pub(in crate::native_usage_stats_service) fn on_uid_removed(&self, uid: i32) -> crate::native_usage_stats_service::Result<()> {
        let _state = self.state_lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Err(crate::native_usage_stats_service::unfinished(&format!("ResponseStats.onUidRemoved({uid}) event/response maps")))
    }
}

pub(in crate::native_usage_stats_service) struct AppTimeLimitController {
    _context: NativeApplicationContext,
    _handler: Handler,
    // The anonymous listener identifies the same UsageStatsService. A weak backedge avoids a
    // Native Arc cycle while the enclosing service owns this controller for its lifetime.
    _callback_owner: Weak<UsageStatsService>,
    monitor: crate::native_usage_stats_service::ReentrantMonitor,
    users: Mutex<std::collections::BTreeMap<i32, TimeLimitUser>>,
}

#[derive(Clone, Eq, PartialEq)]
struct UsageName(Option<String>);
impl native_framework::native_array_map::KeyHash for UsageName {
    fn original_hash(&self) -> i32 { self.0.as_deref().map(crate::native_usage_stats_service::proto::hash).unwrap_or(0) }
}
type UsageGroups = Arc<Mutex<Vec<Arc<dyn UsageTimeGroup>>>>;
#[derive(Default)]
struct TimeLimitUser {
    active: native_framework::native_array_map::ArrayMap<UsageName, i32>,
    observed: native_framework::native_array_map::ArrayMap<UsageName, UsageGroups>,
}
// Original private UsageGroup virtual calls. Observer registration has no issued Native
// producer yet; its empty observedMap is real constructor state, not a discarded usage count.
trait UsageTimeGroup: Send + Sync {
    fn note_usage_start(&self, start: i64, now: i64) -> Result<(), CallbackFailure>;
    fn note_usage_stop(&self, now: i64) -> Result<(), CallbackFailure>;
}

impl AppTimeLimitController {
    pub(in crate::native_usage_stats_service) fn new(context: NativeApplicationContext, usage_handler: &Handler,
        callback_owner: &Arc<UsageStatsService>) -> Self {
        // MyHandler is a distinct synchronous Handler on Usage H's BackgroundThread Looper.
        Self { _context: context, _handler: usage_handler.create_handler(false, false),
            _callback_owner: Arc::downgrade(callback_owner),
            monitor: crate::native_usage_stats_service::ReentrantMonitor::new(), users: Mutex::new(std::collections::BTreeMap::new()) }
    }

    pub(in crate::native_usage_stats_service) fn note_usage_start(&self, name: Option<&str>, user: i32)
        -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        let name = UsageName(name.map(str::to_owned));
        {
            let mut users = self.users.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let user = users.entry(user).or_default();
            if let Some(count) = user.active.get_mut(&name) {
                *count = count.wrapping_add(1);
                return Ok(());
            }
        }
        let now = native_system_clock_client::elapsed_realtime();
        let groups = {
            let mut users = self.users.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let user = users.entry(user).or_default();
            user.active.insert(name.clone(), 1);
            user.observed.get(&name).cloned()
        };
        if let Some(groups) = groups { Self::notify_groups(groups, Some(now), now)?; }
        Ok(())
    }

    pub(in crate::native_usage_stats_service) fn note_usage_stop(&self, name: Option<&str>, user: i32)
        -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        let name = UsageName(name.map(str::to_owned));
        {
            let mut users = self.users.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let user = users.entry(user).or_default();
            let Some(count) = user.active.get_mut(&name) else {
                let message: Vec<u16> = format!("Unable to stop usage for {}, not in use",
                    name.0.as_deref().unwrap_or("null")).to_utf16_vec();
                drop(users);
                return Err(native_framework::native_throwable_sdk::illegal_argument_message(Some(&message)));
            };
            if *count != 1 { *count = count.wrapping_sub(1); return Ok(()); }
            user.active.remove(&name);
        }
        let now = native_system_clock_client::elapsed_realtime();
        let groups = self.users.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&user).and_then(|user| user.observed.get(&name)).cloned();
        if let Some(groups) = groups { Self::notify_groups(groups, None, now)?; }
        Ok(())
    }

    fn notify_groups(groups: UsageGroups, start: Option<i64>, now: i64)
        -> Result<(), CallbackFailure> {
        let size = groups.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
        for index in 0..size {
            let group = { groups.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(index).cloned() };
            let group = group.ok_or_else(|| {
                    let size = groups.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
                    native_framework::native_throwable_sdk::index_out_of_bounds_message(
                        Some(&format!("Index: {index}, Size: {size}").to_utf16_vec()))
                })?;
            let result = match start { Some(start) => group.note_usage_start(start, now),
                None => group.note_usage_stop(now) };
            result?;
        }
        Ok(())
    }
}

struct StandbyChangeListener(Weak<UsageStatsService>);
impl AppIdleStateChangeListener for StandbyChangeListener {
    fn on_app_idle_state_changed(&self, package: &str, user: i32, _idle: bool,
        bucket: i32, reason: i32) -> Result<(), CallbackFailure> {
        let owner = self.0.upgrade().ok_or_else(|| CallbackFailure::new(io::Error::new(
            io::ErrorKind::Other, "UsageStatsService was released before AppStandby callback")))?;
        owner.report_standby_change(package, user, bucket, reason)
            .map_err(crate::native_usage_stats_service::callback_failure)
    }
    // The API-34 anonymous mStandbyChangeListener overrides only onAppIdleStateChanged.
}

pub(in crate::native_usage_stats_service) fn standby_change_listener(owner: &Arc<UsageStatsService>)
    -> Arc<dyn AppIdleStateChangeListener> {
    Arc::new(StandbyChangeListener(Arc::downgrade(owner)))
}
