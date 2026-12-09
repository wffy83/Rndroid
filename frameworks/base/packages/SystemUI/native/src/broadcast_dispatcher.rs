// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/packages/SystemUI/src/com/android/systemui/broadcast/BroadcastDispatcher.kt
// Copyright (C) 2019 The Android Open Source Project

//! SystemUI's BroadcastDispatcher action-only path for the clock's system broadcasts.
use crate::concurrency::executor_impl::{ExecutorImpl, Runnable};
use native_application_abi::Reference;
use native_application_client::InwardApplicationContext;
use native_context_sdk::{
    BroadcastDelivery, BroadcastPendingResult, Context, Intent, IntentFilter, NativeBroadcastReceiver,
    NativeBroadcastReceiverObject, ReceiverCallbackError, ReceiverRegistrationSpec,
};
use native_handler_runtime::{CallbackFailure, Handler, HandlerThread, callback_failure_from_io};
use native_throwable_sdk::null_pointer_failure;
use std::sync::{Arc, Mutex, Weak, atomic::{AtomicBool, Ordering}};

pub(crate) type Consumer = dyn Fn(&Intent) -> Result<(), CallbackFailure> + Send + Sync;

pub(crate) struct Registration {
    actions: &'static [&'static str],
    all_users: bool,
    delivery: Arc<ExecutorImpl>,
    consumer: Arc<Consumer>,
    removed: AtomicBool,
}

struct Action {
    name: &'static str,
    all_users: bool,
    receiver: NativeBroadcastReceiverObject,
    receivers: Vec<Arc<Registration>>,
}

pub(crate) struct BroadcastDispatcher {
    context: InwardApplicationContext,
    _thread: Arc<HandlerThread>,
    handler: Handler,
    executor: Arc<ExecutorImpl>,
    // UserBroadcastDispatcher's ActionReceivers are modified only on BroadcastRunning.
    actions: Mutex<Vec<Action>>,
}

impl BroadcastDispatcher {
    pub(crate) fn new(context: InwardApplicationContext) -> Result<Arc<Self>, CallbackFailure> {
        let thread = Arc::new(HandlerThread::construct("BroadcastRunning", 10).map_err(callback_failure_from_io)?);
        thread.start_constructed().map_err(callback_failure_from_io)?;
        let queue = thread.looper_queue().ok_or_else(null_pointer_failure)?;
        queue.set_slow_log_thresholds(1000, 1000);
        let handler = queue.create_handler(false, false);
        let executor = ExecutorImpl::new(&queue, context.source_binding().clone());
        Ok(Arc::new(Self { context, _thread: thread, handler, executor, actions: Mutex::new(Vec::new()) }))
    }

    pub(crate) fn register(self: &Arc<Self>, actions: &'static [&'static str], all_users: bool,
        delivery: Arc<ExecutorImpl>, consumer: Arc<Consumer>) -> Result<Arc<Registration>, CallbackFailure> {
        let registration = Arc::new(Registration { actions, all_users, delivery, consumer, removed: AtomicBool::new(false) });
        let same = self.clone();
        let pending = registration.clone();
        self.executor.execute(Runnable::new(move || same.add(&pending)))?;
        Ok(registration)
    }

    pub(crate) fn unregister(self: &Arc<Self>, registration: Arc<Registration>) -> Result<(), CallbackFailure> {
        // PendingRemovalStore takes effect before the worker processes unregister.
        registration.removed.store(true, Ordering::Release);
        let same = self.clone();
        self.executor.execute(Runnable::new(move || same.remove(&registration)))
    }

    fn add(self: &Arc<Self>, registration: &Arc<Registration>) -> Result<(), CallbackFailure> {
        let source = self.context.rooted()?;
        let context = Context::from_borrowed(source.as_abi());
        for &name in registration.actions {
            {
                let mut actions = self.actions.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if let Some(action) = actions.iter_mut().find(|action|
                    action.name == name && action.all_users == registration.all_users) {
                    action.receivers.push(registration.clone());
                    continue;
                }
            }
            let receiver = NativeBroadcastReceiverObject::new_with_source(
                "com.android.systemui.broadcast.ActionReceiver",
                Box::new(ActionReceiver { name, all_users: registration.all_users, dispatcher: Arc::downgrade(self) }),
                Some(&source.application_reference()),
            );
            let mut filter = IntentFilter::default();
            filter.add_action(name);
            let spec = ReceiverRegistrationSpec { filter, required_permission: None, flags: 2 };
            context.register_receiver_ignoring_sticky(&receiver, spec, Some(&self.handler), registration.all_users)
                .map_err(native_context_sdk::Error::into_callback_failure)?;
            self.actions.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(Action {
                name, all_users: registration.all_users, receiver, receivers: vec![registration.clone()],
            });
        }
        Ok(())
    }

    fn remove(&self, registration: &Arc<Registration>) -> Result<(), CallbackFailure> {
        let source = self.context.rooted()?;
        let context = Context::from_borrowed(source.as_abi());
        for &name in registration.actions {
            let receiver = {
                let mut actions = self.actions.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let Some(index) = actions.iter().position(|action|
                    action.name == name && action.all_users == registration.all_users) else { continue; };
                actions[index].receivers.retain(|value| !Arc::ptr_eq(value, registration));
                actions[index].receivers.is_empty().then(|| actions.remove(index).receiver)
            };
            if let Some(receiver) = receiver {
                if let Err(error) = context.unregister_receiver(&receiver) {
                    let original = error.into_callback_failure();
                    if !native_throwable_sdk::has_catch_membership(&original, native_throwable_sdk::CatchMembership::IllegalArgument) {
                        return Err(original);
                    }
                    native_log_output::error(native_log_output::MAIN, "BroadcastDispatcher",
                        &format!("Trying to unregister unregistered receiver for {name}: {original}"));
                }
            }
        }
        Ok(())
    }

    fn broadcast(&self, name: &str, all_users: bool, intent: &Intent) -> Result<(), CallbackFailure> {
        let receivers = self.actions.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter()
            .find(|action| action.name == name && action.all_users == all_users)
            .map(|action| action.receivers.clone()).unwrap_or_default();
        for receiver in receivers {
            let selected = receiver.clone();
            let intent = intent.clone();
            receiver.delivery.execute(Runnable::new(move || {
                if selected.removed.load(Ordering::Acquire) { return Ok(()); }
                (selected.consumer)(&intent)
            }))?;
        }
        Ok(())
    }
}

struct ActionReceiver {
    name: &'static str,
    all_users: bool,
    dispatcher: Weak<BroadcastDispatcher>,
}

impl NativeBroadcastReceiver for ActionReceiver {
    fn on_receive(&self, _receiver: &NativeBroadcastReceiverObject, delivery: &BroadcastDelivery,
        _pending: &mut BroadcastPendingResult, _outer: &Reference) -> Result<(), ReceiverCallbackError> {
        if delivery.intent.action.as_deref() != Some(self.name) {
            return Err(ReceiverCallbackError::Original(native_throwable_sdk::illegal_state_message(None)));
        }
        if let Some(dispatcher) = self.dispatcher.upgrade() {
            let intent = delivery.intent.clone();
            let (name, all_users) = (self.name, self.all_users);
            let receiver = dispatcher.clone();
            dispatcher.executor.execute(Runnable::new(move ||
                receiver.broadcast(name, all_users, &intent))).map_err(ReceiverCallbackError::Original)?;
        }
        Ok(())
    }
}
