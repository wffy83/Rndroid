// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/notification/ScheduleConditionProvider.java
// Copyright (C) 2015 The Android Open Source Project

//! Original system ScheduleConditionProvider, retaining its subscriptions, snoozed IDs,
//! Context receiver and AlarmManager on one provider instance.

#[cfg(native_services_image)]
use native_framework::native_core_oj::native_calendar;
use native_framework::native_system_time;
#[cfg(not(native_services_image))]
use native_system_time_client as native_system_time;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_condition_providers::SystemProvider;
use binder::{ExceptionCode, Strong};
use native_framework::native_activity_thread_runtime::{BroadcastDelivery, BroadcastPendingResult,
    NativeBroadcastReceiver, NativeBroadcastReceiverObject, NativeRegisteredReceiver,
    NativeSystemActivityThread, ReceiverCallbackError, ReceiverRegistrationSpec};
use native_condition_provider_aidl::aidl::android::service::notification::IConditionProvider::IConditionProvider;
use native_framework::native_condition_provider_service::{ConditionProviderService, ProviderCallbacks};
use native_framework::native_content_settings_client::NativeSettingsIntClient;
use native_framework::native_context_impl::{NativeApplicationContext, NativeContextAlarmManager};
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_intent::{Intent, IntentFilter, Utf16ComponentName};
use native_framework::native_notification_condition::Condition;
use native_framework::native_schedule_calendar::ScheduleCalendar;
use native_framework::native_uri::StringUri;
use parking_lot::ReentrantMutex;
use std::sync::{Arc, Mutex, Weak};

const ACTION_EVALUATE: &str = "ScheduleConditionProvider.EVALUATE";
const SCP_SETTING: &str = "snoozed_schedule_condition_provider";
const EXPORTED_UNAUDITED: u32 = 0x2;
const FLAG_RECEIVER_FOREGROUND: u32 = 0x1000_0000;

fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}
fn failure(message: &str) -> CallbackFailure {
    CallbackFailure::new(binder::Status::new_exception_str(ExceptionCode::ILLEGAL_STATE,
        Some(message)))
}
fn uri_hash(uri: &StringUri) -> i32 {
    uri.as_utf16().iter().fold(0_i32, |hash, unit|
        hash.wrapping_mul(31).wrapping_add(i32::from(*unit)))
}
fn insert_set(values: &mut Vec<StringUri>, uri: StringUri) -> bool {
    if values.contains(&uri) { return false; }
    let hash = uri_hash(&uri);
    let at = values.iter().position(|old| uri_hash(old) > hash).unwrap_or(values.len());
    values.insert(at, uri);
    true
}
fn condition(id: Option<StringUri>, state: i32) -> Result<Condition, CallbackFailure> {
    // The three NOT_SHOWN strings are independent non-null String values, including ERROR.
    let text: Vec<u16> = "...".to_utf16_vec();
    Condition::new(id, Some(text.clone()), Some(text.clone()), Some(text), 0, state, 2)
        .map_err(|message| CallbackFailure::new(binder::Status::new_exception_str(
            ExceptionCode::ILLEGAL_ARGUMENT, Some(&message))))
}

struct State {
    activity_thread: Arc<NativeSystemActivityThread>,
    settings: NativeSettingsIntClient,
    base: Mutex<Option<Weak<ConditionProviderService>>>,
    context: Mutex<Option<NativeApplicationContext>>,
    receiver_object: NativeBroadcastReceiverObject,
    receiver: Mutex<Option<NativeRegisteredReceiver>>,
    alarm: Mutex<Option<NativeContextAlarmManager>>,
    connected: Mutex<bool>,
    registered: Mutex<bool>,
    subscriptions_monitor: ReentrantMutex<()>,
    subscriptions: Mutex<Vec<(StringUri, Option<ScheduleCalendar>)>>,
    snoozed_monitor: ReentrantMutex<()>,
    snoozed: Mutex<Vec<StringUri>>,
    next_alarm_time: Mutex<i64>,
}
struct EvaluateReceiver { owner: Weak<State> }
impl NativeBroadcastReceiver for EvaluateReceiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery,
        _result: &mut BroadcastPendingResult) -> Result<(), ReceiverCallbackError> {
        let Some(owner) = self.owner.upgrade() else { return Ok(()); };
        if delivery.intent.action.as_deref() == Some("android.intent.action.TIMEZONE_CHANGED") {
            // Each entry executes a fresh Calendar.getInstance().getTimeZone(), as in Java;
            // its original selected zone is retained, not reconstructed from an ID.
            let _monitor = owner.subscriptions_monitor.lock();
            for (_, schedule) in lock(&owner.subscriptions).iter_mut() {
                if let Some(schedule) = schedule {
                    let calendar = native_calendar::get_instance_owned()
                        .map_err(|error| ReceiverCallbackError::Original(CallbackFailure::new(error)))?;
                    schedule.set_time_zone(calendar.time_zone());
                }
            }
        }
        owner.evaluate_subscriptions().map_err(ReceiverCallbackError::Original)
    }
}

