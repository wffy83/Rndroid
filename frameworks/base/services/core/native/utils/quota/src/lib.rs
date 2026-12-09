// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14's shared `com.android.server.utils.quota` count tracker.
//!
//! This is the QuotaTracker/CountQuotaTracker owner used by JobSchedulerService. It
//! retains one Context, its cached AlarmManager, the original broadcast receiver,
//! Background/Fg/main Handler identities, and one rolling event map per UPTC.

mod category;
mod multi_rate_limiter;
mod state;

pub use category::{Categorizer, Category};
pub use multi_rate_limiter::{MultiRateLimiter, MultiRateLimiterBuilder};

use binder::Status;
use native_framework::native_activity_thread_runtime::{BroadcastDelivery, BroadcastPendingResult,
    ContextReceiverError, NativeApplicationContext, NativeBroadcastReceiver,
    NativeContextAlarmManager, NativeRegisteredReceiver, NativeSystemActivityThread,
    ReceiverCallbackError, ReceiverRegistrationSpec};
use native_framework::native_alarm_manager_client::OnAlarmListener;
use crate::native_alarm_queue::{AlarmKey, AlarmQueue, NegativeInterval};
use native_framework::native_background_thread::BackgroundThread;
use crate::native_fg_thread::FgThread;
use native_framework::native_handler_runtime::{CallbackFailure, HandlerError, MessageOptions,
    TypedEventDispatcher, TypedHandler};
use native_framework::native_intent::IntentFilter;
use native_monitor_client::Monitor;
use state::{NoteEffect, State, Uptc};
use once_cell::sync::OnceCell;
use std::{io, sync::{Arc, Mutex, Weak}};

const CLEANUP_ALARM_TAG: &str = "*CountQuotaTracker.cleanup*";
const IN_QUOTA_ALARM_TAG: &str = "*QuotaTracker.quota_check*";
const USER_ALL: i32 = -1;
const ACTION_PACKAGE_FULLY_REMOVED: &str = "android.intent.action.PACKAGE_FULLY_REMOVED";
const ACTION_USER_REMOVED: &str = "android.intent.action.USER_REMOVED";

/// Failure at the original quota owner operation; no unavailable alarm is treated as free quota.
#[derive(Debug)]
pub enum QuotaError {
    /// The original setCountLimit rejects negative limits or windows.
    NegativeLimitOrWindow,
    /// getLimit/getWindowSizeMs was called before defining this category.
    UndefinedCategory(Category),
    /// The original Context manager or main Handler lookup failed.
    Context(Status),
    /// Registering either original broadcast filter failed.
    Receiver(ContextReceiverError),
    /// Creating the existing process BackgroundThread or FgThread failed.
    Thread(io::Error),
    /// The shared AlarmQueue rejected constructor arguments.
    Queue(NegativeInterval),
    /// The shared AlarmQueue could not install or dispatch its original callback.
    QueueRuntime(crate::native_alarm_queue::AlarmQueueError),
    /// Posting to one of the original Handler queues failed.
    Handler(HandlerError),
    /// The cached AlarmManager is absent when an alarm is actually required.
    MissingAlarmManager,
    /// An AlarmManager operation failed.
    Alarm(Status),
    /// The direct listener could not be allocated.
    AlarmListener,
}
impl std::fmt::Display for QuotaError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NegativeLimitOrWindow => out.write_str("Limit and window size must be nonnegative."),
            Self::UndefinedCategory(category) => write!(out, "Limit for {category} not defined"),
            Self::Context(error) => write!(out, "QuotaTracker Context: {error:?}"),
            Self::Receiver(error) => write!(out, "QuotaTracker registerReceiver: {error}"),
            Self::Thread(error) => write!(out, "QuotaTracker thread: {error}"),
            Self::Queue(error) => write!(out, "QuotaTracker AlarmQueue: {error}"),
            Self::QueueRuntime(error) => write!(out, "QuotaTracker AlarmQueue: {error}"),
            Self::Handler(error) => write!(out, "QuotaTracker Handler: {error}"),
            Self::MissingAlarmManager => out.write_str("QuotaTracker cached AlarmManager is null"),
            Self::Alarm(error) => write!(out, "QuotaTracker AlarmManager: {error:?}"),
            Self::AlarmListener => out.write_str("QuotaTracker direct alarm listener allocation failed"),
        }
    }
}
impl std::error::Error for QuotaError {}

