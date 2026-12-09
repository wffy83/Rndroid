// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Selected original BiometricScheduler/UserAwareBiometricScheduler queue and
//! user-session control. All calls occur on their original Handler; no extra executor,
//! per-user registry, HAL cache or sensor list is created here.

#[cfg(native_services_image)]
use native_framework::native_system_time;
#[cfg(not(native_services_image))]
use native_system_time_client as native_system_time;

#[cfg(native_services_image)]
use native_framework::native_core_oj::native_simple_date_format_numeric;

use crate::native_biometric_sensors::client_monitor::{BaseClientMonitor, ClientMonitorCallback};
use crate::native_biometric_sensors::operation::{boundary, prefixed, units, BiometricSchedulerOperation, OperationState,
    SchedulerClient};
use binder::Strong;
use native_framework::native_biometric_interfaces::biometric_service::IBiometricService;
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerError, HandlerExecutor};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, Weak};

/// Original GestureAvailabilityDispatcher call, on the modality's same object.
pub trait GestureAvailability: Send + Sync {
    /// Original sensor-membership update and callback notification.
    fn mark_sensor_active(&self, sensor: i32, active: bool) -> Result<(), CallbackFailure>;
}

/// Original StopUserClient projection, supplied by its actual concrete monitor.
pub trait StopUserOperation: SchedulerClient {
    /// Borrows this same concrete object through the scheduler's base virtual view.
    fn scheduler_client(self: Arc<Self>) -> Arc<dyn SchedulerClient>;
    /// Original onUserStopped callback changes the owner's session before reporting finish.
    fn on_user_stopped(&self) -> Result<(), CallbackFailure>;
}

/// Original CurrentUserRetriever and UserSwitchCallback, implemented by the same Sensor.
/// The inward reference is weak. Each outward posted completion acquires the actual
/// enclosing Sensor/provider root before admission; it is never kept forever here.
pub trait UserSwitchCallback: Send + Sync {
    /// Reads the Sensor's actual current session, including HAL death/reset.
    fn current_user_id(&self) -> Result<i32, CallbackFailure>;
    /// Constructs the original StartUserClient for this target user.
    fn start_user_client(&self, user: i32) -> Result<Arc<dyn SchedulerClient>, CallbackFailure>;
    /// Constructs the original StopUserClient for the actual current user.
    fn stop_user_client(&self, user: i32) -> Result<Arc<dyn StopUserOperation>, CallbackFailure>;
    /// Retains the original enclosing allocation through queue retirement/foreign release.
    fn enclosing_root(&self) -> Result<Arc<dyn Send + Sync>, CallbackFailure>;
}

struct Fields {
    pending: VecDeque<Arc<BiometricSchedulerOperation>>,
    current: Option<Arc<BiometricSchedulerOperation>>,
    stop_user: Option<Arc<dyn StopUserOperation>>,
    total_operations: i32,
    recent_operations: VecDeque<i32>,
    crash_states: VecDeque<CrashState>,
}
struct CrashState {
    timestamp: String, current: Option<Vec<u16>>, pending: Vec<Vec<u16>>,
}
impl CrashState {
    fn java_string(&self) -> Vec<u16> {
        let mut text = units(&format!("{}: Current Operation: {{", self.timestamp));
        text.extend_from_slice(self.current.as_deref().unwrap_or(&[110, 117, 108, 108]));
        text.extend(units(&format!("}}, Pending Operations({})", self.pending.len())));
        if !self.pending.is_empty() { text.extend(units(": ")); }
        for (index, pending) in self.pending.iter().enumerate() {
            if index != 0 { text.extend(units(", ")); }
            text.extend_from_slice(pending);
        }
        text
    }
}

/// Same sensor scheduler. Native bookkeeping locks never span a virtual/foreign call,
/// retained owner release, log, Handler enqueue or original state callback.
pub struct UserAwareBiometricScheduler {
    tag: Vec<u16>,
    handler: Handler,
    gesture: Option<Arc<dyn GestureAvailability>>,
    biometric_service: Option<Strong<dyn IBiometricService>>,
    user_switch: Arc<dyn UserSwitchCallback>,
    fields: Mutex<Fields>,
}

