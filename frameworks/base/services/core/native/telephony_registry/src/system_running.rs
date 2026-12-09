// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/TelephonyRegistry.java
// Copyright (C) 2007 The Android Open Source Project

//! TelephonyRegistry.systemRunning and its original main-Looper receiver/Handler path.
use super::{exception, lock, Error, NativeTelephonyRegistryPermissionPolicyOwner, RecordRef, Result};
use binder::ExceptionCode;
use native_framework::native_activity_thread_runtime::{BroadcastDelivery, BroadcastPendingResult, ContextReceiverError,
    NativeBroadcastReceiver, NativeBroadcastReceiverObject, NativeRegisteredReceiver,
    NativeSystemActivityThread, ReceiverCallbackError, ReceiverRegistrationSpec};
use native_framework::native_binder_process::BinderCallingIdentity;
use native_framework::native_handler_runtime::{CallbackFailure, HandlerError, Looper, MessageOptions,
    TypedEventDispatcher, TypedHandler};
use native_framework::native_intent::IntentFilter;
use std::sync::{Arc, Mutex, atomic::{AtomicI32, Ordering}};

const USER_SWITCHED: &str = "android.intent.action.USER_SWITCHED";
const USER_REMOVED: &str = "android.intent.action.USER_REMOVED";
const DEFAULT_SUB_CHANGED: &str = "android.telephony.action.DEFAULT_SUBSCRIPTION_CHANGED";
const MULTI_SIM_CHANGED: &str = "android.telephony.action.MULTI_SIM_CONFIG_CHANGED";
const DEFAULT_SUB_ID: i32 = i32::MAX;

pub(super) struct BootState {
    messages: TypedHandler<Message>,
    receiver: Mutex<Option<(NativeBroadcastReceiverObject, Arc<NativeRegisteredReceiver>)>>,
    pub(super) default_sub_id: AtomicI32,
    default_phone_id: AtomicI32,
    pub(super) local_log: native_framework::LocalLog,
}
impl BootState {
    pub(super) fn new() -> Result<Self> {
        // The Java field initializer creates Handler() on the constructor's existing Looper.
        let queue = Looper::current_queue().ok_or(
            "Can't create handler inside thread that has not called Looper.prepare()")?;
        Ok(Self {
            messages: queue.create_handler(false, false).typed(Arc::new(Dispatcher)),
            receiver: Mutex::new(None), default_sub_id: AtomicI32::new(-1),
            default_phone_id: AtomicI32::new(-1),
            local_log: native_framework::LocalLog::new(200),
        })
    }
}
enum Message {
    UserSwitched(Arc<NativeTelephonyRegistryPermissionPolicyOwner>, i32),
    DefaultChanged(Arc<NativeTelephonyRegistryPermissionPolicyOwner>, i32, i32),
}
struct Dispatcher;
impl TypedEventDispatcher<Message> for Dispatcher {
    fn dispatch(&self, message: Message) {
        if let Err(error) = self.try_dispatch(message) { panic!("TelephonyRegistry Handler: {error}"); }
    }
    fn try_dispatch(&self, message: Message) -> std::result::Result<(), CallbackFailure> {
        match message {
            Message::UserSwitched(owner, _user_id) => owner.handle_user_switched(),
            Message::DefaultChanged(owner, phone, sub) => owner.handle_default_subscription_changed(phone, sub),
        }.map_err(callback_failure)
    }
}
fn callback_failure(error: Error) -> CallbackFailure {
    match error.downcast::<binder::Status>() {
        Ok(status) => match native_framework::native_binder_death::proxy::into_uncaught_exception(*status) {
            Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
            Err(status) => CallbackFailure::new(status),
        },
        Err(error) => match error.downcast::<CallbackFailure>() {
            Ok(original) => *original,
            Err(error) => CallbackFailure::from_boxed(error),
        },
    }
}
fn receiver_failure(error: ContextReceiverError) -> Error {
    Box::new(error.into_callback_failure())
}
struct Receiver(Arc<NativeTelephonyRegistryPermissionPolicyOwner>);
impl NativeBroadcastReceiver for Receiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery, _: &mut BroadcastPendingResult)
        -> std::result::Result<(), ReceiverCallbackError> {
        self.0.receive_boot_broadcast(delivery)
            .map_err(|error| ReceiverCallbackError::Original(callback_failure(error)))
    }
}
impl NativeTelephonyRegistryPermissionPolicyOwner {
    /// Called at SystemServer's original post-phase600 TelephonyRegistry.systemRunning slot.
    /// Registration retains the same Context, receiver identity and LoadedApk main dispatcher.
    pub fn system_running(self: &Arc<Self>, thread: &NativeSystemActivityThread) -> Result<()> {
        let existing = lock(&self.boot.receiver).clone();
        let (object, receiver) = match existing {
            Some(receiver) => receiver,
            None => {
                let object = NativeBroadcastReceiverObject::new(Box::new(Receiver(Arc::clone(self))));
                let receiver = Arc::new(thread.broadcast_receiver_in_context(
                    &self.inner.context, &object, None).map_err(receiver_failure)?);
                // LoadedApk keeps its dispatcher even if the following AMS registration throws.
                *lock(&self.boot.receiver) = Some((object.clone(), Arc::clone(&receiver)));
                (object, receiver)
            },
        };
        let mut filter = IntentFilter::default();
        for action in [USER_SWITCHED, USER_REMOVED, DEFAULT_SUB_CHANGED, MULTI_SIM_CHANGED] {
            filter.add_action(action);
        }
        native_framework::native_log_output::debug(1 /* RADIO */, "TelephonyRegistry", "systemRunning register for intents");
        let receiver_id = native_framework::native_appops_framework_client::receiver_id_for_object(
            "com.android.server.TelephonyRegistry$2", object.identity_hash_code());
        let _sticky = receiver.register_filter(ReceiverRegistrationSpec {
            filter, package_name: self.inner.context.package_name(), feature_id: None,
            receiver_id: Some(receiver_id), required_permission: None,
            user_id: self.inner.context.user_id() as i32, flags: 0,
        }).map_err(receiver_failure)?;
        Ok(())
    }

