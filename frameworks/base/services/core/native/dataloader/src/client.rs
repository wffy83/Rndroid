// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native Framework/PackageInstaller wrapper for API-34 DataLoader Binder contracts.

#[cfg(not(native_services_image))]
extern crate self as native_data_loader_client;

use binder::{DeathRecipient, IBinder, StatusCode, Strong};
use native_data_loader_aidl::aidl::android::content::pm::DataLoaderParamsParcel::DataLoaderParamsParcel;
use native_data_loader_aidl::aidl::android::content::pm::FileSystemControlParcel::FileSystemControlParcel;
use native_data_loader_aidl::aidl::android::content::pm::IDataLoader::IDataLoader;
use native_data_loader_aidl::aidl::android::content::pm::IDataLoaderManager::IDataLoaderManager;
use native_data_loader_aidl::aidl::android::content::pm::IDataLoaderStatusListener::IDataLoaderStatusListener;
use native_data_loader_aidl::aidl::android::content::pm::InstallationFileParcel::InstallationFileParcel;
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

const DATA_LOADER_MANAGER_SERVICE_NAME: &str = "dataloader_manager";

struct Connection {
    id: u64,
    service: Strong<dyn IDataLoaderManager>,
    death: Option<DeathRecipient>,
}

impl Drop for Connection {
    fn drop(&mut self) {
        if let Some(mut death) = self.death.take() {
            let mut binder = self.service.as_binder();
            let _ = binder.unlink_to_death(&mut death);
        }
    }
}

struct ClientInner {
    service_name: Option<&'static str>,
    connections: Mutex<ClientConnections>,
    next_connection_id: AtomicU64,
}

#[derive(Default)]
struct ClientConnections {
    connection: Option<Connection>,
    pending_ids: BTreeSet<u64>,
    deaths_before_install: BTreeSet<u64>,
}

/// Process-shared manager client with death invalidation and normal ServiceManager reconnect.
#[derive(Clone)]
pub struct NativeDataLoaderManagerClient {
    inner: Arc<ClientInner>,
}

impl NativeDataLoaderManagerClient {
    /// Connects lazily to the process-shared DataLoaderManager service.
    pub fn connect() -> Self {
        Self {
            inner: Arc::new(ClientInner {
                service_name: Some(DATA_LOADER_MANAGER_SERVICE_NAME),
                connections: Mutex::new(ClientConnections::default()),
                next_connection_id: AtomicU64::new(1),
            }),
        }
    }

    /// Creates a client backed by a supplied manager Binder without ServiceManager reconnect.
    pub fn new(service: Strong<dyn IDataLoaderManager>) -> Self {
        Self {
            inner: Arc::new(ClientInner {
                service_name: None,
                connections: Mutex::new(ClientConnections {
                    connection: Some(Connection {
                        id: 0,
                        service,
                        death: None,
                    }),
                    ..ClientConnections::default()
                }),
                next_connection_id: AtomicU64::new(1),
            }),
        }
    }

    /// Requests an asynchronous binding for one DataLoader ID and status listener.
    pub fn bind_to_data_loader(
        &self,
        data_loader_id: i32,
        params: &DataLoaderParamsParcel,
        bind_delay_millis: i64,
        listener: &Strong<dyn IDataLoaderStatusListener>,
    ) -> binder::Result<bool> {
        self.call(|service| {
            service.r#bindToDataLoader(data_loader_id, params, bind_delay_millis, listener)
        })
    }

