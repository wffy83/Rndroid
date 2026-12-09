// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original BaseClientMonitor/HalClientMonitor prefix for the internal startup,
//! ID-load and cleanup constructors. Start/Stop retain Sensor's actual plain
//! local Binder token; ID-load/cleanup supply null. All selected listeners are
//! null. External authentication tokens are not admitted as local tokens here.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_biometric_sensors::client_monitor::{BaseClientMonitor, ClientMonitorCallback};
use crate::native_biometric_context_provider::{BiometricContextProvider,
    logger::BiometricLogger, operation_context::OperationContextExt};
use native_framework::{native_context_impl::NativeApplicationContext,
    native_handler_runtime::CallbackFailure, native_log_output as log,
    native_binder_death::BinderDeathRecipient, native_throwable_sdk};
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, Ordering};

static CLIENT_COUNT: AtomicI32 = AtomicI32::new(0);
const TAG: &str = "BaseClientMonitor";

/// Sensor.java446's same plain `new Binder()`, retained by Sensor and its
/// Start/Stop monitors. Only the real Framework constructor can issue this type.
#[derive(Clone)]
pub struct LocalMonitorToken(binder::SpIBinder);
impl LocalMonitorToken {
    /// Does not substitute an interface Stub or a remote token.
    pub fn new() -> Result<Self, CallbackFailure> {
        native_framework::native_framework_binder_client::new_binder_token().map(Self)
            .map_err(|error| native_framework::native_binder_failure_sdk::
                status_to_callback_failure(error.into()))
    }
    /// The same Binder identity, never a reconstructed token.
    pub fn binder(&self) -> &binder::SpIBinder { &self.0 }
}

