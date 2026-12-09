// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native API-34 `PermissionControllerManager` path used by one-time session expiry.
//!
//! The manager is process-shared for Permission's one `android.perm` Looper. It resolves the
//! user-specific PermissionController component through Package when a user manager is created,
//! then uses the shared ServiceConnector runtime for serialized bind, Binder-death recovery,
//! request execution, and the exact 10-second idle unbind. It creates no thread or Looper.

#[cfg(native_framework_libcore)]
use crate::native_binder_process_owner as native_binder_process;
#[cfg(native_services_image)]
use native_framework::native_binder_process;

#[cfg(native_services_image)]
use native_framework::native_async_task_executor;
#[cfg(native_services_image)]
use native_framework::native_log_output;
#[cfg(target_os = "android")]
use native_framework::native_intent;

use super::binder_clients::{
    NativeOneTimePermissionControllerClient, NativeRuntimePermissionControllerClient,
};
use binder::{BinderFeatures, Interface, ParcelFileDescriptor, SpIBinder, Strong};
use native_async_task_executor::{AsyncTaskExecutor, Executor};
use native_binder_process::BinderCallingIdentity;
use native_handler_runtime::Handler;
use native_intent::ComponentName;
use native_permission_controller_one_time_aidl::aidl::com::android::permissioncontroller::permission::nativeonetime::INativeOneTimePermissionController::INativeOneTimePermissionController;
use native_permission_controller_one_time_aidl::aidl::com::android::permissioncontroller::permission::nativeonetime::INativePermissionControllerPolicyCallback::{
    BnNativePermissionControllerPolicyCallback, INativePermissionControllerPolicyCallback,
};
use native_permission_controller_one_time_aidl::aidl::com::android::permissioncontroller::permission::nativeonetime::INativeRuntimePermissionBackupCallback::{
    BnNativeRuntimePermissionBackupCallback, INativeRuntimePermissionBackupCallback,
};
use native_framework::native_service_connector;
use native_service_connector::platform_binder::PlatformServiceBinder;
use native_service_connector::{
    ConnectedService, ServiceBinding, ServiceConnection, ServiceConnector, ServiceConnectorConfig,
    ServicePromise,
};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, ErrorKind, Read, Write};
use std::os::unix::io::{AsRawFd, FromRawFd};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// `PermissionControllerService.SERVICE_INTERFACE` in API 34.
pub const PERMISSION_CONTROLLER_SERVICE_INTERFACE: &str =
    "android.permission.PermissionControllerService";

const REQUEST_TIMEOUT_MILLIS: u64 = 60_000;
pub use native_service_connector::ServiceUnbindError;
const UNBIND_TIMEOUT_MILLIS: u64 = 10_000;
const STREAM_TIMEOUT_MILLIS: u64 = 30_000;
const SYSTEM_USER_ID: u32 = 0;

/// Package/ActivityManager component route consumed by the one-time manager client.
///
/// Package owns known-package selection and per-user component resolution. ActivityManager owns
/// the real Context-equivalent bind record, process start, publication callback, death handling,
/// and matching unbind. Implementations must not substitute a ServiceManager lookup or local
/// endpoint when either owner is unavailable.
pub trait OneTimePermissionControllerComponentRoute: Send + Sync + 'static {
    /// Creates the original ServiceConnector Context-as-user once, before any binding attempt.
    fn for_user(&self, user_id: u32) -> Result<Arc<dyn OneTimePermissionControllerComponentRoute>, String>;

    /// Returns Package's installed privileged PermissionController package name.
    fn permission_controller_package_name(&self) -> Result<String, String>;

    /// Resolves the package-constrained service for `user_id`, matching `resolveService(..., 0)`.
    fn resolve_permission_controller_component(
        &self,
        service_interface: &str,
        permission_controller_package_name: &str,
        user_id: u32,
    ) -> Result<ComponentName, String>;

    /// Binds the explicit component as system_server for the requested Android user.
    fn bind_permission_controller(
        &self,
        component: &ComponentName,
        user_id: u32,
        binding_flags: u32,
        callback_executor: Arc<dyn Executor>,
        connection: Arc<dyn OneTimePermissionControllerComponentConnection>,
    ) -> Result<bool, native_handler_runtime::CallbackFailure>;

    /// Unbinds the exact connection object supplied to `bind_permission_controller`.
    fn unbind_permission_controller(
        &self,
        connection: Arc<dyn OneTimePermissionControllerComponentConnection>,
    ) -> Result<(), native_service_connector::ServiceUnbindError>;
}

