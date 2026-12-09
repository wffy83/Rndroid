// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/power/Notifier.java
// Copyright (C) 2012 The Android Open Source Project

//! Original Notifier construction, synchronous user-activity statistics and main-Looper queue.
//! User-activity delivery and the remaining event lifecycles are still unfinished.
#[cfg(native_services_image)]
use crate::native_activity_manager_service::ActivityManagerLocalServiceLease as ActivityManagerInternal;
#[cfg(not(native_services_image))]
use native_framework::native_activity_manager_internal_client::ActivityManagerInternal;
use crate::native_power::{face_down_detector::FaceDownDetector, screen_undim_detector::ScreenUndimDetector,
    suspend_blocker::SuspendBlocker, wake_lock_log::WakeLockLog, NotifierEvent, PowerError,
    Wakefulness, WakeLockInfo, WakeReason, PARTIAL_WAKE_LOCK, WAKE_LOCK_LEVEL_MASK, SYSTEM_UID};
use crate::native_battery_stats_device_idle::BatteryStatsServiceClient;
use native_framework::native_context_impl::{NativeApplicationContext, NativeAppOpsConstructionError,
    NativeContextAppOpsManager, NativeContextTrustManager, NativeContextVibrator};
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerExecutor, HandlerError,
    MessageOptions, TypedEventDispatcher};
use crate::native_phone_window_manager::PhoneWindowManager;
use crate::display_service::local_service::DisplayManagerInternal;
use native_framework::{
    native_event_log_client::{write_event_array, EventItem},
    native_metrics_logger::{LogMaker, LogValue, MetricsLogger}};
use crate::native_input_configuration::InputManagerInternal;
use crate::input_method::InputMethodManagerService;
use native_monitor_client::Monitor;
use std::{collections::BTreeMap, sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}}};

const MSG_USER_ACTIVITY: i32 = 1;
const MSG_BROADCAST: i32 = 2;
const MSG_PROFILE_TIMED_OUT: i32 = 5;
const MSG_SCREEN_POLICY: i32 = 7;
struct ScreenPolicyMessage { owner: Arc<Notifier>, group: i32, policy: i32 }
struct ScreenPolicyDispatcher;
impl TypedEventDispatcher<ScreenPolicyMessage> for ScreenPolicyDispatcher {
    fn dispatch(&self, _: ScreenPolicyMessage) { unreachable!("Notifier uses fallible dispatch") }
    fn try_dispatch(&self, message: ScreenPolicyMessage) -> Result<(), CallbackFailure> {
        let owner = message.owner;
        owner.screen_undim.record_screen_policy(message.group, message.policy)
            .map_err(|failure| failure.into_callback_failure())
    }
}
struct ProfileTimeoutMessage { owner: Arc<Notifier>, user: i32 }
struct ProfileTimeoutDispatcher;
impl TypedEventDispatcher<ProfileTimeoutMessage> for ProfileTimeoutDispatcher {
    fn dispatch(&self, _: ProfileTimeoutMessage) { unreachable!("Notifier uses fallible dispatch") }
    fn try_dispatch(&self, message: ProfileTimeoutMessage) -> Result<(), CallbackFailure> {
        let _trust = message.owner.trust_manager.as_ref().ok_or_else(||
            CallbackFailure::new(PowerError::NullPointer("Notifier TrustManager is null".into())))?;
        let _user = message.user;
        Err(CallbackFailure::new(PowerError::NotReady("TrustManager.setDeviceLockedForUser client/owner")))
    }
}
struct UserActivityMessage { owner: Arc<Notifier>, group: i32, event: i32 }
struct UserActivityDispatcher;
impl TypedEventDispatcher<UserActivityMessage> for UserActivityDispatcher {
    fn dispatch(&self, _: UserActivityMessage) { unreachable!("Notifier uses fallible dispatch") }
    fn try_dispatch(&self, message: UserActivityMessage) -> Result<(), CallbackFailure> {
        let owner = message.owner;
        owner.send_user_activity(message.group, message.event)
            .map_err(|failure| failure.into_callback_failure())
    }
}

struct Interactivity {
    interactive: bool,
    change_reason: i32,
    change_start_time: i64,
    changing: bool,
}

