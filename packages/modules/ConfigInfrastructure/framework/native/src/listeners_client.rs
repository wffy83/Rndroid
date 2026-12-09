// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure SDK listener identities and consumer-local Executor overrides; tables remain in ConfigInfra.
use super::listener_abi::*;
use binder::Status;
use native_device_config_sdk_abi::listener_result::{report, invoke};
use native_handler_runtime::{HandlerError, HandlerExecutor};
use native_device_config_values::NativeDeviceConfigProperties;
use std::{ffi::c_void, sync::Arc};
extern "C" {
    fn native_device_config_sdk_current_add_listener(id: u64, namespace: View,
        callback: Listener, source: *const native_device_config_sdk_abi::Reference, error: ErrorSink) -> bool;
    fn native_device_config_remove_listener(id: u64, error: ErrorSink) -> bool;
    fn native_device_config_sdk_system_add_listener(source: *const native_device_config_sdk_abi::SystemSource,
        id: u64, namespace: View, callback: Listener, error: ErrorSink) -> bool;
    fn native_device_config_sdk_app_add_listener(application: *const native_application_context_sdk::ApplicationReference, user: i32, target: i32,
        id: u64, namespace: View, callback: Listener, error: ErrorSink) -> bool;
}
/// Original OnPropertiesChangedListener; the same Arc denotes the same listener identity.
pub trait NativeDeviceConfigChangeListener: Send + Sync + 'static {
    /// Receives the original properties snapshot on the caller's chosen Executor.
    fn on_properties_changed(&self, properties: NativeDeviceConfigProperties);
}
impl<F: Fn(NativeDeviceConfigProperties) + Send + Sync + 'static> NativeDeviceConfigChangeListener
    for F
{
    fn on_properties_changed(&self, properties: NativeDeviceConfigProperties) {
        self(properties);
    }
}
struct Callback {
    submit: Box<dyn Fn(NativeDeviceConfigProperties) -> binder::Result<()> + Send + Sync>,
}
unsafe extern "C" fn retain_callback(raw: *mut c_void) {
    Arc::increment_strong_count(raw.cast::<Callback>());
}
unsafe extern "C" fn release_callback(raw: *mut c_void) {
    Arc::decrement_strong_count(raw.cast::<Callback>());
}
unsafe extern "C" fn execute(
    raw: *mut c_void,
    properties: *const Properties,
    error: ErrorSink,
) -> bool {
    let callback = &*raw.cast::<Callback>();
    let properties = &*properties;
    let values = if properties.len == 0 { &[] }
        else { std::slice::from_raw_parts(properties.values, properties.len) };
    let properties = NativeDeviceConfigProperties {
        namespace: properties.namespace.text().to_owned(),
        generation: properties.generation,
        properties: values
            .iter()
            .map(|entry| {
                (
                    entry.key.text().to_owned(),
                    entry.has_value.then(|| entry.value.text().to_owned()),
                )
            })
            .collect(),
    };
    report((callback.submit)(properties), error)
}

/// Caller override whose original failure escapes through the same Handler dispatch.
pub type HandlerListener = dyn Fn(NativeDeviceConfigProperties) -> Result<(), native_handler_runtime::CallbackFailure>
    + Send
    + Sync;
enum ListenerIdentity {
    Plain(Arc<dyn NativeDeviceConfigChangeListener>),
    Handler(Arc<HandlerListener>),
}
impl ListenerIdentity {
    fn id(&self) -> u64 {
        match self {
            Self::Plain(listener) => Arc::as_ptr(listener) as *const () as u64,
            Self::Handler(listener) => Arc::as_ptr(listener) as *const () as u64,
        }
    }
}
/// A reference to the original listener, not an RAII subscription. DeviceConfig's static table
/// retains listeners until explicit removal; dropping a caller's reference must not unregister.
pub struct NativeDeviceConfigListenerRegistration {
    identity: ListenerIdentity,
}
impl NativeDeviceConfigListenerRegistration {
    /// Removes this same listener identity from the original static registration table.
    pub fn unregister(&self) -> binder::Result<()> {
        invoke(|error| unsafe { native_device_config_remove_listener(self.identity.id(), error) })
    }
}
/// Original caller-supplied Executor. Only its local override crosses the callback view;
/// listener/namespace membership and observer registration stay with the class owner.
pub fn register_namespace_listener(
    source: &native_device_config_sdk_abi::SystemSource,
    namespace: &str,
    executor: Arc<dyn native_handler_runtime::Executor>,
    listener: Arc<dyn NativeDeviceConfigChangeListener>,
) -> binder::Result<NativeDeviceConfigListenerRegistration> {
    let identity = ListenerIdentity::Plain(listener.clone());
    let callback = Arc::new(Callback {
        submit: Box::new(move |properties| {
            let listener = listener.clone();
            executor.execute(Box::new(move || listener.on_properties_changed(properties)))
                .map_err(|error| native_binder_failure_sdk::callback_failure_to_status(
                    error.into_callback_failure()))
        }),
    });
    register_callback(namespace, identity, callback, |id, callback, error| unsafe {
        native_device_config_sdk_system_add_listener(source, id, View::of(namespace), callback, error)
    })
}
    /// Concrete Context.mainExecutor projection: the same Handler/one post, with unchecked
    /// consumer errors returned to its existing Looper dispatch instead of panic or swallowing.