/// Raw component-service callbacks delivered by ActivityManager to the manager client.
pub trait OneTimePermissionControllerComponentConnection: Send + Sync + 'static {
    /// Delivers publication, null binding, or permanent binding death for the component.
    fn on_service_connected(
        &self,
        component: &ComponentName,
        endpoint: Option<SpIBinder>,
        dead: bool,
    );

    /// Delivers temporary component-process disconnection while the Context binding remains.
    fn on_service_disconnected(&self, component: &ComponentName);
}

/// Bound subset of `IPermissionController` used by Permission's one-time and backup consumers.
///
/// The service is selected by the manager's component user; the three runtime-permission calls
/// retain API-34's separately supplied target user. Keeping both facts in this one typed endpoint
/// lets the existing `ServiceConnector` own binding, Binder death, request timeout, and idle
/// unbind exactly once.
trait RemotePermissionController: Send + Sync + 'static {
    fn get_runtime_permission_backup(
        &self,
        user_id: u32,
        pipe: &ParcelFileDescriptor,
    ) -> Result<(), String>;

    fn stage_and_apply_runtime_permissions_backup(
        &self,
        user_id: u32,
        pipe: &ParcelFileDescriptor,
    ) -> Result<(), String>;

    fn apply_staged_runtime_permission_backup(
        &self,
        package_name: &str,
        user_id: u32,
        callback: &Strong<dyn INativeRuntimePermissionBackupCallback>,
    ) -> Result<(), String>;

    fn grant_or_upgrade_default_runtime_permissions(
        &self,
        callback: &Strong<dyn INativePermissionControllerPolicyCallback>,
    ) -> Result<(), String>;

    fn update_user_sensitive_for_app(
        &self,
        uid: i32,
        callback: &Strong<dyn INativePermissionControllerPolicyCallback>,
    ) -> Result<(), String>;

    fn notify_one_time_permission_session_timeout(&self, package_name: &str) -> Result<(), String>;
}

struct NativePermissionControllerClient {
    one_time: NativeOneTimePermissionControllerClient,
    runtime_permissions: NativeRuntimePermissionControllerClient,
}

impl NativePermissionControllerClient {
    fn new(service: Strong<dyn INativeOneTimePermissionController>) -> Self {
        Self {
            one_time: NativeOneTimePermissionControllerClient::new(service.clone()),
            runtime_permissions: NativeRuntimePermissionControllerClient::new(service),
        }
    }
}

impl RemotePermissionController for NativePermissionControllerClient {
    fn get_runtime_permission_backup(
        &self,
        user_id: u32,
        pipe: &ParcelFileDescriptor,
    ) -> Result<(), String> {
        self.runtime_permissions
            .get_runtime_permission_backup(user_id, pipe)
    }

    fn stage_and_apply_runtime_permissions_backup(
        &self,
        user_id: u32,
        pipe: &ParcelFileDescriptor,
    ) -> Result<(), String> {
        self.runtime_permissions
            .stage_and_apply_runtime_permissions_backup(user_id, pipe)
    }

    fn apply_staged_runtime_permission_backup(
        &self,
        package_name: &str,
        user_id: u32,
        callback: &Strong<dyn INativeRuntimePermissionBackupCallback>,
    ) -> Result<(), String> {
        self.runtime_permissions
            .apply_staged_runtime_permission_backup(package_name, user_id, callback)
    }

    fn grant_or_upgrade_default_runtime_permissions(
        &self,
        callback: &Strong<dyn INativePermissionControllerPolicyCallback>,
    ) -> Result<(), String> {
        self.runtime_permissions
            .grant_or_upgrade_default_runtime_permissions(callback)
    }

    fn update_user_sensitive_for_app(
        &self,
        uid: i32,
        callback: &Strong<dyn INativePermissionControllerPolicyCallback>,
    ) -> Result<(), String> {
        self.runtime_permissions
            .update_user_sensitive_for_app(uid, callback)
    }

    fn notify_one_time_permission_session_timeout(&self, package_name: &str) -> Result<(), String> {
        self.one_time
            .notify_one_time_permission_session_timeout(package_name)
    }
}

#[derive(Default)]
struct ManagerState {
    job_handler: Option<Handler>,
    remote_services: BTreeMap<u32, ServiceConnector<dyn RemotePermissionController>>,
    permission_policy_diagnostics: Vec<String>,
}

/// Process-shared one-time subset of API-34 `PermissionControllerManager`.
pub struct NativeOneTimePermissionControllerManager {
    route: Arc<dyn OneTimePermissionControllerComponentRoute>,
    process_main_handler: Handler,
    state: Arc<Mutex<ManagerState>>,
}

