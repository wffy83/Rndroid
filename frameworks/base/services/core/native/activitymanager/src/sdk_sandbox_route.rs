// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SDK Sandbox manager's process-local route into AMS ProcessList and ActiveServices.
//!
//! Package remains responsible for resolving the platform SDK-sandbox service component. This
//! adapter validates the exact client application-thread token, then uses the ordinary
//! ServiceRecord/ConnectionRecord and ProcessRecord chains. It owns no sandbox lifecycle state,
//! creates no thread, and never starts an application outside ActiveServices.

use binder::SpIBinder;
use crate::native_activity_manager_runtime::process::ProcessListAuthority;
use crate::native_activity_manager_runtime::services::{
    ActiveServicesAuthority, SdkSandboxServiceIdentity, SdkSandboxServiceSelector, ServiceCaller,
};
use native_framework::native_activity_thread_runtime::{
    NativeExecutorServiceConnectionDispatcher, NativeServiceConnectionCallbacks,
};
use native_framework::native_handler_runtime::{Handler, HandlerExecutor};
use native_framework::native_binder_process::BinderCallingIdentity;
use native_framework::native_intent::{ComponentName, Intent};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

const SYSTEM_UID: u32 = 1_000;
const FIRST_APPLICATION_UID: u32 = 10_000;
const LAST_APPLICATION_UID: u32 = 19_999;
const FIRST_SDK_SANDBOX_UID: u32 = 20_000;
const LAST_SDK_SANDBOX_UID: u32 = 29_999;
const PER_USER_RANGE: u32 = 100_000;
const SYSTEM_PROCESS_NAME: &str = "system";
const FRAMEWORK_PACKAGE_NAME: &str = "android";

/// Package-resolved arguments for one SDK-sandbox process generation.
#[derive(Clone, Debug)]
pub struct NativeSdkSandboxServiceRequest {
    /// Explicit component selected by Package for `SdkSandboxService.SERVICE_INTERFACE`.
    pub component: ComponentName,
    /// UID of the client application for which the sandbox runs.
    pub client_uid: u32,
    /// Package owned by `client_uid`, rechecked by ActiveServices for start and bind.
    pub client_package_name: String,
    /// `Process.toSdkSandboxUid(client_uid)` used as the sandbox Linux UID.
    pub sandbox_uid: u32,
    /// Per-client custom service instance and sandbox process name.
    pub process_name: String,
    /// Exact attached client `IApplicationThread` Binder token.
    pub client_application_thread: SpIBinder,
}