    /// Returns the currently bound application DataLoader endpoint for an ID, if any.
    pub fn get_data_loader(
        &self,
        data_loader_id: i32,
    ) -> binder::Result<Option<NativeDataLoaderClient>> {
        self.call(|service| service.r#getDataLoader(data_loader_id))
            .map(|loader| loader.map(NativeDataLoaderClient::new))
    }

    /// Destroys the DataLoader instance and unbinds every pending or active generation for an ID.
    pub fn unbind_from_data_loader(&self, data_loader_id: i32) -> binder::Result<()> {
        self.call(|service| service.r#unbindFromDataLoader(data_loader_id))
    }

    fn service(&self) -> binder::Result<Strong<dyn IDataLoaderManager>> {
        if let Some(connection) = self.connections().connection.as_ref() {
            return Ok(connection.service.clone());
        }
        let Some(name) = self.inner.service_name else {
            return Err(StatusCode::DEAD_OBJECT.into());
        };
        let service = binder::get_interface::<dyn IDataLoaderManager>(name)?;
        self.install(service)
    }

    fn install(
        &self,
        service: Strong<dyn IDataLoaderManager>,
    ) -> binder::Result<Strong<dyn IDataLoaderManager>> {
        let id = self
            .inner
            .next_connection_id
            .fetch_add(1, Ordering::Relaxed);
        let mut binder = service.as_binder();
        let remote = binder.is_remote();
        let mut death = if remote {
            self.connections().pending_ids.insert(id);
            let weak = Arc::downgrade(&self.inner);
            let mut recipient = DeathRecipient::new(move || {
                let Some(inner) = weak.upgrade() else { return };
                let mut connections = inner
                    .connections
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let stale = if connections
                    .connection
                    .as_ref()
                    .map(|connection| connection.id)
                    == Some(id)
                {
                    connections.connection.take()
                } else {
                    if connections.pending_ids.contains(&id) {
                        connections.deaths_before_install.insert(id);
                    }
                    None
                };
                drop(connections);
                drop(stale);
            });
            if let Err(error) = binder.link_to_death(&mut recipient) {
                let mut connections = self.connections();
                connections.pending_ids.remove(&id);
                connections.deaths_before_install.remove(&id);
                if let Some(existing) = connections.connection.as_ref() {
                    return Ok(existing.service.clone());
                }
                return Err(error.into());
            }
            Some(recipient)
        } else {
            None
        };
        let mut connections = self.connections();
        if let Some(existing) = connections.connection.as_ref() {
            let existing = existing.service.clone();
            if remote {
                connections.pending_ids.remove(&id);
                connections.deaths_before_install.remove(&id);
            }
            drop(connections);
            if let Some(mut death) = death.take() {
                let _ = binder.unlink_to_death(&mut death);
            }
            return Ok(existing);
        }
        if remote {
            connections.pending_ids.remove(&id);
            if connections.deaths_before_install.remove(&id) {
                drop(connections);
                if let Some(mut death) = death.take() {
                    let _ = binder.unlink_to_death(&mut death);
                }
                return Err(StatusCode::DEAD_OBJECT.into());
            }
        }
        connections.connection = Some(Connection {
            id,
            service: service.clone(),
            death,
        });
        Ok(service)
    }

    fn call<T>(
        &self,
        operation: impl FnOnce(&Strong<dyn IDataLoaderManager>) -> binder::Result<T>,
    ) -> binder::Result<T> {
        let service = self.service()?;
        let result = operation(&service);
        if result.as_ref().err().map_or(false, |error| {
            error.transaction_error() == StatusCode::DEAD_OBJECT
        }) {
            let mut connections = self.connections();
            let stale = if connections
                .connection
                .as_ref()
                .map(|connection| connection.service == service)
                .unwrap_or(false)
            {
                connections.connection.take()
            } else {
                None
            };
            drop(connections);
            drop(stale);
        }
        result
    }

    fn connections(&self) -> MutexGuard<'_, ClientConnections> {
        self.inner
            .connections
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// Typed handle for the actual application DataLoaderService Binder endpoint.
#[derive(Clone)]
pub struct NativeDataLoaderClient {
    loader: Strong<dyn IDataLoader>,
}

impl NativeDataLoaderClient {
    /// Wraps an application DataLoaderService Binder endpoint.
    pub fn new(loader: Strong<dyn IDataLoader>) -> Self {
        Self { loader }
    }

    /// Enqueues creation with the supplied parameters, filesystem control, and status listener.
    pub fn create(
        &self,
        data_loader_id: i32,
        params: &DataLoaderParamsParcel,
        control: &FileSystemControlParcel,
        listener: &Strong<dyn IDataLoaderStatusListener>,
    ) -> binder::Result<()> {
        self.loader
            .r#create(data_loader_id, params, control, listener)
    }

    /// Enqueues start for the DataLoader ID; completion is reported through its listener.
    pub fn start(&self, data_loader_id: i32) -> binder::Result<()> {
        self.loader.r#start(data_loader_id)
    }

    /// Enqueues stop for the DataLoader ID; completion is reported through its listener.
    pub fn stop(&self, data_loader_id: i32) -> binder::Result<()> {
        self.loader.r#stop(data_loader_id)
    }

    /// Enqueues destruction for the DataLoader ID.
    pub fn destroy(&self, data_loader_id: i32) -> binder::Result<()> {
        self.loader.r#destroy(data_loader_id)
    }

    /// Enqueues image preparation using the exact added and removed installation files.
    pub fn prepare_image(
        &self,
        data_loader_id: i32,
        added_files: &[InstallationFileParcel],
        removed_files: &[String],
    ) -> binder::Result<()> {
        self.loader
            .r#prepareImage(data_loader_id, added_files, removed_files)
    }

    /// Returns a strong reference to the wrapped DataLoader Binder endpoint.
    pub fn binder(&self) -> Strong<dyn IDataLoader> {
        self.loader.clone()
    }
}