impl QuotaError {
    /// Carries original Context, Binder and Handler failures across the caller's lifecycle.
    pub fn into_callback_failure(self) -> CallbackFailure { callback_failure(self) }
}

fn callback_failure(error: QuotaError) -> CallbackFailure {
    match error {
        QuotaError::Alarm(error) | QuotaError::Context(error) =>
            native_framework::native_binder_death::failure::status_to_callback_failure(error),
        QuotaError::Handler(HandlerError::CallbackFailed(error)) => error,
        QuotaError::Receiver(error) => error.into_callback_failure(),
        other => CallbackFailure::new(other),
    }
}

/// Live SystemServiceManager boot-completed fact, queried by QuotaTracker's FgThread alarm
/// Runnable through the original LocalServices owner, not captured at construction.
pub trait QuotaBootState: Send + Sync {
    /// Returns SystemServiceManager.isBootCompleted at the moment of alarm dispatch.
    fn is_boot_completed(&self) -> bool;
}

impl AlarmKey for Uptc {
    fn is_for_user(&self, user_id: i32) -> bool { self.user_id == user_id }
}

enum MainEvent { Cleanup(Arc<CountQuotaTracker>), QuotaCheck(Uptc) }
enum BackgroundEvent { CheckAllQuota, StatusChanged(Uptc) }
enum ForegroundEvent { ScheduleCleanup(i64) }

/// One QuotaTracker/CountQuotaTracker instance; JobSchedulerService retains the same owner.
pub struct CountQuotaTracker {
    _context: NativeApplicationContext,
    _activity_thread: Arc<NativeSystemActivityThread>,
    alarm_manager: Option<NativeContextAlarmManager>,
    categorizer: Arc<dyn Categorizer>,
    boot_state: Arc<dyn QuotaBootState>,
    monitor: Monitor,
    state: Mutex<State>,
    in_quota_alarms: Arc<AlarmQueue<Uptc>>,
    main: OnceCell<TypedHandler<MainEvent>>,
    background: OnceCell<TypedHandler<BackgroundEvent>>,
    foreground: OnceCell<TypedHandler<ForegroundEvent>>,
    cleanup_listener: OnceCell<OnAlarmListener>,
    receiver: Mutex<Option<NativeRegisteredReceiver>>,
}

struct MainDispatcher(Weak<CountQuotaTracker>);
impl TypedEventDispatcher<MainEvent> for MainDispatcher {
    fn dispatch(&self, event: MainEvent) {
        self.try_dispatch(event).expect("CountQuotaTracker main Handler failure");
    }
    fn try_dispatch(&self, event: MainEvent) -> Result<(), CallbackFailure> {
        if let Some(owner) = self.0.upgrade() {
            owner.handle_main(event).map_err(callback_failure)?;
        }
        Ok(())
    }
}
struct BackgroundDispatcher(Weak<CountQuotaTracker>);
impl TypedEventDispatcher<BackgroundEvent> for BackgroundDispatcher {
    fn dispatch(&self, event: BackgroundEvent) {
        self.try_dispatch(event).expect("QuotaTracker BackgroundThread failure");
    }
    fn try_dispatch(&self, event: BackgroundEvent) -> Result<(), CallbackFailure> {
        if let Some(owner) = self.0.upgrade() { owner.handle_background(event); }
        Ok(())
    }
}
struct ForegroundDispatcher(Weak<CountQuotaTracker>);
impl TypedEventDispatcher<ForegroundEvent> for ForegroundDispatcher {
    fn dispatch(&self, event: ForegroundEvent) {
        self.try_dispatch(event).expect("QuotaTracker FgThread alarm failure");
    }
    fn try_dispatch(&self, event: ForegroundEvent) -> Result<(), CallbackFailure> {
        if let Some(owner) = self.0.upgrade() {
            owner.handle_foreground(event).map_err(callback_failure)?;
        }
        Ok(())
    }
}

