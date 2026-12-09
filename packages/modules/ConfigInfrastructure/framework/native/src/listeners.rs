// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original DeviceConfig.handleChange and namespace observer leases.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{listener_abi::*, ApplicationDeviceConfig};
use super::super::listener_owner::{native_device_config_add_listener, native_device_config_dispatch};
use binder::{ExceptionCode, Status};
use native_device_config_sdk_abi::listener_result::{report, invoke};
use native_context_content_sdk::{ContentResolver, NativeContentObserverTransport};
use native_device_config_values::NativeDeviceConfigProperties;
use std::{collections::BTreeMap, ffi::c_void, sync::{Arc, Mutex}};
/// Original registering source; the static table retains its original read capability.
pub trait ObserverConfigReader: Send + Sync {
    fn read_properties(&self, namespace: &str) -> binder::Result<NativeDeviceConfigProperties>;
    fn user_id(&self) -> i32;
    fn target_sdk(&self) -> binder::Result<i32>;
    fn resolver(&self) -> binder::Result<ContentResolver>;
}
/// Calls the same listener table before any observer registration, preserving partial insertion.
/// # Safety
/// Callback and namespace/error views remain live during synchronous insertion and registration.
pub unsafe fn add_listener(reader: Arc<dyn ObserverConfigReader>, id: u64, namespace: View,
    callback: Listener, error: ErrorSink) -> bool {
    native_device_config_add_listener(id, namespace, callback,
        (&reader as *const Arc<dyn ObserverConfigReader>).cast_mut().cast(), register_observer, error)
}
/// Application branch of the same original Settings.Config source.
pub fn app_reader(config: ApplicationDeviceConfig, target_sdk: i32) -> Arc<dyn ObserverConfigReader> {
    Arc::new(AppReader { config, target_sdk: Some(target_sdk) })
}
/// Original static registration obtains target policy from the actual Application Context.
pub fn app_reader_current(config: ApplicationDeviceConfig) -> Arc<dyn ObserverConfigReader> {
    Arc::new(AppReader { config, target_sdk: None })
}
struct AppReader { config: ApplicationDeviceConfig, target_sdk: Option<i32> }
impl ObserverConfigReader for AppReader {
    fn user_id(&self) -> i32 { self.config.user_id() }
    fn target_sdk(&self) -> binder::Result<i32> {
        if let Some(target) = self.target_sdk { return Ok(target); }
        let context = self.config.application().application_context()
            .map_err(runtime_error)?.ok_or_else(|| Status::new_exception_str(
                ExceptionCode::NULL_POINTER, Some("Application context is null")))?;
        native_context_content_sdk::application_target_sdk(context.as_abi())
            .map_err(native_context_content_sdk::Error::into_status)
    }
    fn read_properties(&self, namespace: &str) -> binder::Result<NativeDeviceConfigProperties> {
        self.config.read_properties(namespace, &[]).map_err(native_settings_config_sdk::AppError::into_status)
    }
    fn resolver(&self) -> binder::Result<ContentResolver> {
        let context = self.config.application().application_context()
            .map_err(runtime_error)?.ok_or_else(|| Status::new_exception_str(
                ExceptionCode::NULL_POINTER, Some("Application context is null")))?;
        native_context_content_sdk::content_resolver(context.as_abi()).map_err(native_context_content_sdk::Error::into_status)
    }
}
struct Transport {
    client: Mutex<Option<Arc<dyn ObserverConfigReader>>>,
}
impl Transport {
    fn on_change(&self, uris: &[native_context_content_sdk::ContentUri]) -> binder::Result<()> {
        // ContentObserver's base overload visits each Uri, then DeviceConfig.handleChange.
        let client = self
            .client
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        let Some(client) = client else { return Ok(()); };
        for uri in uris {
            let segments = uri.path_segments().map_err(native_context_content_sdk::Error::into_status)?;
            let namespace = segments
                .get(1)
                .ok_or_else(|| runtime_error("DeviceConfig URI has no namespace"))?;
            let namespace = String::from_utf16_lossy(namespace);
            // Reread before sLock, and suppress only the original SecurityException.
            let all = match client.read_properties(&namespace) {
                Ok(all) => all,
                Err(error) if native_binder_failure_sdk::parcel_catch_membership(&error)
                    == Some(native_binder_failure_sdk::CatchMembership::Security) => {
                    native_log_sdk::error("DeviceConfig",
                        "OnPropertyChangedListener update failed: permission violation.",
                    );
                    continue;
                }
                Err(error) => return Err(error),
            };
            let changed: BTreeMap<String, Option<String>> = segments
                .iter()
                .skip(2)
                .map(|key| {
                    let key = String::from_utf16_lossy(key);
                    let value = all.properties.get(&key).cloned().flatten();
                    (key, value)
                })
                .collect();
            let values: Vec<_> = changed
                .iter()
                .map(|(key, value)| Property {
                    key: View::of(key),
                    value: View::of(value.as_deref().unwrap_or("")),
                    has_value: value.is_some(),
                })
                .collect();
            let properties = Properties {
                namespace: View::of(&namespace),
                generation: all.generation,
                values: values.as_ptr(),
                len: values.len(),
            };
            invoke(|error| unsafe { native_device_config_dispatch(&properties, error) })?;
        }
        Ok(())
    }
}