/// Callback boundary implemented by the SDK Sandbox owner adapter.
///
/// The adapter must enqueue onto its retained callback Handler/Executor before entering manager
/// state. SDK Sandbox manager remains responsible for rejecting callbacks from stale generations.
pub trait NativeSdkSandboxBindingCallbacks: Send + Sync + 'static {
    /// Reports a published non-null SDK-sandbox process endpoint.
    fn on_service_connected(&self, component: &ComponentName, endpoint: &SpIBinder);
    /// Reports process loss while the ServiceConnection remains registered.
    fn on_service_disconnected(&self, component: &ComponentName);
    /// Reports permanent death of the current binding.
    fn on_binding_died(&self, component: &ComponentName);
    /// Reports a deliberately null service binding.
    fn on_null_binding(&self, component: &ComponentName);
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct SandboxConnectionKey {
    component: ComponentName,
    client_uid: u32,
    client_package_name: String,
    process_name: String,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum BindingPhase {
    Binding,
    Bound,
    Rejected,
}

struct BoundSdkSandboxConnection {
    sandbox_uid: u32,
    client_application_thread: SpIBinder,
    dispatcher: Arc<NativeExecutorServiceConnectionDispatcher>,
    phase: BindingPhase,
    unbind_requested: bool,
}

/// The one AMS-owned route used by `SdkSandboxManagerLocal` operations.
pub struct NativeSdkSandboxActiveServicesRoute {
    services: ActiveServicesAuthority,
    processes: ProcessListAuthority,
    oom_adjuster: Arc<crate::native_activity_manager_runtime::oom_adjuster::OomAdjusterAuthority>,
    service_pid: i32,
    callback_executor: Arc<HandlerExecutor>,
    connections: Mutex<BTreeMap<SandboxConnectionKey, BoundSdkSandboxConnection>>,
}

impl NativeSdkSandboxActiveServicesRoute {
    /// Creates a route over the already-shared ProcessList and ActiveServices authorities.
    pub fn new(
        services: ActiveServicesAuthority,
        processes: ProcessListAuthority,
        oom_adjuster: Arc<crate::native_activity_manager_runtime::oom_adjuster::OomAdjusterAuthority>,
        service_pid: i32,
        system_server_main_handler: &Handler,
    ) -> Result<Self, String> {
        if service_pid <= 0 {
            return Err(format!(
                "system_server PID {service_pid} is invalid for SDK-sandbox binding"
            ));
        }
        Ok(Self {
            services,
            processes,
            oom_adjuster,
            service_pid,
            callback_executor: Arc::new(HandlerExecutor::new(system_server_main_handler)),
            connections: Mutex::new(BTreeMap::new()),
        })
    }

    /// Starts the exact custom SDK-sandbox service instance through ActiveServices.
    pub fn start(&self, request: &NativeSdkSandboxServiceRequest) -> Result<bool, String> {
        let Some(identity) = self.live_identity(request)? else {
            return Ok(false);
        };
        let caller = self.caller(request.client_uid)?;
        let intent = explicit_intent(&request.component);
        let _identity = BinderCallingIdentity::clear();
        self.services
            .start_sdk_sandbox_service(&caller, intent, identity)
            .map(|_| true)
            .map_err(|error| format!("ActiveServices SDK-sandbox start failed: {error}"))
    }

    /// Binds with API-34's fixed flags value zero and exact attributed client ProcessRecord.
    pub fn bind(
        &self,
        request: &NativeSdkSandboxServiceRequest,
        callbacks: Arc<dyn NativeSdkSandboxBindingCallbacks>,
    ) -> Result<bool, String> {
        let Some(identity) = self.live_identity(request)? else {
            return Ok(false);
        };
        let key = connection_key(request);
        let dispatcher = Arc::new(NativeExecutorServiceConnectionDispatcher::new(
            self.callback_executor.clone(),
            Arc::new(SdkSandboxConnectionCallbacks { callbacks }),
        ));
        {
            let mut connections = lock_unpoisoned(&self.connections);
            if connections.contains_key(&key) {
                return Err(format!(
                    "SDK-sandbox connection for {}/{} is already bound",
                    request.client_uid, request.client_package_name
                ));
            }
            connections.insert(
                key.clone(),
                BoundSdkSandboxConnection {
                    sandbox_uid: request.sandbox_uid,
                    client_application_thread: request.client_application_thread.clone(),
                    dispatcher: Arc::clone(&dispatcher),
                    phase: BindingPhase::Binding,
                    unbind_requested: false,
                },
            );
        }

        let caller = self.caller(request.client_uid)?;
        let intent = explicit_intent(&request.component);
        let _identity = BinderCallingIdentity::clear();
        let bind_result = self.services.bind_sdk_sandbox_service(
            &caller,
            intent,
            dispatcher.as_binder(),
            identity,
        );
        match bind_result {
            Ok(value) if value > 0 => {
                let compensate = {
                    let mut connections = lock_unpoisoned(&self.connections);
                    let Some(connection) = connections.get_mut(&key) else {
                        return self.compensate_bind(&dispatcher).map(|_| false);
                    };
                    if connection.unbind_requested {
                        connections.remove(&key);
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
                // ContextImpl keeps the LoadedApk dispatcher when AMS returns false. The remote
                // side accepted no binding, so retain the local generation until explicit unbind.
                self.finish_rejected_bind(&key);
                Ok(false)
            }
            Err(error) => {
                // ContextImpl registers LoadedApk.ServiceDispatcher before calling AMS and keeps
                // it when bindServiceInstance throws. Preserve the same local dispatcher and
                // binding generation; an explicit later unbind forgets it, while no compensating
                // AMS unbind is issued for a request the server never accepted.
                self.finish_rejected_bind(&key);
                Err(format!("ActiveServices SDK-sandbox bind failed: {error}"))
            }
        }
    }

    /// Completes a bind that the server did not accept. If unbind raced the in-flight call,
    /// release the retained local dispatcher now; otherwise preserve it in Rejected state just
    /// as LoadedApk does after a false/exception result.
    fn finish_rejected_bind(&self, key: &SandboxConnectionKey) {
        let forgotten = {
            let mut connections = lock_unpoisoned(&self.connections);
            let Some(connection) = connections.get_mut(key) else { return; };
            if connection.unbind_requested {
                connections.remove(key).map(|connection| connection.dispatcher)
            } else {
                connection.phase = BindingPhase::Rejected;
                None
            }
        };
        if let Some(dispatcher) = forgotten {
            dispatcher.forget();
        }
    }

    /// Unbinds only the connection created for the same client token and sandbox UID.
    pub fn unbind(&self, request: &NativeSdkSandboxServiceRequest) -> Result<(), String> {
        validate_request(request)?;
        let key = connection_key(request);
        let removed = {
            let mut connections = lock_unpoisoned(&self.connections);
            let Some(connection) = connections.get_mut(&key) else {
                return Ok(());
            };
            if connection.sandbox_uid != request.sandbox_uid
                || connection.client_application_thread != request.client_application_thread
            {
                return Err(
                    "SDK-sandbox unbind does not match the bound client generation".to_owned(),
                );
            }
            if connection.phase == BindingPhase::Binding {
                connection.unbind_requested = true;
                return Ok(());
            }
            connections.remove(&key).map(|connection| {
                let accepted = connection.phase == BindingPhase::Bound;
                (connection.dispatcher, accepted)
            })
        };
        let Some((dispatcher, _accepted)) = removed else {
            return Ok(());
        };
        dispatcher.forget();
        // ContextImpl.unbindService always calls ActivityManager.unbindService after
        // forgetting its local dispatcher, including after a false/exception bind result.
        // ActiveServices treats the unknown callback as the ordinary false race/misuse path.
        let _identity = BinderCallingIdentity::clear();
        self.services
            .unbind_service(&dispatcher.as_binder())
            .map(|_| ())
            .map_err(|error| format!("ActiveServices SDK-sandbox unbind failed: {error}"))
    }

    /// Stops the exact started instance even after the client ProcessRecord has died.
    pub fn stop(&self, request: &NativeSdkSandboxServiceRequest) -> Result<bool, String> {
        validate_request(request)?;
        let caller = self.caller(request.client_uid)?;
        let intent = explicit_intent(&request.component);
        let selector = SdkSandboxServiceSelector {
            client_uid: request.client_uid,
            client_package_name: request.client_package_name.clone(),
            sandbox_uid: request.sandbox_uid,
            process_name: request.process_name.clone(),
        };
        let _identity = BinderCallingIdentity::clear();
        self.services
            .stop_sdk_sandbox_service(&caller, &intent, &selector)
            .map_err(|error| format!("ActiveServices SDK-sandbox stop failed: {error}"))
    }

    /// Kills only the process generation owning the exact application-thread token.
    pub fn kill_client_application_process(&self, application_thread: &SpIBinder)
        -> Result<bool, native_framework::native_handler_runtime::CallbackFailure> {
        let _identity = BinderCallingIdentity::clear();
        self.processes
            .kill_application_thread_process(application_thread, "sdk sandbox died")
    }

    /// Kills every ProcessRecord for one exact SDK-sandbox runtime UID.
    pub fn kill_sandbox_uid(&self, sandbox_uid: u32, reason: &str)
        -> Result<usize, native_framework::native_handler_runtime::CallbackFailure> {
        let _identity = BinderCallingIdentity::clear();
        self.processes.kill_sdk_sandbox_uid(sandbox_uid, reason, &self.oom_adjuster)
    }

    fn live_identity(
        &self,
        request: &NativeSdkSandboxServiceRequest,
    ) -> Result<Option<SdkSandboxServiceIdentity>, String> {
        validate_request(request)?;
        let Some(client) = self
            .processes
            .sdk_sandbox_client_for_application_thread(
                &request.client_application_thread,
                request.client_uid,
            )?
        else {
            return Ok(None);
        };
        let client_application_thread = client
            .process
            .application_thread
            .clone()
            .ok_or_else(|| "SDK-sandbox client lost its application thread".to_owned())?;
        Ok(Some(SdkSandboxServiceIdentity {
            client_uid: request.client_uid,
            client_package_name: request.client_package_name.clone(),
            client_process: client.process.key.clone(),
            client_pid: client.process.pid,
            client_start_seq: client.process.start_seq,
            client_application_thread,
            client_debuggable: client.debuggable,
            client_profileable_from_shell: client.profileable_from_shell,
            sandbox_uid: request.sandbox_uid,
            process_name: request.process_name.clone(),
        }))
    }

    fn caller(&self, client_uid: u32) -> Result<ServiceCaller, String> {
        let user_id = i32::try_from(client_uid / PER_USER_RANGE)
            .map_err(|_| format!("SDK-sandbox client UID {client_uid} has an invalid user"))?;
        Ok(ServiceCaller {
            pid: self.service_pid,
            uid: SYSTEM_UID,
            process: Some(crate::native_activity_manager_runtime::process::ProcessKey::new(
                SYSTEM_PROCESS_NAME,
                SYSTEM_UID,
            )),
            package_name: FRAMEWORK_PACKAGE_NAME.to_owned(),
            user_id,
            system: true,
        })
    }

    fn compensate_bind(
        &self,
        dispatcher: &NativeExecutorServiceConnectionDispatcher,
    ) -> Result<(), String> {
        dispatcher.forget();
        self.services
            .unbind_service(&dispatcher.as_binder())
            .map(|_| ())
            .map_err(|error| {
                format!("ActiveServices SDK-sandbox bind compensation failed: {error}")
            })
    }
}

fn validate_request(request: &NativeSdkSandboxServiceRequest) -> Result<(), String> {
    let client_app_id = request.client_uid % PER_USER_RANGE;
    let sandbox_app_id = request.sandbox_uid % PER_USER_RANGE;
    if request.component.package_name().is_empty() || request.component.class_name().is_empty() {
        return Err("SDK-sandbox service requires an explicit component".to_owned());
    }
    if request.client_package_name.is_empty() || request.process_name.is_empty() {
        return Err("SDK-sandbox client package and process name must be nonempty".to_owned());
    }
    if !(FIRST_APPLICATION_UID..=LAST_APPLICATION_UID).contains(&client_app_id)
        || !(FIRST_SDK_SANDBOX_UID..=LAST_SDK_SANDBOX_UID).contains(&sandbox_app_id)
        || request.client_uid.checked_add(FIRST_APPLICATION_UID) != Some(request.sandbox_uid)
        || request.client_uid / PER_USER_RANGE != request.sandbox_uid / PER_USER_RANGE
    {
        return Err(
            "SDK-sandbox client and runtime UIDs do not form one Android user mapping".to_owned(),
        );
    }
    Ok(())
}

fn connection_key(request: &NativeSdkSandboxServiceRequest) -> SandboxConnectionKey {
    SandboxConnectionKey {
        component: request.component.clone(),
        client_uid: request.client_uid,
        client_package_name: request.client_package_name.clone(),
        process_name: request.process_name.clone(),
    }
}

fn explicit_intent(component: &ComponentName) -> Intent {
    Intent {
        component: Some(component.clone()),
        ..Intent::default()
    }
}

struct SdkSandboxConnectionCallbacks {
    callbacks: Arc<dyn NativeSdkSandboxBindingCallbacks>,
}

impl NativeServiceConnectionCallbacks for SdkSandboxConnectionCallbacks {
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