impl NativeOneTimePermissionControllerManager {
    /// Creates an unprepared manager on the existing process-main Looper.
    ///
    /// `android.perm` remains lazy and is supplied to [`Self::prepare_user`] only when Permission
    /// constructs its first one-time user manager.
    pub fn new(
        route: Arc<dyn OneTimePermissionControllerComponentRoute>,
        process_main_handler: Handler,
    ) -> Self {
        Self {
            route,
            process_main_handler,
            state: Arc::new(Mutex::new(ManagerState::default())),
        }
    }

    /// Returns a zero-state PermissionPolicy projection over this process-shared manager.
    pub fn permission_policy_projection(
        self: &Arc<Self>,
    ) -> NativePermissionPolicyControllerProjection {
        NativePermissionPolicyControllerProjection {
            manager: Arc::clone(self),
        }
    }

    /// Resolves and freezes one user's component on Permission's shared `android.perm` Looper.
    pub fn prepare_user(&self, user_id: u32, job_handler: &Handler) -> Result<(), String> {
        let mut state = lock_unpoisoned(&self.state);
        if let Some(bound_handler) = state.job_handler.as_ref() {
            if !bound_handler.is_same_looper(job_handler) {
                return Err(
                    "one-time PermissionControllerManager was reused across Handler threads"
                        .to_owned(),
                );
            }
        }
        if state.remote_services.contains_key(&user_id) {
            return Ok(());
        }

        let package_name = self.route.permission_controller_package_name()?;
        if package_name.is_empty() {
            return Err("Package returned an empty PermissionController package name".to_owned());
        }
        let component = self.route.resolve_permission_controller_component(
            PERMISSION_CONTROLLER_SERVICE_INTERFACE,
            &package_name,
            user_id,
        )?;
        if component.package_name().is_empty() || component.class_name().is_empty() {
            return Err(format!(
                "PermissionController resolver returned an empty component for user {user_id}"
            ));
        }
        if component.package_name() != package_name {
            return Err(format!(
                "PermissionController resolver returned component {component} outside package {package_name}"
            ));
        }

        let binding: Arc<dyn ServiceBinding<dyn RemotePermissionController>> =
            Arc::new(NativeOneTimePermissionControllerServiceBinding {
                route: self.route.for_user(user_id)?,
                component,
                user_id,
                state: Mutex::new(BindingState::default()),
            });
        let connector = ServiceConnector::new(
            binding,
            job_handler,
            &self.process_main_handler,
            ServiceConnectorConfig {
                binding_flags: 0,
                disconnect_timeout_millis: Some(UNBIND_TIMEOUT_MILLIS),
                request_timeout_millis: Some(REQUEST_TIMEOUT_MILLIS),
            },
        );
        if state.job_handler.is_none() {
            state.job_handler = Some(job_handler.clone());
        }
        state.remote_services.insert(user_id, connector);
        Ok(())
    }

    /// Obtains the one component connector for `user_id` on its existing `android.perm` Looper.
    ///
    /// This is intentionally private to the PermissionController manager family: it shares the
    /// API-34 manager's connection, timeout, idle-unbind, and Binder-death state instead of
    /// inventing a second backup-specific binding or a direct local endpoint.
    fn connector_for_user(
        &self,
        user_id: u32,
        job_handler: &Handler,
    ) -> Result<ServiceConnector<dyn RemotePermissionController>, String> {
        self.prepare_user(user_id, job_handler)?;
        lock_unpoisoned(&self.state)
            .remote_services
            .get(&user_id)
            .cloned()
            .ok_or_else(|| {
                format!(
                    "PermissionControllerManager lost the connector it prepared for Android user {user_id}"
                )
            })
    }

    /// Enqueues API-34's target-user default grant/upgrade and delivers its boolean callback.
    ///
    /// The component is resolved for `user_id`, while callback delivery uses the executor paired
    /// with the supplied `android.perm` Handler. ServiceConnector owns Binder death and its
    /// 60-second request timeout. PermissionPolicy, not this client, owns the blocking wait.
    pub fn grant_or_upgrade_default_runtime_permissions(
        &self,
        user_id: u32,
        permission_handler: &Handler,
        callback_executor: Arc<dyn Executor>,
        callback: Box<dyn FnOnce(bool) + Send>,
    ) -> Result<(), String> {
        let connector = self.connector_for_user(user_id, permission_handler)?;
        let future = connector.post_async(move |service, promise| {
            let callback: Strong<dyn INativePermissionControllerPolicyCallback> =
                BnNativePermissionControllerPolicyCallback::new_binder(
                    PermissionControllerPolicyCompletion { promise },
                    BinderFeatures::default(),
                );
            service.grant_or_upgrade_default_runtime_permissions(&callback)
        });
        future.when_complete(Some(callback_executor), move |result| {
            callback(match result {
                Ok(successful) => successful,
                Err(error) => {
                    native_log_output::error(native_log_output::MAIN, "PermissionControllerManager",
                        &format!("Error granting or upgrading runtime permissions: {error}"));
                    false
                }
            });
        });
        Ok(())
    }

