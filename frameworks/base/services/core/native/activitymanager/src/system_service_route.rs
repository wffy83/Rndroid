// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Shared system_server component-binding edge backed by AMS's one ActiveServices authority.
//!
//! DataLoader, PackageInstaller, Account, Role and Credential retain their own request/generation
//! state and Handler placement. This adapter owns only the Context.bindService-style connection
//! identity and routes the explicit component through the normal ServiceRecord/ConnectionRecord,
//! process-start, publication, death and unbind paths. It creates no thread and no service state
//! outside ActiveServices.

use binder::SpIBinder;
use crate::native_activity_manager_runtime::process::ProcessKey;
use crate::native_activity_manager_runtime::services::{
    ActiveServicesAuthority, ServiceCaller, BIND_AUTO_CREATE,
};
use native_framework::native_activity_thread_runtime::{
    NativeExecutorServiceConnectionDispatcher, NativeServiceConnectionCallbacks,
};
use native_framework::native_async_task_executor::{Executor, ExecutorError, ExecutorTask};
use native_framework::native_binder_process::BinderCallingIdentity;
use native_framework::native_intent::{ComponentName, Intent};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

const SYSTEM_UID: u32 = 1_000;
const SYSTEM_PROCESS_NAME: &str = "system";
const FRAMEWORK_PACKAGE_NAME: &str = "android";

/// Owner-neutral projection of an already-resolved system_server service bind.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NativeSystemServiceBindingRequest {
    /// Requesting-owner generation used as the unique ServiceConnection identity.
    pub connection_id: u64,
    /// Package-resolved explicit application service component.
    pub component: ComponentName,
    /// Concrete Android user in whose service map the component is bound.
    pub user_id: i32,
    /// Whether this connection carries Android's `BIND_AUTO_CREATE` flag.
    pub auto_create: bool,
}

/// Callback handoff to the requesting owner. Implementations enqueue onto that owner's existing
/// Handler/Executor and perform their own generation filtering; AMS never creates such a thread.
pub trait NativeSystemServiceBindingCallbacks: Send + Sync + 'static {
    /// Reports a published non-null service endpoint.
    fn on_service_connected(&self, component: &ComponentName, endpoint: &SpIBinder);
    /// Reports that the service process disconnected while the binding remains registered.
    fn on_service_disconnected(&self, component: &ComponentName);
    /// Reports that the binding must be recreated after its service died.
    fn on_binding_died(&self, component: &ComponentName);
    /// Reports a service which deliberately published a null binding.
    fn on_null_binding(&self, component: &ComponentName);
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum BindingPhase {
    Binding,
    Bound,
}

struct BoundSystemServiceConnection {
    dispatcher: Arc<NativeExecutorServiceConnectionDispatcher>,
    phase: BindingPhase,
    unbind_requested: bool,
}

/// Reusable process-local route for system_server owners that bind explicit application services.
pub struct NativeSystemServiceActiveServicesRoute {
    services: ActiveServicesAuthority,
    service_pid: i32,
    connections: Mutex<BTreeMap<u64, BoundSystemServiceConnection>>,
}

impl NativeSystemServiceActiveServicesRoute {
    /// Creates a route for the already-installed system_server ProcessRecord and shared services.
    pub fn new(services: ActiveServicesAuthority, service_pid: i32) -> Result<Self, String> {
        if service_pid <= 0 {
            return Err(format!(
                "system_server PID {service_pid} is invalid for component binding"
            ));
        }
        Ok(Self {
            services,
            service_pid,
            connections: Mutex::new(BTreeMap::new()),
        })
    }

