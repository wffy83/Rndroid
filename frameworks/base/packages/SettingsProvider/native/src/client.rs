// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Process-shared DeviceConfig read client for the extension on AOSP service `device_config`.
//!
//! Clones share one death-aware proxy cache. A dead in-flight transaction is returned to its
//! caller unchanged; only the next operation resolves the restarted raw Binder and extension.

#[cfg(target_os = "android")]
use native_framework::native_content_runtime;

use binder::binder_impl::IBinderInternal;
use binder::{DeathRecipient, IBinder, StatusCode, Strong};
use native_content_runtime::{ContentError, NativeContentResolver, ProviderLease, ProviderReference};
use native_settings_provider_read_aidl::aidl::com::android::providers::settings::nativesettings::INativeDeviceConfigRead::INativeDeviceConfigRead;
use native_settings_provider_read_aidl::aidl::com::android::providers::settings::nativesettings::NativeDeviceConfigProperties::NativeDeviceConfigProperties as WireDeviceConfigProperties;
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

/// API-34 `ServiceManager` name registered by `SettingsProvider` for `DeviceConfigService`.
pub const DEVICE_CONFIG_SERVICE_NAME: &str = "device_config";
/// API-34 `DeviceConfig.NAMESPACE_PRIVACY`.
pub const DEVICE_CONFIG_NAMESPACE_PRIVACY: &str = "privacy";
/// API-34 `SafetyLabelConstants.SAFETY_LABEL_CHANGE_NOTIFICATIONS_ENABLED`.
pub const SAFETY_LABEL_CHANGE_NOTIFICATIONS_ENABLED: &str =
    "safety_label_change_notifications_enabled";
/// Default passed by `BroadcastHelper.isPrivacySafetyLabelChangeNotificationsEnabled`.
pub const SAFETY_LABEL_CHANGE_NOTIFICATIONS_DEFAULT: bool = true;

pub use native_device_config_values::{NativeDeviceConfigValue, NativeDeviceConfigSnapshot,
    NativeDeviceConfigProperties, NativeDeviceConfigBooleanSnapshot};

struct ClientConnection {
    id: u64,
    service: Strong<dyn INativeDeviceConfigRead>,
    death_recipient: Option<DeathRecipient>,
}

impl Drop for ClientConnection {
    fn drop(&mut self) {
        let Some(mut recipient) = self.death_recipient.take() else {
            return;
        };
        let mut binder = self.service.as_binder();
        let _ = binder.unlink_to_death(&mut recipient);
    }
}

#[derive(Default)]
struct ClientConnectionState {
    connection: Option<ClientConnection>,
    pending_connection_ids: BTreeSet<u64>,
    deaths_before_install: BTreeSet<u64>,
}

struct ClientInner {
    resolve_service_manager: bool,
    resolver: Option<NativeContentResolver>,
    config_provider: Mutex<Option<Arc<ProviderLease>>>,
    calling_package: String,
    connection: Mutex<ClientConnectionState>,
    next_connection_id: AtomicU64,
}

fn lock_connection(inner: &ClientInner) -> MutexGuard<'_, ClientConnectionState> {
    inner
        .connection
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Lazy Settings client whose sole ServiceManager lookup is Android's existing `device_config`.
#[derive(Clone)]
pub struct NativeDeviceConfigClient {
    inner: Arc<ClientInner>,
}

impl NativeDeviceConfigClient {
    /// Creates a lazy ServiceManager-backed client shared by all clones.
    pub fn connect(calling_package: impl Into<String>) -> binder::Result<Self> {
        let calling_package = validate_calling_package(calling_package.into())?;
        Ok(Self {
            inner: Arc::new(ClientInner {
                resolve_service_manager: true,
                resolver: None,
                config_provider: Mutex::new(None),
                calling_package,
                connection: Mutex::new(ClientConnectionState::default()),
                next_connection_id: AtomicU64::new(1),
            }),
        })
    }

    /// System-server Config uses the existing ActivityThread resolver and one retained holder.
    /// Early acquisition errors precede the SettingsProvider extension lookup, as in AOSP.
    pub fn connect_with_resolver(calling_package: impl Into<String>, resolver: NativeContentResolver)
        -> binder::Result<Self> {
        let calling_package = validate_calling_package(calling_package.into())?;
        Ok(Self { inner: Arc::new(ClientInner {
            resolve_service_manager: true, resolver: Some(resolver),
            config_provider: Mutex::new(None), calling_package,
            connection: Mutex::new(ClientConnectionState::default()),
            next_connection_id: AtomicU64::new(1),
        }) })
    }

    /// Wraps an injected endpoint while preserving death/resource behavior.
    pub fn new(
        service: Strong<dyn INativeDeviceConfigRead>,
        calling_package: impl Into<String>,
    ) -> binder::Result<Self> {
        let calling_package = validate_calling_package(calling_package.into())?;
        let client = Self {
            inner: Arc::new(ClientInner {
                resolve_service_manager: false,
                resolver: None,
                config_provider: Mutex::new(None),
                calling_package,
                connection: Mutex::new(ClientConnectionState::default()),
                next_connection_id: AtomicU64::new(1),
            }),
        };
        client.install_connection(service)?;
        Ok(client)
    }