#[derive(Default)]
struct ScreenBroadcast {
    pending: Option<bool>,
    sent: Option<bool>,
    pending_wake: bool,
    pending_sleep: bool,
    running: bool,
}

struct ScreenBroadcastDispatcher;
impl TypedEventDispatcher<Arc<Notifier>> for ScreenBroadcastDispatcher {
    fn dispatch(&self, _: Arc<Notifier>) { unreachable!("Notifier uses fallible dispatch") }
    fn try_dispatch(&self, owner: Arc<Notifier>) -> Result<(), CallbackFailure> {
        owner.send_next_screen_broadcast().map_err(PowerError::into_callback_failure)
    }
}

#[allow(dead_code)]
pub(in crate::native_power) struct Notifier {
    lock: Monitor,
    core_diagnostic: bool,
    context: NativeApplicationContext,
    battery_stats: Arc<BatteryStatsServiceClient>,
    app_ops: Option<NativeContextAppOpsManager>,
    suspend_blocker: SuspendBlocker,
    policy: Option<Arc<PhoneWindowManager>>,
    face_down: Arc<FaceDownDetector>,
    screen_undim: Arc<ScreenUndimDetector>,
    activity_manager: Option<ActivityManagerInternal>,
    input_manager: Option<InputManagerInternal>,
    input_method_manager: Option<Arc<InputMethodManagerService>>,
    status_bar: Option<crate::native_statusbar::internal::StatusBarManagerInternal>,
    display_manager: Option<Arc<DisplayManagerInternal>>,
    trust_manager: Option<NativeContextTrustManager>,
    vibrator: NativeContextVibrator,
    handler: Handler,
    user_activity_pending: AtomicBool,
    background_executor: HandlerExecutor,
    screen_on: native_framework::native_intent::Intent,
    screen_off: native_framework::native_intent::Intent,
    screen_options: native_framework::native_broadcast_options::Snapshot,
    suspend_when_screen_off_due_to_proximity: bool,
    show_wireless_charging_animation: bool,
    wake_lock_log: WakeLockLog,
    interactivity_by_group: Mutex<BTreeMap<i32, Interactivity>>,
    global_interactivity: Mutex<Interactivity>,
    screen_broadcast: Mutex<ScreenBroadcast>,
}
impl Notifier {
    pub(in crate::native_power) fn on_screen_policy_update(self: &Arc<Self>, group: i32, policy: i32) -> Result<(), PowerError> {
        let _lock = self.lock.enter();
        match self.handler.typed(Arc::new(ScreenPolicyDispatcher)).send(
            ScreenPolicyMessage { owner: self.clone(), group, policy },
            MessageOptions { what: MSG_SCREEN_POLICY, asynchronous: true, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(PowerError::Construction(CallbackFailure::new(error))),
        }
    }
    pub(in crate::native_power) fn on_profile_timeout(self: &Arc<Self>, user: i32) -> Result<(), PowerError> {
        let options = MessageOptions { what: MSG_PROFILE_TIMED_OUT, asynchronous: true,
            ..MessageOptions::default() };
        match self.handler.typed(Arc::new(ProfileTimeoutDispatcher)).send(
            ProfileTimeoutMessage { owner: self.clone(), user }, options) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(PowerError::Construction(CallbackFailure::new(error))),
        }
    }
    #[allow(clippy::too_many_arguments)]
    pub(in crate::native_power) fn new(main: &Handler, context: NativeApplicationContext,
        battery_stats: Option<Arc<BatteryStatsServiceClient>>, suspend_blocker: SuspendBlocker,
        policy: Option<Arc<PhoneWindowManager>>, face_down: Arc<FaceDownDetector>,
        screen_undim: Arc<ScreenUndimDetector>, background_executor: HandlerExecutor,
        core_diagnostic: bool)
        -> Result<Arc<Self>, PowerError> {
        let lock = Monitor::new();
        let app_ops = context.appops_manager().map_err(|error| match error {
            NativeAppOpsConstructionError::Framework(status) => PowerError::Context(status),
            NativeAppOpsConstructionError::Pending(path) => PowerError::NotReady(path),
        })?;
        // Original nullable LocalService references: acquiring them is not permission to
        // substitute another owner or silently accept a null dereference in a later operation.
        let activity_manager = ActivityManagerInternal::get();
        let input_manager = crate::native_input_configuration::get_input_manager_internal();
        let input_method_manager = InputMethodManagerService::get_local_service();
        let status_bar = crate::native_statusbar::internal::get();
        let display_manager = DisplayManagerInternal::get().map(Arc::new);
        let trust_manager = context.trust_manager().map_err(PowerError::Context)?;
        let vibrator = context.vibrator().map_err(construction_error)?;
        // A distinct asynchronous Handler on the supplied MAIN Looper, never Power's thread
        // or ActivityThread.H. No message is sent by the original constructor.
        let handler = main.create_handler(true, false);
        let mut screen_on = native_framework::native_intent::Intent::with_action("android.intent.action.SCREEN_ON");
        screen_on.flags = 0x40000000 | 0x10000000 | 0x00200000;
        let mut screen_off = native_framework::native_intent::Intent::with_action("android.intent.action.SCREEN_OFF");
        screen_off.flags = screen_on.flags;
        let mut options = native_framework::native_broadcast_options::BroadcastOptions::make_basic();
        options.set_delivery_group_policy(native_framework::native_broadcast_options::DELIVERY_GROUP_POLICY_MOST_RECENT)
            .set_delivery_group_matching_key(&uuid::Uuid::new_v4().to_string(), "android.intent.action.SCREEN_ON")
            .set_deferral_policy(native_framework::native_broadcast_options::DEFERRAL_POLICY_UNTIL_ACTIVE);
        let screen_options = options.snapshot().map_err(|error|
            PowerError::Construction(CallbackFailure::new(error)))?;
        let suspend_when_screen_off_due_to_proximity = context.context_boolean_classified(
            crate::native_power::constructor_resources::r::CONFIG_SUSPENDWHENSCREENOFFDUETOPROXIMITY)
            .map_err(|error| PowerError::Construction(CallbackFailure::new(error)))?;
        let show_wireless_charging_animation = context.context_boolean_classified(
            crate::native_power::constructor_resources::r::CONFIG_SHOWBUILTINWIRELESSCHARGINGANIM)
            .map_err(|error| PowerError::Construction(CallbackFailure::new(error)))?;
        let wake_lock_log = WakeLockLog::new()?;
        let battery_stats = battery_stats.ok_or_else(||
            PowerError::NullPointer("Notifier IBatteryStats is null".into()))?;
        if let Err(error) = battery_stats.note_interactive(true) {
            // Catch the original checked RemoteException only, not SecurityException or
            // failures from the local permission/Handler/owner implementation.
            if !error.downcast_ref::<binder::Status>().map_or(false, |s| s.is_remote_transport_failure()) {
                return Err(construction_error(error));
            }
        }
        unsafe { native_power_notifier_interactive_stats(true) };
        Ok(Arc::new(Self { lock, core_diagnostic, context, battery_stats, app_ops, suspend_blocker, policy,
            face_down, screen_undim, activity_manager, input_manager, input_method_manager,
            status_bar, display_manager, trust_manager, vibrator, handler, background_executor,
            user_activity_pending: AtomicBool::new(false),
            screen_on, screen_off, screen_options, suspend_when_screen_off_due_to_proximity,
            show_wireless_charging_animation, wake_lock_log,
            interactivity_by_group: Mutex::new(BTreeMap::new()),
            global_interactivity: Mutex::new(Interactivity { interactive: true, change_reason: 0,
                change_start_time: 0, changing: false }),
            screen_broadcast: Mutex::new(ScreenBroadcast::default()) }))
    }
    pub(in crate::native_power) fn on_user_activity(self: &Arc<Self>, group: i32, event: crate::native_power::UserActivityEvent,
        uid: u32) -> Result<(), PowerError> {
        // Statistics are recorded on EVERY call, before the pending-message coalescing lock.
        if let Err(error) = self.battery_stats.note_user_activity(uid as i32, event.raw()) {
            match error.downcast::<binder::Status>() {
                Ok(status) if status.is_remote_transport_failure() => {},
                Ok(status) => return Err(PowerError::Context(*status)),
                Err(error) => return Err(construction_error(error)),
            }
        }
        let _lock = self.lock.enter();
        if !self.user_activity_pending.load(Ordering::Relaxed) {
            self.user_activity_pending.store(true, Ordering::Relaxed);
            let options = MessageOptions { what: MSG_USER_ACTIVITY, asynchronous: true,
                ..MessageOptions::default() };
            match self.handler.typed(Arc::new(UserActivityDispatcher)).send(
                UserActivityMessage { owner: self.clone(), group, event: event.raw() }, options) {
                Ok(()) | Err(HandlerError::QueueClosed) => {}, // Original ignored false, no rollback.
                Err(error) => return Err(PowerError::Construction(CallbackFailure::new(error))),
            }
        }
        Ok(())
    }
    fn send_user_activity(&self, group: i32, event: i32) -> Result<(), PowerError> {
        {
            let _lock = self.lock.enter();
            if !self.user_activity_pending.load(Ordering::Relaxed) { return Ok(()); }
            self.user_activity_pending.store(false, Ordering::Relaxed);
        }
        // Original MAIN callback order, after releasing Notifier.mLock. Each
        // captured LocalService remains the one selected by this constructor.
        let telephony = self.context.telephony_manager().map_err(PowerError::Context)?
            .ok_or_else(|| PowerError::NullPointer("Notifier TelephonyManager is null".into()))?;
        telephony.notify_user_activity().map_err(PowerError::Notifier)?;
        self.input_manager.as_ref().ok_or_else(|| PowerError::NullPointer(
            "Notifier InputManagerInternal is null".into()))?
            .notify_user_activity().map_err(PowerError::Notifier)?;
        let policy = self.policy.as_ref().ok_or_else(|| PowerError::NullPointer(
            "Notifier WindowManagerPolicy is null".into()))?;
        policy.user_activity(group, event).map_err(PowerError::Notifier)?;
        self.face_down.user_activity(event)?;
        self.screen_undim.user_activity(group);
        Ok(())
    }
    // Notifier catches only the original checked RemoteException from IBatteryStats. A local
    // SecurityException or worker failure escapes after PMS has already changed its lock state.
    fn battery_note(&self, result: crate::native_battery_stats_device_idle::BatteryStatsResult<()>)
        -> Result<bool, PowerError> {
        match result {
            Ok(()) => Ok(true),
            Err(error) => match error.downcast::<binder::Status>() {
                // Java's catch encloses BOTH the BatteryStats call and AppOps. A checked
                // RemoteException exits that try and skips AppOps, but logging follows it.
                Ok(status) if native_framework::native_binder_death::is_remote_aidl_exception_status(&status) =>
                    Ok(false),
                Ok(status) => Err(PowerError::Context(*status)),
                Err(error) => Err(PowerError::Notifier(CallbackFailure::from_boxed(error))),
            },
        }
    }
    // Original getBatteryStatsWakeLockMonitorType, including legal unmonitored levels.
    // The proximity configuration is the same constructor resource, not a new policy.
    fn battery_wake_lock_monitor_type(&self, flags: u32) -> i32 {
        match flags & WAKE_LOCK_LEVEL_MASK {
            PARTIAL_WAKE_LOCK => 0,
            6 | 10 => 1, // SCREEN_DIM / SCREEN_BRIGHT -> WAKE_TYPE_FULL
            32 if self.suspend_when_screen_off_due_to_proximity => -1,
            32 => 0,
            128 => 18, // DRAW -> WAKE_TYPE_DRAW (its Impl consumer remains unpaired)
            _ => -1, // Includes original unmonitored DOZE and default.
        }
    }