impl State {
    fn context(&self) -> Result<NativeApplicationContext, CallbackFailure> {
        lock(&self.context).clone().ok_or_else(|| failure("ScheduleConditionProvider has no attached Context"))
    }
    fn base(&self) -> Result<Arc<ConditionProviderService>, CallbackFailure> {
        lock(&self.base).as_ref().and_then(Weak::upgrade)
            .ok_or_else(|| failure("ScheduleConditionProvider base was released"))
    }
    fn cached_alarm(&self, context: &NativeApplicationContext)
        -> Result<Option<NativeContextAlarmManager>, CallbackFailure> {
        if let Some(alarm) = lock(&self.alarm).clone() { return Ok(Some(alarm)); }
        let alarm = context.alarm_manager().map_err(CallbackFailure::new)?;
        if let Some(alarm) = alarm.as_ref() { *lock(&self.alarm) = Some(alarm.clone()); }
        Ok(alarm)
    }
    fn require_alarm(alarm: Option<NativeContextAlarmManager>)
        -> Result<NativeContextAlarmManager, CallbackFailure> {
        alarm.ok_or_else(|| CallbackFailure::new(binder::Status::new_exception_str(
            ExceptionCode::NULL_POINTER, Some("AlarmManager is null"))))
    }
    fn settings_context(&self, context: &NativeApplicationContext) -> Result<(), CallbackFailure> {
        let resolver = context.content_resolver().map_err(|error|
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, error)))?;
        if !self.settings.matches_resolver(&resolver) {
            return Err(failure("ScheduleConditionProvider Settings resolver differs from Context"));
        }
        Ok(())
    }
    fn save_snoozed_locked(&self) -> Result<(), CallbackFailure> {
        let values = lock(&self.snoozed);
        let setting = values.iter().map(|uri| String::from_utf16(uri.as_utf16())
            .map_err(CallbackFailure::new)).collect::<Result<Vec<_>, _>>()?.join(";");
        drop(values);
        let user = native_framework::native_activity_manager_framework_client::current_user_id()
            .map_err(CallbackFailure::new)?;
        let context = self.context()?;
        self.settings_context(&context)?;
        let _ = self.settings.secure_put_string_for_user(SCP_SETTING, Some(setting.as_str()), user)?;
        Ok(())
    }
    fn add_snoozed(&self, id: &StringUri) -> Result<(), CallbackFailure> {
        let _monitor = self.snoozed_monitor.lock();
        insert_set(&mut lock(&self.snoozed), id.clone());
        self.save_snoozed_locked()
    }
    fn remove_snoozed(&self, id: Option<&StringUri>) -> Result<(), CallbackFailure> {
        let _monitor = self.snoozed_monitor.lock();
        if let Some(id) = id { lock(&self.snoozed).retain(|stored| stored != id); }
        // Java saves even if the ID was absent from the ArraySet.
        self.save_snoozed_locked()
    }
    fn snoozed(&self, id: &StringUri) -> bool {
        let _monitor = self.snoozed_monitor.lock();
        lock(&self.snoozed).contains(id)
    }
    fn read_snoozed(&self) -> Result<(), CallbackFailure> {
        let _monitor = self.snoozed_monitor.lock();
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        let context = self.context()?;
        self.settings_context(&context)?;
        let user = native_framework::native_activity_manager_framework_client::current_user_id()
            .map_err(CallbackFailure::new)?;
        let setting = self.settings.secure_string_for_user(SCP_SETTING, user)?;
        if let Some(setting) = setting {
            let mut tokens: Vec<_> = setting.split(';').collect();
            while tokens.last().map_or(false, |token| token.is_empty()) { tokens.pop(); }
            for token in tokens {
                // Java String.trim removes only U+0000..U+0020, unlike Rust Unicode trim.
                let token = token.trim_matches(|ch: char| ch <= '\u{20}');
                if !token.is_empty() { insert_set(&mut lock(&self.snoozed), StringUri::parse(token)); }
            }
        }
        Ok(())
    }
    fn set_registered(&self, desired: bool, context: &NativeApplicationContext)
        -> Result<(), CallbackFailure> {
        let mut registered = lock(&self.registered);
        if *registered == desired { return Ok(()); }
        *registered = desired;
        drop(registered);
        if desired {
            let receiver = self.activity_thread.broadcast_receiver_in_context(context,
                &self.receiver_object, None).map_err(CallbackFailure::new)?;
            let mut filter = IntentFilter::default();
            for action in ["android.intent.action.TIME_SET", "android.intent.action.TIMEZONE_CHANGED",
                ACTION_EVALUATE, "android.app.action.NEXT_ALARM_CLOCK_CHANGED"] {
                filter.add_action(action);
            }
            receiver.register_filter(ReceiverRegistrationSpec {
                filter, package_name: context.package_name(), feature_id: None,
                receiver_id: None, required_permission: None,
                user_id: context.registration_user_id(), flags: EXPORTED_UNAUDITED,
            }).map_err(CallbackFailure::new)?;
            *lock(&self.receiver) = Some(receiver);
        } else if let Some(receiver) = lock(&self.receiver).take() {
            receiver.unregister_typed().map_err(CallbackFailure::new)?;
        }
        Ok(())
    }
    fn evaluate_subscriptions(&self) -> Result<(), CallbackFailure> {
        let context = self.context()?;
        let alarm = Self::require_alarm(self.cached_alarm(&context)?)?;
        let now = native_system_time::current_time_millis();
        *lock(&self.next_alarm_time) = 0;
        let current_user = native_framework::native_activity_manager_framework_client::current_user_id()
            .map_err(CallbackFailure::new)?;
        let next_user_alarm = alarm.next_alarm_clock_time(current_user)
            .map_err(CallbackFailure::new)?.unwrap_or(0);
        let mut conditions = Vec::new();
        {
            let _monitor = self.subscriptions_monitor.lock();
            self.set_registered(!lock(&self.subscriptions).is_empty(), &context)?;
            let mut subscriptions = lock(&self.subscriptions);
            for (id, calendar) in subscriptions.iter_mut() {
                let state = if let Some(calendar) = calendar {
                    if calendar.is_in_schedule(now) {
                        if self.snoozed(id) { 0 }
                        else if calendar.should_exit_for_alarm(now) {
                            self.add_snoozed(id)?;
                            0
                        } else { 1 }
                    } else {
                        self.remove_snoozed(Some(id))?;
                        0
                    }
                } else {
                    self.remove_snoozed(Some(id))?;
                    3
                };
                conditions.push(condition(Some(id.clone()), state)?);
                if let Some(calendar) = calendar {
                    calendar.maybe_set_next_alarm(now, next_user_alarm);
                    let next = calendar.next_change_time(now);
                    if next > now {
                        let mut earliest = lock(&self.next_alarm_time);
                        if *earliest == 0 || next < *earliest { *earliest = next; }
                    }
                }
            }
        }
        self.base()?.notify_conditions(&context.package_name(), Some(&conditions))?;
        let next = *lock(&self.next_alarm_time);
        self.update_alarm(&context, now, next)
    }
    fn update_alarm(&self, context: &NativeApplicationContext, now: i64, time: i64)
        -> Result<(), CallbackFailure> {
        // Java asks Context for AlarmManager again here, even though mAlarmManager was
        // populated before evaluation. The Context returns the same cached instance.
        let alarm = Self::require_alarm(context.alarm_manager().map_err(CallbackFailure::new)?)?;
        let intent = Intent { action: Some(ACTION_EVALUATE.to_owned()),
            package_name: Some("android".to_owned()), flags: FLAG_RECEIVER_FOREGROUND,
            extra_time: Some(time), ..Intent::default() };
        let context_ref = context.for_application_attach();
        let pending = native_framework::native_pending_intent_client::get_broadcast_notification_update_current(
            &context_ref, 1, intent)?;
        let pending = pending.ok_or_else(|| CallbackFailure::new(
            binder::Status::new_exception_str(ExceptionCode::NULL_POINTER,
                Some("cancel() called with a null PendingIntent"))))?;
        alarm.cancel_pending_intent(&pending).map_err(CallbackFailure::new)?;
        if time > now { alarm.set_exact_rtc_wakeup(time, &pending).map_err(CallbackFailure::new)?; }
        Ok(())
    }
}
impl ProviderCallbacks for State {
    fn on_connected(&self) -> Result<(), CallbackFailure> {
        *lock(&self.connected) = true;
        self.read_snoozed()
    }
    fn on_subscribe(&self, id: Option<StringUri>) -> Result<(), CallbackFailure> {
        if !native_framework::native_zen_mode_config::condition_ids::valid_schedule(id.as_ref(), false)
            .map_err(|message| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Other, message)))? {
            let result = condition(id, 3)?;
            return self.base()?.notify_condition(&self.context()?.package_name(), Some(&result));
        }
        let schedule = ScheduleCalendar::from_condition_id(id.as_ref())
            .map_err(CallbackFailure::new)?;
        let id = id.expect("validated non-null schedule ID");
        {
            let _monitor = self.subscriptions_monitor.lock();
            let mut subscriptions = lock(&self.subscriptions);
            if let Some((_, old)) = subscriptions.iter_mut().find(|(existing, _)| *existing == id) {
                *old = schedule;
            } else {
                let at = subscriptions.iter().position(|(existing, _)| uri_hash(existing) > uri_hash(&id))
                    .unwrap_or(subscriptions.len());
                subscriptions.insert(at, (id, schedule));
            }
        }
        self.evaluate_subscriptions()
    }
    fn on_unsubscribe(&self, id: Option<StringUri>) -> Result<(), CallbackFailure> {
        {
            let _monitor = self.subscriptions_monitor.lock();
            if let Some(id) = id.as_ref() {
                lock(&self.subscriptions).retain(|(existing, _)| existing != id);
            }
        }
        self.remove_snoozed(id.as_ref())?;
        self.evaluate_subscriptions()
    }
}

