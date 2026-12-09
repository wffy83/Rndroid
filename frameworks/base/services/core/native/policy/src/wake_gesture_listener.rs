// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/policy/WakeGestureListener.java
// Copyright (C) 2014 The Android Open Source Project

//! Policy WakeGestureListener's constructor and original retained state.

use super::PhoneWindowManager;
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerError, HandlerExecutor};
use native_monitor_client::Monitor;
use native_framework::native_sensor_manager_reference::{SensorReference, SensorTriggered, TriggerListenerReference};
use native_framework::native_system_sensor_manager::ContextSensorManager;
use once_cell::sync::OnceCell;
use std::{io, sync::{atomic::{AtomicBool, Ordering}, Arc, Weak}};

const TYPE_WAKE_GESTURE: i32 = 23;

/// Same Context-cached SensorManager, one-shot sensor, Handler and private monitor as Java.
#[allow(dead_code)]
pub(super) struct WakeGestureListener {
    manager: ContextSensorManager,
    sensor: Option<SensorReference>,
    handler: Handler,
    lock: Monitor,
    trigger_requested: AtomicBool,
    policy: Weak<PhoneWindowManager>,
    listener: OnceCell<TriggerListenerReference>,
}

struct WakeTrigger(Weak<WakeGestureListener>);
impl SensorTriggered for WakeTrigger {
    fn owner_name(&self) -> &'static str { "com.android.server.policy.WakeGestureListener" }
    fn triggered(&self, _sensor: SensorReference, _values: &[f32], _timestamp: i64)
        -> Result<(), CallbackFailure> {
        let listener = self.0.upgrade().ok_or_else(|| CallbackFailure::new(io::Error::new(
            io::ErrorKind::Other, "WakeGestureListener owner was released")))?;
        listener.on_trigger()
    }
}

impl WakeGestureListener {
    /// `new MyWakeGestureListener(context, mHandler)` synchronously selects the default
    /// wake-up TYPE_WAKE_GESTURE sensor; absence is a real nullable Sensor result.
    pub fn new(
        context: &NativeApplicationContext,
        handler: Handler,
        policy: &Arc<PhoneWindowManager>,
    ) -> Result<Arc<Self>, String> {
        let manager = ContextSensorManager::get(context).map_err(|error| error.to_string())?;
        let sensor = manager.default_sensor(TYPE_WAKE_GESTURE);
        let owner = Arc::new(Self {
            manager,
            sensor,
            handler,
            lock: Monitor::new(),
            trigger_requested: AtomicBool::new(false),
            policy: Arc::downgrade(policy),
            listener: OnceCell::new(),
        });
        let callback = owner.manager.trigger_listener(Arc::new(WakeTrigger(Arc::downgrade(&owner))));
        owner.listener.set(callback).map_err(|_| "duplicate wake trigger listener".to_owned())?;
        Ok(owner)
    }

    /// Original isSupported; no hardware-presence constant is substituted.
    pub fn is_supported(&self) -> bool {
        let _lock = self.lock.enter();
        self.sensor.is_some()
    }

    /// Java sets mTriggerRequested before calling SensorManager and ignores its boolean result.
    pub fn request_wake_up_trigger(&self) -> Result<(), CallbackFailure> {
        let _lock = self.lock.enter();
        if let Some(sensor) = self.sensor.as_ref() {
            if !self.trigger_requested.load(Ordering::SeqCst) {
                self.trigger_requested.store(true, Ordering::SeqCst);
                let _ = self.manager.request_trigger(self.listener.get().expect("listener"), Some(sensor))?;
            }
        }
        Ok(())
    }

    /// Java clears mTriggerRequested before cancelling; the native queue disables the sensor.
    pub fn cancel_wake_up_trigger(&self) -> Result<(), CallbackFailure> {
        let _lock = self.lock.enter();
        if let Some(sensor) = self.sensor.as_ref() {
            if self.trigger_requested.load(Ordering::SeqCst) {
                self.trigger_requested.store(false, Ordering::SeqCst);
                let _ = self.manager.cancel_trigger(self.listener.get().expect("listener"), Some(sensor))?;
            }
        }
        Ok(())
    }

    fn on_trigger(&self) -> Result<(), CallbackFailure> {
        let _lock = self.lock.enter();
        self.trigger_requested.store(false, Ordering::SeqCst);
        let owner = self.policy.clone();
        match HandlerExecutor::new(&self.handler).execute_fallible(move || {
            owner.upgrade().ok_or_else(|| CallbackFailure::new(io::Error::new(
                io::ErrorKind::Other, "PhoneWindowManager owner was released")))?
                .on_wake_up_from_gesture()
        }) {
            // Handler.post returns false after Looper quit; the original Runnable is not run
            // and WakeGestureListener ignores that boolean.
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(error)) => Err(error),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
}
