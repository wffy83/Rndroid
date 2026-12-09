// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original BiometricSchedulerOperation. State, monitor and callbacks belong to this
//! operation; Handler admission, delays and retirement remain in shared Framework.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_biometric_sensors::client_monitor::{BaseClientMonitor, ClientMonitorCallback, ClientMonitorCompositeCallback};
use native_framework::native_handler_runtime::{CallbackFailure, CallbackToken, Handler,
    HandlerError, MessageOptions, TypedEventDispatcher};
use std::sync::{Arc, Mutex, Weak};

const TAG: &str = "BiometricSchedulerOperation";

/// Original OperationState constants, including the distinct queued-cancel and active-cancel states.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(i32)]
pub enum OperationState {
    /// Queued, not started.
    Waiting = 0,
    /// Queued and marked for cancellation.
    WaitingCanceling = 1,
    /// Monitor has started.
    Started = 2,
    /// Cancellation was requested of the started monitor.
    StartedCanceling = 3,
    /// Waiting for BiometricService's cookie.
    WaitingCookie = 4,
    /// destroy and the original completion chain returned successfully.
    Finished = 5,
}

/// Original HalClientMonitor virtual calls, supplied only by actual HAL monitors.
pub trait HalOperation: Send + Sync {
    /// Calls this monitor's original lazy daemon supplier at this point.
    fn has_fresh_daemon(&self) -> Result<bool, CallbackFailure>;
    /// Original unableToStart override, not a synthesized cancellation.
    fn unable_to_start(&self) -> Result<(), CallbackFailure>;
}

/// Original ErrorConsumer projection used by marked queued cancellation.
pub trait ErrorConsumer: Send + Sync {
    /// Delivers the original error and vendor code to this concrete monitor.
    fn on_error(&self, error: i32, vendor: i32) -> Result<(), CallbackFailure>;
}

/// Scheduler's original BaseClientMonitor calls. Concrete classes supply factual
/// interface projections; a diagnostic string is never used as instanceof.
pub trait SchedulerClient: BaseClientMonitor {
    /// Concrete allocation identity for original class tests, not its rendered name.
    fn as_any(&self) -> &dyn std::any::Any;
    /// Borrows this same concrete allocation as the original callback argument.
    fn base_view(&self) -> &dyn BaseClientMonitor;
    /// Original getCookie.
    fn cookie(&self) -> i32;
    /// Original getProtoEnum.
    fn proto_enum(&self) -> i32;
    /// Original isInterruptable.
    fn is_interruptable(&self) -> bool;
    /// Original interruptsPrecedingClients.
    fn interrupts_preceding_clients(&self) -> bool;
    /// Original AcquisitionClient instanceof.
    fn is_acquisition_client(&self) -> bool;
    /// Actual HAL-monitor projection, absent for non-HAL monitors.
    fn hal_operation(&self) -> Option<&dyn HalOperation>;
    /// Actual ErrorConsumer projection.
    fn error_consumer(&self) -> Option<&dyn ErrorConsumer>;
    /// Original waitForCookie stores this lifecycle callback without starting.
    fn wait_for_cookie(&self, callback: Arc<dyn ClientMonitorCallback>) -> Result<(), CallbackFailure>;
    /// Original concrete start override, including its BaseClientMonitor prefix.
    fn start(&self, callback: Arc<dyn ClientMonitorCallback>) -> Result<(), CallbackFailure>;
    /// Original cancelWithoutStarting, not a forced finish of an active HAL request.
    fn cancel_without_starting(&self, callback: Arc<dyn ClientMonitorCallback>)
        -> Result<(), CallbackFailure>;
    /// Original cancel override.
    fn cancel(&self) -> Result<(), CallbackFailure>;
    /// Original destroy override, including token unlink and HalClientMonitor unsubscribe.
    fn destroy(&self) -> Result<(), CallbackFailure>;
}

struct Fields {
    state: OperationState,
    on_start_callback: Option<Arc<dyn ClientMonitorCallback>>,
}

/// The original operation, retaining its monitor until it leaves the scheduler/posted watchdog.
pub struct BiometricSchedulerOperation {
    client: Arc<dyn SchedulerClient>,
    client_callback: Option<Arc<dyn ClientMonitorCallback>>,
    fields: Arc<Mutex<Fields>>,
}

impl BiometricSchedulerOperation {
    /// Original constructor; user-switch monitors explicitly supply Started as in AOSP.
    pub fn new(client: Arc<dyn SchedulerClient>, callback: Option<Arc<dyn ClientMonitorCallback>>,
        state: OperationState) -> Arc<Self> {
        Arc::new(Self { client, client_callback: callback,
            fields: Arc::new(Mutex::new(Fields { state, on_start_callback: None })) })
    }

    /// Original getClientMonitor, retaining this same monitor rather than copying its base.
    pub fn client(&self) -> Arc<dyn SchedulerClient> { Arc::clone(&self.client) }

