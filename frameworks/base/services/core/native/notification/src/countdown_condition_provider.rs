// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/notification/CountdownConditionProvider.java
// Copyright (C) 2014 The Android Open Source Project

//! Built-in CountdownConditionProvider retained by the same ConditionProviders instance.
//! Its Binder ingress is the original ConditionProviderService Handler, not a new timer thread.

#[cfg(native_services_image)]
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
use native_framework::native_context_impl::{NativeApplicationContext, NativeContextAlarmManager};
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_intent::{Intent, IntentFilter, Utf16ComponentName};
use native_framework::native_notification_condition::Condition;
use native_framework::native_uri::StringUri;
use std::sync::{Arc, Mutex, Weak};

const ACTION: &str = "com.android.server.notification.CountdownConditionProvider";
const REQUEST_CODE: i32 = 100;
const RECEIVER_EXPORTED_UNAUDITED: u32 = 0x2;
const FLAG_RECEIVER_REGISTERED_ONLY: u32 = 0x4000_0000;

fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}
fn failure(code: ExceptionCode, message: &str) -> CallbackFailure {
    CallbackFailure::new(binder::Status::new_exception_str(code, Some(message)))
}
fn parse_time(id: Option<&StringUri>) -> Result<i64, CallbackFailure> {
    native_framework::native_zen_mode_config::condition_ids::countdown_time(id)
        .map_err(|message| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other, message)))
}
fn is_alarm(id: Option<&StringUri>) -> Result<bool, CallbackFailure> {
    native_framework::native_zen_mode_config::condition_ids::countdown_is_alarm(id)
        .map_err(|message| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other, message)))
}
fn false_condition(time: i64, alarm: bool) -> Result<Condition, CallbackFailure> {
    // Uri.Builder creates a HierarchicalUri and appends four literal path segments.
    let id = StringUri::parse(&format!(
        "condition://android/countdown/{time}/alarm/{alarm}"));
    Condition::new(Some(id), Some(Vec::new()), Some(Vec::new()), Some(Vec::new()),
        0, 0, 2).map_err(|message| failure(ExceptionCode::ILLEGAL_ARGUMENT, &message))
}

