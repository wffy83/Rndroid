// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Process-shared Native Framework client for the `credential` Binder owner.

use crate::CREDENTIAL_SERVICE_NAME;
use binder::{DeathRecipient, IBinder, StatusCode, Strong};
use native_credential_aidl::aidl::com::android::server::credentials::nativeowner::INativeCredentialCallback::INativeCredentialCallback;
use native_credential_aidl::aidl::com::android::server::credentials::nativeowner::INativeCredentialCancellation::INativeCredentialCancellation;
use native_credential_aidl::aidl::com::android::server::credentials::nativeowner::INativeCredentialManager::INativeCredentialManager;
use native_credential_aidl::aidl::com::android::server::credentials::nativeowner::NativeCredentialDescription::NativeCredentialDescription;
use native_credential_aidl::aidl::com::android::server::credentials::nativeowner::NativeCredentialProviderInfo::NativeCredentialProviderInfo;
use native_credential_aidl::aidl::com::android::server::credentials::nativeowner::NativeCredentialRequest::NativeCredentialRequest;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

struct Connection {
    id: u64,
    service: Strong<dyn INativeCredentialManager>,
    death_recipient: Option<DeathRecipient>,
}

impl Drop for Connection {
    fn drop(&mut self) {
        if let Some(mut recipient) = self.death_recipient.take() {
            let mut binder = self.service.as_binder();
            let _ = binder.unlink_to_death(&mut recipient);
        }
    }
}

struct ClientInner {
    service_name: Option<&'static str>,
    connection: Mutex<Option<Connection>>,
    next_id: AtomicU64,
}

#[derive(Clone)]
pub struct NativeCredentialManagerClient {
    inner: Arc<ClientInner>,
}

impl NativeCredentialManagerClient {
    pub fn new(service: Strong<dyn INativeCredentialManager>) -> Self {
        let client = Self {
            inner: Arc::new(ClientInner {
                service_name: None,
                connection: Mutex::new(None),
                next_id: AtomicU64::new(1),
            }),
        };
        // Keep the non-fallible Framework constructor shape. A failed death link leaves the
        // injected endpoint disconnected, so the first call reports DEAD_OBJECT without retaining
        // a dead remote Strong reference.
        let _ = client.install(service);
        client
    }

    /// Lazily resolves the process-shared owner. Binder death invalidates only the cached proxy;
    /// an in-flight transaction is never replayed, while the next independent call re-resolves.
    pub fn connect() -> Self {
        Self {
            inner: Arc::new(ClientInner {
                service_name: Some(CREDENTIAL_SERVICE_NAME),
                connection: Mutex::new(None),
                next_id: AtomicU64::new(1),
            }),
        }
    }

    fn connection(&self) -> MutexGuard<'_, Option<Connection>> {
        self.inner
            .connection
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn service(&self) -> binder::Result<Strong<dyn INativeCredentialManager>> {
        if let Some(connection) = self.connection().as_ref() {
            return Ok(connection.service.clone());
        }
        let Some(service_name) = self.inner.service_name else {
            return Err(StatusCode::DEAD_OBJECT.into());
        };
        let service = binder::get_interface::<dyn INativeCredentialManager>(service_name)?;
        self.install(service)
    }

    fn install(
        &self,
        service: Strong<dyn INativeCredentialManager>,
    ) -> binder::Result<Strong<dyn INativeCredentialManager>> {
        let id = self.inner.next_id.fetch_add(1, Ordering::Relaxed);
        let mut binder = service.as_binder();
        let mut death_recipient = if binder.is_remote() {
            let weak = Arc::downgrade(&self.inner);
            let mut recipient = DeathRecipient::new(move || {
                let Some(inner) = weak.upgrade() else { return };
                let mut connection = inner
                    .connection
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                if connection.as_ref().map(|item| item.id) == Some(id) {
                    connection.take();
                }
            });
            binder.link_to_death(&mut recipient)?;
            Some(recipient)
        } else {
            None
        };
        let mut connection = self.connection();
        if let Some(existing) = connection.as_ref() {
            if let Some(mut recipient) = death_recipient.take() {
                let _ = binder.unlink_to_death(&mut recipient);
            }
            return Ok(existing.service.clone());
        }
        *connection = Some(Connection {
            id,
            service: service.clone(),
            death_recipient,
        });
        // A death notification can arrive between `link_to_death()` and inserting the cache
        // entry. The callback cannot invalidate an entry that is not visible yet, so verify the
        // installed proxy before exposing it to a caller. Do not retry the caller's transaction;
        // the next independent call resolves the ServiceManager endpoint again.
        if binder.ping_binder().is_err() {
            connection.take();
            return Err(StatusCode::DEAD_OBJECT.into());
        }
        Ok(service)
    }

