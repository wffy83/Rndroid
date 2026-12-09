// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original com.android.server.biometrics.log context owner. The singleton,
//! session values and HAL subscriptions belong to this services component.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
pub mod operation_context;
pub mod logger;

use binder::{BinderFeatures, Interface, Strong};
use native_framework::native_activity_thread_runtime::{self as runtime, BroadcastDelivery,
    BroadcastPendingResult, NativeBroadcastReceiver, NativeBroadcastReceiverBinding,
    NativeBroadcastReceiverObject, ReceiverCallbackError, ReceiverRegistrationSpec};
use native_framework::native_biometric_interfaces::{CallFailure,
    context_listener::{BnBiometricContextListener, IBiometricContextListener}};
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerError, HandlerExecutor};
use native_framework::native_instance_id::InstanceId;
use native_framework::native_statusbar_interfaces::{service::{self, IStatusBarService},
    session_listener::{BnSessionListener, ISessionListener, SessionListener}};
use native_framework::native_window_manager_impl::WindowManagerReference;
use native_monitor_client::Monitor;
use crate::native_biometric_auth_session_coordinator::AuthSessionCoordinator;
use once_cell::sync::Lazy;
use operation_context::OperationContextExt;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicI32, Ordering};

const TAG: &str = "BiometricContextProvider";
const DOCK_CLASS: &str = "com.android.server.biometrics.log.BiometricContextProvider$1";
static CLASS_MONITOR: Lazy<Monitor> = Lazy::new(Monitor::new);
static INSTANCE: Mutex<Option<Arc<BiometricContextProvider>>> = Mutex::new(None);

/// Same nullable constructor argument of BiometricContextSessionInfo. Null does
/// not fail until the original getId/toString dereference, not at map insertion.
pub struct SessionInfo {
    id: Option<Arc<InstanceId>>,
    order: AtomicI32,
}
impl SessionInfo {
    fn new(id: Option<Arc<InstanceId>>) -> Self { Self { id, order: AtomicI32::new(0) } }
    /// Original InstanceId.getId on the exact session object.
    pub fn id(&self) -> Result<i32, CallbackFailure> {
        Ok(self.id.as_ref().ok_or_else(null_pointer)?.id())
    }
    /// Original AtomicInteger.getAndIncrement, including integer wrap.
    pub fn order_and_increment(&self) -> i32 { self.order.fetch_add(1, Ordering::SeqCst) }
}

/// The actual OperationContext consumer receives the same mutable generated
/// AIDL object retained by OperationContextExt, not a recomputed copy.
pub type OperationConsumer = Arc<dyn Fn(Arc<Mutex<
    android_hardware_biometrics_common::aidl::android::hardware::biometrics::common::
        OperationContext::OperationContext>>) -> Result<(), CallbackFailure> + Send + Sync>;
type Subscription = (Arc<OperationContextExt>, OperationConsumer);

/// Same original BiometricContextProvider. Inward receiver metadata is weak;
/// accepted LoadedApk and Binder registrations retain the actual enclosing object.
pub struct BiometricContextProvider {
    subscribers: Mutex<BTreeMap<usize, Subscription>>,
    sessions: Mutex<BTreeMap<i32, Arc<SessionInfo>>>,
    coordinator: Arc<AuthSessionCoordinator>,
    window_manager: WindowManagerReference,
    handler: Option<Handler>,
    dock_state: AtomicI32,
    fold_state: AtomicI32,
    display_state: AtomicI32,
    dock_receiver: Mutex<Option<NativeBroadcastReceiverBinding>>,
}

impl BiometricContextProvider {
    /// Original class-monitor singleton. Evaluation keeps WindowManager before
    /// getServiceOrThrow and coordinator construction. Failed construction does
    /// not commit sInstance or roll back already accepted external registrations.
    pub fn default_provider(context: Arc<NativeApplicationContext>)
        -> Result<Arc<Self>, CallbackFailure> {
        let _monitor = CLASS_MONITOR.enter();
        if let Some(instance) = INSTANCE.lock().unwrap_or_else(
            std::sync::PoisonError::into_inner).clone() { return Ok(instance); }
        let window_manager = context.window_manager()?;
        use native_framework::native_framework_service_manager::GetServiceError;
        let binder = match native_framework::native_framework_service_manager::
            get_service_or_throw("statusbar") {
            Ok(binder) => binder,
            Err(GetServiceError::NotFound(error)) => return Err(
                native_framework::native_throwable_sdk::illegal_state_message_cause(
                    Some(&"Failed to find required service".to_utf16_vec()),
                    error.into_cause())),
            Err(GetServiceError::Lookup(error)) => return Err(
                native_framework::native_binder_failure_sdk::status_to_callback_failure(
                    binder::Status::from_ndk_fields(error.exception_code, error.transaction_error,
                        error.service_specific_error, Some(&error.message), None))),
        };
        let service = service::from_binder(binder).map_err(
            native_framework::native_binder_failure_sdk::status_to_callback_failure)?;
        let coordinator = Arc::new(AuthSessionCoordinator::default());
        let instance = Self::new(context, window_manager, service, None, coordinator)?;
        *INSTANCE.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(instance.clone());
        Ok(instance)
    }

