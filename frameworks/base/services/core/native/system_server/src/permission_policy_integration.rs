// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Process-local wiring for the API-34 PermissionPolicy system service.
//!
//! Every adapter below is a zero-state type join between existing owners. Package, User,
//! Permission, AppOps, PermissionController, ActivityThread and SystemServiceManager retain their
//! original authority, scheduling and lifecycle responsibilities.

use native_framework::native_activity_thread_runtime::{
    BroadcastDelivery, BroadcastPendingResult, NativeBroadcastReceiver, NativeRegisteredReceiver,
    NativeSystemActivityThread, NativeContextPackageManager, ReceiverRegistrationSpec,
};
use crate::native_activity_task_manager::{
    ActivityInterceptResult, ActivityInterceptorInfo, ActivityInterceptorTaskInfo,
    ActivityStartInterceptorCallback, ActivityTaskManagerAuthority,
};
use crate::native_appops_service::{
    AppOpsManagementStorageSource, AppOpsPermissionPolicyOp,
    NativeAppOpsPermissionPolicyProjection,
};
use crate::native_appops_state::{
    MODE_ALLOWED, MODE_DEFAULT, MODE_ERRORED, MODE_FOREGROUND, MODE_IGNORED,
};
use native_framework::native_async_task_executor::Executor;
use native_framework::native_binder_process::BinderCallingIdentity;
use native_framework::native_content_settings_client::NativeSettingsIntClient;
use native_device_config_read::DeviceConfigInterface;
use native_device_config_system_server::SystemServerDeviceConfig;
use native_framework::native_handler_runtime::Handler;
use crate::native_package_service::{
    install_broadcast_consumer::{
        PackageInstallDecodedBroadcastExtras, PackageInstallUserBroadcastPayloadCodec,
    },
    PackagePermissionPolicyBroadcastAction, PackagePermissionPolicyBroadcastDeliveryEndpoint,
    PackagePermissionPolicyDeliveredBroadcast, PackagePermissionPolicyPackageBroadcastObserver,
    PackagePermissionPolicyPackageObserver, PackagePermissionPolicyProjection,
};
use crate::native_permission_controller_one_time::controller_manager::NativePermissionPolicyControllerProjection;
use crate::native_permission_manager::{
    permission_policy::{
        NativePermissionPolicyService, PermissionPolicyAppOpMetadata, PermissionPolicyAppOpMode,
        PermissionPolicyAppOpsAuthority, PermissionPolicyAppOpsObserver,
        PermissionPolicyControllerAuthority, PermissionPolicyMultiSimConfigObserver,
        PermissionPolicyActivityInterceptorCallback, PermissionPolicyActivityLaunchInfo,
        PermissionPolicyActivityTaskAuthority, PermissionPolicyActivityThemeSource,
        PermissionPolicyTaskInfo,
        PermissionPolicyDeviceConfigSource, PermissionPolicyStorageAuthority,
        PermissionPolicyPackageAuthority, PermissionPolicyPackageBroadcastObserver,
        PermissionPolicyPackageManagerSource, PermissionPolicyPackageObserver,
        PermissionPolicyPackageSnapshot,
        PermissionPolicySetupCompleteAuthority, PermissionPolicyUserSetupState,
        PermissionPolicyUserAuthority,
    },
    system_server::NativePermissionSystemServerComposition,
};
use crate::native_system_service::{
    SystemService, TargetUser, PHASE_ACTIVITY_MANAGER_READY, PHASE_BOOT_COMPLETED,
    PHASE_DEVICE_SPECIFIC_SERVICES_READY,
};
use crate::native_storage_process::{
    AppOpMode as StorageAppOpMode, AppOpStorageAction, ProcessStorageSnapshotAdapter,
    StorageAppOp,
};
use crate::native_storage_process::system_server::StorageManagerMutationEndpoint;
use crate::native_activity_manager_service::process_owner::ActivityManagerProcessOwner;
use crate::native_user_service::NativeUserPermissionPolicyProjection;
use std::sync::{Arc, Mutex, MutexGuard};

