// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Typed Binder facade for the user-scoped PermissionController service owner.

#[cfg(native_framework_libcore)]
use crate::native_binder_process_owner as native_binder_process;
#[cfg(native_services_image)]
use native_framework::native_binder_process;

#[cfg(native_services_image)]
use native_framework::native_async_task_executor;
use super::binder_clients::{
    NativeAppOpsOwnerClient, NativeOneTimeSessionClient, NativeOneTimeSessionConfigSource,
    NativeOneTimeTimeoutCallerAuthorizer, NativePackageOwnerClient, NativePermissionOwnerClient,
};
use super::service::{
    OneTimePermissionControllerOwner, OneTimeSessionConfigReader, OneTimeTimeoutCaller,
    OneTimeTimeoutCallerAuthorizer, OneTimeTimeoutEntryError,
};
use super::{
    LocationOwnerClient, OneTimeSessionConfigSource, OneTimeStatsSink, OneTimeTimeoutExecutor,
};
use super::runtime_backup::RuntimePermissionBackupAuthority;
use binder::{BinderFeatures, ExceptionCode, Interface, ParcelFileDescriptor, Status, Strong};
use native_async_task_executor::AsyncTaskExecutor;
use native_activity_manager_compat_aidl::aidl::android::app::IActivityManager::IActivityManager;
use native_appops_permission_controller_aidl::aidl::com::android::server::appop::nativeappops::INativeAppOpsPermissionController::INativeAppOpsPermissionController;
use native_binder_process::BinderTransactionContext;
use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::INativePackagePermissionController::INativePackagePermissionController;
use native_permission_controller_backend_aidl::aidl::com::android::server::pm::nativepermission::INativePermissionControllerBackend::INativePermissionControllerBackend;
use native_permission_controller_backend_aidl::aidl::com::android::server::pm::nativepermission::INativePermissionManager::INativePermissionManager;
use native_permission_controller_one_time_aidl::aidl::com::android::permissioncontroller::permission::nativeonetime::INativeOneTimePermissionController::{
    BnNativeOneTimePermissionController, INativeOneTimePermissionController,
};
use native_permission_controller_one_time_aidl::aidl::com::android::permissioncontroller::permission::nativeonetime::INativePermissionControllerPolicyCallback::INativePermissionControllerPolicyCallback;
use native_permission_controller_one_time_aidl::aidl::com::android::permissioncontroller::permission::nativeonetime::INativeRuntimePermissionBackupCallback::INativeRuntimePermissionBackupCallback;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};

/// PermissionController app-owned policy reached by PermissionPolicy's manager calls.
///
/// Implementations retain API-34's package/permission/resource data loading, runtime-permission
/// database version, main-Looper retry, persistence, and logging authorities. They must schedule
/// on the app's existing executors and invoke the transferred callback exactly once; this Binder
/// facade neither constructs a substitute policy nor reports success without a completed effect.
pub trait PermissionControllerPolicyAuthority: Send + Sync + 'static {
    /// Performs default grants followed by the complete runtime-permission database upgrade.
    fn grant_or_upgrade_default_runtime_permissions(
        &self,
        callback: Box<dyn FnOnce(Result<(), String>) + Send>,
    ) -> Result<(), String>;

    /// Updates user-sensitive flags for all packages (`uid == -1`) or one exact full UID.
    fn update_user_sensitive_permission_flags(
        &self,
        uid: i32,
        callback: Box<dyn FnOnce(Result<(), String>) + Send>,
    ) -> Result<(), String>;
}

/// Original PermissionControllerServiceImpl.onOneTimePermissionSessionTimeout callback.
/// The Binder facade authorizes before invoking it. Its request-only dependencies are not
/// prerequisites of Application, Service construction or unrelated permission requests.
pub trait OneTimePermissionTimeoutAuthority: Send + Sync + 'static {
    /// Runs the authorized callback synchronously on its receiving Binder thread.
    fn on_one_time_permission_session_timeout(&self, package_name: &str) -> Result<(), String>;
}