/// Same inherited fields belonging to one concrete internal monitor. The
/// callback's argument always remains that actual monitor, not this prefix.
pub struct BaseClientState {
    sequential_id: i32,
    context: Arc<NativeApplicationContext>,
    user: i32,
    owner: Arc<[u16]>,
    sensor: i32,
    logger: Arc<BiometricLogger>,
    biometric_context: Arc<BiometricContextProvider>,
    request: AtomicI64,
    cookie: i32,
    already_done: AtomicBool,
    callback: Mutex<Arc<dyn ClientMonitorCallback>>,
    token: Mutex<Option<LocalMonitorToken>>,
    death_recipient: BinderDeathRecipient,
    class_name: &'static str,
    proto: i32,
}
impl BaseClientState {
    /// Constructor assignments precede the same token link. Local Binder's
    /// original link is a successful no-op: no obituary can escape this recipient
    /// to require a separate death-registration root. The monitor still owns its
    /// actual recipient and token until the original destroy/clear point.
    #[allow(clippy::too_many_arguments)]
    pub fn new(context: Arc<NativeApplicationContext>, token: Option<LocalMonitorToken>,
        user: i32, owner: Arc<[u16]>,
        cookie: i32, sensor: i32, logger: Arc<BiometricLogger>,
        biometric_context: Arc<BiometricContextProvider>, class_name: &'static str, proto: i32)
        -> Result<Arc<Self>, CallbackFailure> {
        let base = Arc::new_cyclic(|weak: &std::sync::Weak<Self>| {
            let inward = weak.clone();
            let death_recipient = BinderDeathRecipient::new_fallible(move |_| {
                let owner = inward.upgrade().ok_or_else(|| CallbackFailure::new(
                    std::io::Error::new(std::io::ErrorKind::Other,
                        "Biometric local monitor recipient has no live monitor")))?;
                owner.binder_died()
            });
            Self { sequential_id: CLIENT_COUNT.fetch_add(1, Ordering::Relaxed), context,
            user, owner, sensor, logger, biometric_context, request: AtomicI64::new(-1),
            cookie, already_done: AtomicBool::new(false),
            callback: Mutex::new(Arc::new(UnsetCallback)), token: Mutex::new(token),
            death_recipient, class_name, proto }
        });
        if let Some(token) = base.token() {
            if let Err(error) = base.death_recipient.link(token.binder()) {
                let original = native_framework::native_binder_failure_sdk::
                    status_to_callback_failure(error.original_link_exception_status());
                if !error.is_remote_failure() { return Err(original); }
                log_cause(5, &units("caught remote exception in linkToDeath: "), &original)?;
            }
        }
        Ok(base)
    }
    /// Same constructor Context; no new package or user lookup.
    pub fn context(&self) -> &Arc<NativeApplicationContext> { &self.context }
    /// Original target user ID.
    pub fn user(&self) -> i32 { self.user }
    /// Original owner String units, without round-tripping via UTF-8.
    pub fn owner(&self) -> &Arc<[u16]> { &self.owner }
    /// Original sensor ID.
    pub fn sensor(&self) -> i32 { self.sensor }
    /// Original prepared-cookie field.
    pub fn cookie(&self) -> i32 { self.cookie }
    /// Same per-client logger allocation.
    pub fn logger(&self) -> &Arc<BiometricLogger> { &self.logger }
    /// Same provider singleton, not another context/subscriber registry.
    pub fn biometric_context(&self) -> &Arc<BiometricContextProvider> { &self.biometric_context }
    /// Original request ID field and positive-value test.
    pub fn request_id(&self) -> i64 { self.request.load(Ordering::Relaxed) }
    /// Original hasRequestId does not change the initial -1 value.
    pub fn has_request_id(&self) -> bool { self.request_id() > 0 }
    /// Original positive-ID validation before committing the field.
    pub fn set_request_id(&self, request: i64) -> Result<(), CallbackFailure> {
        if request <= 0 {
            return Err(native_framework::native_throwable_sdk::illegal_argument_message(
                Some(&units("request id must be positive"))));
        }
        self.request.store(request, Ordering::Relaxed);
        Ok(())
    }
    /// Original getCallback; the actual callback allocation stays retained.
    pub fn callback(&self) -> Arc<dyn ClientMonitorCallback> {
        self.callback.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    /// Original waitForCookie assignment, without starting or calling the callback.
    pub fn wait_for_cookie(&self, callback: Arc<dyn ClientMonitorCallback>) {
        let previous = std::mem::replace(&mut *self.callback.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), callback);
        drop(previous);
    }
    /// Selected monitors retain the original default wrapCallbackForStart identity.
    /// Concrete overrides, if added later, must supply their wrapped callback here.
    pub fn start(&self, monitor: &dyn BaseClientMonitor, callback: Arc<dyn ClientMonitorCallback>)
        -> Result<(), CallbackFailure> {
        self.wait_for_cookie(callback);
        self.callback().on_client_started(Some(monitor))
    }
    /// Same nullable token, with its original Binder retained across the caller's use.
    pub fn token(&self) -> Option<LocalMonitorToken> {
        self.token.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    /// Original destroy commits alreadyDone before unlink. A failed original unlink
    /// is NoSuchElementException and logs a fresh Exception("here"), not that error.
    /// Logging failure escapes before token=null, preserving that partial state.
    pub fn destroy(&self) -> Result<(), CallbackFailure> {
        self.already_done.store(true, Ordering::Relaxed);
        if let Some(token) = self.token() {
            if self.death_recipient.unlink(token.binder()).is_err() {
                let mut message = prefixed("destroy(): ", &self.concrete_string());
                message.push(':' as u16);
                let here = native_throwable_sdk::exception_message(Some(&units("here")), None)?;
                unsafe { log::write_exception_utf16(log::SYSTEM, 6, &units(TAG),
                    &message, here.readout()).map_err(log::LogPrintFailure::into_callback_failure)?; }
            }
            let old = self.token.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
            drop(old);
        }
        Ok(())
    }
    fn binder_died(&self) -> Result<(), CallbackFailure> {
        log::error_nullable(log::SYSTEM, Some(&units(TAG)),
            Some(&prefixed("Binder died, operation: ", &self.concrete_string())))?;
        if self.already_done() {
            log::warning_nullable(log::SYSTEM, Some(&units(TAG)),
                Some(&units("Binder died but client is finished, ignoring")))?;
            return Ok(());
        }
        // All selected Start/Stop/GetId/cleanup classes inherit noninterruptable.
        // No remote token can enter this type. External AcquisitionClient death
        // cancellation/listener clearing requires its own actual class projection.
        let old = self.token.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        drop(old);
        Ok(())
    }
    fn concrete_string(&self) -> Vec<u16> { self.java_string(self.class_name, self.proto) }
    /// Original done field, including HAL cancellation/watchdog callbacks.
    pub fn already_done(&self) -> bool { self.already_done.load(Ordering::Relaxed) }
    /// Original markAlreadyDone log precedes the field write.
    pub fn mark_already_done(&self, monitor: &dyn BaseClientMonitor) -> Result<(), CallbackFailure> {
        debug(&prefixed("marking operation as done: ", &monitor.java_string()))?;
        self.already_done.store(true, Ordering::Relaxed);
        Ok(())
    }
    /// Original cancelWithoutStarting with these constructors' actual null listener:
    /// logging precedes completion, and callback receives the same concrete monitor.
    pub fn cancel_without_starting(&self, monitor: &dyn BaseClientMonitor,
        callback: Arc<dyn ClientMonitorCallback>) -> Result<(), CallbackFailure> {
        debug(&prefixed("cancelWithoutStarting: ", &monitor.java_string()))?;
        callback.on_client_finished(Some(monitor), true)
    }
    /// Base's default cancel passes its currently stored callback unchanged.
    pub fn cancel(&self, monitor: &dyn BaseClientMonitor) -> Result<(), CallbackFailure> {
        self.cancel_without_starting(monitor, self.callback())
    }
    /// Original toString uses the concrete class fact/getProtoEnum, not Rust type names.
    pub fn java_string(&self, class_name: &str, proto: i32) -> Vec<u16> {
        let mut text = units(&format!("{{[{}] {}, proto={}, owner=",
            self.sequential_id, class_name, proto));
        text.extend_from_slice(&self.owner);
        text.extend(format!(", cookie={}, requestId={}, userId={}}}",
            self.cookie, self.request_id(), self.user).encode_utf16());
        text
    }
}

/// Same inherited lazy supplier and independently constructed OperationContextExt.
/// Generic T is the original HAL/session type, not a daemon registry or adapter.
pub struct HalClientState<T: Send + Sync + 'static> {
    base: Arc<BaseClientState>,
    lazy: Arc<dyn Fn() -> Result<Option<T>, CallbackFailure> + Send + Sync>,
    operation_context: Arc<OperationContextExt>,
}
impl<T: Send + Sync + 'static> HalClientState<T> {
    /// Base prefix has completed before mLazyDaemon and the new context assignment.
    pub fn new(base: Arc<BaseClientState>,
        lazy: Arc<dyn Fn() -> Result<Option<T>, CallbackFailure> + Send + Sync>) -> Self {
        use android_hardware_biometrics_common::aidl::android::hardware::biometrics::common::
            OperationContext::OperationContext;
        let prompt = base.cookie() != 0;
        Self { base, lazy, operation_context: OperationContextExt::new(
            Arc::new(Mutex::new(OperationContext::default())), prompt) }
    }
    /// Same inherited fields; no second BaseClientMonitor is allocated.
    pub fn base(&self) -> &BaseClientState { &self.base }
    /// Original getFreshDaemon reevaluates the supplier at each virtual call.
    pub fn fresh_daemon(&self) -> Result<Option<T>, CallbackFailure> { (self.lazy)() }
    /// Same supplier for the actual cleanup subtask constructors.
    pub fn lazy_daemon(&self) -> Arc<dyn Fn() -> Result<Option<T>, CallbackFailure> + Send + Sync> {
        Arc::clone(&self.lazy)
    }
    /// Original getOperationContext updates and returns the same mutable object.
    pub fn operation_context(&self, crypto: bool) -> Result<Arc<OperationContextExt>, CallbackFailure> {
        self.operation_context.update(self.base.biometric_context(), crypto)?;
        Ok(Arc::clone(&self.operation_context))
    }
    /// Original base destroy precedes unconditional context unsubscribe.
    pub fn destroy(&self) -> Result<(), CallbackFailure> {
        self.base.destroy()?;
        self.unsubscribe();
        Ok(())
    }
    /// Same original OperationContextExt key and provider subscriber map.
    pub fn unsubscribe(&self) {
        self.base.biometric_context().unsubscribe(&self.operation_context);
    }
}
struct UnsetCallback;
impl ClientMonitorCallback for UnsetCallback {
    fn on_client_started(&self, _: Option<&dyn BaseClientMonitor>) -> Result<(), CallbackFailure> {
        error("mCallback onClientStarted: called before set (should not happen)")
    }
    fn on_client_finished(&self, _: Option<&dyn BaseClientMonitor>, _: bool)
        -> Result<(), CallbackFailure> {
        error("mCallback onClientFinished: called before set (should not happen)")
    }
}
fn units(value: &str) -> Vec<u16> { value.to_utf16_vec() }
fn prefixed(prefix: &str, value: &[u16]) -> Vec<u16> {
    let mut text = units(prefix); text.extend_from_slice(value); text
}
fn debug(value: &[u16]) -> Result<(), CallbackFailure> {
    log::debug_nullable(log::SYSTEM, Some(&units(TAG)), Some(value)).map(|_| ())
}
fn error(value: &str) -> Result<(), CallbackFailure> {
    log::error_nullable(log::SYSTEM, Some(&units(TAG)), Some(&units(value))).map(|_| ())
}
fn log_cause(priority: i32, message: &[u16], cause: &CallbackFailure)
    -> Result<(), CallbackFailure> {
    let readout = native_throwable_sdk::borrowed_readout(cause).ok_or_else(|| cause.clone())?;
    unsafe { log::write_exception_utf16(log::SYSTEM, priority, &units(TAG), message,
        readout).map(|_| ()).map_err(log::LogPrintFailure::into_callback_failure) }
}
