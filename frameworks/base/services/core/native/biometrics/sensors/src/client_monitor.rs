// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original ClientMonitorCallback and the selected BaseClientMonitor views.
//! Concrete monitors own their class facts, state, HAL operation and lifetime. These
//! views only express original instanceof/interface calls; they do not infer types
//! from diagnostic text or add a client registry.

use native_framework::native_handler_runtime::CallbackFailure;
use std::sync::Arc;

/// Original AuthenticationClient methods, evaluated only after its factual type test.
pub trait AuthenticationClient: Send + Sync {
    /// Original isKeyguard may query the same Context permission/package facts.
    fn is_keyguard(&self) -> Result<bool, CallbackFailure>;
    /// Original isBiometricPrompt, not a classification of the rendered client name.
    fn is_biometric_prompt(&self) -> bool;
}

/// Original EnrollmentModifier implemented by enrollment-changing concrete monitors.
pub trait EnrollmentModifier: Send + Sync {
    /// Original comparison of before/after enrollment persistence.
    fn has_enrollment_state_changed(&self) -> Result<bool, CallbackFailure>;
    /// Original current enrollment query, evaluated after the state-change test.
    fn has_enrollments(&self) -> Result<bool, CallbackFailure>;
}

/// Selected original BaseClientMonitor virtual/interface projections. Every concrete
/// monitor must supply its actual class views rather than inheriting false defaults.
pub trait BaseClientMonitor: Send + Sync {
    /// Immutable original Class.getSimpleName fact belonging to the concrete monitor.
    fn simple_class_name(&self) -> &'static str;
    /// Original BaseClientMonitor.toString, with the same fields and UTF-16 owner text.
    fn java_string(&self) -> Vec<u16>;
    /// Original instanceof AuthenticationClient, including its actual receiver.
    fn authentication_client(&self) -> Option<&dyn AuthenticationClient>;
    /// Original instanceof EnrollClient.
    fn is_enrollment_client(&self) -> bool;
    /// Original instanceof EnrollmentModifier, including its actual receiver.
    fn enrollment_modifier(&self) -> Option<&dyn EnrollmentModifier>;
    /// Original target user, not a reconstructed provider/scheduler current user.
    fn target_user_id(&self) -> i32;
    /// Original sensor ID.
    fn sensor_id(&self) -> i32;
}

/// Original ClientMonitorCallback, including its three default no-op methods. Callback
/// owners are captured by the actual scheduler/client, not by another dispatch thread.
pub trait ClientMonitorCallback: Send + Sync {
    /// Called at the original client start point. Null handling belongs to each override.
    fn on_client_started(&self, _client: Option<&dyn BaseClientMonitor>)
        -> Result<(), CallbackFailure> { Ok(()) }
    /// Original biometric-action callback.
    fn on_biometric_action(&self, _action: i32) -> Result<(), CallbackFailure> { Ok(()) }
    /// Original completion callback; success is not replaced by a derived ready flag.
    fn on_client_finished(&self, _client: Option<&dyn BaseClientMonitor>, _success: bool)
        -> Result<(), CallbackFailure> { Ok(()) }
}

/// Original ClientMonitorCompositeCallback. Constructor removes only null entries;
/// start/action run forward and finish runs backward, with the first failure escaping.
pub struct ClientMonitorCompositeCallback {
    callbacks: Vec<Arc<dyn ClientMonitorCallback>>,
}

impl ClientMonitorCompositeCallback {
    /// Same immutable original callback list and ordering, retaining the actual receivers.
    pub fn new(callbacks: impl IntoIterator<Item = Option<Arc<dyn ClientMonitorCallback>>>) -> Self {
        Self { callbacks: callbacks.into_iter().flatten().collect() }
    }
}

impl ClientMonitorCallback for ClientMonitorCompositeCallback {
    fn on_client_started(&self, client: Option<&dyn BaseClientMonitor>)
        -> Result<(), CallbackFailure> {
        for callback in &self.callbacks { callback.on_client_started(client)?; }
        Ok(())
    }
    fn on_biometric_action(&self, action: i32) -> Result<(), CallbackFailure> {
        for callback in &self.callbacks { callback.on_biometric_action(action)?; }
        Ok(())
    }
    fn on_client_finished(&self, client: Option<&dyn BaseClientMonitor>, success: bool)
        -> Result<(), CallbackFailure> {
        for callback in self.callbacks.iter().rev() { callback.on_client_finished(client, success)?; }
        Ok(())
    }
}