/// Real owner dependencies composed for one authorized timeout request.
///
/// Package, Permission, AppOps, and the session manager are existing typed Binder authorities.
/// Location, stats, and DeviceConfig remain explicit contracts because no broad replacement
/// manager or local fallback is allowed in PermissionController.
pub struct NativeOneTimeTimeoutDependencies {
    /// User selected by the component binding. It scopes only the one-time endpoint; API-34
    /// runtime-permission backup receives its independently validated target user over Binder.
    pub user_id: u32,
    /// Package's private PermissionController facts endpoint.
    pub package_service: Strong<dyn INativePackagePermissionController>,
    /// Permission's private snapshot and optimistic mutation endpoint.
    pub permission_service: Strong<dyn INativePermissionControllerBackend>,
    /// AppOps's private one-time mode endpoint.
    pub app_ops_service: Strong<dyn INativeAppOpsPermissionController>,
    /// The actual Service Context field shared with the image wrapper, populated at attach.
    pub base_context: super::binder_clients::PermissionControllerBaseContext,
    /// Permission's existing `permissionmgr` endpoint for one-time session lifecycle.
    pub permission_manager: Strong<dyn INativePermissionManager>,
    /// Location's one-time provider/controller policy and warning client.
    pub location: Arc<dyn LocationOwnerClient>,
    /// PermissionController's non-blocking stats writer.
    pub stats: Arc<dyn OneTimeStatsSink>,
    /// PermissionController's live permissions-namespace DeviceConfig reader.
    pub session_config_reader: Arc<dyn OneTimeSessionConfigReader>,
    /// Runtime platform-group additions, including the enabled Health permission mapping.
    pub additional_platform_groups: Arc<super::permission_mapping::PermissionMapping>,
}

/// Binder facade over one PermissionController Service instance for one Android user.
///
/// PermissionControllerService.onBind creates a new Stub on each call. Clones retain the SAME
/// request authority, policy, backup owner and process AsyncTask executor; only into_binder()
/// allocates a new Binder identity. Existing Binders remain usable after the host drops its
/// reference, and the last reference releases these owners without a new thread or registry.
#[derive(Clone)]
pub struct NativeOneTimePermissionControllerService {
    timeout: Arc<dyn OneTimePermissionTimeoutAuthority>,
    timeout_authorizer: Arc<NativeOneTimeTimeoutCallerAuthorizer>,
    activity_manager: Strong<dyn IActivityManager>,
    runtime_permission_backup: Arc<RuntimePermissionBackupAuthority>,
    permission_policy: Arc<dyn PermissionControllerPolicyAuthority>,
    async_task_executor: Arc<AsyncTaskExecutor>,
}

impl NativeOneTimePermissionControllerService {
    /// Composes the Service without invoking its future timeout callback.
    pub fn new(
        timeout: Arc<dyn OneTimePermissionTimeoutAuthority>,
        activity_manager: Strong<dyn IActivityManager>,
        runtime_permission_backup: Arc<RuntimePermissionBackupAuthority>,
        permission_policy: Arc<dyn PermissionControllerPolicyAuthority>,
    ) -> Self {
        Self {
            timeout,
            timeout_authorizer: Arc::new(NativeOneTimeTimeoutCallerAuthorizer::new(activity_manager.clone())),
            activity_manager,
            runtime_permission_backup,
            permission_policy,
            async_task_executor: AsyncTaskExecutor::process_shared(),
        }
    }

    /// Produces a fresh Binder identity referring to this same Service/request authority.
    pub fn into_binder(self) -> Strong<dyn INativeOneTimePermissionController> {
        BnNativeOneTimePermissionController::new_binder(self, BinderFeatures::default())
    }
}

impl NativeOneTimeTimeoutDependencies {
    /// Composes only this request's existing timeout executor; no other-owner state is copied.
    pub fn into_owner(self) -> OneTimePermissionControllerOwner {
        let Self {
            user_id,
            package_service,
            permission_service,
            app_ops_service,
            base_context,
            permission_manager,
            location,
            stats,
            session_config_reader,
            additional_platform_groups,
        } = self;
        let session_config: Arc<dyn OneTimeSessionConfigSource> =
            Arc::new(NativeOneTimeSessionConfigSource::new(session_config_reader));
        let sessions = Arc::new(NativeOneTimeSessionClient::new(permission_manager.clone()));
        let executor = OneTimeTimeoutExecutor::new(
            Arc::new(NativePackageOwnerClient::new(package_service)),
            Arc::new(NativePermissionOwnerClient::new(permission_service)),
            Arc::new(NativeAppOpsOwnerClient::new(app_ops_service, base_context)),
            location,
            stats,
            session_config,
            sessions,
            additional_platform_groups,
        );
        OneTimePermissionControllerOwner::new(user_id, executor)
    }
}

impl Interface for NativeOneTimePermissionControllerService {}

