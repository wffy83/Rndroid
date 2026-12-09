// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ConditionProviderService's original Binder-to-Handler ingress. Concrete provider state and
//! callbacks stay in their provider owner. NMS notification/unbind clients are not attached yet.
#[cfg(native_framework_libcore)]
use crate::native_framework_service_manager;
#[cfg(not(native_framework_libcore))]
use native_framework_service_manager_client as native_framework_service_manager;
use binder::{BinderFeatures, ExceptionCode, Interface, Strong};
use native_condition_provider_aidl::aidl::android::service::notification::IConditionProvider::{
    BnConditionProvider, IConditionProvider,
};
use crate::native_notification_condition::Condition;
use native_notification_manager_aidl::aidl::android::app::nativenotification::NativeCondition::NativeCondition;
use crate::native_notification_manager_client::NotificationInterface;
use native_handler_runtime::{CallbackFailure, HandlerError, Looper, MessageOptions,
    TypedEventDispatcher, TypedHandler};
use crate::native_uri::StringUri;
use std::sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex};

/// Implemented by the original concrete provider, not by a shared condition authority.
pub trait ProviderCallbacks: Send + Sync + 'static {
    /// Runs on the service's construction Looper after ON_CONNECTED.
    fn on_connected(&self) -> Result<(), CallbackFailure>;
    /// Receives the original nullable URI, without new validation or permission checks.
    fn on_subscribe(&self, id: Option<StringUri>) -> Result<(), CallbackFailure>;
    /// Receives the original nullable URI for cancellation.
    fn on_unsubscribe(&self, id: Option<StringUri>) -> Result<(), CallbackFailure>;
}

enum Event { Connected, Subscribe(Option<StringUri>), Unsubscribe(Option<StringUri>) }
struct Dispatch {
    connected: Arc<AtomicBool>,
    tag: String,
    callbacks: Arc<dyn ProviderCallbacks>,
}
impl TypedEventDispatcher<Event> for Dispatch {
    fn dispatch(&self, event: Event) {
        if !self.connected.load(Ordering::Relaxed) { return; }
        let (name, result) = match event {
            Event::Connected => ("onConnected", self.callbacks.on_connected()),
            Event::Subscribe(id) => ("onSubscribe", self.callbacks.on_subscribe(id)),
            Event::Unsubscribe(id) => ("onUnsubscribe", self.callbacks.on_unsubscribe(id)),
        };
        // H.handleMessage catches owner callback failures here; they do not terminate the
        // Looper, change connection state, or become an error reply to the oneway caller.
        if let Err(error) = result {
            crate::native_log_output::warning(crate::native_log_output::MAIN, &self.tag,
                &format!("Error running {name}: {error}"));
        }
    }
}

struct Provider {
    connected: Arc<AtomicBool>,
    handler: TypedHandler<Event>,
}
impl Interface for Provider {}
impl Provider {
    fn enqueue(&self, what: i32, event: Event) -> binder::Result<()> {
        match self.handler.send(event, MessageOptions { what, ..MessageOptions::default() }) {
            // Message.sendToTarget discards sendMessage's false result on a quitting queue.
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(binder::Status::new_exception_str(
                binder::ExceptionCode::ILLEGAL_STATE, Some(&error.to_string()))),
        }
    }
}
impl IConditionProvider for Provider {
    fn r#onConnected(&self) -> binder::Result<()> {
        self.connected.store(true, Ordering::Relaxed);
        self.enqueue(1, Event::Connected)
    }
    fn r#onSubscribe(&self, id: Option<&[u16]>) -> binder::Result<()> {
        self.enqueue(3, Event::Subscribe(id.map(|id| StringUri::parse_utf16(id.to_vec()))))
    }
    fn r#onUnsubscribe(&self, id: Option<&[u16]>) -> binder::Result<()> {
        self.enqueue(4, Event::Unsubscribe(id.map(|id| StringUri::parse_utf16(id.to_vec()))))
    }
}

/// Base service fields. A retained Binder retains the same dispatcher/concrete callbacks even
/// if the wrapper is dropped; there is no Binder-to-wrapper strong-reference cycle.
pub struct ConditionProviderService {
    connected: Arc<AtomicBool>,
    tag: String,
    handler: TypedHandler<Event>,
    provider: Mutex<Option<Strong<dyn IConditionProvider>>>,
    // ConditionProviderService.mNoMan belongs to this instance, not to the process-static
    // NotificationManager.sService used by ordinary Context NotificationManager clients.
    notification_manager: Mutex<Option<NotificationInterface>>,
}
impl ConditionProviderService {
    /// Original `new H()` uses construction-thread Looper, not the main/shared background
    /// queue or a newly created thread. Missing Looper is a construction failure.
    pub fn new(class_name: &str, callbacks: Arc<dyn ProviderCallbacks>) -> Result<Self, String> {
        let queue = Looper::current_queue().ok_or_else(||
            "Can't create handler inside thread that has not called Looper.prepare()".to_owned())?;
        let connected = Arc::new(AtomicBool::new(false));
        let tag = format!("ConditionProviderService[{class_name}]");
        let handler = queue.create_handler(false, false).typed(Arc::new(Dispatch {
            connected: connected.clone(), tag: tag.clone(), callbacks,
        }));
        Ok(Self { connected, tag, handler, provider: Mutex::new(None),
            notification_manager: Mutex::new(None) })
    }

