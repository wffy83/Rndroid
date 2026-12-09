// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Actual KeyguardViewMediator shutdown and delayed-lock receivers.
use crate::{
    broadcast_dispatcher::{BroadcastDispatcher, Registration},
    concurrency::executor_impl::ExecutorImpl,
    keyguard_view_mediator::KeyguardViewMediator,
};
use native_application_abi::Reference;
use native_application_client::InwardApplicationContext;
use native_context_sdk::{
    AlarmManager, BroadcastDelivery, BroadcastPendingResult, Context, Error, IntentFilter,
    NativeBroadcastReceiver, NativeBroadcastReceiverObject, NativePendingIntent, ReceivedIntent,
    ReceiverCallbackError, ReceiverRegistrationSpec,
};
use native_handler_runtime::CallbackFailure;
use native_intent_sdk::Intent;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

const SHUTDOWN: &str = "android.intent.action.ACTION_SHUTDOWN";
const DELAYED_KEYGUARD: &str = "com.android.internal.policy.impl.PhoneWindowManager.DELAYED_KEYGUARD";
const DELAYED_PROFILE: &str = "com.android.internal.policy.impl.PhoneWindowManager.DELAYED_LOCK";
const SYSTEMUI_PERMISSION: &str = "com.android.systemui.permission.SELF";
const SYSTEM_HIGH_PRIORITY: i32 = 1000;
const RECEIVER_EXPORTED: u32 = 2;
const RECEIVER_FOREGROUND: i32 = 0x1000_0000;
const FLAG_CANCEL_CURRENT: u32 = 1 << 28;
const FLAG_IMMUTABLE: u32 = 1 << 26;
const ELAPSED_REALTIME_WAKEUP: i32 = 2;
const SEQUENCE: &str = "seq";
const USER_ID: &str = "android.intent.extra.USER_ID";
const LOCK_AFTER_TIMEOUT: &str = "lock_screen_lock_after_timeout";
const SCREEN_OFF_TIMEOUT: &str = "screen_off_timeout";
const DEFAULT_LOCK_AFTER: i32 = 5000;
const DEFAULT_SCREEN_OFF: i32 = 30_000;

#[derive(Default)]
struct Fields {
    shutdown: Option<Arc<Registration>>,
    delayed: Option<NativeBroadcastReceiverObject>,
    manager: Option<AlarmManager>,
}

pub struct KeyguardAlarms {
    context: InwardApplicationContext,
    broadcasts: Arc<BroadcastDispatcher>,
    main: Arc<ExecutorImpl>,
    fields: Mutex<Fields>,
}

struct DelayedLockReceiver(Weak<KeyguardViewMediator>);

impl KeyguardAlarms {
    pub(crate) fn new(context: InwardApplicationContext, broadcasts: Arc<BroadcastDispatcher>,
        main: Arc<ExecutorImpl>) -> Self {
        Self { context, broadcasts, main, fields: Mutex::new(Fields::default()) }
    }

    fn fields(&self) -> MutexGuard<'_, Fields> {
        self.fields.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn setup(&self, mediator: Weak<KeyguardViewMediator>) -> Result<(), CallbackFailure> {
        let owner = mediator.clone();
        let shutdown = self.broadcasts.register(&[SHUTDOWN], false, self.main.clone(), Arc::new(move |intent| {
            if intent.action.as_deref() == Some(SHUTDOWN) {
                if let Some(mediator) = owner.upgrade() {
                    mediator.on_shutdown();
                }
            }
            Ok(())
        }))?;
        self.fields().shutdown = Some(shutdown);

        let application = self.context.rooted()?;
        let context = Context::from(&application);
        let receiver = NativeBroadcastReceiverObject::new_with_source(
            "com.android.systemui.keyguard.KeyguardViewMediator$DelayedLockBroadcastReceiver",
            Box::new(DelayedLockReceiver(mediator)), Some(&application.application_reference()),
        );
        let mut filter = IntentFilter::default();
        filter.add_action(DELAYED_KEYGUARD);
        filter.add_action(DELAYED_PROFILE);
        filter.set_priority(SYSTEM_HIGH_PRIORITY);
        let spec = ReceiverRegistrationSpec {
            filter, required_permission: Some(SYSTEMUI_PERMISSION.into()), flags: RECEIVER_EXPORTED,
        };
        context.register_receiver_ignoring_sticky(&receiver, spec, None, false)
            .map_err(Error::into_callback_failure)?;
        self.fields().delayed = Some(receiver);
        self.fields().manager = context.alarm_manager().map_err(Error::into_callback_failure)?;
        Ok(())
    }