pub fn register_handler_namespace_listener(
    source: &native_device_config_sdk_abi::SystemSource,
        namespace: &str,
        executor: native_handler_runtime::HandlerExecutor,
        listener: Arc<HandlerListener>,
    ) -> binder::Result<NativeDeviceConfigListenerRegistration> {
        NativeDeviceConfigListenerRegistration::register_handler_with_outward(
            source,namespace,executor,listener.clone(),listener)
    }
impl NativeDeviceConfigListenerRegistration {
    /// Same original listener identity, with its outward callback lease. The
    /// returned handle may be an inward original field; it must not retain
    /// that complete enclosing owner through a permanent owner -> field ->
    /// owner cycle. Only the real static table and accepted Executor work keep
    /// the outward value, through callback/error and foreign release RETURN.
    /// No second membership, identity or executor is introduced.
    pub fn register_handler_with_outward(
        source:&native_device_config_sdk_abi::SystemSource,namespace:&str,
        executor:HandlerExecutor,listener:Arc<HandlerListener>,outward:Arc<HandlerListener>)
        ->binder::Result<Self>{
        let identity = ListenerIdentity::Handler(listener);
        let callback = Arc::new(Callback {
            submit: Box::new(move |properties| {
                let listener = outward.clone();
                executor
                    .execute_fallible_original(move || listener(properties))
                    .map_err(native_binder_failure_sdk::callback_failure_to_status)
            }),
        });
        register_callback(namespace, identity, callback, |id, callback, error| unsafe {
            native_device_config_sdk_system_add_listener(source, id, View::of(namespace), callback, error)
        })
    }
}
/// AssistantSettings.this::postToHandler ignores Handler.post's boolean result. The listener
/// object remains in DeviceConfig's one process-static table until explicit removal.
impl super::ApplicationDeviceConfig {
    /// Registers the same listener on the Application's original Handler-backed Executor.
    pub fn register_handler_namespace_listener(
        &self,
        namespace: &str,
        target_sdk: i32,
        executor: HandlerExecutor,
        listener: Arc<HandlerListener>,
    ) -> binder::Result<NativeDeviceConfigListenerRegistration> {
        let identity = ListenerIdentity::Handler(listener.clone());
        let callback = Arc::new(Callback {
            submit: Box::new(move |properties| {
                let listener = listener.clone();
                match executor.execute_fallible(move || listener(properties)) {
                    Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
                    Err(HandlerError::CallbackFailed(failure)) => Err(
                        native_binder_failure_sdk::callback_failure_to_status(failure),
                    ),
                    Err(HandlerError::NullTokenOnSharedHandler) => {
                        Err(Status::from(binder::StatusCode::INVALID_OPERATION))
                    }
                }
            }),
        });
        register_callback(namespace, identity, callback, |id, callback, error| unsafe {
            native_device_config_sdk_app_add_listener(&self.application, self.user_id,
                target_sdk, id, View::of(namespace), callback, error)
        })
    }
    /// Registers the original Application listener with HandlerExecutor.execute semantics.
    /// Unlike an AssistantSettings Handler.post override, executor rejection escapes through
    /// the same callback failure carrier; no service/identity projection is substituted.
    pub fn register_executor_namespace_listener(
        &self,
        namespace: &str,
        target_sdk: i32,
        executor: HandlerExecutor,
        listener: Arc<HandlerListener>,
    ) -> binder::Result<NativeDeviceConfigListenerRegistration> {
        let identity = ListenerIdentity::Handler(listener.clone());
        let callback = Arc::new(Callback {
            submit: Box::new(move |properties| {
                let listener = listener.clone();
                executor.execute_fallible_original(move || listener(properties))
                    .map_err(native_binder_failure_sdk::callback_failure_to_status)
            }),
        });
        register_callback(namespace, identity, callback, |id, callback, error| unsafe {
            native_device_config_sdk_app_add_listener(&self.application, self.user_id,
                target_sdk, id, View::of(namespace), callback, error)
        })
    }
}

/// Original static API with the caller's actual ShellExecutor override, not generic Handler.post.
/// The same listener Arc remains its identity; dropping the result does not unregister.
pub fn register_current_namespace_listener(namespace: &str, listener: Arc<HandlerListener>,
    source: &native_device_config_sdk_abi::Reference) -> binder::Result<NativeDeviceConfigListenerRegistration> {
    let identity = ListenerIdentity::Handler(listener.clone());
    let callback = Arc::new(Callback { submit: Box::new(move |properties|
        listener(properties).map_err(native_binder_failure_sdk::callback_failure_to_status)) });
    register_callback(namespace, identity, callback, |id, callback, error| unsafe {
        native_device_config_sdk_current_add_listener(id, View::of(namespace), callback, source, error)
    })
}
fn register_callback(
    _namespace: &str, identity: ListenerIdentity, callback: Arc<Callback>,
    add: impl FnOnce(u64, Listener, ErrorSink) -> bool,
) -> binder::Result<NativeDeviceConfigListenerRegistration> {
    let id = identity.id();
    let context = Arc::as_ptr(&callback).cast_mut().cast();
    invoke(|error| add(id, Listener { context, retain: retain_callback,
        release: release_callback, execute }, error))?;
    Ok(NativeDeviceConfigListenerRegistration { identity })
}