    /// Reads one live property while retaining absent separately from present-null.
    pub fn read_property(
        &self,
        namespace: &str,
        name: &str,
    ) -> binder::Result<NativeDeviceConfigValue> {
        self.read_property_snapshot(namespace, name)
            .map(|snapshot| snapshot.value)
    }

    /// Atomically reads one property and its namespace-prefix generation.
    pub fn read_property_snapshot(
        &self,
        namespace: &str,
        name: &str,
    ) -> binder::Result<NativeDeviceConfigSnapshot> {
        let value = self
            .call(|service| service.r#readProperty(namespace, name, &self.inner.calling_package))?;
        let generation = u64::try_from(value.r#generation).map_err(|_| {
            binder::Status::new_exception_str(
                binder::ExceptionCode::ILLEGAL_STATE,
                Some("DeviceConfig owner returned a negative namespace generation"),
            )
        })?;
        let value = if value.r#present {
            NativeDeviceConfigValue::Present(value.r#value)
        } else {
            NativeDeviceConfigValue::Absent
        };
        Ok(NativeDeviceConfigSnapshot { generation, value })
    }

    /// Atomically reads requested keys, or the complete namespace when `names` is empty.
    pub fn read_properties(
        &self,
        namespace: &str,
        names: &[&str],
    ) -> binder::Result<NativeDeviceConfigProperties> {
        let names = names
            .iter()
            .map(|name| (*name).to_owned())
            .collect::<Vec<_>>();
        let properties = self.call(|service| {
            service.r#readProperties(namespace, &names, &self.inner.calling_package)
        })?;
        let properties = device_config_properties_from_wire(&properties)?;
        if properties.namespace != namespace {
            return Err(binder::Status::new_exception_str(
                binder::ExceptionCode::ILLEGAL_STATE,
                Some("DeviceConfig owner returned the wrong namespace"),
            ));
        }
        if !names.is_empty()
            && properties
                .properties
                .keys()
                .any(|name| !names.iter().any(|requested| requested == name))
        {
            return Err(binder::Status::new_exception_str(
                binder::ExceptionCode::ILLEGAL_STATE,
                Some("DeviceConfig owner returned an unrequested property"),
            ));
        }
        Ok(properties)
    }

    /// Performs a live `DeviceConfig.getBoolean` read without retaining a consumer-side cache.
    pub fn get_boolean_snapshot(
        &self,
        namespace: &str,
        name: &str,
        default_value: bool,
    ) -> binder::Result<NativeDeviceConfigBooleanSnapshot> {
        let snapshot = self.read_property_snapshot(namespace, name)?;
        let value = match snapshot.value {
            NativeDeviceConfigValue::Present(Some(value)) => value.eq_ignore_ascii_case("true"),
            NativeDeviceConfigValue::Absent | NativeDeviceConfigValue::Present(None) => {
                default_value
            }
        };
        Ok(NativeDeviceConfigBooleanSnapshot {
            generation: snapshot.generation,
            value,
        })
    }

    /// Live Package post-install flag read matching API-34 `BroadcastHelper`.
    ///
    /// Automotive/Leanback/Watch feature suppression remains a PackageManager feature decision
    /// and is intentionally not folded into the shared DeviceConfig owner.
    pub fn privacy_safety_label_change_notifications_enabled(
        &self,
    ) -> binder::Result<NativeDeviceConfigBooleanSnapshot> {
        self.get_boolean_snapshot(
            DEVICE_CONFIG_NAMESPACE_PRIVACY,
            SAFETY_LABEL_CHANGE_NOTIFICATIONS_ENABLED,
            SAFETY_LABEL_CHANGE_NOTIFICATIONS_DEFAULT,
        )
    }

    /// Performs a live `DeviceConfig.getLong` read; only missing/null/malformed data uses the
    /// caller's default, while Binder and Settings authority failures remain errors.
    pub fn get_long(&self, namespace: &str, name: &str, default_value: i64) -> binder::Result<i64> {
        self.call(|service| {
            service.r#getLong(namespace, name, default_value, &self.inner.calling_package)
        })
    }