    /// Enqueues API-34's asynchronous user-sensitive update in the target user's component.
    pub fn update_user_sensitive(
        &self,
        user_id: u32,
        permission_handler: &Handler,
    ) -> Result<(), String> {
        self.enqueue_user_sensitive_update(user_id, -1, permission_handler)
    }

    /// Enqueues the full UID update in the component selected by that UID's Android user.
    pub fn update_user_sensitive_for_app(
        &self,
        uid: u32,
        permission_handler: &Handler,
    ) -> Result<(), String> {
        let user_id = uid / 100_000;
        let uid = i32::try_from(uid)
            .map_err(|_| format!("Android UID {uid} does not fit the AIDL int range"))?;
        self.enqueue_user_sensitive_update(user_id, uid, permission_handler)
    }

    fn enqueue_user_sensitive_update(
        &self,
        user_id: u32,
        uid: i32,
        permission_handler: &Handler,
    ) -> Result<(), String> {
        validate_runtime_backup_user_id(user_id)?;
        let connector = self.connector_for_user(user_id, permission_handler)?;
        let future = connector.post_async(move |service, promise| {
            let callback: Strong<dyn INativePermissionControllerPolicyCallback> =
                BnNativePermissionControllerPolicyCallback::new_binder(
                    PermissionControllerPolicyCompletion { promise },
                    BinderFeatures::default(),
                );
            service.update_user_sensitive_for_app(uid, &callback)
        });
        let state = Arc::clone(&self.state);
        future.when_complete(None, move |result| {
            if let Err(error) = result {
                lock_unpoisoned(&state)
                    .permission_policy_diagnostics
                    .push(format!(
                        "PermissionController user-sensitive update failed for user {user_id}, uid {uid}: {error}"
                    ));
            }
        });
        // PermissionControllerManager.updateUserSensitiveForApp returns immediately after
        // postAsync and only logs its future's later terminal error. `Ok` therefore means the
        // real connector owns the request, never that app policy mutation has completed.
        Ok(())
    }

    /// Drains asynchronous PermissionPolicy failures that API 34 logs instead of returning.
    pub fn drain_permission_policy_diagnostics(&self) -> Vec<String> {
        std::mem::take(&mut lock_unpoisoned(&self.state).permission_policy_diagnostics)
    }

    /// Enqueues the synchronous PermissionController callback on `android.perm`.
    ///
    /// The return value covers Handler acceptance only, matching `ServiceConnector.run`; Binder
    /// failures are retained by the connector as fire-and-forget diagnostics.
    pub fn notify_one_time_permission_session_timeout(
        &self,
        user_id: u32,
        package_name: &str,
    ) -> Result<(), String> {
        let connector = lock_unpoisoned(&self.state)
            .remote_services
            .get(&user_id)
            .cloned()
            .ok_or_else(|| {
                format!("PermissionControllerManager was not prepared for Android user {user_id}")
            })?;
        let package_name = package_name.to_owned();
        if connector
            .run(move |service| service.notify_one_time_permission_session_timeout(&package_name))
        {
            Ok(())
        } else {
            Err("android.perm rejected the PermissionController request".to_owned())
        }
    }
}

/// Zero-state owner projection adapted by system_server to PermissionPolicy's consumer trait.
#[derive(Clone)]
pub struct NativePermissionPolicyControllerProjection {
    manager: Arc<NativeOneTimePermissionControllerManager>,
}

impl NativePermissionPolicyControllerProjection {
    /// Resolves the user-specific service into the shared manager without binding yet.
    pub fn prepare_permission_controller_for_user(
        &self,
        user_id: u32,
        permission_handler: &Handler,
    ) -> Result<(), String> {
        self.manager.prepare_user(user_id, permission_handler)
    }

    /// Enqueues the target-user grant/upgrade through its callback Executor.
    pub fn grant_or_upgrade_default_runtime_permissions_if_needed(
        &self,
        user_id: u32,
        permission_handler: &Handler,
        callback_executor: Arc<dyn Executor>,
        callback: Box<dyn FnOnce(bool) + Send>,
    ) -> Result<(), String> {
        self.manager.grant_or_upgrade_default_runtime_permissions(
            user_id,
            permission_handler,
            callback_executor,
            callback,
        )
    }