struct State {
    activity_thread: Arc<NativeSystemActivityThread>,
    base: Mutex<Option<Weak<ConditionProviderService>>>,
    context: Mutex<Option<NativeApplicationContext>>,
    receiver_object: NativeBroadcastReceiverObject,
    receiver: Mutex<Option<NativeRegisteredReceiver>>,
    connected: Mutex<bool>,
    time: Mutex<i64>,
    alarm: Mutex<bool>,
}
struct Receiver { owner: Weak<State> }
impl NativeBroadcastReceiver for Receiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery,
        _result: &mut BroadcastPendingResult) -> Result<(), ReceiverCallbackError> {
        if delivery.intent.action.as_deref() != Some(ACTION) { return Ok(()); }
        let Some(owner) = self.owner.upgrade() else { return Ok(()); };
        let id = delivery.intent.extra_condition_id.as_deref().map(StringUri::parse);
        let alarm = is_alarm(id.as_ref()).map_err(ReceiverCallbackError::Original)?;
        let time = parse_time(id.as_ref()).map_err(ReceiverCallbackError::Original)?;
        if time > 0 {
            let condition = false_condition(time, alarm).map_err(ReceiverCallbackError::Original)?;
            owner.base().map_err(ReceiverCallbackError::Original)?
                .notify_condition(&owner.context().map_err(ReceiverCallbackError::Original)?
                    .package_name(), Some(&condition))
                .map_err(ReceiverCallbackError::Original)?;
        }
        Ok(())
    }
}
impl State {
    fn base(&self) -> Result<Arc<ConditionProviderService>, CallbackFailure> {
        lock(&self.base).as_ref().and_then(Weak::upgrade)
            .ok_or_else(|| failure(ExceptionCode::ILLEGAL_STATE, "Countdown provider base released"))
    }
    fn context(&self) -> Result<NativeApplicationContext, CallbackFailure> {
        lock(&self.context).clone().ok_or_else(||
            failure(ExceptionCode::NULL_POINTER, "Countdown provider has no attached Context"))
    }
    fn alarm_manager(&self, context: &NativeApplicationContext)
        -> Result<NativeContextAlarmManager, CallbackFailure> {
        context.alarm_manager().map_err(CallbackFailure::new)?.ok_or_else(||
            failure(ExceptionCode::NULL_POINTER, "AlarmManager is null"))
    }
    fn pending_intent(&self, context: &NativeApplicationContext,
        id: Option<&StringUri>) -> Result<native_framework::native_pending_intent_client::NativePendingIntent,
            CallbackFailure> {
        let intent = Intent { action: Some(ACTION.to_owned()),
            package_name: Some("android".to_owned()), flags: FLAG_RECEIVER_REGISTERED_ONLY,
            extra_condition_id: id.map(|value| String::from_utf16_lossy(value.as_utf16())),
            extra_condition_id_uri_type: 3, ..Intent::default() };
        let context_ref = context.for_application_attach();
        native_framework::native_pending_intent_client::get_broadcast_notification_update_current(
            &context_ref, REQUEST_CODE, intent)?.ok_or_else(||
                failure(ExceptionCode::NULL_POINTER, "PendingIntent.getBroadcast returned null"))
    }
}
impl ProviderCallbacks for State {
    fn on_connected(&self) -> Result<(), CallbackFailure> {
        let context = self.context()?;
        let receiver = self.activity_thread.broadcast_receiver_in_context(&context,
            &self.receiver_object, None).map_err(CallbackFailure::new)?;
        let mut filter = IntentFilter::default();
        filter.add_action(ACTION);
        receiver.register_filter(ReceiverRegistrationSpec {
            filter, package_name: context.package_name(), feature_id: None,
            receiver_id: None, required_permission: None,
            user_id: context.registration_user_id(), flags: RECEIVER_EXPORTED_UNAUDITED,
        }).map_err(CallbackFailure::new)?;
        *lock(&self.receiver) = Some(receiver);
        *lock(&self.connected) = true;
        Ok(())
    }
    fn on_subscribe(&self, id: Option<StringUri>) -> Result<(), CallbackFailure> {
        let time = parse_time(id.as_ref())?;
        let alarm = is_alarm(id.as_ref())?;
        *lock(&self.time) = time;
        *lock(&self.alarm) = alarm;
        let context = self.context()?;
        let alarms = self.alarm_manager(&context)?;
        let pending = self.pending_intent(&context, id.as_ref())?;
        alarms.cancel_pending_intent(&pending).map_err(CallbackFailure::new)?;
        if time > 0 {
            let now = native_system_time::current_time_millis();
            // DateUtils' relative span is used only by the DEBUG log, which is not enabled for
            // this product; it does not choose the alarm or Condition state.
            if time <= now {
                let condition = false_condition(time, alarm)?;
                self.base()?.notify_condition(&context.package_name(), Some(&condition))?;
            } else {
                alarms.set_exact_rtc_wakeup(time, &pending).map_err(CallbackFailure::new)?;
            }
        }
        Ok(())
    }
    fn on_unsubscribe(&self, _id: Option<StringUri>) -> Result<(), CallbackFailure> {
        // Original onUnsubscribe is intentionally empty; alarms fire or are replaced later.
        Ok(())
    }
}

/// Concrete provider whose Binder/Handler callbacks retain the same State instance.
pub(in crate::notification_manager_service) struct CountdownConditionProvider {
    state: Arc<State>,
    base: Arc<ConditionProviderService>,
    identity_hash: i32,
}
impl CountdownConditionProvider {
    pub(in crate::notification_manager_service) fn new(activity_thread: Arc<NativeSystemActivityThread>)
        -> Result<Arc<Self>, CallbackFailure> {
        let state = Arc::new_cyclic(|owner| State {
            activity_thread, base: Mutex::new(None), context: Mutex::new(None),
            receiver_object: NativeBroadcastReceiverObject::new(Box::new(Receiver {
                owner: owner.clone(),
            })), receiver: Mutex::new(None), connected: Mutex::new(false),
            time: Mutex::new(0), alarm: Mutex::new(false),
        });
        let base = Arc::new(ConditionProviderService::new("CountdownConditionProvider",
            state.clone()).map_err(|message| failure(ExceptionCode::ILLEGAL_STATE, &message))?);
        *lock(&state.base) = Some(Arc::downgrade(&base));
        extern "C" { fn arc4random() -> u32; }
        let identity_hash = (unsafe { arc4random() } & 0x7fff_ffff) as i32;
        Ok(Arc::new(Self { state, base, identity_hash }))
    }
}
impl SystemProvider for CountdownConditionProvider {
    fn identity_hash_code(&self) -> i32 { self.identity_hash }
    fn component(&self) -> Utf16ComponentName {
        Utf16ComponentName::from_utf16("android".to_utf16_vec(),
            ACTION.to_utf16_vec())
    }
    fn is_valid_condition_id(&self, id: &StringUri) -> bool {
        parse_time(Some(id)).map_or(false, |value| value != 0)
    }
    fn attach_base(&self, context: NativeApplicationContext) { *lock(&self.state.context) = Some(context); }
    fn as_interface(&self) -> Strong<dyn IConditionProvider> { self.base.on_bind() }
    fn on_boot_complete(&self) -> binder::Result<()> { Ok(()) }
}