/// The package receiver's binding to its real SystemService Context's Settings resolver.
pub(crate) struct PermissionPolicySetupCompleteBridge {
    pub settings: NativeSettingsIntClient,
    pub user_id: i32,
}

impl PermissionPolicySetupCompleteAuthority for PermissionPolicySetupCompleteBridge {
    fn user_setup_complete_state(&self) -> Result<PermissionPolicyUserSetupState, String> {
        self.settings.permission_policy_setup_complete(self.user_id)
            .map(|state| match state {
                Some(true) => PermissionPolicyUserSetupState::Complete,
                Some(false) => PermissionPolicyUserSetupState::Incomplete,
                None => PermissionPolicyUserSetupState::Missing,
            })
            .map_err(|failure| failure.to_string())
    }
}

/// The original `mPackageManager` field is created from PermissionPolicy's SystemService Context.
pub(crate) struct PermissionPolicyPackageManagerBridge {
    manager: NativeContextPackageManager,
    context_user_id: i32,
}

impl PermissionPolicyPackageManagerBridge {
    pub(crate) fn new(manager: NativeContextPackageManager, context_user_id: i32) -> Self {
        Self { manager, context_user_id }
    }
}

impl PermissionPolicyPackageManagerSource for PermissionPolicyPackageManagerBridge {
    fn permission_controller_package_name(&self) -> Result<String, String> {
        self.manager.permission_controller_package_name().map_err(|error| error.to_string())
    }

    fn package_uid(&self, package_name: &str) -> Result<Option<u32>, String> {
        self.manager.package_uid_for_user(Some(package_name), self.context_user_id)
            .map_err(|error| error.to_string())?
            .map(|uid| u32::try_from(uid).map_err(|_| format!(
                "PackageManager returned negative UID {uid} for {package_name:?}"
            )))
            .transpose()
    }

    fn application_target_sdk_as_user(&self, package_name: &str, user_id: i32)
        -> Result<Option<i32>, String> {
        self.manager.application_target_sdk_as_user(package_name, user_id)
            .map_err(|error| error.to_string())
    }
}

/// Original AttributeCache lookup for PermissionPolicyService.onActivityLaunched
/// Window_windowNoDisplay check on UserHandle.USER_SYSTEM.
pub(crate) struct PermissionPolicyAttributeCacheThemeSource;

impl PermissionPolicyActivityThemeSource for PermissionPolicyAttributeCacheThemeSource {
    fn window_no_display(&self, package_name: &str, theme_resource: u32) -> Result<bool, String> {
        use native_framework::native_system_resources_client::styleables;
        let no_display = native_framework::native_attribute_cache::get(
            package_name,
            theme_resource,
            &styleables::WINDOW,
            0,
            |array| array.get_boolean_classified(styleables::WINDOW_WINDOWNODISPLAY, false),
        )
        .map_err(|error| error.to_string())?
        .unwrap_or(false);
        Ok(no_display)
    }
}

/// Original PermissionPolicy Internal registers its one callback with ATMS at phase 550.
pub(crate) struct PermissionPolicyActivityTaskBridge {
    activity_task: Arc<ActivityTaskManagerAuthority>,
}

impl PermissionPolicyActivityTaskBridge {
    pub(crate) fn new(activity_task: Arc<ActivityTaskManagerAuthority>) -> Self {
        Self { activity_task }
    }
}

struct PermissionPolicyStartInterceptorBridge {
    callback: Arc<dyn PermissionPolicyActivityInterceptorCallback>,
}

impl ActivityStartInterceptorCallback for PermissionPolicyStartInterceptorBridge {
    fn on_intercept_activity_launch(
        &self,
        _info: &ActivityInterceptorInfo,
    ) -> Result<Option<ActivityInterceptResult>, String> {
        // API-34 PermissionPolicy's onInterceptActivityLaunch always returns null.
        Ok(None)
    }