    /// Enqueues an all-package sensitivity update for the target user's component.
    pub fn update_user_sensitive(
        &self,
        user_id: u32,
        permission_handler: &Handler,
    ) -> Result<(), String> {
        self.manager
            .update_user_sensitive(user_id, permission_handler)
    }

    /// Enqueues a sensitivity update for one exact full Android UID.
    pub fn update_user_sensitive_for_app(
        &self,
        uid: u32,
        permission_handler: &Handler,
    ) -> Result<(), String> {
        self.manager
            .update_user_sensitive_for_app(uid, permission_handler)
    }
}

struct PermissionControllerPolicyCompletion {
    promise: ServicePromise<bool>,
}

impl Interface for PermissionControllerPolicyCompletion {}

impl INativePermissionControllerPolicyCallback for PermissionControllerPolicyCompletion {
    fn r#onComplete(&self, successful: bool) -> binder::Result<()> {
        let _ = self.promise.complete(successful);
        Ok(())
    }

    fn r#onError(&self, message: &str) -> binder::Result<()> {
        let message = if message.is_empty() {
            "PermissionController policy operation failed without a diagnostic"
        } else {
            message
        };
        let _ = self.promise.fail(message);
        Ok(())
    }
}

/// Narrow local client seam consumed by Permission's `systemReady` owner.
///
/// This mirrors the three API-34 `PermissionControllerManager` runtime-permission operations
/// without importing Permission's trait back into this app-owned crate. The system-server adapter
/// is deliberately one layer outside this owner to preserve the original module direction.
pub trait RuntimePermissionControllerManagerClient: Send + Sync + 'static {
    /// Streams one target user's runtime-permission backup and delivers bytes on the caller's
    /// supplied completion Executor.
    fn get_runtime_permission_backup(
        &self,
        user_id: u32,
        callback_executor: Arc<dyn Executor>,
        callback: Box<dyn FnOnce(Vec<u8>) + Send>,
    ) -> Result<(), String>;

    /// Sends one target user's staged runtime-permission backup through the bound system-user
    /// PermissionController component.
    fn stage_and_apply_runtime_permissions_backup(
        &self,
        backup: Vec<u8>,
        user_id: u32,
    ) -> Result<(), String>;

    /// Applies one package's delayed staged state and reports whether staged work remains.
    fn apply_staged_runtime_permission_backup(
        &self,
        package_name: String,
        user_id: u32,
        callback_executor: Arc<dyn Executor>,
        callback: Box<dyn FnOnce(bool) + Send>,
    ) -> Result<(), String>;
}

/// Factory supplied to Permission at the API-34 `PermissionManager.systemReady` seam.
///
/// `PermissionControllerManager` is constructed from system_server's system-user context. The
/// actual backup/restore user remains an operation argument; using that target user to bind the
/// component would conflate two distinct API-34 ownership scopes.
pub struct NativeRuntimePermissionControllerManagerFactory {
    component_manager: Arc<NativeOneTimePermissionControllerManager>,
}

impl NativeRuntimePermissionControllerManagerFactory {
    /// Creates the factory backed by the existing process-shared PermissionController manager.
    pub fn new(component_manager: Arc<NativeOneTimePermissionControllerManager>) -> Self {
        Self { component_manager }
    }

    /// Prepares or reuses the real system-user component binding on Permission's `android.perm`
    /// Handler and returns the typed runtime-permission client.
    pub fn create(
        &self,
        handler: Handler,
    ) -> Result<Arc<dyn RuntimePermissionControllerManagerClient>, String> {
        let connector = self
            .component_manager
            .connector_for_user(SYSTEM_USER_ID, &handler)?;
        Ok(Arc::new(NativeRuntimePermissionControllerManager {
            connector,
        }))
    }
}

/// Concrete API-34 runtime-permission manager client. It owns no process, Handler, Looper, or
/// thread: `ServiceConnector` uses the supplied `android.perm` Handler, and stream bodies use the
/// existing process-shared AsyncTask `THREAD_POOL_EXECUTOR` equivalent.
pub struct NativeRuntimePermissionControllerManager {
    connector: ServiceConnector<dyn RemotePermissionController>,
}