impl INativeOneTimePermissionController for NativeOneTimePermissionControllerService {
    fn r#getRuntimePermissionBackup(
        &self,
        user_id: i32,
        pipe: &ParcelFileDescriptor,
    ) -> binder::Result<()> {
        self.enforce_caller_any(&["android.permission.GET_RUNTIME_PERMISSIONS"])?;
        let user_id = runtime_backup_user_id(user_id)?;
        let mut output = pipe.as_ref().try_clone().map_err(|error| {
            illegal_state(format!(
                "cannot duplicate runtime-permission backup output: {error}"
            ))
        })?;
        let authority = Arc::clone(&self.runtime_permission_backup);
        self.run_serial_and_wait(move || {
            // PermissionControllerServiceImpl logs owner/XML/pipe failures and still counts down
            // the Binder-thread latch. The client observes EOF/partial bytes, not a second Binder
            // exception after its oneway transaction was accepted.
            let _ = authority
                .get_runtime_permission_backup(user_id)
                .and_then(|backup| {
                    output.write_all(&backup).map_err(|error| {
                        super::runtime_backup::RuntimePermissionBackupError::Io(error.to_string())
                    })
                });
            Ok(())
        })
    }

    fn r#stageAndApplyRuntimePermissionsBackup(
        &self,
        user_id: i32,
        pipe: &ParcelFileDescriptor,
    ) -> binder::Result<()> {
        self.enforce_caller_any(&[
            "android.permission.GRANT_RUNTIME_PERMISSIONS",
            "android.permission.RESTORE_RUNTIME_PERMISSIONS",
        ])?;
        let user_id = runtime_backup_user_id(user_id)?;
        let mut input = pipe.as_ref().try_clone().map_err(|error| {
            illegal_state(format!(
                "cannot duplicate runtime-permission backup input: {error}"
            ))
        })?;
        let authority = Arc::clone(&self.runtime_permission_backup);
        self.run_serial_and_wait(move || {
            // As in the Java service, parse/restore/pipe failures leave the prior staged file in
            // place, are logged by the process diagnostics owner, and release the Binder latch.
            let mut bytes = Vec::new();
            let _ = input
                .read_to_end(&mut bytes)
                .map_err(|error| {
                    super::runtime_backup::RuntimePermissionBackupError::Io(error.to_string())
                })
                .and_then(|_| authority.stage_and_apply_runtime_permission_backup(user_id, &bytes));
            Ok(())
        })
    }

    fn r#applyStagedRuntimePermissionBackup(
        &self,
        package_name: &str,
        user_id: i32,
        callback: &Strong<dyn INativeRuntimePermissionBackupCallback>,
    ) -> binder::Result<()> {
        self.enforce_caller_any(&[
            "android.permission.GRANT_RUNTIME_PERMISSIONS",
            "android.permission.RESTORE_RUNTIME_PERMISSIONS",
        ])?;
        let user_id = runtime_backup_user_id(user_id)?;
        let package_name = package_name.to_owned();
        let callback = callback.clone();
        let authority = Arc::clone(&self.runtime_permission_backup);
        self.async_task_executor
            .execute_serial(move || {
                let has_more = authority
                    .apply_staged_runtime_permission_backup(&package_name, user_id)
                    .unwrap_or(false);
                let _ = callback.r#onComplete(has_more);
            })
            .map_err(|error| illegal_state(format!("AsyncTask rejected staged restore: {error}")))
    }

    fn r#grantOrUpgradeDefaultRuntimePermissions(
        &self,
        callback: &Strong<dyn INativePermissionControllerPolicyCallback>,
    ) -> binder::Result<()> {
        self.enforce_caller_any(&["android.permission.ADJUST_RUNTIME_PERMISSIONS_POLICY"])?;
        let terminal = Arc::new(PermissionPolicyBinderCompletion::new(callback.clone()));
        let terminal_for_callback = Arc::clone(&terminal);
        let completion = Box::new(move |result| terminal_for_callback.complete(result));
        if let Err(error) = self
            .permission_policy
            .grant_or_upgrade_default_runtime_permissions(completion)
        {
            terminal.complete(Err(error));
        }
        Ok(())
    }

    fn r#updateUserSensitiveForApp(
        &self,
        uid: i32,
        callback: &Strong<dyn INativePermissionControllerPolicyCallback>,
    ) -> binder::Result<()> {
        self.enforce_caller_any(&["android.permission.ADJUST_RUNTIME_PERMISSIONS_POLICY"])?;
        let terminal = Arc::new(PermissionPolicyBinderCompletion::new(callback.clone()));
        let terminal_for_callback = Arc::clone(&terminal);
        let completion = Box::new(move |result| terminal_for_callback.complete(result));
        if let Err(error) = self
            .permission_policy
            .update_user_sensitive_permission_flags(uid, completion)
        {
            terminal.complete(Err(error));
        }
        Ok(())
    }

    fn r#notifyOneTimePermissionSessionTimeout(&self, package_name: &str) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let caller = OneTimeTimeoutCaller {
            uid: transaction.calling_uid(), pid: transaction.calling_pid(),
        };
        // PermissionControllerService.java611: authorization precedes the implementation,
        // including request-specific dependency construction. Do not clear calling identity.
        let permitted = self.timeout_authorizer.may_notify_one_time_timeout(caller)
            .map_err(|error| timeout_status(OneTimeTimeoutEntryError::Authorization(error)))?;
        if !permitted {
            return Err(timeout_status(OneTimeTimeoutEntryError::Security { uid: caller.uid }));
        }
        self.timeout.on_one_time_permission_session_timeout(package_name).map_err(illegal_state)
    }
}