impl UserAwareBiometricScheduler {
    /// Captures the original Handler, nullable BiometricService and Sensor retriever once.
    pub fn new(tag: &str, handler: Handler, gesture: Option<Arc<dyn GestureAvailability>>,
        biometric_service: Option<Strong<dyn IBiometricService>>,
        user_switch: Arc<dyn UserSwitchCallback>) -> Arc<Self> {
        Arc::new(Self { tag: units(&format!("UaBiometricScheduler/{tag}")), handler,
            gesture, biometric_service, user_switch,
            fields: Mutex::new(Fields { pending: VecDeque::new(), current: None, stop_user: None,
                total_operations: 0, recent_operations: VecDeque::new(), crash_states: VecDeque::new() }) })
    }

    /// Original scheduleClientMonitor, preserving pending marks before insertion and
    /// the second interruptsPrecedingClients evaluation after the original added log.
    pub fn schedule_client_monitor(self: &Arc<Self>, client: Arc<dyn SchedulerClient>,
        callback: Option<Arc<dyn ClientMonitorCallback>>) -> Result<(), CallbackFailure> {
        if client.interrupts_preceding_clients() {
            let pending: Vec<_> = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .pending.iter().cloned().collect();
            for operation in pending {
                if operation.mark_canceling() {
                    self.log(3, &prefixed("New client, marking pending op as canceling: ", &operation.java_string()))?;
                }
            }
        }
        let operation = BiometricSchedulerOperation::new(Arc::clone(&client), callback, OperationState::Waiting);
        let count = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.pending.push_back(operation);
            fields.pending.len()
        };
        let mut message = prefixed("[Added] ", &client.java_string());
        message.extend(format!(", new queue size: {count}").encode_utf16());
        self.log(3, &message)?;
        let current = self.current_operation();
        if client.interrupts_preceding_clients() && current.as_ref().map_or(false, |operation|
            operation.client().is_interruptable() && operation.state() == OperationState::Started) {
            let operation = current.expect("same checked current operation");
            self.log(3, &prefixed("[Cancelling Interruptable]: ", &operation.java_string()))?;
            operation.cancel(&self.handler, self.internal_callback(&operation))
        } else { self.start_next_operation_if_idle() }
    }

    /// Original current monitor; the returned reference keeps its actual lifetime.
    pub fn current_client(&self) -> Option<Arc<dyn SchedulerClient>> {
        self.current_operation().map(|operation| operation.client())
    }

    fn current_operation(&self) -> Option<Arc<BiometricSchedulerOperation>> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).current.clone()
    }

    fn replace_current(&self, current: Option<Arc<BiometricSchedulerOperation>>) {
        let previous = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).current, current);
        drop(previous);
    }

    /// Original UserAware prefix, including direct Start/Stop start (not operation.start).
    pub fn start_next_operation_if_idle(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        if let Some(current) = self.current_operation() {
            return self.log(2, &prefixed("Not idle, current operation: ", &current.java_string()));
        }
        let next = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .pending.front().cloned();
        let Some(next) = next else { return self.log(3, &units("No operations, returning to idle")); };
        let current_user = self.user_switch.current_user_id()?;
        let next_user = next.client().target_user_id();
        if next_user == current_user { return self.start_next_base(); }
        if current_user == -10000 {
            let client = self.user_switch.start_user_client(next_user)?;
            let callback = self.user_finished_callback(&client, false);
            self.log(3, &prefixed("[Starting User] ", &client.java_string()))?;
            self.replace_current(Some(BiometricSchedulerOperation::new(Arc::clone(&client),
                Some(Arc::clone(&callback)), OperationState::Started)));
            return client.start(callback);
        }
        let stop = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).stop_user.clone();
        if let Some(stop) = stop {
            return self.log(3, &prefixed("[Waiting for StopUser] ", &stop.java_string()));
        }
        let stop = self.user_switch.stop_user_client(current_user)?;
        let previous = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .stop_user.replace(Arc::clone(&stop));
        drop(previous);
        let client = Arc::clone(&stop).scheduler_client();
        let callback = self.user_finished_callback(&client, true);
        let prefix = format!("[Stopping User] current: {current_user}, next: {next_user}. ");
        self.log(3, &prefixed(&prefix, &client.java_string()))?;
        self.replace_current(Some(BiometricSchedulerOperation::new(Arc::clone(&client),
            Some(Arc::clone(&callback)), OperationState::Started)));
        client.start(callback)
    }

    fn start_next_base(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let operation = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .pending.pop_front().expect("same nonempty owner-thread pending queue");
        self.replace_current(Some(Arc::clone(&operation)));
        self.log(3, &prefixed("[Polled] ", &operation.java_string()))?;
        let callback = self.internal_callback(&operation);
        if operation.state() == OperationState::WaitingCanceling {
            self.log(3, &prefixed("[Now Cancelling] ", &operation.java_string()))?;
            return operation.cancel(&self.handler, callback);
        }
        if let Some(gesture) = &self.gesture {
            if operation.client().is_acquisition_client() {
                gesture.mark_sensor_active(operation.client().sensor_id(), true)?;
            }
        }
        let cookie = operation.is_ready_to_start(Arc::clone(&callback))?;
        if cookie != 0 {
            // This branch is BiometricPrompt preparation, not a selected boot client.
            // Retain the true service/null distinction; do not pretend readiness or silently
            // finish. Its actual onReadyForAuthentication service body is still unpaired.
            if self.biometric_service.is_none() {
                return Err(native_framework::native_throwable_sdk::null_pointer_failure());
            }
            return Err(boundary("BiometricScheduler nonzero-cookie authentication is not yet paired"));
        }
        if operation.start(callback)? { return Ok(()); }
        let (length, last) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.pending.len(), fields.pending.back().cloned())
        };
        let mut message = prefixed("[Unable To Start] ", &operation.java_string());
        message.extend(units(". Last pending operation: "));
        message.extend(last.map_or_else(|| units("null"), |last| last.java_string()));
        self.log(6, &message)?;
        // Fixed original length: new operations admitted by a callback are not implicitly
        // added to this abort batch. Failure retains the original partially consumed queue.
        for index in 0..length {
            let pending = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pending.pop_front();
            if let Some(pending) = pending {
                self.log(5, &prefixed("[Aborting Operation] ", &pending.java_string()))?;
                pending.abort()?;
            } else { self.log(6, &units(&format!("Null operation, index: {index}, expected length: {length}")))?; }
        }
        self.replace_current(None);
        self.start_next_operation_if_idle()
    }

    /// Original session callback; only the StopUserClient clears its corresponding session.
    pub fn on_user_stopped(&self) -> Result<(), CallbackFailure> {
        let stop = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).stop_user.clone();
        let Some(stop) = stop else { return self.log(6, &units("Unexpected onUserStopped")); };
        self.log(3, &prefixed("[OnUserStopped]: ", &stop.java_string()))?;
        stop.on_user_stopped()?;
        let old = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).stop_user.take();
        drop(old);
        Ok(())
    }

    /// Original reset clears only pending/current; it does not clear stopUser, history,
    /// destroy monitors or cancel their already posted completions/watchdogs.
    pub fn reset(&self) -> Result<(), CallbackFailure> {
        self.log(3, &units("Resetting scheduler"))?;
        let (pending, current) = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (std::mem::take(&mut fields.pending), fields.current.take())
        };
        drop(pending); drop(current);
        Ok(())
    }

    /// Original HAL-death crash history: evict before formatter construction,
    /// capture the actual queue/operation, append before the final log. Failure
    /// preserves the already evicted/appended state at its original throw point.
    pub fn record_crash_state(&self) -> Result<(), CallbackFailure> {
        let previous = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.crash_states.len() >= 10 { fields.crash_states.pop_front() } else { None }
        };
        drop(previous);
        let format = native_simple_date_format_numeric::NumericDateFormat::biometric_scheduler_crash()
            .map_err(CallbackFailure::new)?;
        let timestamp = format.format_one(native_system_time::current_time_millis())
            .map_err(CallbackFailure::new)?;
        let (pending, current) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.pending.iter().cloned().collect::<Vec<_>>(), fields.current.clone())
        };
        let crash = CrashState { timestamp, current: current.map(|operation| operation.java_string()),
            pending: pending.into_iter().map(|operation| operation.java_string()).collect() };
        let text = prefixed("Recorded crash state: ", &crash.java_string());
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).crash_states.push_back(crash);
        self.log(6, &text)
    }

    fn internal_callback(self: &Arc<Self>, operation: &Arc<BiometricSchedulerOperation>)
        -> Arc<dyn ClientMonitorCallback> {
        Arc::new(FinishedCallback { scheduler: Arc::downgrade(self), client: Arc::downgrade(&operation.client()),
            user_switch: None })
    }

    fn user_finished_callback(self: &Arc<Self>, client: &Arc<dyn SchedulerClient>, stop: bool)
        -> Arc<dyn ClientMonitorCallback> {
        Arc::new(FinishedCallback { scheduler: Arc::downgrade(self), client: Arc::downgrade(client),
            user_switch: Some(stop) })
    }

    fn completed(self: &Arc<Self>, client: Arc<dyn SchedulerClient>, success: bool,
        user_switch: Option<bool>) -> Result<(), CallbackFailure> {
        if let Some(is_stop) = user_switch {
            let mut message = prefixed("[Client finished] ", &client.java_string());
            message.extend(format!(", success: {success}").encode_utf16());
            self.log(3, &message)?;
            if is_stop {
                if !success { self.log(5, &units("StopUserClient failed(), is the HAL stuck? Clearing mStopUserClient"))?; }
                let old = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).stop_user.take();
                drop(old);
            }
            let current = self.current_operation();
            if current.as_ref().map_or(false, |current| current.is_for(client.base_view())) {
                self.replace_current(None);
            } else {
                let text = current.map_or_else(|| units("null"), |current| current.java_string());
                self.log(5, &prefixed("operation is already null or different (reset?): ", &text))?;
            }
            return self.start_next_operation_if_idle();
        }
        let Some(current) = self.current_operation() else {
            let mut text = prefixed("[Finishing] ", &client.java_string());
            text.extend(format!(" but current operation is null, success: {success}, possible lifecycle bug in clientMonitor implementation?").encode_utf16());
            return self.log(6, &text);
        };
        if !current.is_for(client.base_view()) {
            let mut text = prefixed("[Ignoring Finish] ", &client.java_string());
            text.extend(units(" does not match current: ")); text.extend(current.java_string());
            return self.log(6, &text);
        }
        let mut text = prefixed("[Finishing] ", &client.java_string());
        text.extend(format!(", success: {success}").encode_utf16());
        self.log(3, &text)?;
        if let Some(gesture) = &self.gesture { gesture.mark_sensor_active(current.client().sensor_id(), false)?; }
        let proto = current.client().proto_enum();
        let old = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.recent_operations.len() >= 50 { fields.recent_operations.pop_front(); }
            fields.recent_operations.push_back(proto);
            let old = fields.current.take();
            fields.total_operations = fields.total_operations.wrapping_add(1);
            old
        };
        drop(old);
        self.start_next_operation_if_idle()
    }

    fn log(&self, priority: i32, message: &[u16]) -> Result<(), CallbackFailure> {
        let result = match priority {
            2 => native_framework::native_log_output::verbose_nullable(3, Some(&self.tag), Some(message)),
            3 => native_framework::native_log_output::debug_nullable(3, Some(&self.tag), Some(message)),
            5 => native_framework::native_log_output::warning_nullable(3, Some(&self.tag), Some(message)),
            6 => native_framework::native_log_output::error_nullable(3, Some(&self.tag), Some(message)),
            _ => unreachable!("original scheduler log priority"),
        };
        result.map(|_| ())
    }
}