struct QuotaReceiver(Arc<CountQuotaTracker>);
impl NativeBroadcastReceiver for QuotaReceiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery,
        _pending_result: &mut BroadcastPendingResult) -> Result<(), ReceiverCallbackError> {
        self.0.handle_broadcast(delivery).map_err(|error|
            ReceiverCallbackError::Original(callback_failure(error)))
    }
}

impl CountQuotaTracker {
    /// Constructs QuotaTracker before CqtHandler, registering both filters on one original
    /// receiver identity and preserving the same Context-cached AlarmManager instance.
    pub fn new(context: NativeApplicationContext,
        activity_thread: Arc<NativeSystemActivityThread>,
        categorizer: Arc<dyn Categorizer>, boot_state: Arc<dyn QuotaBootState>)
        -> Result<Arc<Self>, QuotaError> {
        let alarm_manager = context.alarm_manager().map_err(QuotaError::Context)?;
        let foreground = FgThread::process_shared().map_err(QuotaError::Thread)?;
        let in_quota_alarms = Arc::new(AlarmQueue::new(context.clone(), foreground.queue(),
            IN_QUOTA_ALARM_TAG.to_owned(), "In quota".to_owned(), false, 0)
            .map_err(QuotaError::Queue)?);
        let owner = Arc::new(Self { _context: context.clone(),
            _activity_thread: activity_thread.clone(), alarm_manager, categorizer, boot_state,
            monitor: Monitor::new(), state: Mutex::new(State::default()), in_quota_alarms,
            main: OnceCell::new(), background: OnceCell::new(), foreground: OnceCell::new(),
            cleanup_listener: OnceCell::new(), receiver: Mutex::new(None) });
        let weak = Arc::downgrade(&owner);
        owner.in_quota_alarms.set_expiry_callback(Arc::new(move |expired| {
            if let Some(owner) = weak.upgrade() {
                for key in expired { owner.post_main(MainEvent::QuotaCheck(key))
                    .map_err(QuotaError::into_callback_failure)?; }
            }
            Ok(())
        })).map_err(QuotaError::QueueRuntime)?;
        let background = BackgroundThread::process_shared().map_err(QuotaError::Thread)?;
        let bg_handler = background.handler();
        let _ = owner.background.set(bg_handler.typed(Arc::new(
            BackgroundDispatcher(Arc::downgrade(&owner)))));
        let _ = owner.foreground.set(foreground.handler().typed(Arc::new(
            ForegroundDispatcher(Arc::downgrade(&owner)))));
        let mut package_filter = IntentFilter::default();
        package_filter.add_action(ACTION_PACKAGE_FULLY_REMOVED);
        package_filter.add_data_scheme("package");
        let registration = |filter| ReceiverRegistrationSpec { filter,
            package_name: context.package_name(), feature_id: None, receiver_id: None,
            required_permission: None, user_id: USER_ALL, flags: 0 };
        let (receiver, _) = activity_thread.register_receiver_on_handler(
            Box::new(QuotaReceiver(owner.clone())), registration(package_filter), &bg_handler)
            .map_err(QuotaError::Receiver)?;
        *owner.receiver.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(receiver);
        let mut user_filter = IntentFilter::default();
        user_filter.add_action(ACTION_USER_REMOVED);
        {
            let receiver = owner.receiver.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            activity_thread.register_additional_receiver_filter(receiver.as_ref().unwrap(),
                registration(user_filter)).map_err(QuotaError::Receiver)?;
        }

        let main_handler = context.main_thread_handler().map_err(QuotaError::Context)?
            .queue().create_handler(false, false);
        let _ = owner.main.set(main_handler.typed(Arc::new(
            MainDispatcher(Arc::downgrade(&owner)))));
        // Original onAlarm itself sends MSG_CLEAN_UP_EVENTS. This second queued turn is
        // distinct from ListenerWrapper's HandlerExecutor; its finally acknowledges after
        // sendToTarget returns, not after the cleanup message is later dispatched.
        let listener = OnAlarmListener::for_owner(&owner, |owner| {
            owner.post_main(MainEvent::Cleanup(Arc::clone(&owner))).map_err(callback_failure)
        });
        let _ = owner.cleanup_listener.set(listener);
        Ok(owner)
    }