    /// Original state field, with no foreign call under the native bookkeeping lock.
    pub fn state(&self) -> OperationState {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).state
    }

    fn set_state(&self, state: OperationState) {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).state = state;
    }

    /// Original isFor uses object data identity, not a non-unique trait vtable address.
    pub fn is_for(&self, client: &dyn BaseClientMonitor) -> bool {
        std::ptr::eq(self.client.base_view() as *const dyn BaseClientMonitor as *const (),
            client as *const dyn BaseClientMonitor as *const ())
    }

    /// Original monitor + state rendering; owner text retains its exact UTF-16 units.
    pub fn java_string(&self) -> Vec<u16> {
        let mut text = self.client.java_string();
        text.extend(format!(", State: {}", self.state() as i32).encode_utf16());
        text
    }

    /// Zero-cookie boot clients start immediately; nonzero cookies use the original callback.
    pub fn is_ready_to_start(&self, callback: Arc<dyn ClientMonitorCallback>)
        -> Result<i32, CallbackFailure> {
        if matches!(self.state(), OperationState::WaitingCookie | OperationState::Waiting) {
            let cookie = self.client.cookie();
            if cookie != 0 {
                self.set_state(OperationState::WaitingCookie);
                self.client.wait_for_cookie(self.wrapped_callback(Some(callback)))?;
            }
            return Ok(cookie);
        }
        Ok(0)
    }

    /// Original start without a prepared cookie.
    pub fn start(&self, callback: Arc<dyn ClientMonitorCallback>) -> Result<bool, CallbackFailure> {
        if self.error_when_none_of("start", &[OperationState::Waiting, OperationState::WaitingCookie,
            OperationState::WaitingCanceling])? { return Ok(false); }
        if self.client.cookie() != 0 { state_error("operation requires cookie")?; }
        self.do_start(callback)
    }

    /// Original prepared operation start, including mismatch before state validation.
    pub fn start_with_cookie(&self, callback: Arc<dyn ClientMonitorCallback>, cookie: i32)
        -> Result<bool, CallbackFailure> {
        if self.client.cookie() != cookie {
            let mut message = prefixed("Mismatched cookie for operation: ", &self.java_string());
            message.extend(format!(", received: {cookie}").encode_utf16());
            log(6, &message)?;
            return Ok(false);
        }
        if self.error_when_none_of("start", &[OperationState::Waiting, OperationState::WaitingCookie,
            OperationState::WaitingCanceling])? { return Ok(false); }
        self.do_start(callback)
    }

    fn do_start(&self, callback: Arc<dyn ClientMonitorCallback>) -> Result<bool, CallbackFailure> {
        let old = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .on_start_callback.replace(Arc::clone(&callback));
        drop(old);
        let wrapped = self.wrapped_callback(Some(callback));
        if self.state() == OperationState::WaitingCanceling {
            log(3, &prefixed("Operation marked for cancellation, cancelling now: ", &self.java_string()))?;
            wrapped.on_client_finished(Some(self.client.base_view()), true)?;
            match self.client.error_consumer() {
                Some(consumer) => consumer.on_error(5, 0)?,
                None => log(5, &units("monitor cancelled but does not implement ErrorConsumer"))?,
            }
            return Ok(false);
        }
        if let Some(hal) = self.client.hal_operation() {
            if !hal.has_fresh_daemon()? {
                log(2, &prefixed("unable to start: ", &self.java_string()))?;
                hal.unable_to_start()?;
                wrapped.on_client_finished(Some(self.client.base_view()), false)?;
                return Ok(false);
            }
        }
        self.set_state(OperationState::Started);
        self.client.start(wrapped)?;
        log(2, &prefixed("started: ", &self.java_string()))?;
        Ok(true)
    }

    /// Original abort only applies before start and omits the scheduler's on-start callback.
    pub fn abort(&self) -> Result<(), CallbackFailure> {
        if self.error_when_none_of("abort", &[OperationState::Waiting, OperationState::WaitingCookie,
            OperationState::WaitingCanceling])? { return Ok(()); }
        if let Some(hal) = self.client.hal_operation() { hal.unable_to_start()?; }
        self.wrapped_callback(None).on_client_finished(Some(self.client.base_view()), false)?;
        log(2, &prefixed("Aborted: ", &self.java_string()))
    }

    /// Original queued mark applies only to interruptable monitors.
    pub fn mark_canceling(&self) -> bool {
        if self.state() == OperationState::Waiting && self.client.is_interruptable() {
            self.set_state(OperationState::WaitingCanceling);
            true
        } else { false }
    }

    /// Original cancel commits StartedCanceling before the monitor and then posts the SAME
    /// operation's 3000ms watchdog. The queue holds its real monitor/state until recycling.
    pub fn cancel(self: &Arc<Self>, handler: &Handler, callback: Arc<dyn ClientMonitorCallback>)
        -> Result<(), CallbackFailure> {
        let current = self.state();
        if current == OperationState::Finished {
            state_error(&format!("cancel: mState must not be {}", current as i32))?;
            return Ok(());
        }
        if current == OperationState::StartedCanceling {
            return log(5, &prefixed("Cannot cancel - already invoked for operation: ", &self.java_string()));
        }
        self.set_state(OperationState::StartedCanceling);
        if matches!(current, OperationState::Waiting | OperationState::WaitingCanceling
            | OperationState::WaitingCookie) {
            log(3, &prefixed("[Cancelling] Current client (without start): ", &self.client.java_string()))?;
            self.client.cancel_without_starting(self.wrapped_callback(Some(callback)))?;
        } else {
            log(3, &prefixed("[Cancelling] Current client: ", &self.client.java_string()))?;
            self.client.cancel()?;
        }
        let posted = handler.typed(Arc::new(CancelWatchdog)).send_delayed(Arc::clone(self), 3000,
            MessageOptions { callback_token: Some(CallbackToken::new()), ..MessageOptions::default() });
        match posted {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()), // original ignores postDelayed(false).
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    fn wrapped_callback(&self, callback: Option<Arc<dyn ClientMonitorCallback>>)
        -> Arc<dyn ClientMonitorCallback> {
        // The monitor stores this callback. Its reverse edge is weak to avoid a native
        // monitor->callback->monitor cycle. Real operations/HAL deliveries/posted tasks
        // retain the monitor before invoking any callback; no permanent root is installed.
        let destroy: Arc<dyn ClientMonitorCallback> = Arc::new(DestroyCallback {
            client: Arc::downgrade(&self.client), fields: Arc::clone(&self.fields) });
        Arc::new(ClientMonitorCompositeCallback::new([
            Some(destroy), callback, self.client_callback.clone()]))
    }

    fn error_when_none_of(&self, operation: &str, states: &[OperationState])
        -> Result<bool, CallbackFailure> {
        let state = self.state();
        if states.contains(&state) { return Ok(false); }
        let expected: Vec<i32> = states.iter().map(|state| *state as i32).collect();
        state_error(&format!("{operation}: mState={} must be one of {expected:?}", state as i32))?;
        Ok(true)
    }
}