    /// Original optional callback precedes the monitor-type test. Current WMS,
    /// Netstats and Alarm locks supply no callback; positive callback delivery is separate.
    pub(in crate::native_power) fn on_wake_lock_acquired(&self, info: &WakeLockInfo) -> Result<(), PowerError> {
        if info.callback.is_some() {
            return Err(PowerError::NotReady("Notifier IWakeLockCallback delivery"));
        }
        let monitor_type = self.battery_wake_lock_monitor_type(info.flags);
        if monitor_type >= 0 {
        let unimportant = info.owner_uid == SYSTEM_UID && info.flags & 0x4000_0000 != 0;
        let battery_completed = if let Some(source) = info.work_source.as_ref() {
            self.battery_note(self.battery_stats.note_start_wakelock_from_source(
                source, info.owner_pid, &info.tag, info.history_tag.as_deref(), monitor_type,
                unimportant))?
        } else {
            self.battery_note(self.battery_stats.note_start_wakelock(
                info.owner_uid as i32, info.owner_pid, &info.tag, info.history_tag.as_deref(), monitor_type,
                unimportant))?
        };
        if battery_completed && info.work_source.is_none() {
            let app_ops = self.app_ops.as_ref()
                .ok_or_else(|| PowerError::NullPointer("Notifier AppOpsManager is null".into()))?;
            let _mode = app_ops.start_op_no_throw(40, info.owner_uid as i32, &info.package_name)
                .map_err(|error| PowerError::Context(error.into_status()))?;
        }
        }
        self.wake_lock_log.acquired(&info.tag, info.owner_uid, info.flags);
        Ok(())
    }
    /// Original release order: optional callback, BatteryStats stop, AppOps finish, then log.
    pub(in crate::native_power) fn on_wake_lock_released(&self, info: &WakeLockInfo) -> Result<(), PowerError> {
        if info.callback.is_some() {
            return Err(PowerError::NotReady("Notifier IWakeLockCallback delivery"));
        }
        let monitor_type = self.battery_wake_lock_monitor_type(info.flags);
        if monitor_type >= 0 {
        let battery_completed = if let Some(source) = info.work_source.as_ref() {
            self.battery_note(self.battery_stats.note_stop_wakelock_from_source(
                source, info.owner_pid, &info.tag, info.history_tag.as_deref(), monitor_type))?
        } else {
            self.battery_note(self.battery_stats.note_stop_wakelock(
                info.owner_uid as i32, info.owner_pid, &info.tag, info.history_tag.as_deref(), monitor_type))?
        };
        if battery_completed && info.work_source.is_none() {
            let app_ops = self.app_ops.as_ref()
                .ok_or_else(|| PowerError::NullPointer("Notifier AppOpsManager is null".into()))?;
            app_ops.finish_op(40, info.owner_uid as i32, Some(&info.package_name), None)
                .map_err(|error| PowerError::Context(error.into_status()))?;
        }
        }
        self.wake_lock_log.released(&info.tag, info.owner_uid);
        Ok(())
    }
    /// The Alarm lock changes attribution while held. Two non-null WorkSources use the
    /// original single BatteryStats change call, without an AppOps or WakeLockLog transition.
    pub(in crate::native_power) fn on_wake_lock_changing(&self, old: &WakeLockInfo,
        new: &WakeLockInfo) -> Result<(), PowerError> {
        let monitor_type = self.battery_wake_lock_monitor_type(old.flags);
        let new_monitor_type = self.battery_wake_lock_monitor_type(new.flags);
        if let (Some(old_source), Some(new_source)) =
            (old.work_source.as_ref(), new.work_source.as_ref()) {
            if monitor_type >= 0 && new_monitor_type >= 0 {
            let unimportant = new.owner_uid == SYSTEM_UID && new.flags & 0x4000_0000 != 0;
            let _completed = self.battery_note(
                self.battery_stats.note_change_wakelock_from_source(
                    old_source, old.owner_pid, &old.tag, old.history_tag.as_deref(), monitor_type,
                    new_source, new.owner_pid, &new.tag, new.history_tag.as_deref(), new_monitor_type,
                    unimportant))?;
            return Ok(());
            }
        }
        // AOSP falls back to release then acquire for null/non-null transitions.
        // Only this fallback consumes callbacks; the two-WorkSource branch does not.
        self.on_wake_lock_released(old)?;
        self.on_wake_lock_acquired(new)
    }
    pub(in crate::native_power) fn notify(self: &Arc<Self>, event: NotifierEvent) -> Result<(), PowerError> {
        match event {
            NotifierEvent::WakeLockAcquired(info) => self.on_wake_lock_acquired(&info),
            NotifierEvent::WakeLockChanging { old, new } => self.on_wake_lock_changing(&old, &new),
            NotifierEvent::WakeLockReleased(info) => self.on_wake_lock_released(&info),
            NotifierEvent::LongPartialWakeLockStarted(_info) =>
                self.deferred_long_partial_statistics("Power Notifier.onLongPartialWakeLockStart"),
            NotifierEvent::LongPartialWakeLockFinished(_info) =>
                self.deferred_long_partial_statistics("Power Notifier.onLongPartialWakeLockFinish"),
            NotifierEvent::GroupRemoved(id) => {
                // Original deletion does not cancel queued group messages.
                self.interactivity_by_group.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
                Ok(())
            }
            NotifierEvent::WakefulnessStarted { group_id, wakefulness, reason, event_time_millis } =>
                self.on_group_wakefulness_started(group_id, wakefulness, reason, event_time_millis),
            NotifierEvent::GlobalWakefulnessStarted { wakefulness, reason, event_time_millis } =>
                self.on_global_wakefulness_started(wakefulness, reason, event_time_millis),
            NotifierEvent::WakeUp { .. } =>
                self.deferred_long_partial_statistics("Power Notifier.onWakeUp"),
            NotifierEvent::WakefulnessFinished => self.on_wakefulness_finished(),
            NotifierEvent::LowPowerStandbyEnabledChanged(_) =>
                Err(PowerError::NotReady("Power Notifier.LowPowerStandbyEnabledChanged (unimplemented)")),
            NotifierEvent::LowPowerStandbyPolicyChanged(_) =>
                Err(PowerError::NotReady("Power Notifier.LowPowerStandbyPolicyChanged (unimplemented)")),
            NotifierEvent::LowPowerStandbyPortsChanged =>
                Err(PowerError::NotReady("Power Notifier.LowPowerStandbyPortsChanged (unimplemented)")),
            NotifierEvent::ScreenBrightnessBoostChanged(_) =>
                Err(PowerError::NotReady("Power Notifier.ScreenBrightnessBoostChanged (unimplemented)")),
        }
    }