    fn on_activity_launched(
        &self,
        task: &ActivityInterceptorTaskInfo,
        info: &ActivityInterceptorInfo,
    ) -> Result<(), String> {
        let user_id = u32::try_from(task.user_id)
            .map_err(|_| format!("ATMS callback supplied negative user {}", task.user_id))?;
        self.callback.on_activity_launched(PermissionPolicyActivityLaunchInfo {
            task: PermissionPolicyTaskInfo {
                task_id: task.task_id,
                user_id,
                base_intent: task.base_intent.clone(),
                base_activity_package: task.base_activity.as_ref()
                    .map(|component| component.package_name().to_owned()),
                top_activity_name: task.top_activity_name.clone(),
                num_activities: task.num_activities,
                focused: task.focused,
                visible: task.visible,
                running: task.running,
            },
            activity_package: info.resolved.package_name.clone(),
            activity_name: info.resolved.activity_name.clone(),
            theme_resource: info.resolved.theme_resource,
            calling_package: info.calling_package.clone(),
            intent: info.intent.clone(),
            eligible_for_legacy_prompt: false,
        })
    }
}

impl PermissionPolicyActivityTaskAuthority for PermissionPolicyActivityTaskBridge {
    fn register_permission_policy_activity_interceptor(
        &self,
        callback: Arc<dyn PermissionPolicyActivityInterceptorCallback>,
    ) -> Result<(), String> {
        self.activity_task.register_activity_start_interceptor(
            1, Arc::new(PermissionPolicyStartInterceptorBridge { callback }),
        ).map_err(|error| error.to_string())
    }

    fn app_tasks_for_package(
        &self,
        _package_name: &str,
        _uid: u32,
    ) -> Result<Vec<PermissionPolicyTaskInfo>, String> {
        Err("ATMS RecentTasks.getAppTasksList is not yet connected to the PermissionPolicy trampoline branch".to_owned())
    }
}

const ACTION_PACKAGE_ADDED: &str = "android.intent.action.PACKAGE_ADDED";
const ACTION_PACKAGE_CHANGED: &str = "android.intent.action.PACKAGE_CHANGED";
const ACTION_MULTI_SIM_CONFIG_CHANGED: &str = "android.telephony.action.MULTI_SIM_CONFIG_CHANGED";

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// DeviceConfig's original Settings path supplies data; PermissionPolicy owns the static copy.
pub(crate) struct PermissionPolicyDeviceConfigBridge(pub(crate) SystemServerDeviceConfig);

impl PermissionPolicyDeviceConfigSource for PermissionPolicyDeviceConfigBridge {
    fn forced_scoped_storage_whitelist(&self) -> Result<Option<String>, String> {
        self.0.get_string("storage_native_boot", "forced_scoped_storage_whitelist")
            .map_err(|error| format!("PermissionPolicy DeviceConfig read failed: {error}"))
    }
}

/// Storage's existing UID set is queried live, including before its user-start AppOps scan.
pub(crate) struct PermissionPolicyStorageBridge(pub(crate) ProcessStorageSnapshotAdapter);

impl PermissionPolicyStorageAuthority for PermissionPolicyStorageBridge {
    fn has_legacy_external_storage(&self, uid: u32) -> Result<bool, String> {
        self.0.has_legacy_external_storage(uid)
            .map_err(|error| format!("StorageManager legacy-storage query failed: {error}"))
    }
}

/// AppOps' one synchronous StorageManagerInternal notification, including its AMS kill effect.
pub(crate) struct AppOpsStorageObserverBridge {
    pub(crate) storage: StorageManagerMutationEndpoint,
    pub(crate) processes: Arc<ActivityManagerProcessOwner>,
}