struct ObserverLease {
    observer: Mutex<Option<Arc<NativeContentObserverTransport>>>,
    transport: Arc<Transport>,
    resolver: ContentResolver,
}
// API: M:android.provider.DeviceConfig#addOnPropertiesChangedListener(String,java.util.concurrent.Executor,android.provider.DeviceConfig.OnPropertiesChangedListener)
unsafe extern "C" fn register_observer(raw: *mut c_void, namespace: View,
    output: *mut Observer, error: ErrorSink) -> bool {
    let client = &*raw.cast::<Arc<dyn ObserverConfigReader>>();
    let user = client.user_id();
    let target = client.target_sdk();
    report((|| {
        let target = target?;
        let transport = Arc::new(Transport { client: Mutex::new(Some(client.clone())) });
        let callback = transport.clone();
        let observer = NativeContentObserverTransport::new_fallible_direct_original(Arc::new(move |change| {
            callback.on_change(&change.uris).map_err(native_binder_failure_sdk::status_to_callback_failure)
        })).map_err(native_context_content_sdk::Error::into_status)?;
        let uri = native_context_content_sdk::ContentUri::parse(format!("content://settings/config/{}",
            native_context_content_sdk::ContentUri::encode(Some(&namespace.text().to_utf16_vec()))
                .map_err(native_context_content_sdk::Error::into_status)?
                .expect("Uri.encode(non-null) returns non-null")))
            .map_err(native_context_content_sdk::Error::into_status)?;
        let resolver = client.resolver()?;
        let service = resolver.retained_service().map_err(native_context_content_sdk::Error::into_status)?;
        resolver.register_retained_content_observer(&service, &uri, true, observer.clone(), user, target)
            .map_err(native_context_content_sdk::Error::into_status)?;
        *output = Observer { context: Box::into_raw(Box::new(ObserverLease {
            observer: Mutex::new(Some(observer)), transport, resolver })).cast(),
            unregister: unregister_observer, release: release_observer };
        Ok(())
    })(), error)
}
// API: M:android.provider.DeviceConfig#removeOnPropertiesChangedListener(android.provider.DeviceConfig.OnPropertiesChangedListener)
unsafe extern "C" fn unregister_observer(raw: *mut c_void, error: ErrorSink) -> bool {
    let lease = &*raw.cast::<ObserverLease>();
    lease.transport.client.lock().unwrap_or_else(|error| error.into_inner()).take();
    let observer = lease.observer.lock().unwrap_or_else(|error| error.into_inner()).take();
    report(match observer {
        None => Ok(()),
        Some(observer) => lease.resolver.unregister_content_observer(&observer)
            .map_err(native_context_content_sdk::Error::into_status),
    }, error)
}
// API: M:android.provider.DeviceConfig#removeOnPropertiesChangedListener(android.provider.DeviceConfig.OnPropertiesChangedListener)
unsafe extern "C" fn release_observer(raw: *mut c_void) {
    drop(Box::from_raw(raw.cast::<ObserverLease>()));
}
fn runtime_error(message: impl AsRef<str>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(message.as_ref()))
}

/// Original static API's source lookup, invoked only for a NEW namespace after listener put.
pub type ObserverFactory = dyn Fn() -> binder::Result<Arc<dyn ObserverConfigReader>> + Send + Sync;
/// Same listener table/lock; the factory is a synchronous stack loan, never queued.
/// # Safety
/// Original listener/error views remain live until this insertion/registration returns.
pub unsafe fn add_listener_deferred(factory: Arc<ObserverFactory>, id: u64, namespace: View,
    callback: Listener, error: ErrorSink) -> bool {
    native_device_config_add_listener(id, namespace, callback,
        (&factory as *const Arc<ObserverFactory>).cast_mut().cast(), register_observer_deferred, error)
}
// API: M:android.provider.DeviceConfig#addOnPropertiesChangedListener(String,java.util.concurrent.Executor,android.provider.DeviceConfig.OnPropertiesChangedListener)
unsafe extern "C" fn register_observer_deferred(raw: *mut c_void, namespace: View,
    output: *mut Observer, error: ErrorSink) -> bool {
    report((|| {
        // DeviceConfig.incrementNamespace creates ContentObserver(null) BEFORE
        // Settings.Config queries currentApplication/getContentResolver.
        let transport = Arc::new(Transport { client: Mutex::new(None) });
        let same = transport.clone();
        let observer = NativeContentObserverTransport::new_fallible_direct_original(Arc::new(move |change| {
            same.on_change(&change.uris).map_err(native_binder_failure_sdk::status_to_callback_failure)
        })).map_err(native_context_content_sdk::Error::into_status)?;
        let client = (*raw.cast::<Arc<ObserverFactory>>())()?;
        let resolver = client.resolver()?;
        let uri = native_context_content_sdk::ContentUri::parse(format!("content://settings/config/{}",
            native_context_content_sdk::ContentUri::encode(Some(&namespace.text().to_utf16_vec()))
                .map_err(native_context_content_sdk::Error::into_status)?
                .expect("Uri.encode(non-null) returns non-null")))
            .map_err(native_context_content_sdk::Error::into_status)?;
        let user = client.user_id();
        let service = resolver.retained_service().map_err(native_context_content_sdk::Error::into_status)?;
        let target = client.target_sdk()?;
        *transport.client.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(client);
        resolver.register_retained_content_observer(&service, &uri, true, observer.clone(), user, target)
            .map_err(native_context_content_sdk::Error::into_status)?;
        output.write(Observer { context: Box::into_raw(Box::new(ObserverLease {
            observer: Mutex::new(Some(observer)), transport, resolver })).cast(),
            unregister: unregister_observer, release: release_observer });
        Ok(())
    })(), error)
}