    /// Original field initializers and constructor subscription order. The
    /// local receiver reference spans construction; only its weak inward binding
    /// is a provider member, avoiding callback -> provider -> callback cycles.
    pub fn new(context: Arc<NativeApplicationContext>, window_manager: WindowManagerReference,
        service: Strong<dyn IStatusBarService>, handler: Option<Handler>,
        coordinator: Arc<AuthSessionCoordinator>) -> Result<Arc<Self>, CallbackFailure> {
        let owner = Arc::new(Self { subscribers: Mutex::new(BTreeMap::new()),
            sessions: Mutex::new(BTreeMap::new()), coordinator, window_manager, handler,
            dock_state: AtomicI32::new(0), fold_state: AtomicI32::new(0),
            display_state: AtomicI32::new(0), dock_receiver: Mutex::new(None) });
        let dock = NativeBroadcastReceiverObject::new_with_class(DOCK_CLASS,
            Box::new(DockReceiver(Arc::clone(&owner))));
        *owner.dock_receiver.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            = dock.resident_binding();
        owner.subscribe_context_listener(&service)?;
        owner.subscribe_dock_state(&context, &dock)?;
        Ok(owner)
    }

    fn subscribe_context_listener(self: &Arc<Self>, service: &Strong<dyn IStatusBarService>)
        -> Result<(), CallbackFailure> {
        let result: Result<(), CallFailure> = (|| {
            let listener = BnBiometricContextListener::new_binder(ContextListener(Arc::clone(self)),
                BinderFeatures::default());
            service.set_biometic_context_listener(Some(listener))?;
            let listener = BnSessionListener::new_binder(Sessions(Arc::clone(self)),
                BinderFeatures::default());
            service.register_session_listener(3, Some(SessionListener::new_with_class(listener,
                "com.android.server.biometrics.log.BiometricContextProvider$3")))
        })();
        match result {
            Ok(()) => Ok(()),
            Err(error) if error.remote_exception => {
                let readout = native_framework::native_throwable_sdk::borrowed_readout(&error.original)
                    .ok_or_else(|| error.original.clone())?;
                unsafe { native_framework::native_log_output::write_exception_utf16(
                    native_framework::native_log_output::SYSTEM, 6,
                    &TAG.to_utf16_vec(),
                    &"Unable to register biometric context listener".to_utf16_vec(),
                    readout) }
                    .map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)?;
                Ok(())
            },
            Err(error) => Err(error.original),
        }
    }

    fn subscribe_dock_state(&self, context: &NativeApplicationContext,
        dock: &NativeBroadcastReceiverObject) -> Result<(), CallbackFailure> {
        let mut filter = native_framework::native_intent::IntentFilter::default();
        filter.add_action("android.intent.action.DOCK_EVENT");
        let receiver = runtime::platform_receiver_in_context(context, dock, None)?;
        receiver.register_filter(ReceiverRegistrationSpec { filter,
            package_name: context.package_name(), feature_id: context.attribution_tag().map(str::to_owned),
            receiver_id: Some(format!("{DOCK_CLASS}@{}", dock.identity_hash_code())),
            required_permission: None, user_id: context.user_id() as i32, flags: 0 })
            .map_err(runtime::ContextReceiverError::into_callback_failure)?;
        // Context owns the accepted dispatcher. No RAII unregister on this facade's Drop.
        Ok(())
    }

    /// Original session map read; retained reference is the same session value.
    pub fn session(&self, kind: i32) -> Option<Arc<SessionInfo>> {
        self.sessions.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&kind).cloned()
    }
    /// Original AOD state predicate.
    pub fn is_aod(&self) -> bool { self.display_state() == 4 }
    /// Original UNKNOWN/LOCKSCREEN/SCREENSAVER awake predicate.
    pub fn is_awake(&self) -> bool { matches!(self.display_state(), 0 | 1 | 3) }
    /// Original display state integer, without enum validation.
    pub fn display_state(&self) -> i32 { self.display_state.load(Ordering::SeqCst) }
    /// Original Dock receiver value.
    pub fn docked_state(&self) -> i32 { self.dock_state.load(Ordering::SeqCst) }
    /// Original fold callback value.
    pub fn fold_state(&self) -> i32 { self.fold_state.load(Ordering::SeqCst) }
    /// Original WindowManager.getDefaultDisplay().getState, queried at this point.
    pub fn display_on(&self) -> Result<bool, CallbackFailure> {
        let display = self.window_manager.context().display_no_verify()?.ok_or_else(null_pointer)?;
        Ok(native_framework::native_display_manager_global::display_state(&display)? == 2)
    }
    /// Original same Display.getRotation, not a newly allocated/default display cache.
    pub fn rotation(&self) -> Result<i32, CallbackFailure> {
        let display = self.window_manager.context().display_no_verify()?.ok_or_else(null_pointer)?;
        native_framework::native_display_manager_global::display_rotation(&display)
    }
    /// Original shared coordinator object.
    pub fn auth_session_coordinator(&self) -> Arc<AuthSessionCoordinator> {
        Arc::clone(&self.coordinator)
    }
    /// Original ConcurrentHashMap.put before the display-state race check.
    pub fn subscribe(&self, context: Arc<OperationContextExt>, consumer: OperationConsumer)
        -> Result<(), CallbackFailure> {
        let previous = self.subscribers.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(Arc::as_ptr(&context) as usize, (context.clone(), consumer.clone()));
        drop(previous);
        if context.display_state() != self.display_state() {
            context.update(self, context.crypto())?;
            consumer(context.aidl_context())?;
        }
        Ok(())
    }
    /// Original remove, releasing foreign consumer/state after the storage lock.
    pub fn unsubscribe(&self, context: &Arc<OperationContextExt>) {
        let previous = self.subscribers.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&(Arc::as_ptr(context) as usize));
        drop(previous);
    }
    fn notify_changed(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        if let Some(handler) = &self.handler {
            let owner = Arc::clone(self);
            match HandlerExecutor::new(handler).execute_fallible(move || owner.notify_subscribers()) {
                Ok(()) | Err(HandlerError::QueueClosed) => Ok(()), // original post(false) ignored.
                Err(HandlerError::CallbackFailed(error)) => Err(error),
                Err(error) => Err(CallbackFailure::new(error)),
            }
        } else { self.notify_subscribers() }
    }
    fn notify_subscribers(&self) -> Result<(), CallbackFailure> {
        // ConcurrentHashMap iteration is weakly consistent, not an all-entry strong
        // snapshot or a synchronized callback. Retain only the current entry, with
        // no storage lock across update/consumer and no tombstones retaining removals.
        let limit = self.subscribers.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .last_key_value().map(|(key, _)| *key);
        let mut previous = None;
        while let Some(limit) = limit {
            let next = {
                let subscribers = self.subscribers.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let range = match previous { Some(key) => (std::ops::Bound::Excluded(key),
                    std::ops::Bound::Included(limit)), None => (std::ops::Bound::Unbounded,
                    std::ops::Bound::Included(limit)) };
                subscribers.range(range).next().map(|(key, value)| (*key, value.clone()))
            };
            let Some((key, (context, consumer))) = next else { break; };
            previous = Some(key);
            context.update(self, context.crypto())?;
            consumer(context.aidl_context())?;
        }
        Ok(())
    }
}