struct PermissionPolicyBinderCompletion {
    callback: Strong<dyn INativePermissionControllerPolicyCallback>,
    terminal: AtomicBool,
}

impl PermissionPolicyBinderCompletion {
    fn new(callback: Strong<dyn INativePermissionControllerPolicyCallback>) -> Self {
        Self {
            callback,
            terminal: AtomicBool::new(false),
        }
    }

    fn complete(&self, result: Result<(), String>) {
        if self.terminal.swap(true, Ordering::AcqRel) {
            return;
        }
        match result {
            Ok(()) => {
                let _ = self.callback.r#onComplete(true);
            }
            Err(error) => {
                let _ = self.callback.r#onError(&error);
            }
        }
    }
}

impl NativeOneTimePermissionControllerService {
    fn enforce_caller_any(&self, permissions: &[&str]) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let uid = i32::try_from(transaction.calling_uid()).map_err(|_| {
            illegal_state("calling UID does not fit ActivityManager permission-check range")
        })?;
        for permission in permissions {
            let granted = self
                .activity_manager
                .r#checkPermission(Some(permission), transaction.calling_pid(), uid)
                .map_err(|error| {
                    illegal_state(format!("caller permission check failed: {error:?}"))
                })?;
            if granted == 0 {
                return Ok(());
            }
        }
        Err(Status::new_exception_str(
            ExceptionCode::SECURITY,
            Some(format!(
                "uid {} lacks one of {permissions:?}",
                transaction.calling_uid()
            )),
        ))
    }

    fn run_serial_and_wait<F>(&self, operation: F) -> binder::Result<()>
    where
        F: FnOnce() -> Result<(), super::runtime_backup::RuntimePermissionBackupError>
            + Send
            + 'static,
    {
        let (sender, receiver) = mpsc::sync_channel(1);
        self.async_task_executor
            .execute_serial(move || {
                let _ = sender.send(operation());
            })
            .map_err(|error| {
                illegal_state(format!("AsyncTask rejected backup operation: {error}"))
            })?;
        receiver
            .recv()
            .map_err(|_| illegal_state("AsyncTask backup operation ended without completion"))?
            .map_err(|error| illegal_state(error.to_string()))
    }
}

fn illegal_state(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(message.into()))
}

/// `UserHandle` is an `int` in the API-34 controller contract. Negative special handles cannot
/// name a per-user Package/Permission snapshot or app-private delayed file, so fail before the
/// serial restore body can observe or mutate any owner state.
fn runtime_backup_user_id(user_id: i32) -> binder::Result<u32> {
    u32::try_from(user_id).map_err(|_| {
        Status::new_exception_str(
            ExceptionCode::ILLEGAL_ARGUMENT,
            Some(format!(
                "runtime-permission backup requires a concrete user, got {user_id}"
            )),
        )
    })
}

fn timeout_status(error: OneTimeTimeoutEntryError) -> Status {
    let message = error.to_string();
    match error {
        OneTimeTimeoutEntryError::Security { .. } => {
            Status::new_exception_str(ExceptionCode::SECURITY, Some(message))
        }
        OneTimeTimeoutEntryError::Authorization(_) | OneTimeTimeoutEntryError::Execution(_) => {
            Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(message))
        }
    }
}