    /// Implements the D03 portion of Context.bindServiceAsUser for an explicit component.
    pub fn bind(
        &self,
        request: NativeSystemServiceBindingRequest,
        callbacks: Arc<dyn NativeSystemServiceBindingCallbacks>,
    ) -> Result<bool, String> {
        if request.connection_id == 0 {
            return Err("system-service connection ID must be nonzero".to_owned());
        }
        if request.user_id < 0 {
            return Err(format!(
                "system-service bind has invalid user {}",
                request.user_id
            ));
        }
        if request.component.package_name().is_empty() || request.component.class_name().is_empty()
        {
            return Err("system-service bind requires an explicit component".to_owned());
        }

        // The requesting owner already owns its Handler. This inline executor is only the
        // LoadedApk-style ServiceConnection trampoline; callbacks immediately enqueue onto that
        // retained owner Handler and never allocate another thread.
        let dispatcher = Arc::new(NativeExecutorServiceConnectionDispatcher::new(
            Arc::new(InlineExecutor),
            Arc::new(SystemServiceConnectionCallbacks { callbacks }),
        ));
        {
            let mut connections = lock_unpoisoned(&self.connections);
            if connections.contains_key(&request.connection_id) {
                return Err(format!(
                    "system-service connection {} is already bound",
                    request.connection_id
                ));
            }
            connections.insert(
                request.connection_id,
                BoundSystemServiceConnection {
                    dispatcher: Arc::clone(&dispatcher),
                    phase: BindingPhase::Binding,
                    unbind_requested: false,
                },
            );
        }

        let intent = Intent {
            component: Some(request.component),
            ..Intent::default()
        };
        let flags = if request.auto_create {
            BIND_AUTO_CREATE
        } else {
            0
        };
        let caller = ServiceCaller {
            pid: self.service_pid,
            uid: SYSTEM_UID,
            process: Some(ProcessKey::new(SYSTEM_PROCESS_NAME, SYSTEM_UID)),
            package_name: FRAMEWORK_PACKAGE_NAME.to_owned(),
            user_id: request.user_id,
            system: true,
        };
        let _identity = BinderCallingIdentity::clear();
        let bind_result =
            self.services
                .bind_service(&caller, intent, dispatcher.as_binder(), flags, None);

        match bind_result {
            Ok(value) if value > 0 => {
                let compensate = {
                    let mut connections = lock_unpoisoned(&self.connections);
                    let Some(connection) = connections.get_mut(&request.connection_id) else {
                        // Only this route removes entries. Treat an impossible missing generation
                        // as cancellation and close the ActiveServices record defensively.
                        return self.compensate_bind(&dispatcher).map(|_| false);
                    };
                    if connection.unbind_requested {
                        connections.remove(&request.connection_id);
                        true
                    } else {
                        connection.phase = BindingPhase::Bound;
                        false
                    }
                };
                if compensate {
                    self.compensate_bind(&dispatcher)?;
                    Ok(false)
                } else {
                    Ok(true)
                }
            }
            Ok(_) => {
                self.remove_generation(request.connection_id);
                self.compensate_bind(&dispatcher)?;
                Ok(false)
            }
            Err(error) => {
                self.remove_generation(request.connection_id);
                let cleanup = self.compensate_bind(&dispatcher);
                match cleanup {
                    Ok(()) => Err(format!("ActiveServices system-service bind failed: {error}")),
                    Err(cleanup) => Err(format!(
                        "ActiveServices system-service bind failed: {error}; cleanup failed: {cleanup}"
                    )),
                }
            }
        }
    }

    /// Implements Context.unbindService for the identical connection generation.
    pub fn unbind(&self, connection_id: u64) -> Result<(), String> {
        let dispatcher = {
            let mut connections = lock_unpoisoned(&self.connections);
            let Some(connection) = connections.get_mut(&connection_id) else {
                return Ok(());
            };
            if connection.phase == BindingPhase::Binding {
                connection.unbind_requested = true;
                return Ok(());
            }
            connections
                .remove(&connection_id)
                .map(|connection| connection.dispatcher)
        };
        let Some(dispatcher) = dispatcher else {
            return Ok(());
        };
        dispatcher.forget();
        let _identity = BinderCallingIdentity::clear();
        self.services
            .unbind_service(&dispatcher.as_binder())
            .map(|_| ())
            .map_err(|error| format!("ActiveServices system-service unbind failed: {error}"))
    }

    fn remove_generation(&self, connection_id: u64) {
        if let Some(connection) = lock_unpoisoned(&self.connections).remove(&connection_id) {
            connection.dispatcher.forget();
        }
    }

    fn compensate_bind(
        &self,
        dispatcher: &NativeExecutorServiceConnectionDispatcher,
    ) -> Result<(), String> {
        dispatcher.forget();
        self.services
            .unbind_service(&dispatcher.as_binder())
            .map(|_| ())
            .map_err(|error| format!("ActiveServices bind compensation failed: {error}"))
    }
}

struct InlineExecutor;

impl Executor for InlineExecutor {
    fn execute(&self, task: ExecutorTask) -> Result<(), ExecutorError> {
        task();
        Ok(())
    }
}

struct SystemServiceConnectionCallbacks {
    callbacks: Arc<dyn NativeSystemServiceBindingCallbacks>,
}

impl NativeServiceConnectionCallbacks for SystemServiceConnectionCallbacks {
    fn on_service_connected(
        &self,
        component: &ComponentName,
        endpoint: &SpIBinder,
    ) -> Result<(), String> {
        self.callbacks.on_service_connected(component, endpoint);
        Ok(())
    }

    fn on_service_disconnected(&self, component: &ComponentName) -> Result<(), String> {
        self.callbacks.on_service_disconnected(component);
        Ok(())
    }

    fn on_binding_died(&self, component: &ComponentName) -> Result<(), String> {
        self.callbacks.on_binding_died(component);
        Ok(())
    }

    fn on_null_binding(&self, component: &ComponentName) -> Result<(), String> {
        self.callbacks.on_null_binding(component);
        Ok(())
    }
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}