    pub(crate) fn teardown(&self) -> Result<(), CallbackFailure> {
        let previous = std::mem::take(&mut *self.fields());
        let delayed = if let Some(delayed) = previous.delayed {
            let application = self.context.rooted()?;
            Context::from(&application).unregister_receiver(&delayed)
                .map_err(Error::into_callback_failure)
        } else { Ok(()) };
        let shutdown = if let Some(shutdown) = previous.shutdown {
            self.broadcasts.unregister(shutdown)
        } else { Ok(()) };
        delayed.and(shutdown)
    }

    pub(crate) fn schedule_keyguard(&self, sequence: i32, when: i64) -> Result<(), CallbackFailure> {
        self.schedule(DELAYED_KEYGUARD, sequence, when, None)
    }

    pub(crate) fn lock_timeout(&self, user: i32) -> Result<i64, CallbackFailure> {
        let application = self.context.rooted()?;
        let context = Context::from(&application);
        let resolver = context.content_resolver().map_err(Error::into_callback_failure)?.resolver_client();
        let lock_after = i64::from(native_settings_app_sdk::secure_int_for_user(
            &resolver, LOCK_AFTER_TIMEOUT, DEFAULT_LOCK_AFTER, user)?);
        let policy = context.device_policy_manager().map_err(Error::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let policy_timeout = policy.maximum_time_to_lock(user).map_err(Error::into_callback_failure)?;
        if policy_timeout <= 0 {
            return Ok(lock_after);
        }
        let display_timeout = i64::from(native_settings_app_sdk::system_int_for_user(
            &resolver, SCREEN_OFF_TIMEOUT, DEFAULT_SCREEN_OFF, user)?.max(0));
        Ok((policy_timeout - display_timeout).min(lock_after).max(0))
    }

    pub(crate) fn schedule_profile(&self, user: i32, sequence: i32, when: i64)
        -> Result<(), CallbackFailure> {
        self.schedule(DELAYED_PROFILE, sequence, when, Some(user))
    }

    fn schedule(&self, action: &str, sequence: i32, when: i64, user: Option<i32>)
        -> Result<(), CallbackFailure> {
        let application = self.context.rooted()?;
        let context = Context::from(&application);
        let action = action.encode_utf16().collect::<Vec<_>>();
        let package = context.package_name().encode_utf16().collect::<Vec<_>>();
        let intent = Intent::new_action(Some(&action))?;
        intent.set_package(Some(&package))?;
        intent.put_int_extra(SEQUENCE, sequence)?;
        if let Some(user) = user {
            intent.put_int_extra(USER_ID, user)?;
        }
        intent.add_flags(RECEIVER_FOREGROUND)?;
        let sender = NativePendingIntent::get_broadcast(application.as_abi(), 0, &intent,
            FLAG_CANCEL_CURRENT | FLAG_IMMUTABLE)?;
        let manager = self.fields().manager.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        manager.set_exact_and_allow_while_idle(ELAPSED_REALTIME_WAKEUP, when, sender.as_ref())
            .map_err(Error::into_callback_failure)
    }
}

impl NativeBroadcastReceiver for DelayedLockReceiver {
    fn on_receive(&self, _: &NativeBroadcastReceiverObject, delivery: &BroadcastDelivery,
        _: &mut BroadcastPendingResult, _: &Reference) -> Result<(), ReceiverCallbackError> {
        let Some(mediator) = self.0.upgrade() else { return Ok(()); };
        let action = delivery.intent.action.as_deref();
        if !matches!(action, Some(DELAYED_KEYGUARD | DELAYED_PROFILE)) {
            return Ok(());
        }
        let delivered = ReceivedIntent::from_delivery(&delivery.intent)
            .ok_or_else(|| ReceiverCallbackError::Original(native_throwable_sdk::null_pointer_failure()))?;
        let sequence = delivered.int_extra(SEQUENCE, 0).map_err(ReceiverCallbackError::Original)?;
        if action == Some(DELAYED_KEYGUARD) {
            mediator.delayed_lock(sequence).map_err(ReceiverCallbackError::Original)
        } else {
            let user = delivered.int_extra(USER_ID, 0).map_err(ReceiverCallbackError::Original)?;
            mediator.delayed_lock_profile(user, sequence).map_err(ReceiverCallbackError::Original)
        }
    }
}