    /// onBind returns one stable Binder; it neither connects the provider nor sends a callback.
    pub fn on_bind(&self) -> Strong<dyn IConditionProvider> {
        let mut provider = self.provider.lock().unwrap_or_else(|e| e.into_inner());
        provider.get_or_insert_with(|| BnConditionProvider::new_binder(Provider {
            connected: self.connected.clone(), handler: self.handler.clone(),
        }, BinderFeatures::default())).clone()
    }

    /// Original isBound diagnostics and connection flag, including before first onConnected.
    pub fn is_bound(&self) -> bool {
        if !self.connected.load(Ordering::Relaxed) {
            crate::native_log_output::warning(crate::native_log_output::MAIN, &self.tag,
                "Condition provider service not yet bound.");
        }
        self.connected.load(Ordering::Relaxed)
    }

    fn notification_interface(&self)
        -> Result<Option<NotificationInterface>, CallbackFailure> {
        if let Some(service) = self.notification_manager.lock()
            .unwrap_or_else(|e| e.into_inner()).clone() {
            return Ok(Some(service));
        }
        // Java caches only a non-null result. This is a separate service-manager lookup from
        // the Framework NotificationManager class's static getService cache.
        let service: Option<NotificationInterface> =
            native_framework_service_manager::get_service("notification")
            .map_err(CallbackFailure::new)?
            .map(|binder| crate::native_notification_manager_client::as_interface(binder).map_err(CallbackFailure::new))
            .transpose()?;
        if let Some(service) = service.as_ref() {
            let mut cached = self.notification_manager.lock().unwrap_or_else(|e| e.into_inner());
            if cached.is_none() { *cached = Some(service.clone()); }
        }
        Ok(service)
    }

    /// `notifyConditions`: test connection before the nullable-array test, then use this
    /// provider's stable Binder token and its own lazy notification-service reference.
    /// The remote call is oneway. Only the original checked RemoteException is caught and
    /// logged here; all other failures reach the provider H callback boundary.
    pub fn notify_conditions(&self, package: &str,
        conditions: Option<&[Condition]>) -> Result<(), CallbackFailure> {
        if !self.is_bound() { return Ok(()); }
        let Some(conditions) = conditions else { return Ok(()); };
        let service = self.notification_interface()?.ok_or_else(|| CallbackFailure::new(
            binder::Status::new_exception_str(ExceptionCode::NULL_POINTER,
                Some("ConditionProviderService notification service is null"))))?;
        let provider = self.on_bind().as_binder();
        let wire: Vec<_> = conditions.iter().map(|condition| Some(NativeCondition {
            idUtf16: condition.id().as_utf16().iter().map(|unit| i32::from(*unit)).collect(),
            summaryUtf16: condition.summary().iter().map(|unit| i32::from(*unit)).collect(),
            line1Utf16: condition.line1().map(|value| value.iter().map(|unit| i32::from(*unit)).collect()),
            line2Utf16: condition.line2().map(|value| value.iter().map(|unit| i32::from(*unit)).collect()),
            icon: condition.icon(), state: condition.state(), flags: condition.flags(),
        })).collect();
        // Java's INotificationManager accepts nullable pkg/provider/array even though this
        // provider supplies all three. Keep the transport shape so null callers reach NMS's
        // original token, permission and array checks in their original order.
        match service.notifyConditions(Some(package), Some(&provider), Some(&wire)) {
            Ok(()) => Ok(()),
            Err(error) if native_binder_death::is_remote_aidl_exception_status(&error) => {
                crate::native_log_output::debug(crate::native_log_output::MAIN, &self.tag,
                    &format!("Unable to contact notification manager: {error}"));
                Ok(())
            }
            Err(error) => Err(native_binder_death::failure::status_to_callback_failure(error)),
        }
    }

    /// Original singular null guard, then delegation to the plural method.
    pub fn notify_condition(&self, package: &str,
        condition: Option<&Condition>) -> Result<(), CallbackFailure> {
        let Some(condition) = condition else { return Ok(()); };
        self.notify_conditions(package, Some(std::slice::from_ref(condition)))
    }
}