    fn receive_boot_broadcast(self: &Arc<Self>, delivery: &BroadcastDelivery) -> Result<()> {
        match delivery.intent.action.as_deref() {
            Some(USER_SWITCHED) => {
                let user = delivery.intent.extra_user_handle.unwrap_or(0);
                self.post_boot_message(Message::UserSwitched(Arc::clone(self), user), 1)
            },
            Some(DEFAULT_SUB_CHANGED) => {
                // Java evaluates the default argument even when the extra is present.
                let default_sub = native_framework::native_context_impl::NativeContextSubscriptionManager::default_subscription_id()?;
                if !delivery.owner_payload.is_empty() {
                    return Err("Native SubscriptionManager default-subscription broadcast extras producer is not paired; original payload cannot be discarded".into());
                }
                let sub = delivery.intent.extra_subscription_index.unwrap_or(default_sub);
                // The slot default is also evaluated eagerly, after selecting the subscription.
                let default_phone = self.phone_id_from_sub_id(sub)?;
                let phone = delivery.intent.extra_slot_index.unwrap_or(default_phone);
                if self.valid_phone(phone)? && (sub != self.boot.default_sub_id.load(Ordering::Relaxed)
                    || phone != self.boot.default_phone_id.load(Ordering::Relaxed)) {
                    self.post_boot_message(Message::DefaultChanged(Arc::clone(self), phone, sub), 2)?;
                }
                Ok(())
            },
            Some(MULTI_SIM_CHANGED) => self.on_multi_sim_config_changed(),
            // USER_REMOVED is in the original filter but has no onReceive branch.
            Some(_) => Ok(()),
            None => Err(exception(ExceptionCode::NULL_POINTER, "TelephonyRegistry broadcast action is null")),
        }
    }