impl RuntimePermissionControllerManagerClient for NativeRuntimePermissionControllerManager {
    #[allow(clippy::manual_unwrap_or_default)] // Keep the original failure/default branch.
    fn get_runtime_permission_backup(
        &self,
        user_id: u32,
        callback_executor: Arc<dyn Executor>,
        callback: Box<dyn FnOnce(Vec<u8>) + Send>,
    ) -> Result<(), String> {
        validate_runtime_backup_user_id(user_id)?;
        let future = self.connector.post_async(move |service, promise| {
            let (read_end, write_end) = create_runtime_permission_stream_pipe()?;
            set_nonblocking(&read_end)?;
            let remote_end = ParcelFileDescriptor::new(write_end);
            service.get_runtime_permission_backup(user_id, &remote_end)?;
            drop(remote_end);
            AsyncTaskExecutor::process_shared()
                .execute_async_task(move || match read_stream_to_end(read_end) {
                    Ok(backup) => {
                        let _ = promise.complete(backup);
                    }
                    Err(error) => {
                        let _ = promise.fail(error);
                    }
                })
                .map_err(|error| {
                    format!("AsyncTask rejected runtime-permission backup stream: {error}")
                })
        });
        // API-34's `RemoteStream.receiveBytes(...).whenCompleteAsync(...)` returns an empty
        // payload on every remote/pipe/timeout failure. It does not clear Binder identity here.
        future.when_complete(Some(callback_executor), move |result| {
            callback(match result {
                Ok(backup) => backup,
                Err(_) => Vec::new(),
            });
        });
        Ok(())
    }

    fn stage_and_apply_runtime_permissions_backup(
        &self,
        backup: Vec<u8>,
        user_id: u32,
    ) -> Result<(), String> {
        validate_runtime_backup_user_id(user_id)?;
        let future = self.connector.post_async(move |service, promise| {
            let (read_end, write_end) = create_runtime_permission_stream_pipe()?;
            set_nonblocking(&write_end)?;
            let remote_end = ParcelFileDescriptor::new(read_end);
            service.stage_and_apply_runtime_permissions_backup(user_id, &remote_end)?;
            drop(remote_end);
            AsyncTaskExecutor::process_shared()
                .execute_async_task(move || match write_stream_all(write_end, &backup) {
                    Ok(()) => {
                        let _ = promise.complete(());
                    }
                    Err(error) => {
                        let _ = promise.fail(error);
                    }
                })
                .map_err(|error| {
                    format!("AsyncTask rejected staged runtime-permission restore stream: {error}")
                })
        });
        // Java's `whenComplete` only logs this asynchronous result. The connector retains its
        // failure diagnostics and the caller intentionally receives no completion callback.
        future.when_complete(None, |_| {});
        Ok(())
    }

    fn apply_staged_runtime_permission_backup(
        &self,
        package_name: String,
        user_id: u32,
        callback_executor: Arc<dyn Executor>,
        callback: Box<dyn FnOnce(bool) + Send>,
    ) -> Result<(), String> {
        validate_runtime_backup_user_id(user_id)?;
        let future = self.connector.post_async(move |service, promise| {
            let completion: Strong<dyn INativeRuntimePermissionBackupCallback> =
                BnNativeRuntimePermissionBackupCallback::new_binder(
                    RuntimePermissionBackupCompletion { promise },
                    BinderFeatures::default(),
                );
            service.apply_staged_runtime_permission_backup(&package_name, user_id, &completion)
        });
        // This is the one API-34 manager callback that clears inbound Binder identity before
        // invoking Permission's continuation. Error means "try the next package" (`true`).
        future.when_complete(Some(callback_executor), move |result| {
            let _identity = BinderCallingIdentity::clear();
            callback(result.unwrap_or(true));
        });
        Ok(())
    }
}

struct RuntimePermissionBackupCompletion {
    promise: ServicePromise<bool>,
}

impl Interface for RuntimePermissionBackupCompletion {}

impl INativeRuntimePermissionBackupCallback for RuntimePermissionBackupCompletion {
    fn r#onComplete(&self, has_more_backup: bool) -> binder::Result<()> {
        let _ = self.promise.complete(has_more_backup);
        Ok(())
    }
}

#[derive(Default)]
struct BindingState {
    connection: Option<Arc<PermissionControllerBindingConnection>>,
}

struct NativeOneTimePermissionControllerServiceBinding {
    route: Arc<dyn OneTimePermissionControllerComponentRoute>,
    component: ComponentName,
    user_id: u32,
    state: Mutex<BindingState>,
}