    fn post_main(&self, event: MainEvent) -> Result<(), QuotaError> {
        match self.main.get().expect("CqtHandler assigned after QuotaTracker constructor")
            .send(event, MessageOptions::default()) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(QuotaError::Handler(error)),
        }
    }

    fn post_background(&self, event: BackgroundEvent) -> Result<(), QuotaError> {
        match self.background.get().expect("BackgroundThread assigned before receiver registration")
            .send(event, MessageOptions::default()) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(QuotaError::Handler(error)),
        }
    }

    fn post_foreground(&self, event: ForegroundEvent) -> Result<(), QuotaError> {
        match self.foreground.get().expect("FgThread assigned before receiver registration")
            .send(event, MessageOptions::default()) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(QuotaError::Handler(error)),
        }
    }

    fn handle_main(&self, event: MainEvent) -> Result<(), QuotaError> {
        match event {
            MainEvent::Cleanup(_owner) => {
                let _monitor = self.monitor.enter();
                let next = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .cleanup_events(native_framework::native_system_clock_client::elapsed_realtime());
                if let Some(next) = next { self.post_foreground(ForegroundEvent::ScheduleCleanup(next))?; }
            },
            MainEvent::QuotaCheck(key) => {
                // The JobScheduler consumer does not register QuotaChangeListeners, hence
                // InQuotaAlarmQueue has no active keys for this admitted path.
                let _ = key;
            },
        }
        Ok(())
    }

    fn handle_background(&self, event: BackgroundEvent) {
        let _monitor = self.monitor.enter();
        match event {
            BackgroundEvent::CheckAllQuota => {
                // Original scheduleQuotaCheck only scans when a listener is registered.
            },
            BackgroundEvent::StatusChanged(key) => {
                // JobScheduler registers no QuotaChangeListener. Preserve the queued
                // BackgroundThread callback without inventing one.
                let _ = key;
            },
        }
    }

    fn handle_foreground(&self, event: ForegroundEvent) -> Result<(), QuotaError> {
        if !self.boot_state.is_boot_completed() {
            log::warn!(target: "QuotaTracker", "Alarm not scheduled because boot isn't completed");
            return Ok(());
        }
        let alarm = self.alarm_manager.as_ref().ok_or(QuotaError::MissingAlarmManager)?;
        let listener = self.cleanup_listener.get().expect("cleanup listener assigned after constructor");
        match event {
            ForegroundEvent::ScheduleCleanup(trigger) => alarm.set_listener_legacy(
                3, trigger, Some(CLEANUP_ALARM_TAG), listener,
                Some(self.main.get().expect("CqtHandler assigned after constructor").handler()))
                .map_err(QuotaError::Alarm),
        }
    }

    fn handle_broadcast(&self, delivery: &BroadcastDelivery) -> Result<(), QuotaError> {
        let intent = &delivery.intent;
        if intent.extra_replacing.unwrap_or(false) { return Ok(()); }
        match intent.action.as_deref() {
            Some(ACTION_PACKAGE_FULLY_REMOVED) => {
                let uid = intent.extra_uid.unwrap_or(-1);
                let user = native_framework::native_user_handle::get_user_id(uid);
                let Some(package) = intent.data.scheme_specific_part.as_deref() else {
                    let _ = native_framework::native_log_wtf::wtf_message(native_framework::native_log_wtf::SYSTEM,
                        "CountQuotaTracker", "Told app removed but given null package name.");
                    return Ok(());
                };
                let _monitor = self.monitor.enter();
                self.on_app_removed_locked(user, package);
            },
            Some(ACTION_USER_REMOVED) => {
                let user = intent.extra_user_handle.unwrap_or(0);
                let _monitor = self.monitor.enter();
                self.in_quota_alarms.remove_alarms_for_user_id(user);
                self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .remove_user(user);
            },
            Some(_) => {},
            None => log::error!(target: "QuotaTracker", "Received intent with null action"),
        }
        Ok(())
    }

    // Original onAppRemovedLocked is also called directly by MultiRateLimiter under its
    // own monitor. Representation state locks do not extend across alarm-queue operations.
    fn on_app_removed_locked(&self, user: i32, package: &str) {
        self.in_quota_alarms.remove_alarms_if(|key|
            key.user_id == user && key.package == package);
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove_app(user, package);
    }

    /// Completely enables or disables quota tracking. Disabling drops events and free flags.
    pub fn set_enabled(&self, enabled: bool) -> Result<(), QuotaError> {
        let _monitor = self.monitor.enter();
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.enabled == enabled { return Ok(()); }
        state.enabled = enabled;
        if !enabled {
            self.in_quota_alarms.remove_all_alarms();
            state.clear();
        }
        Ok(())
    }

    /// Sets one category's count limit and clamped rolling window, then posts quota check.
    pub fn set_count_limit(&self, category: Category, limit: i32, window_ms: i64)
        -> Result<(), QuotaError> {
        // Java validates arguments before entering QuotaTracker.mLock.
        if limit < 0 || window_ms < 0 { return Err(QuotaError::NegativeLimitOrWindow); }
        let changed = {
            let _monitor = self.monitor.enter();
            self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .set_count_limit(category, limit, window_ms,
                    native_framework::native_system_clock_client::elapsed_realtime())?
        };
        if changed { self.post_background(BackgroundEvent::CheckAllQuota)?; }
        Ok(())
    }

    /// Returns the category's configured count or the original undefined-category error.
    pub fn get_limit(&self, category: &Category) -> Result<i32, QuotaError> {
        let _monitor = self.monitor.enter();
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).limit(category)
    }

    /// Returns the category's clamped rolling window or undefined-category error.
    pub fn get_window_size_ms(&self, category: &Category) -> Result<i64, QuotaError> {
        let _monitor = self.monitor.enter();
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).window(category)
    }

    /// Checks the live user-package-tag rolling count; disabled/free quota is genuinely free.
    pub fn is_within_quota(&self, user_id: i32, package: &str, tag: Option<&str>)
        -> Result<bool, QuotaError> {
        let _monitor = self.monitor.enter();
        let key = Uptc::new(user_id, package, tag);
        Ok(self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_within_quota(&key, self.categorizer.as_ref(),
                native_framework::native_system_clock_client::elapsed_realtime()))
    }

    /// Records one instantaneous event, including status notification and cleanup-alarm posts.
    pub fn note_event(&self, user_id: i32, package: &str, tag: Option<&str>)
        -> Result<bool, QuotaError> {
        let _monitor = self.monitor.enter();
        let key = Uptc::new(user_id, package, tag);
        let NoteEffect { within_quota, status_changed, cleanup_at, high_watermark } =
            self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .note_event(&key, self.categorizer.as_ref(),
                    native_framework::native_system_clock_client::elapsed_realtime());
        if status_changed { self.post_background(BackgroundEvent::StatusChanged(key.clone()))?; }
        if let Some(limit) = high_watermark {
            log::warn!(target: "CountQuotaTracker", "{} has reached 80% of it's count limit of {limit}",
                key.display());
        }
        if let Some(trigger) = cleanup_at {
            self.post_foreground(ForegroundEvent::ScheduleCleanup(trigger))?;
        }
        Ok(within_quota)
    }

    /// Clears saved events, per-app free flags and in-quota alarms without changing enabled.
    pub fn clear(&self) -> Result<(), QuotaError> {
        let _monitor = self.monitor.enter();
        self.in_quota_alarms.remove_all_alarms();
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clear();
        Ok(())
    }
}