/// Same instance exposed to ConditionProviders and retained by its Binder/Handler callbacks.
pub(in crate::notification_manager_service) struct ScheduleConditionProvider {
    state: Arc<State>,
    base: Arc<ConditionProviderService>,
    identity_hash: i32,
}
impl ScheduleConditionProvider {
    pub(in crate::notification_manager_service) fn new(activity_thread: Arc<NativeSystemActivityThread>,
        settings: NativeSettingsIntClient) -> Result<Arc<Self>, CallbackFailure> {
        let state = Arc::new_cyclic(|owner| State {
            receiver_object: NativeBroadcastReceiverObject::new(Box::new(EvaluateReceiver {
                owner: owner.clone(),
            })), activity_thread, settings, base: Mutex::new(None), context: Mutex::new(None),
            receiver: Mutex::new(None), alarm: Mutex::new(None), connected: Mutex::new(false),
            registered: Mutex::new(false), subscriptions_monitor: ReentrantMutex::new(()),
            subscriptions: Mutex::new(Vec::new()), snoozed_monitor: ReentrantMutex::new(()),
            snoozed: Mutex::new(Vec::new()), next_alarm_time: Mutex::new(0),
        });
        let base = Arc::new(ConditionProviderService::new("ScheduleConditionProvider",
            state.clone()).map_err(|message| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Other, message)))?);
        *lock(&state.base) = Some(Arc::downgrade(&base));
        extern "C" { fn arc4random() -> u32; }
        let identity_hash = (unsafe { arc4random() } & 0x7fff_ffff) as i32;
        Ok(Arc::new(Self { state, base, identity_hash }))
    }
}
impl SystemProvider for ScheduleConditionProvider {
    fn identity_hash_code(&self) -> i32 { self.identity_hash }
    fn component(&self) -> Utf16ComponentName {
        Utf16ComponentName::from_utf16("android".to_utf16_vec(),
            "com.android.server.notification.ScheduleConditionProvider".to_utf16_vec())
    }
    fn is_valid_condition_id(&self, id: &StringUri) -> bool {
        native_framework::native_zen_mode_config::condition_ids::valid_schedule(Some(id), false).unwrap_or(false)
    }
    fn attach_base(&self, context: NativeApplicationContext) { *lock(&self.state.context) = Some(context); }
    fn as_interface(&self) -> Strong<dyn IConditionProvider> { self.base.on_bind() }
    fn on_boot_complete(&self) -> binder::Result<()> { Ok(()) }
}