    fn on_group_wakefulness_started(&self, group: i32, wakefulness: Wakefulness, reason: i32,
        event_time: i64) -> Result<(), PowerError> {
        let interactive = wakefulness.is_interactive();
        let previous = {
            let groups = self.interactivity_by_group.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match groups.get(&group) {
                Some(previous) if previous.interactive == interactive => return Ok(()),
                Some(previous) if previous.changing => Some((previous.interactive, previous.change_reason)),
                _ => None,
            }
        };
        if let Some((interactive, reason)) = previous {
            self.post_group_interactivity(group, interactive, reason, true)?;
        }
        self.interactivity_by_group.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(group, Interactivity { interactive, change_reason: reason,
                change_start_time: event_time, changing: true });
        self.post_group_interactivity(group, interactive, reason, false)
    }

    fn on_global_wakefulness_started(self: &Arc<Self>, wakefulness: Wakefulness, reason: i32,
        event_time: i64) -> Result<(), PowerError> {
        let activity_manager = self.activity_manager.clone();
        self.post_interactivity_callback(move || activity_manager
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .on_wakefulness_changed(wakefulness as i32))?;
        let interactive = wakefulness.is_interactive();
        {
            let state = self.global_interactivity.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.interactive == interactive { return Ok(()); }
        }
        self.finish_global_interactivity()?;
        self.input_manager.as_ref().ok_or_else(|| PowerError::NullPointer(
            "Notifier InputManagerInternal is null".into()))?.set_interactive(interactive)
            .map_err(PowerError::LocalService)?;
        if let Some(ime) = &self.input_method_manager {
            ime.set_interactive(interactive).map_err(PowerError::LocalService)?;
        }
        self.battery_note(self.battery_stats.note_interactive(interactive))?;
        unsafe { native_power_notifier_interactive_stats(interactive); }
        *self.global_interactivity.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Interactivity { interactive, change_reason: reason, change_start_time: event_time, changing: true };
        self.post_global_interactivity(interactive, false, 0, 0)?;
        if interactive { self.schedule_screen_broadcast(true)?; }
        Ok(())
    }