    fn service(&self) -> binder::Result<Strong<dyn INativeDeviceConfigRead>> {
        if let Some(resolver) = &self.inner.resolver {
            let mut holder = self.inner.config_provider.lock().unwrap_or_else(|p| p.into_inner());
            if holder.is_none() {
                *holder = Some(Arc::new(resolver.acquire_authority("settings", 0,
                    ProviderReference::Stable).map_err(|error| match error {
                        ContentError::NullPointer(message) => binder::Status::new_exception_str(
                            binder::ExceptionCode::NULL_POINTER, Some(message)),
                        ContentError::PermissionDenied(message) => binder::Status::new_exception_str(
                            binder::ExceptionCode::SECURITY, Some(message)),
                        ContentError::ProviderDead => StatusCode::DEAD_OBJECT.into(),
                        error => binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE,
                            Some(error.to_string())),
                    })?));
            }
        }
        if let Some(connection) = lock_connection(&self.inner).connection.as_ref() {
            return Ok(connection.service.clone());
        }
        if !self.inner.resolve_service_manager {
            return Err(StatusCode::DEAD_OBJECT.into());
        }
        let mut legacy = binder::wait_for_service(DEVICE_CONFIG_SERVICE_NAME)
            .ok_or_else(|| binder::Status::from(StatusCode::NAME_NOT_FOUND))?;
        let extension = legacy
            .get_extension()?
            .ok_or_else(|| binder::Status::from(StatusCode::BAD_TYPE))?;
        let service = extension.into_interface::<dyn INativeDeviceConfigRead>()?;
        self.install_connection(service)
    }

    fn install_connection(
        &self,
        service: Strong<dyn INativeDeviceConfigRead>,
    ) -> binder::Result<Strong<dyn INativeDeviceConfigRead>> {
        if let Some(connection) = lock_connection(&self.inner).connection.as_ref() {
            return Ok(connection.service.clone());
        }
        let id = self
            .inner
            .next_connection_id
            .fetch_add(1, Ordering::Relaxed);
        let mut binder = service.as_binder();
        let remote = binder.is_remote();
        let death_recipient = if remote {
            lock_connection(&self.inner)
                .pending_connection_ids
                .insert(id);
            let weak = Arc::downgrade(&self.inner);
            let mut recipient = DeathRecipient::new(move || {
                let Some(inner) = weak.upgrade() else {
                    return;
                };
                let mut state = lock_connection(&inner);
                let stale = if state.connection.as_ref().map(|connection| connection.id) == Some(id)
                {
                    state.connection.take()
                } else if state.pending_connection_ids.contains(&id) {
                    state.deaths_before_install.insert(id);
                    None
                } else {
                    None
                };
                drop(state);
                drop(stale);
            });
            if let Err(error) = binder.link_to_death(&mut recipient) {
                let mut state = lock_connection(&self.inner);
                state.pending_connection_ids.remove(&id);
                state.deaths_before_install.remove(&id);
                if let Some(connection) = state.connection.as_ref() {
                    return Ok(connection.service.clone());
                }
                return Err(error.into());
            }
            Some(recipient)
        } else {
            None
        };

        let mut state = lock_connection(&self.inner);
        if let Some(existing) = state
            .connection
            .as_ref()
            .map(|connection| connection.service.clone())
        {
            if remote {
                state.pending_connection_ids.remove(&id);
                state.deaths_before_install.remove(&id);
            }
            drop(state);
            if let Some(mut recipient) = death_recipient {
                let _ = binder.unlink_to_death(&mut recipient);
            }
            return Ok(existing);
        }
        if remote {
            state.pending_connection_ids.remove(&id);
            if state.deaths_before_install.remove(&id) {
                drop(state);
                if let Some(mut recipient) = death_recipient {
                    let _ = binder.unlink_to_death(&mut recipient);
                }
                return Err(StatusCode::DEAD_OBJECT.into());
            }
        }
        state.connection = Some(ClientConnection {
            id,
            service: service.clone(),
            death_recipient,
        });
        Ok(service)
    }

    fn call<T>(
        &self,
        operation: impl FnOnce(&Strong<dyn INativeDeviceConfigRead>) -> binder::Result<T>,
    ) -> binder::Result<T> {
        let service = self.service()?;
        let result = operation(&service);
        if result.as_ref().err().map_or(false, |status| {
            status.transaction_error() == StatusCode::DEAD_OBJECT
        }) {
            let mut state = lock_connection(&self.inner);
            let stale = if state
                .connection
                .as_ref()
                .map_or(false, |connection| connection.service == service)
            {
                state.connection.take()
            } else {
                None
            };
            drop(state);
            drop(stale);
        }
        result
    }
}

fn device_config_properties_from_wire(
    properties: &WireDeviceConfigProperties,
) -> binder::Result<NativeDeviceConfigProperties> {
    let generation = u64::try_from(properties.r#generation).map_err(|_| {
        binder::Status::new_exception_str(
            binder::ExceptionCode::ILLEGAL_STATE,
            Some("DeviceConfig owner returned a negative namespace generation"),
        )
    })?;
    let mut values = std::collections::BTreeMap::new();
    for property in &properties.r#properties {
        if property.r#name.is_empty() || values.contains_key(&property.r#name) {
            return Err(binder::Status::new_exception_str(
                binder::ExceptionCode::ILLEGAL_STATE,
                Some("DeviceConfig owner returned an empty or duplicate property name"),
            ));
        }
        values.insert(property.r#name.clone(), property.r#value.clone());
    }
    Ok(NativeDeviceConfigProperties {
        namespace: properties.r#namespace.clone(),
        generation,
        properties: values,
    })
}

fn validate_calling_package(calling_package: String) -> binder::Result<String> {
    if calling_package.is_empty() || calling_package.as_bytes().contains(&0) {
        return Err(binder::Status::new_exception_str(
            binder::ExceptionCode::ILLEGAL_ARGUMENT,
            Some("DeviceConfig client requires its real non-empty calling package"),
        ));
    }
    Ok(calling_package)
}