    fn call<T>(
        &self,
        operation: impl FnOnce(&Strong<dyn INativeCredentialManager>) -> binder::Result<T>,
    ) -> binder::Result<T> {
        let service = self.service()?;
        let result = operation(&service);
        if result.as_ref().err().map_or(false, |error| {
            error.transaction_error() == StatusCode::DEAD_OBJECT
        }) {
            let mut connection = self.connection();
            if connection
                .as_ref()
                .map_or(false, |connection| connection.service == service)
            {
                connection.take();
            }
        }
        result
    }

    pub fn get_credential(
        &self,
        request: &NativeCredentialRequest,
        callback: &Strong<dyn INativeCredentialCallback>,
        calling_package: &str,
    ) -> binder::Result<Strong<dyn INativeCredentialCancellation>> {
        self.call(|service| service.r#executeGetCredential(request, callback, calling_package))
    }

    pub fn prepare_get_credential(
        &self,
        request: &NativeCredentialRequest,
        callback: &Strong<dyn INativeCredentialCallback>,
        calling_package: &str,
    ) -> binder::Result<Strong<dyn INativeCredentialCancellation>> {
        self.call(|service| {
            service.r#executePrepareGetCredential(request, callback, calling_package)
        })
    }

    pub fn create_credential(
        &self,
        request: &NativeCredentialRequest,
        callback: &Strong<dyn INativeCredentialCallback>,
        calling_package: &str,
    ) -> binder::Result<Strong<dyn INativeCredentialCancellation>> {
        self.call(|service| service.r#executeCreateCredential(request, callback, calling_package))
    }

    pub fn clear_credential_state(
        &self,
        request: &NativeCredentialRequest,
        callback: &Strong<dyn INativeCredentialCallback>,
        calling_package: &str,
    ) -> binder::Result<Strong<dyn INativeCredentialCancellation>> {
        self.call(|service| service.r#clearCredentialState(request, callback, calling_package))
    }

    pub fn set_enabled_providers(
        &self,
        primary: &[String],
        enabled: &[String],
        user_id: i32,
        callback: &Strong<dyn INativeCredentialCallback>,
    ) -> binder::Result<()> {
        self.call(|service| service.r#setEnabledProviders(primary, enabled, user_id, callback))
    }

    pub fn list_providers(
        &self,
        user_id: i32,
        filter: i32,
    ) -> binder::Result<Vec<NativeCredentialProviderInfo>> {
        self.call(|service| service.r#getCredentialProviderServices(user_id, filter))
    }

    pub fn list_providers_for_testing(
        &self,
        filter: i32,
    ) -> binder::Result<Vec<NativeCredentialProviderInfo>> {
        self.call(|service| service.r#getCredentialProviderServicesForTesting(filter))
    }

    pub fn register_descriptions(
        &self,
        descriptions: &[NativeCredentialDescription],
        calling_package: &str,
    ) -> binder::Result<()> {
        self.call(|service| service.r#registerCredentialDescriptions(descriptions, calling_package))
    }

    pub fn unregister_descriptions(
        &self,
        descriptions: &[NativeCredentialDescription],
        calling_package: &str,
    ) -> binder::Result<()> {
        self.call(|service| {
            service.r#unregisterCredentialDescriptions(descriptions, calling_package)
        })
    }

    pub fn is_enabled_provider(
        &self,
        component_name: &str,
        calling_package: &str,
    ) -> binder::Result<bool> {
        self.call(|service| {
            service.r#isEnabledCredentialProviderService(component_name, calling_package)
        })
    }

    pub fn is_service_enabled(&self) -> binder::Result<bool> {
        self.call(|service| service.r#isServiceEnabled())
    }
}