    fn finish_global_interactivity(self: &Arc<Self>) -> Result<(), PowerError> {
        let (interactive, start_time, reason) = {
            let mut state = self.global_interactivity.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if !state.changing { return Ok(()); }
            state.changing = false;
            (state.interactive, state.change_start_time, state.change_reason)
        };
        let _lock = self.lock.enter();
        if !interactive && self.user_activity_pending.swap(false, Ordering::Relaxed) {
            self.handler.remove_messages(MSG_USER_ACTIVITY);
        }
        let elapsed = (native_framework::native_handler_runtime::uptime_millis() as i64)
            .wrapping_sub(start_time) as i32;
        let off_reason = if interactive { 0 } else { translate_sleep_reason(reason) };
        self.post_global_interactivity(interactive, true, elapsed, off_reason)?;
        if !interactive { self.schedule_screen_broadcast(false)?; }
        Ok(())
    }

    fn post_global_interactivity(self: &Arc<Self>, interactive: bool, finished: bool, elapsed: i32, off_reason: i32)
        -> Result<(), PowerError> {
        let owner = self.clone();
        self.post_interactivity_callback(move || {
            let reason = owner.global_interactivity.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).change_reason;
            if finished {
                let (kind, subtype, field) = if interactive {
                    (1, translate_wake_reason(reason), 1694) // TYPE_OPEN, FIELD_SCREEN_WAKE_REASON
                } else { (2, off_reason, 1695) }; // TYPE_CLOSE, FIELD_SCREEN_SLEEP_REASON
                let mut log = LogMaker::new(198); // SCREEN
                log.set_type(kind).set_subtype(subtype).set_latency(i64::from(elapsed))
                    .add_tagged_data(field, Some(LogValue::Int32(reason)));
                MetricsLogger::action(&mut log).map_err(CallbackFailure::new)?;
                let _ = write_event_array(2728, Some(&[EventItem::Int32(i32::from(interactive)),
                    EventItem::Int32(off_reason), EventItem::Int64(0), EventItem::Int32(0),
                    EventItem::Int32(elapsed)]));
            } else {
                owner.display_manager.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .on_early_interactivity_change(interactive)?;
            }
            let policy = owner.policy.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            // The original policy's global waking callbacks have empty bodies.
            if !interactive {
                if finished {
                    policy.finished_going_to_sleep_global(reason);
                } else {
                    policy.started_going_to_sleep_global(reason);
                }
            }
            Ok(())
        })
    }

    fn schedule_screen_broadcast(self: &Arc<Self>, interactive: bool) -> Result<(), PowerError> {
        let _lock = self.lock.enter();
        {
            let mut state = self.screen_broadcast.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.pending = Some(interactive);
            if interactive { state.pending_wake = true; } else { state.pending_sleep = true; }
            if state.running { return Ok(()); }
            state.running = true;
        }
        self.suspend_blocker.acquire(crate::native_power::suspend_blocker::UNKNOWN_ID).map_err(PowerError::Environment)?;
        let message = MessageOptions { what: MSG_BROADCAST, asynchronous: true, ..MessageOptions::default() };
        if let Err(error) = self.handler.typed(Arc::new(ScreenBroadcastDispatcher)).send(self.clone(), message) {
            self.finish_screen_broadcast()?;
            if !matches!(error, HandlerError::QueueClosed) { return Err(PowerError::Notifier(CallbackFailure::new(error))); }
        }
        Ok(())
    }

    fn finish_screen_broadcast(&self) -> Result<(), PowerError> {
        let _lock = self.lock.enter();
        self.screen_broadcast.lock().unwrap_or_else(std::sync::PoisonError::into_inner).running = false;
        self.suspend_blocker.release(crate::native_power::suspend_blocker::UNKNOWN_ID).map_err(PowerError::Environment)
    }

    fn send_next_screen_broadcast(self: &Arc<Self>) -> Result<(), PowerError> {
        loop {
            let next = {
                let _lock = self.lock.enter();
                let mut state = self.screen_broadcast.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let next = match state.sent {
                    None => state.pending,
                    Some(interactive) if state.pending_wake || state.pending_sleep
                        || state.pending == Some(!interactive) => Some(!interactive),
                    Some(_) => None,
                };
                if let Some(interactive) = next {
                    if interactive { state.pending_wake = false; } else { state.pending_sleep = false; }
                    state.sent = next;
                } else {
                    drop(state);
                    return self.finish_screen_broadcast();
                }
                next.expect("selected screen broadcast state")
            };
            let _ = write_event_array(2725, Some(&[EventItem::Int32(1)]));
            let Some(am) = self.activity_manager.as_ref() else {
                self.finish_screen_broadcast()?;
                return Err(PowerError::NullPointer("Notifier ActivityManagerInternal is null".into()));
            };
            if !am.is_system_ready() {
                let reason = if next { 2 } else { 3 };
                let _ = write_event_array(2727, Some(&[EventItem::Int32(reason), EventItem::Int32(1)]));
                continue;
            }
            let begin = native_framework::native_handler_runtime::uptime_millis();
            let owner = self.clone();
            let complete = Arc::new(move || {
                let duration = native_framework::native_handler_runtime::uptime_millis().saturating_sub(begin);
                let _ = write_event_array(2726, Some(&[EventItem::Int32(i32::from(next)),
                    EventItem::Int64(duration as i64), EventItem::Int32(1)]));
                owner.send_next_screen_broadcast().map_err(PowerError::into_callback_failure)
            });
            let intent = if next { &self.screen_on } else { &self.screen_off };
            if let Err(failure) = am.broadcast_screen_state(intent.clone(), self.screen_options.clone(), complete) {
                self.finish_screen_broadcast()?;
                return Err(PowerError::LocalService(failure));
            }
            return Ok(());
        }
    }

    fn on_wakefulness_finished(self: &Arc<Self>) -> Result<(), PowerError> {
        let groups: Vec<i32> = self.interactivity_by_group.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).keys().copied().collect();
        for group in groups {
            let finish = {
                let mut groups = self.interactivity_by_group.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                groups.get_mut(&group).filter(|state| state.changing).map(|state| {
                    state.changing = false;
                    (state.interactive, state.change_reason)
                })
            };
            if let Some((interactive, reason)) = finish {
                self.post_group_interactivity(group, interactive, reason, true)?;
            }
        }
        self.finish_global_interactivity()
    }

    fn post_group_interactivity(&self, group: i32, interactive: bool, reason: i32,
        finished: bool) -> Result<(), PowerError> {
        let policy = self.policy.clone().ok_or_else(||
            PowerError::NullPointer("Notifier WindowManagerPolicy is null".into()))?;
        let callback = move || match (interactive, finished) {
            (true, false) => policy.started_waking_up(group, reason),
            (true, true) => policy.finished_waking_up(group, reason),
            (false, false) => policy.started_going_to_sleep(group, reason),
            (false, true) => policy.finished_going_to_sleep(group, reason),
        };
        // Original Notifier posts to its own async Handler, preserving the captured prior
        // group's reason when a new wakefulness transition supersedes its pending finish.
        self.post_interactivity_callback(callback)
    }

    fn post_interactivity_callback(&self, callback: impl FnOnce() -> Result<(), CallbackFailure> + Send + 'static)
        -> Result<(), PowerError> {
        match HandlerExecutor::new(&self.handler).execute_fallible(callback) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(PowerError::Notifier(failure)),
            Err(error) => Err(PowerError::Notifier(CallbackFailure::new(error))),
        }
    }
    fn deferred_long_partial_statistics(&self, operation: &'static str) -> Result<(), PowerError> {
        if !self.core_diagnostic { return Err(PowerError::NotReady(operation)); }
        // Existing core-recovery diagnostic authorization covers these wakeup
        // statistics only. No control/lock transition is skipped, and this is
        // not the normal product's BatteryStats/FrameworkStats implementation.
        native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM,
            "PowerManagerNotifier", &format!("CORE RECOVERY DIAGNOSTIC: {operation} BatteryStats/FrameworkStats wakeup statistics explicitly deferred; normal statistics remain unfinished"));
        Ok(())
    }

}

fn translate_sleep_reason(reason: i32) -> i32 {
    match reason {
        1 => 1,
        2 | 9 => 3,
        _ => 2,
    }
}

fn translate_wake_reason(reason: i32) -> i32 {
    match WakeReason::from_raw(reason) {
        WakeReason::PowerButton | WakeReason::PluggedIn | WakeReason::Gesture | WakeReason::Tap
        | WakeReason::Lift | WakeReason::Biometric | WakeReason::CameraLaunch | WakeReason::WakeKey
        | WakeReason::WakeMotion | WakeReason::Lid => 1,
        WakeReason::Application => 2,
        _ => 3,
    }
}
pub(in crate::native_power) fn construction_error(error: Box<dyn std::error::Error + Send + Sync>) -> PowerError {
    PowerError::Construction(CallbackFailure::from_boxed(error))
}
extern "C" { fn native_power_notifier_interactive_stats(interactive: bool); }