    fn post_boot_message(&self, message: Message, what: i32) -> Result<()> {
        match self.boot.messages.send(message, MessageOptions { what, ..Default::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(Box::new(error)),
        }
    }

    fn validate_boot_event_and_user(&self, record: &RecordRef, event: i32) -> Result<bool> {
        let _identity = BinderCallingIdentity::clear();
        // This query precedes the event test, including when events 6/29 cannot match.
        let foreground = native_framework::native_activity_manager_framework_client::current_user_id()?;
        let record = lock(record);
        if record.caller_uid / 100_000 != foreground as u32 || record.phone.is_none() {
            return Ok(false);
        }
        let events = record.events.as_ref().ok_or_else(|| exception(ExceptionCode::NULL_POINTER,
            "TelephonyRegistry Record.eventList is null"))?;
        Ok(events.contains(&event))
    }

    fn handle_user_switched(&self) -> Result<()> {
        let count = self.active_modem_count()?;
        for phone in 0..count {
            let mut sub = native_framework::native_subscription_manager_client::subscription_id(phone)?;
            if sub < 0 { sub = DEFAULT_SUB_ID; }
            // Existing admitted notify/listen families never populate mCellIdentity. The
            // original array read still throws if a modem resize raced this Handler message.
            if lock(&self.inner.state).slots.get(phone as usize).is_none() {
                return Err("TelephonyRegistry CellIdentity index disappeared (IndexOutOfBoundsException readout incomplete)".into());
            }
            native_framework::native_log_output::debug(1 /* RADIO */, "TelephonyRegistry",
                &format!("notifyCellLocationForSubscriber: subId={sub} cellIdentity=null"));
            if !self.can_notify()? { continue; }
            let selected_phone = self.phone_id_from_sub_id(sub)?;
            let _monitor = self.inner.records_monitor.lock();
            if self.valid_phone(selected_phone)? {
                if lock(&self.inner.state).slots.get(selected_phone as usize).is_none() {
                    return Err("TelephonyRegistry CellIdentity update index disappeared (IndexOutOfBoundsException readout incomplete)".into());
                }
                let records = lock(&self.inner.state).records.clone();
                for record in records {
                    if self.validate_boot_event_and_user(&record, 5)? {
                        return Err("Native CellIdentity listener notification is not implemented".into());
                    }
                }
            }
            self.remove_boot_dead_records();
        }
        Ok(())
    }

    fn handle_default_subscription_changed(&self, phone: i32, sub: i32) -> Result<()> {
        {
            let _monitor = self.inner.records_monitor.lock();
            let records = lock(&self.inner.state).records.clone();
            for record in records {
                let record_state = lock(&record);
                if record_state.sub_id != DEFAULT_SUB_ID { continue; }
                let Some(events) = record_state.events.clone().filter(|events| !events.is_empty()) else {
                    native_framework::native_log_output::debug(1 /* RADIO */, "TelephonyRegistry",
                        "checkPossibleMissNotify: events = null.");
                    continue;
                };
                drop(record_state);
                // checkPossibleMissNotify has no replay for the admitted events 6, 23, 29 or 36.
                // Its two foreground-user queries still occur at their original positions.
                if events.iter().any(|event| !matches!(event, 6 | 23 | 29 | 36)) {
                    return Err("Native default-subscription replay for this event family is not implemented".into());
                }
                let _ = self.validate_boot_event_and_user(&record, 11)?;
                let _ = self.validate_boot_event_and_user(&record, 5)?;
            }
            self.remove_boot_dead_records();
        }
        self.boot.default_sub_id.store(sub, Ordering::Relaxed);
        self.boot.default_phone_id.store(phone, Ordering::Relaxed);
        self.boot.local_log.log(&format!("Default subscription updated: mDefaultPhoneId={phone}, mDefaultSubId={sub}"))?;
        Ok(())
    }

    fn remove_boot_dead_records(&self) {
        let pending = lock(&self.inner.state).remove_list.clone();
        for binder in pending { self.inner.remove(native_framework::native_binder_death::object_identity(&binder)); }
        lock(&self.inner.state).remove_list.clear();
    }
}