impl ServiceBinding<dyn RemotePermissionController> for NativeOneTimePermissionControllerServiceBinding {
    fn bind(&self, binding_flags: u32, callback_executor: Arc<dyn Executor>,
        connection: Arc<dyn ServiceConnection<dyn RemotePermissionController>>) -> Result<bool, native_handler_runtime::CallbackFailure> {
        // This is only a typed callback projection of ServiceConnector.this. Its identity
        // survives false/exceptional binds and unbind/rebind; LoadedApk owns registration.
        let route_connection = {
            let mut state = lock_unpoisoned(&self.state);
            if let Some(current) = state.connection.as_ref() {
                current.clone()
            } else {
                let current = Arc::new(PermissionControllerBindingConnection {
                    connector_connection: connection,
                });
                state.connection = Some(current.clone());
                current
            }
        };
        self.route.bind_permission_controller(&self.component, self.user_id, binding_flags,
            callback_executor, route_connection)
    }

    fn unbind(&self) -> Result<(), native_service_connector::ServiceUnbindError> {
        let connection = lock_unpoisoned(&self.state).connection.clone()
            .ok_or_else(|| native_service_connector::ServiceUnbindError::IllegalArgument(
                "ServiceConnection not registered".to_owned()))?;
        self.route.unbind_permission_controller(connection)
    }
}

struct PermissionControllerBindingConnection {
    connector_connection: Arc<dyn ServiceConnection<dyn RemotePermissionController>>,
}

impl PermissionControllerBindingConnection {
    fn binding_died(&self) {
        self.connector_connection.on_binding_died();
    }
}

impl OneTimePermissionControllerComponentConnection for PermissionControllerBindingConnection {
    fn on_service_connected(
        &self,
        _component: &ComponentName,
        endpoint: Option<SpIBinder>,
        dead: bool,
    ) {
        if dead {
            self.binding_died();
            return;
        }
        let Some(endpoint) = endpoint else {
            // LoadedApk.ServiceDispatcher delivers this state as onNullBinding(). API-34
            // ServiceConnector.Impl does not override it, so preserve the live Context binding
            // and leave queued work pending rather than treating it as permanent binding death.
            return;
        };
        let service = match endpoint
            .clone()
            .into_interface::<dyn INativeOneTimePermissionController>()
        {
            Ok(service) => service,
            Err(_) => {
                self.binding_died();
                return;
            }
        };
        let interface: Arc<dyn RemotePermissionController> =
            Arc::new(NativePermissionControllerClient::new(service));
        self.connector_connection
            .on_service_connected(ConnectedService {
                interface,
                binder: Arc::new(PlatformServiceBinder::new(endpoint)),
            });
    }