impl AppOpsManagementStorageSource for AppOpsStorageObserverBridge {
    fn on_app_ops_changed(
        &self, code: u32, uid: u32, package_name: Option<&str>, mode: i32,
        previous_mode: i32,
    ) -> Result<(), String> {
        let op = match code {
            66 => StorageAppOp::RequestInstallPackages,
            87 => StorageAppOp::LegacyStorage,
            92 => StorageAppOp::ManageExternalStorage,
            _ => return Ok(()),
        };
        let mode = storage_app_op_mode(mode)?;
        let previous_mode = storage_app_op_mode(previous_mode)?;
        // StorageManagerInternal clears Binder identity before changing its UID set or
        // requesting AMS kill. The guard restores identity on every return path.
        let _identity = BinderCallingIdentity::clear();
        let action = self.storage.on_app_op_changed(
            op, uid, package_name.map(str::to_owned), mode, previous_mode,
        ).map_err(|error| format!("StorageManager AppOps change failed: {error}"))?;
        if let Some(AppOpStorageAction::KillUid { uid, op }) = action {
            let name = match op {
                StorageAppOp::RequestInstallPackages => "REQUEST_INSTALL_PACKAGES",
                StorageAppOp::ManageExternalStorage => "MANAGE_EXTERNAL_STORAGE",
                StorageAppOp::LegacyStorage => "LEGACY_STORAGE",
            };
            self.processes.kill_uid_for_permission_change(
                uid % 100_000, -1, &format!("{name} changed."),
            ).map_err(|error| error.to_string())?;
        }
        Ok(())
    }
}

fn storage_app_op_mode(mode: i32) -> Result<StorageAppOpMode, String> {
    match mode {
        MODE_ALLOWED => Ok(StorageAppOpMode::Allowed),
        MODE_IGNORED => Ok(StorageAppOpMode::Ignored),
        MODE_ERRORED => Ok(StorageAppOpMode::Errored),
        MODE_DEFAULT => Ok(StorageAppOpMode::Default),
        MODE_FOREGROUND => Ok(StorageAppOpMode::Foreground),
        _ => Err(format!("AppOps supplied invalid StorageManager mode {mode}")),
    }
}

struct PackageObserverBridge(Arc<dyn PermissionPolicyPackageObserver>);

impl PackagePermissionPolicyPackageObserver for PackageObserverBridge {
    fn on_package_added(&self, package_name: &str, app_id: u32) -> Result<(), String> {
        self.0.on_package_added(package_name, app_id)
    }

    fn on_package_changed(&self, package_name: &str, app_id: u32) -> Result<(), String> {
        self.0.on_package_changed(package_name, app_id)
    }

    fn on_package_removed(&self, package_name: &str, app_id: u32) -> Result<(), String> {
        self.0.on_package_removed(package_name, app_id)
    }
}

struct PackageBroadcastObserverBridge(Arc<dyn PermissionPolicyPackageBroadcastObserver>);

impl PackagePermissionPolicyPackageBroadcastObserver for PackageBroadcastObserverBridge {
    fn on_package_added_or_changed_broadcast(&self, uid: u32) -> Result<(), String> {
        self.0.on_package_added_or_changed_broadcast(uid)
    }
}

/// Live Package projection adapted without retaining any query result.
pub(crate) struct PermissionPolicyPackageBridge {
    package: Arc<PackagePermissionPolicyProjection>,
}

impl PermissionPolicyPackageBridge {
    pub(crate) fn new(package: Arc<PackagePermissionPolicyProjection>) -> Self {
        Self { package }
    }
}

impl PermissionPolicyPackageAuthority for PermissionPolicyPackageBridge {
    fn register_permission_policy_observer(
        &self,
        observer: Arc<dyn PermissionPolicyPackageObserver>,
    ) -> Result<(), String> {
        self.package
            .register_package_observer(Arc::new(PackageObserverBridge(observer)))
    }

    fn register_permission_policy_broadcast_observer(
        &self,
        observer: Arc<dyn PermissionPolicyPackageBroadcastObserver>,
    ) -> Result<(), String> {
        self.package
            .register_package_broadcast_observer(Arc::new(PackageBroadcastObserverBridge(observer)))
    }