struct DestroyCallback { client: Weak<dyn SchedulerClient>, fields: Arc<Mutex<Fields>> }
impl ClientMonitorCallback for DestroyCallback {
    fn on_client_finished(&self, client: Option<&dyn BaseClientMonitor>, _success: bool)
        -> Result<(), CallbackFailure> {
        let text = client.map_or_else(|| units("null"), BaseClientMonitor::java_string);
        log(3, &prefixed("[Finished / destroy]: ", &text))?;
        let owner = self.client.upgrade().ok_or_else(|| boundary(
            "Biometric operation callback delivered without its original monitor root"))?;
        owner.destroy()?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).state = OperationState::Finished;
        Ok(())
    }
}

struct CancelWatchdog;
impl TypedEventDispatcher<Arc<BiometricSchedulerOperation>> for CancelWatchdog {
    fn dispatch(&self, operation: Arc<BiometricSchedulerOperation>) {
        self.try_dispatch(operation).expect("Biometric cancel watchdog callback failed");
    }
    fn try_dispatch(&self, operation: Arc<BiometricSchedulerOperation>) -> Result<(), CallbackFailure> {
        if operation.state() != OperationState::Finished {
            log(6, &prefixed("[Watchdog Triggered]: ", &operation.java_string()))?;
            let callback = operation.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .on_start_callback.clone();
            operation.wrapped_callback(callback)
                .on_client_finished(Some(operation.client.base_view()), false)?;
        }
        Ok(())
    }
}

fn state_error(message: &str) -> Result<(), CallbackFailure> {
    let debug = native_framework::native_build_time_owner::is_debuggable()?;
    if debug {
        return Err(native_framework::native_throwable_sdk::illegal_state_message(Some(&units(message))));
    }
    log(6, &units(message))
}

pub(crate) fn units(message: &str) -> Vec<u16> { message.to_utf16_vec() }
pub(crate) fn prefixed(prefix: &str, message: &[u16]) -> Vec<u16> {
    let mut result = units(prefix); result.extend_from_slice(message); result
}
pub(crate) fn log(priority: i32, message: &[u16]) -> Result<(), CallbackFailure> {
    let tag = units(TAG);
    let result = match priority {
        2 => native_framework::native_log_output::verbose_nullable(3, Some(&tag), Some(message)),
        3 => native_framework::native_log_output::debug_nullable(3, Some(&tag), Some(message)),
        5 => native_framework::native_log_output::warning_nullable(3, Some(&tag), Some(message)),
        6 => native_framework::native_log_output::error_nullable(3, Some(&tag), Some(message)),
        _ => unreachable!("original operation uses v/d/w/e only"),
    };
    result.map(|_| ())
}
/// Explicit Native protocol/ownership failure for actual modality consumers.
/// It is not an inferred Android exception or a successful HAL/state fallback.
pub fn boundary(message: &str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message.to_owned()))
}