struct ContextListener(Arc<BiometricContextProvider>);
impl Interface for ContextListener {}
impl IBiometricContextListener for ContextListener {
    fn on_fold_changed(&self, state: i32) -> Result<(), CallFailure> {
        self.0.fold_state.store(state, Ordering::SeqCst);
        Ok(())
    }
    fn on_display_state_changed(&self, state: i32) -> Result<(), CallFailure> {
        if self.0.display_state() != state {
            self.0.display_state.store(state, Ordering::SeqCst);
            self.0.notify_changed().map_err(CallFailure::local)?;
        }
        Ok(())
    }
}
struct Sessions(Arc<BiometricContextProvider>);
impl Interface for Sessions {}
impl ISessionListener for Sessions {
    fn on_session_started(&self, kind: i32, instance: Option<Arc<InstanceId>>)
        -> Result<(), CallFailure> {
        let previous = self.0.sessions.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(kind, Arc::new(SessionInfo::new(instance)));
        drop(previous);
        Ok(())
    }
    fn on_session_ended(&self, kind: i32, instance: Option<Arc<InstanceId>>)
        -> Result<(), CallFailure> {
        let previous = self.0.sessions.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&kind);
        if let (Some(previous), Some(instance)) = (previous, instance) {
            if previous.id().map_err(CallFailure::local)? != instance.id() {
                native_framework::native_log_output::warning_nullable(
                    native_framework::native_log_output::SYSTEM,
                    Some(&TAG.to_utf16_vec()),
                    Some(&"session id mismatch".to_utf16_vec()))
                    .map_err(CallFailure::local)?;
            }
        }
        Ok(())
    }
}
struct DockReceiver(Arc<BiometricContextProvider>);
impl NativeBroadcastReceiver for DockReceiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery, _: &mut BroadcastPendingResult)
        -> Result<(), ReceiverCallbackError> {
        self.0.dock_state.store(delivery.intent.extra_dock_state.unwrap_or(0), Ordering::SeqCst);
        Ok(())
    }
}
fn null_pointer() -> CallbackFailure { native_framework::native_throwable_sdk::null_pointer_failure() }