    fn package_for_user(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<Option<PermissionPolicyPackageSnapshot>, String> {
        self.package
            .package_for_user(package_name, user_id)?
            .map(|package| {
                if package.package_name() != package_name || package.user_id() != user_id {
                    return Err(
                        "Package PermissionPolicy projection did not echo its query".to_owned()
                    );
                }
                let uid = package.uid();
                let target_sdk_version = package.target_sdk_version();
                let requested_legacy_external_storage = package.requested_legacy_external_storage();
                let preserve_legacy_external_storage = package.preserve_legacy_external_storage();
                let (package_name, requested_permissions) = package.into_package_name_and_permissions();
                Ok(PermissionPolicyPackageSnapshot { package_name, uid, target_sdk_version,
                    requested_permissions, requested_legacy_external_storage,
                    preserve_legacy_external_storage })
            })
            .transpose()
    }

    fn package_names_in_scan_order(&self) -> Result<Vec<String>, String> {
        self.package.package_names_in_scan_order()
    }

    fn shared_uid_packages_for_package(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<Vec<String>, String> {
        self.package
            .shared_uid_packages_for_package(package_name, user_id)
    }

    fn package_names_for_uid(&self, uid: u32) -> Result<Vec<String>, String> {
        self.package.package_names_for_uid(uid)
    }

    fn has_package_for_uid(&self, uid: u32) -> Result<bool, String> {
        self.package.has_package_for_uid(uid)
    }

    fn is_permission_upgrade_needed(&self, user_id: u32) -> Result<bool, String> {
        self.package.is_runtime_permissions_upgrade_needed(user_id)
    }

    fn update_runtime_permissions_fingerprint(&self, user_id: u32) -> Result<(), String> {
        self.package.update_runtime_permissions_fingerprint(user_id)
    }
}

/// Live User projection adapted without caching the returned user list or running state.
pub(crate) struct PermissionPolicyUserBridge {
    users: NativeUserPermissionPolicyProjection,
}

impl PermissionPolicyUserBridge {
    pub(crate) fn new(users: NativeUserPermissionPolicyProjection) -> Self {
        Self { users }
    }
}

impl PermissionPolicyUserAuthority for PermissionPolicyUserBridge {
    fn user_ids(&self) -> Result<Vec<u32>, String> {
        self.users.user_ids()
    }

    fn is_user_running(&self, user_id: u32) -> Result<bool, String> {
        self.users.is_user_running(user_id)
    }
}

fn permission_mode(mode: i32) -> Result<PermissionPolicyAppOpMode, String> {
    match mode {
        MODE_ALLOWED => Ok(PermissionPolicyAppOpMode::Allowed),
        MODE_IGNORED => Ok(PermissionPolicyAppOpMode::Ignored),
        MODE_FOREGROUND => Ok(PermissionPolicyAppOpMode::Foreground),
        MODE_DEFAULT => Ok(PermissionPolicyAppOpMode::Default),
        MODE_ERRORED => Ok(PermissionPolicyAppOpMode::Errored),
        value => Err(format!(
            "AppOps returned invalid PermissionPolicy mode {value}"
        )),
    }
}

fn appops_mode(mode: PermissionPolicyAppOpMode) -> i32 {
    match mode {
        PermissionPolicyAppOpMode::Allowed => MODE_ALLOWED,
        PermissionPolicyAppOpMode::Ignored => MODE_IGNORED,
        PermissionPolicyAppOpMode::Foreground => MODE_FOREGROUND,
        PermissionPolicyAppOpMode::Default => MODE_DEFAULT,
        PermissionPolicyAppOpMode::Errored => MODE_ERRORED,
    }
}

fn permission_metadata(
    op: &AppOpsPermissionPolicyOp,
) -> Result<PermissionPolicyAppOpMetadata, String> {
    Ok(PermissionPolicyAppOpMetadata {
        requested_op: i32::try_from(op.requested_code)
            .map_err(|_| "AppOps requested operation exceeds Android's signed range".to_owned())?,
        switch_op: i32::try_from(op.switch_code)
            .map_err(|_| "AppOps switch operation exceeds Android's signed range".to_owned())?,
        default_mode: permission_mode(op.default_mode)?,
    })
}

fn checked_appops_metadata(
    appops: &NativeAppOpsPermissionPolicyProjection,
    metadata: PermissionPolicyAppOpMetadata,
) -> Result<AppOpsPermissionPolicyOp, String> {
    let requested = u32::try_from(metadata.requested_op).map_err(|_| {
        format!(
            "negative PermissionPolicy operation {}",
            metadata.requested_op
        )
    })?;
    let current = appops.op_metadata(requested)?;
    if permission_metadata(&current)? != metadata {
        return Err("PermissionPolicy AppOps metadata became stale before mutation".to_owned());
    }
    Ok(current)
}

/// Live AppOps projection. Every mutation reacquires and validates the owner-signed operation.
pub(crate) struct PermissionPolicyAppOpsBridge {
    appops: NativeAppOpsPermissionPolicyProjection,
}

impl PermissionPolicyAppOpsBridge {
    pub(crate) fn new(appops: NativeAppOpsPermissionPolicyProjection) -> Self {
        Self { appops }
    }
}

impl PermissionPolicyAppOpsAuthority for PermissionPolicyAppOpsBridge {
    fn permission_op(
        &self,
        permission_name: &str,
    ) -> Result<Option<PermissionPolicyAppOpMetadata>, String> {
        self.appops
            .permission_op(permission_name)?
            .as_ref()
            .map(permission_metadata)
            .transpose()
    }

    fn explicit_op_metadata(&self, op: i32) -> Result<PermissionPolicyAppOpMetadata, String> {
        let op = u32::try_from(op)
            .map_err(|_| format!("negative explicit PermissionPolicy operation {op}"))?;
        permission_metadata(&self.appops.op_metadata(op)?)
    }

    fn start_watching_permission_policy_mode(
        &self,
        op: i32,
        observer: Arc<dyn PermissionPolicyAppOpsObserver>,
    ) -> Result<(), String> {
        self.appops.watch_mode_change(op, observer)
    }

    fn check_op_raw(
        &self,
        op: i32,
        uid: u32,
        package_name: &str,
    ) -> Result<PermissionPolicyAppOpMode, String> {
        let op = u32::try_from(op)
            .map_err(|_| format!("negative checked PermissionPolicy operation {op}"))?;
        permission_mode(self.appops.check_op_raw(op, uid, package_name)?)
    }

    fn set_uid_mode_from_permission_policy(
        &self,
        op: i32,
        uid: u32,
        mode: PermissionPolicyAppOpMode,
    ) -> Result<(), String> {
        let metadata = permission_metadata(
            &self.appops.op_metadata(
                u32::try_from(op)
                    .map_err(|_| format!("negative PermissionPolicy UID operation {op}"))?,
            )?,
        )?;
        let signed = checked_appops_metadata(&self.appops, metadata)?;
        self.appops.set_uid_mode(&signed, uid, appops_mode(mode))?;
        Ok(())
    }

    fn set_package_mode_from_permission_policy(
        &self,
        op: i32,
        uid: u32,
        package_name: &str,
        mode: PermissionPolicyAppOpMode,
    ) -> Result<(), String> {
        let metadata = permission_metadata(
            &self.appops.op_metadata(
                u32::try_from(op)
                    .map_err(|_| format!("negative PermissionPolicy package operation {op}"))?,
            )?,
        )?;
        let signed = checked_appops_metadata(&self.appops, metadata)?;
        self.appops
            .set_package_mode(&signed, uid, package_name, appops_mode(mode))?;
        Ok(())
    }
}

/// Type join to the process-shared PermissionController manager; it owns no connector state.
pub(crate) struct PermissionPolicyControllerBridge {
    controller: NativePermissionPolicyControllerProjection,
}

impl PermissionPolicyControllerBridge {
    pub(crate) fn new(controller: NativePermissionPolicyControllerProjection) -> Self {
        Self { controller }
    }
}

impl PermissionPolicyControllerAuthority for PermissionPolicyControllerBridge {
    fn prepare_permission_controller_for_user(
        &self,
        user_id: u32,
        permission_handler: &Handler,
    ) -> Result<(), String> {
        self.controller
            .prepare_permission_controller_for_user(user_id, permission_handler)
    }

    fn grant_or_upgrade_default_runtime_permissions_if_needed(
        &self,
        user_id: u32,
        permission_handler: &Handler,
        callback_executor: Arc<dyn Executor>,
        callback: Box<dyn FnOnce(bool) + Send>,
    ) -> Result<(), String> {
        self.controller
            .grant_or_upgrade_default_runtime_permissions_if_needed(
                user_id,
                permission_handler,
                callback_executor,
                callback,
            )
    }

    fn update_user_sensitive(
        &self,
        user_id: u32,
        permission_handler: &Handler,
    ) -> Result<(), String> {
        self.controller
            .update_user_sensitive(user_id, permission_handler)
    }

    fn update_user_sensitive_for_app(
        &self,
        uid: u32,
        permission_handler: &Handler,
    ) -> Result<(), String> {
        self.controller
            .update_user_sensitive_for_app(uid, permission_handler)
    }
}

/// The real D03 registered-receiver ingress into Package's one PermissionPolicy endpoint.
pub(crate) struct PermissionPolicyPackageReceiver {
    endpoint: PackagePermissionPolicyBroadcastDeliveryEndpoint,
}

impl PermissionPolicyPackageReceiver {
    pub(crate) fn new(endpoint: PackagePermissionPolicyBroadcastDeliveryEndpoint) -> Self {
        Self { endpoint }
    }

    fn uid(payload: &[u8]) -> Result<Option<u32>, String> {
        if payload.is_empty() {
            // Intent.getIntExtra(EXTRA_UID, -1), followed by getPackage(-1) == null.
            return Ok(None);
        }
        if !payload.starts_with(b"NPIU") {
            return Err(
                "PermissionPolicy package receiver received an unknown Package extras schema"
                    .to_owned(),
            );
        }
        let decoded = PackageInstallUserBroadcastPayloadCodec::decode_bytes(payload)?;
        let uid = match decoded.extras() {
            PackageInstallDecodedBroadcastExtras::Install(extras) => extras.uid(),
            PackageInstallDecodedBroadcastExtras::SystemPackageRestore(extras) => extras.uid(),
            PackageInstallDecodedBroadcastExtras::None => -1,
        };
        if uid < 0 {
            return Ok(None);
        }
        Ok(Some(uid as u32))
    }
}

impl NativeBroadcastReceiver for PermissionPolicyPackageReceiver {
    fn on_receive(
        &mut self,
        delivery: &BroadcastDelivery,
        _pending_result: &mut BroadcastPendingResult,
    ) -> std::result::Result<(), native_framework::native_activity_thread_runtime::ReceiverCallbackError> {
        let action = match delivery.intent.action.as_deref() {
            Some(ACTION_PACKAGE_ADDED) => PackagePermissionPolicyBroadcastAction::PackageAdded,
            Some(ACTION_PACKAGE_CHANGED) => PackagePermissionPolicyBroadcastAction::PackageChanged,
            other => {
                return Err(format!(
                    "PermissionPolicy package receiver received action {other:?}"
                ).into())
            }
        };
        if delivery.intent.data.scheme.as_deref() != Some("package") {
            return Err("PermissionPolicy package receiver lost its package: scheme".into());
        }
        let package_name = delivery
            .intent
            .data
            .scheme_specific_part
            .as_deref()
            .ok_or_else(|| {
                "PermissionPolicy package receiver has no package: scheme-specific part".to_owned()
            })?;
        let uid = match delivery.intent.extra_uid {
            Some(uid) => u32::try_from(uid).ok(),
            None => Self::uid(&delivery.owner_payload)?,
        };
        let Some(uid) = uid else {
            return Ok(());
        };
        self.endpoint
            .dispatch(PackagePermissionPolicyDeliveredBroadcast::new(
                action,
                package_name,
                uid,
            )?).map_err(Into::into)
    }
}

/// SystemServiceManager entry retaining PermissionPolicy's original boot/user callbacks.
pub(crate) struct PermissionPolicySystemService {
    permission: Arc<NativePermissionSystemServerComposition>,
    policy: Arc<NativePermissionPolicyService>,
    activity_thread: Arc<NativeSystemActivityThread>,
    multi_sim_receiver: Mutex<Option<NativeRegisteredReceiver>>,
}

impl PermissionPolicySystemService {
    pub(crate) fn new(
        permission: Arc<NativePermissionSystemServerComposition>,
        policy: Arc<NativePermissionPolicyService>,
        activity_thread: Arc<NativeSystemActivityThread>,
    ) -> Self {
        Self {
            permission,
            policy,
            activity_thread,
            multi_sim_receiver: Mutex::new(None),
        }
    }

    fn register_multi_sim_receiver(&self) -> Result<(), String> {
        let mut retained = lock_unpoisoned(&self.multi_sim_receiver);
        if retained.is_some() {
            return Err("PermissionPolicy multi-SIM receiver was already registered".to_owned());
        }

        let mut filter = native_framework::native_intent::IntentFilter::default();
        filter.add_action(ACTION_MULTI_SIM_CONFIG_CHANGED);
        let observer: Arc<dyn PermissionPolicyMultiSimConfigObserver> = self.policy.clone();
        let (receiver, _sticky) = self.activity_thread.register_receiver(
            Some(Box::new(PermissionPolicyMultiSimReceiver { observer })),
            ReceiverRegistrationSpec {
                filter,
                package_name: "android".to_owned(),
                feature_id: None,
                receiver_id: None,
                required_permission: None,
                user_id: 0,
                flags: 0,
            },
        ).map_err(|error| error.to_string())?;
        // The original caller ignores the returned sticky Intent. Any initial delivery is
        // already owned by AMS/LoadedApk; it is neither rejected nor replayed by this host.
        *retained = Some(receiver.ok_or_else(|| {
            "PermissionPolicy multi-SIM registration omitted its receiver handle".to_owned()
        })?);
        Ok(())
    }
}

struct PermissionPolicyMultiSimReceiver {
    observer: Arc<dyn PermissionPolicyMultiSimConfigObserver>,
}

impl NativeBroadcastReceiver for PermissionPolicyMultiSimReceiver {
    fn on_receive(
        &mut self,
        delivery: &BroadcastDelivery,
        _pending_result: &mut BroadcastPendingResult,
    ) -> std::result::Result<(), native_framework::native_activity_thread_runtime::ReceiverCallbackError> {
        if delivery.intent.action.as_deref() != Some(ACTION_MULTI_SIM_CONFIG_CHANGED) {
            return Ok(());
        }
        self.observer.on_multi_sim_config_changed().map_err(Into::into)
    }
}

impl SystemService for PermissionPolicySystemService {
    fn name(&self) -> &'static str {
        "com.android.server.policy.PermissionPolicyService"
    }

    fn on_start(&self) -> Result<(), String> {
        self.permission
            .attach_permission_policy(self.policy.clone())
    }

    fn on_boot_phase(&self, phase: i32) -> Result<(), String> {
        match phase {
            PHASE_DEVICE_SPECIFIC_SERVICES_READY => {
                self.permission
                    .permission_policy_on_device_specific_services_ready()?;
                self.register_multi_sim_receiver()
            }
            PHASE_ACTIVITY_MANAGER_READY => self
                .permission
                .permission_policy_on_activity_manager_ready(),
            PHASE_BOOT_COMPLETED => self.permission.permission_policy_on_boot_completed(),
            _ => Ok(()),
        }
    }

    fn on_user_starting(&self, user: &TargetUser) -> Result<(), String> {
        self.permission
            .permission_policy_on_user_starting(user.user_id())
    }

    fn on_user_stopping(&self, user: &TargetUser) -> Result<(), String> {
        self.permission
            .permission_policy_on_user_stopping(user.user_id())
    }
}