    fn on_service_disconnected(&self, _component: &ComponentName) {
        self.connector_connection.on_service_disconnected();
    }
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn validate_runtime_backup_user_id(user_id: u32) -> Result<(), String> {
    i32::try_from(user_id)
        .map(|_| ())
        .map_err(|_| format!("Android user ID {user_id} does not fit the AIDL int range"))
}

// These are Linux/Android's stable `fcntl.h` and `poll.h` values. The app module already links
// Bionic through libbinder; using the real kernel pipe preserves `RemoteStream`'s one-way FD
// semantics instead of introducing a socket, helper process, or background daemon.
const O_NONBLOCK: i32 = 0o4000;
const O_CLOEXEC: i32 = 0o2000000;
const F_GETFL: i32 = 3;
const F_SETFL: i32 = 4;
const POLLIN: i16 = 0x0001;
const POLLOUT: i16 = 0x0004;
const POLLERR: i16 = 0x0008;
const POLLHUP: i16 = 0x0010;
const POLLNVAL: i16 = 0x0020;
const STREAM_BUFFER_BYTES: usize = 16 * 1024;

#[repr(C)]
struct PollFd {
    fd: i32,
    events: i16,
    revents: i16,
}

extern "C" {
    fn pipe2(pipefd: *mut i32, flags: i32) -> i32;
    fn fcntl(fd: i32, command: i32, ...) -> i32;
    fn poll(fds: *mut PollFd, nfds: usize, timeout: i32) -> i32;
}

/// Creates the two real ends passed through `ParcelFileDescriptor`, with close-on-exec retained
/// on both ends. The caller chooses which local side needs nonblocking deadline enforcement; the
/// remote side stays blocking, matching `ParcelFileDescriptor.createPipe()`.
fn create_runtime_permission_stream_pipe() -> Result<(File, File), String> {
    let mut descriptors = [-1_i32; 2];
    let result = unsafe {
        // Safety: `descriptors` has room for exactly the two owned FDs written by `pipe2`.
        pipe2(descriptors.as_mut_ptr(), O_CLOEXEC)
    };
    if result != 0 {
        return Err(format!(
            "cannot create runtime-permission stream pipe: {}",
            io::Error::last_os_error()
        ));
    }
    let read_end = unsafe {
        // Safety: a successful `pipe2` initialized a unique owned read descriptor.
        File::from_raw_fd(descriptors[0])
    };
    let write_end = unsafe {
        // Safety: a successful `pipe2` initialized a distinct unique owned write descriptor.
        File::from_raw_fd(descriptors[1])
    };
    Ok((read_end, write_end))
}

fn set_nonblocking(file: &File) -> Result<(), String> {
    let flags = unsafe {
        // Safety: `file` owns a live descriptor for the duration of this call.
        fcntl(file.as_raw_fd(), F_GETFL)
    };
    if flags < 0 {
        return Err(format!(
            "cannot get runtime-permission stream flags: {}",
            io::Error::last_os_error()
        ));
    }
    let result = unsafe {
        // Safety: this updates flags only for the live descriptor borrowed above.
        fcntl(file.as_raw_fd(), F_SETFL, flags | O_NONBLOCK)
    };
    if result < 0 {
        return Err(format!(
            "cannot set runtime-permission stream nonblocking mode: {}",
            io::Error::last_os_error()
        ));
    }
    Ok(())
}

fn read_stream_to_end(mut input: File) -> Result<Vec<u8>, String> {
    let deadline = Instant::now() + Duration::from_millis(STREAM_TIMEOUT_MILLIS);
    let mut bytes = Vec::new();
    let mut buffer = [0_u8; STREAM_BUFFER_BYTES];
    loop {
        wait_for_pipe(input.as_raw_fd(), POLLIN, deadline, "read")?;
        match input.read(&mut buffer) {
            Ok(0) => return Ok(bytes),
            Ok(count) => bytes.extend_from_slice(&buffer[..count]),
            Err(error) if error.kind() == ErrorKind::WouldBlock => continue,
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(error) => {
                return Err(format!(
                    "cannot read runtime-permission backup stream: {error}"
                ));
            }
        }
    }
}

fn write_stream_all(mut output: File, bytes: &[u8]) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_millis(STREAM_TIMEOUT_MILLIS);
    let mut offset = 0;
    while offset < bytes.len() {
        wait_for_pipe(output.as_raw_fd(), POLLOUT, deadline, "write")?;
        match output.write(&bytes[offset..]) {
            Ok(0) => {
                return Err(
                    "runtime-permission staged-restore stream closed before all bytes were written"
                        .to_owned(),
                );
            }
            Ok(count) => offset += count,
            Err(error) if error.kind() == ErrorKind::WouldBlock => continue,
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(error) => {
                return Err(format!(
                    "cannot write runtime-permission staged-restore stream: {error}"
                ));
            }
        }
    }
    Ok(())
}

fn wait_for_pipe(fd: i32, wanted: i16, deadline: Instant, operation: &str) -> Result<(), String> {
    loop {
        let now = Instant::now();
        if now >= deadline {
            return Err(format!(
                "runtime-permission stream {operation} timed out after {STREAM_TIMEOUT_MILLIS}ms"
            ));
        }
        let remaining = deadline.duration_since(now);
        let timeout_millis = remaining.as_millis().clamp(1, i32::MAX as u128) as i32;
        let mut descriptor = PollFd {
            fd,
            events: wanted,
            revents: 0,
        };
        let result = unsafe {
            // Safety: `descriptor` remains valid and writable for this synchronous `poll` call.
            poll(&mut descriptor, 1, timeout_millis)
        };
        if result == 0 {
            return Err(format!(
                "runtime-permission stream {operation} timed out after {STREAM_TIMEOUT_MILLIS}ms"
            ));
        }
        if result < 0 {
            let error = io::Error::last_os_error();
            if error.kind() == ErrorKind::Interrupted {
                continue;
            }
            return Err(format!(
                "cannot poll runtime-permission stream for {operation}: {error}"
            ));
        }
        if descriptor.revents & POLLNVAL != 0 {
            return Err(format!(
                "runtime-permission stream {operation} has an invalid FD"
            ));
        }
        if descriptor.revents & wanted != 0 {
            return Ok(());
        }
        // A hung-up read end may still have buffered bytes. Let `read` consume them and return
        // EOF, while a hung-up write end is a failed client transfer just as `RemoteStream` is.
        if wanted == POLLIN && descriptor.revents & POLLHUP != 0 {
            return Ok(());
        }
        if descriptor.revents & (POLLERR | POLLHUP) != 0 {
            return Err(format!(
                "runtime-permission stream peer closed during {operation}"
            ));
        }
    }
}