struct FinishedCallback { scheduler: Weak<UserAwareBiometricScheduler>, client: Weak<dyn SchedulerClient>,
    user_switch: Option<bool> }
impl ClientMonitorCallback for FinishedCallback {
    fn on_client_started(&self, client: Option<&dyn BaseClientMonitor>) -> Result<(), CallbackFailure> {
        if self.user_switch.is_some() { return Ok(()); }
        let scheduler = self.scheduler.upgrade().ok_or_else(|| boundary("Biometric started callback lost original scheduler root"))?;
        scheduler.log(3, &prefixed("[Started] ", &client.map_or_else(|| units("null"), BaseClientMonitor::java_string)))
    }
    fn on_client_finished(&self, client: Option<&dyn BaseClientMonitor>, success: bool)
        -> Result<(), CallbackFailure> {
        let scheduler = self.scheduler.upgrade().ok_or_else(|| boundary("Biometric completion lost original scheduler root"))?;
        let original = self.client.upgrade().ok_or_else(|| boundary("Biometric completion lost its original monitor root"))?;
        if !client.map_or(false, |client| {
            std::ptr::eq(original.base_view() as *const dyn BaseClientMonitor as *const (),
                client as *const dyn BaseClientMonitor as *const ())
        }) { return Err(boundary("Biometric monitor callback supplied a different original client")); }
        let enclosing = scheduler.user_switch.enclosing_root()?;
        let user_switch = self.user_switch;
        let executor = HandlerExecutor::new(&scheduler.handler);
        let result = executor.execute_fallible(move || {
            let result = scheduler.completed(original, success, user_switch);
            drop(enclosing); // actual ancestor outlives callbacks, foreign release and all locals.
            result
        });
        match result {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()), // original Handler.post(false) is ignored.
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
}
