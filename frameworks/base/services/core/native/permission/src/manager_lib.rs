// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Complete Native PermissionManager owner and Binder frontends.

#![allow(missing_docs)]

#[cfg(not(native_services_image))]
extern crate self as native_permission_manager;
#[cfg(not(native_services_image))]
extern crate native_device_policy_service;
#[cfg(not(native_services_image))]
extern crate native_permission_attribution_service;
#[cfg(not(native_services_image))]
extern crate native_permission_controller_backend;
#[cfg(not(native_services_image))]
extern crate native_permission_one_time_runtime;
#[cfg(not(native_services_image))]
extern crate native_permission_thread;

pub mod checker_service;
pub mod legacy_service;
pub mod manager_service;
pub mod one_time_device_config;
pub mod owner;
pub mod permission_policy;
pub mod system_server;

use checker_service::{
    NativePermissionCheckerService, PermissionCheckerAppOps, PermissionCheckerPackageSource,
};
use binder::ThreadState;
use native_framework::native_binder_process::BinderCallingIdentity;
use native_framework::native_async_task_executor::Executor;
use native_framework::native_permission_framework_client::IPermissionChecker;
use legacy_service::{
    LegacyPermissionEnvironment, NativeLegacyPermissionManagerService,
    NativeDefaultPermissionGrantPolicy,
};
use manager_service::{
    NativeOneTimePermissionSessions, NativePermissionChangeSource, NativePermissionManagerEffects,
    NativePermissionManagerService, OneTimePermissionUserManagerFactory, PermissionChangeQueue,
    PermissionCheckDelegateState,
};
use crate::native_permission_attribution_service::{
    NativePermissionAttributionService, PermissionAttributionEnvironment,
    PermissionAttributionRegistry, UidPermissionChecker,
};
use native_permission_attribution_aidl::aidl::com::android::server::pm::nativepermission::INativePermissionAttribution::INativePermissionAttribution;
use native_framework::native_permission_controller_backend_aidl::aidl::com::android::server::pm::nativepermission::INativeLegacyPermissionManager::INativeLegacyPermissionManager;
use native_framework::native_permission_controller_backend_aidl::aidl::com::android::server::pm::nativepermission::INativePermissionManager::INativePermissionManager;
use crate::native_permission_state::state::PermissionStore;
use owner::{
    PermissionAutoRevokeAppOps, PermissionCaller, PermissionCallerAuthorizer,
    PermissionManagerOwner, PermissionOwnerEffects, PermissionOwnerError,
    PermissionPolicyRuntimePermissionStateNotifier,
    PermissionPackageInstallBatchPersistenceFailure,
    PersistedPermissionPackageInstallBatchTransaction,
    PermissionPackageInstallBatchRequest, PermissionPackageInstallBatchTransaction,
    PermissionPackageInstallReport, PermissionPackageSnapshot, PermissionPackageSource,
    PermissionPackageUninstallPostRequest, PermissionPackageUninstallPreRequest,
    PermissionPackageUninstallTransaction,
    PermissionPersistenceScheduler, PermissionSoftRestrictedPolicy,
    RuntimePermissionControllerManager, PermissionUserSource,
};
use std::collections::BTreeSet;
use std::sync::{Arc, RwLock};

const SYSTEM_CONTEXT_OPERATION_PACKAGE: &str = "android";
const SYSTEM_USER_ID: u32 = 0;

/// API-34 PermissionManagerService.create publication order. Legacy is constructed separately.
pub const PERMISSION_SERVICE_PUBLICATION_ORDER: [&str; 2] = [
    manager_service::PERMISSIONMGR_SERVICE_NAME,
    checker_service::PERMISSION_CHECKER_SERVICE_NAME,
];

/// Exact external authorities/queues required by the API-34 Permission service construction.
/// Every field is mandatory, so the host cannot publish a partially-authorized service set.
pub(in crate::native_permission_manager) struct PermissionServiceDependencies {
    pub store: Arc<RwLock<PermissionStore>>,
    pub packages: Arc<dyn PermissionPackageSource>,
    pub users: Arc<dyn PermissionUserSource>,
    pub authorizer: Arc<dyn PermissionCallerAuthorizer>,
    pub persistence: Arc<dyn PermissionPersistenceScheduler>,
    pub auto_revoke_appops: Arc<dyn PermissionAutoRevokeAppOps>,
    pub soft_restricted_policy: Arc<dyn PermissionSoftRestrictedPolicy>,
    /// Exact PermissionManager ServiceThread kill queue plus Package settings-write effects.
    pub permission_manager_effects: Arc<dyn PermissionOwnerEffects>,
    pub policy_runtime_permission_notifier: Arc<dyn PermissionPolicyRuntimePermissionStateNotifier>,
    pub foreground_permission_change_queue: Arc<dyn PermissionChangeQueue>,
    pub one_time_factory: Arc<dyn OneTimePermissionUserManagerFactory>,
    pub attribution_environment: Arc<dyn PermissionAttributionEnvironment>,
    pub checker_packages: Arc<dyn PermissionCheckerPackageSource>,
    pub checker_appops: Arc<dyn PermissionCheckerAppOps>,
    pub check_delegate: Arc<PermissionCheckDelegateState>,
}

/// PermissionManager and PermissionChecker endpoints sharing one Permission authority.
/// ServiceManager publication and readiness ordering remain system_server host responsibilities.
pub(in crate::native_permission_manager) struct PermissionServiceBinders {
    pub(in crate::native_permission_manager) permission_manager: binder::Strong<dyn INativePermissionManager>,
    pub(in crate::native_permission_manager) permission_checker: binder::Strong<dyn IPermissionChecker>,
    /// Private Permission-to-AppOps authority injection; it is not a ServiceManager endpoint.
    pub(in crate::native_permission_manager) attribution: binder::Strong<dyn INativePermissionAttribution>,
    /// Exact wrapped FgThread/AMS effects shared with the PermissionController backend.
    pub(in crate::native_permission_manager) controller_effects: Arc<dyn PermissionOwnerEffects>,
    pub(in crate::native_permission_manager) permission_change_source: NativePermissionChangeSource,
    pub(in crate::native_permission_manager) owner: Arc<PermissionManagerOwner>,
    pub(in crate::native_permission_manager) package_adapter: PermissionPackageAdapter,
    pub(in crate::native_permission_manager) appops_adapter: PermissionAppOpsAdapter,
    pub(in crate::native_permission_manager) activity_manager_adapter: PermissionActivityManagerAdapter,
}

impl PermissionServiceBinders {
    /// Internal Binder assembly used only by the checked system-server composer.
    ///
    /// This deliberately does not create a production lifecycle boundary.  In particular, it
    /// does not prove Package scan/reconciliation, runtime-permission recovery, AMS's UID source
    /// attachment, or the AppOps composition edge.  External callers must use
    /// [`system_server::NativePermissionSystemServerComposition`].
    pub(in crate::native_permission_manager) fn compose_unpublished(dependencies: PermissionServiceDependencies) -> Result<Self, String> {
        let boot_handler_effects = Arc::clone(&dependencies.permission_manager_effects);
        let effects = Arc::new(NativePermissionManagerEffects::new(
            dependencies.permission_manager_effects,
            dependencies.foreground_permission_change_queue,
        ));
        let owner_effects: Arc<dyn PermissionOwnerEffects> = effects.clone();
        let controller_effects = Arc::clone(&owner_effects);
        let permission_change_source = effects.change_source();
        // PermissionManagerServiceImpl has its own constructor invalidation after the outer
        // service's action; repeated calls update the same PackageManager AutoCorker deadline.
        manager_service::prepare_permission_manager_caches()?;
        let owner = Arc::new(
            PermissionManagerOwner::new_with_policy_runtime_permission_notifier(
                Arc::clone(&dependencies.store),
                dependencies.packages,
                dependencies.users,
                Arc::clone(&dependencies.authorizer),
                dependencies.persistence,
                dependencies.auto_revoke_appops,
                dependencies.soft_restricted_policy,
                owner_effects,
                boot_handler_effects,
                dependencies.policy_runtime_permission_notifier,
            ),
        );
        let check_delegate = dependencies.check_delegate;
        let attribution_permission_checker: Arc<dyn UidPermissionChecker> = Arc::new(
            AttributionPermissionChecker(Arc::clone(&dependencies.authorizer)),
        );
        let attribution = Arc::new(PermissionAttributionRegistry::new(
            dependencies.attribution_environment,
            attribution_permission_checker,
        ));
        let attribution_binder =
            NativePermissionAttributionService::new(Arc::clone(&attribution)).into_binder();
        let one_time = Arc::new(NativeOneTimePermissionSessions::new(
            dependencies.one_time_factory,
        ));
        let permission_manager = NativePermissionManagerService::new(
            Arc::clone(&owner),
            dependencies.authorizer,
            one_time.clone(),
            Arc::clone(&attribution),
            effects.as_ref(),
            Arc::clone(&check_delegate),
        )
        .into_binder();
        let permission_checker = NativePermissionCheckerService::new(
            Arc::clone(&dependencies.store),
            dependencies.checker_packages,
            dependencies.checker_appops,
            attribution,
            Arc::clone(&owner),
            Arc::clone(&check_delegate),
        )
        .into_binder();
        let package_adapter = PermissionPackageAdapter(Arc::clone(&owner), permission_manager.clone());
        let appops_adapter = PermissionAppOpsAdapter {
            owner: Arc::clone(&owner),
            check_delegate: Arc::clone(&check_delegate),
        };
        let activity_manager_adapter = PermissionActivityManagerAdapter {
            owner: Arc::clone(&owner),
            one_time,
            check_delegate: Arc::clone(&check_delegate),
        };
        Ok(Self {
            permission_manager,
            permission_checker,
            attribution: attribution_binder,
            controller_effects,
            permission_change_source,
            owner,
            package_adapter,
            appops_adapter,
            activity_manager_adapter,
        })
    }
}

/// Constructor inputs for the later PMS LegacyPermissionManagerService entry.
/// Holding these references performs no policy construction, thread start or publication.
/// Consuming this value constructs the one Legacy service after Settings has been created.
pub struct LegacyPermissionServiceConstructor {
    pub(in crate::native_permission_manager) owner: Arc<PermissionManagerOwner>,
    pub(in crate::native_permission_manager) environment: Arc<dyn LegacyPermissionEnvironment>,
    pub(in crate::native_permission_manager) check_delegate: Arc<PermissionCheckDelegateState>,
}

/// The original Legacy service and its one DefaultPermissionGrantPolicy.
pub struct LegacyPermissionServices {
    binder: binder::Strong<dyn INativeLegacyPermissionManager>,
    pub(in crate::native_permission_manager) policy: Arc<NativeDefaultPermissionGrantPolicy>,
}

impl LegacyPermissionServiceConstructor {
    pub fn construct(self) -> Result<LegacyPermissionServices, String> {
        let policy = NativeDefaultPermissionGrantPolicy::new(
            Arc::clone(&self.owner), Arc::clone(&self.environment),
        )?;
        let binder = NativeLegacyPermissionManagerService::new(
            self.owner, self.environment, self.check_delegate, Arc::clone(&policy),
        ).into_binder();
        Ok(LegacyPermissionServices { binder, policy })
    }
}

impl LegacyPermissionServices {
    /// PMS's no-upgrade branch posts the original policy exception pre-read message.
    pub fn schedule_read_default_permission_exceptions(&self) {
        self.policy.schedule_read_default_permission_exceptions();
    }

    /// Original LegacyPermissionManagerInternal grantDefaultPermissions. PMS must call it
    /// only at its real living-user/permission-upgrade entry, after original provider registration.
    pub fn grant_default_permissions(&self, user_id: u32) -> Result<(), String> {
        self.policy.grant_default_permissions(user_id)
    }

    /// TelecomLoader's original LegacyPermissionManagerInternal entry. Preserve the calling
    /// thread and Binder identity; the selected package is not restricted to system apps.
    pub fn grant_default_permissions_to_default_sim_call_manager(
        &self, package_name: Option<&str>, user_id: u32,
    ) -> Result<(), String> {
        self.policy
            .grant_default_permissions_to_default_sim_call_manager(package_name, user_id)
    }

    /// LegacyPermissionManagerInternal's provider setters. These retain the original owner's
    /// callback on the same default policy; registration neither invokes it nor posts work.
    pub fn set_default_permission_packages_provider(&self,
        kind: crate::native_permission_manager::legacy_service::DefaultPermissionPackagesProviderKind,
        provider: Option<Arc<crate::native_permission_manager::legacy_service::DefaultPermissionPackagesProvider>>)
        -> Result<(), String> {
        self.policy.set_packages_provider(kind, provider)
    }

    /// ContentService's distinct authority-keyed sync-adapter provider slot.
    pub fn set_default_permission_sync_adapter_provider(&self,
        provider: Option<Arc<crate::native_permission_manager::legacy_service::DefaultPermissionSyncAdapterProvider>>)
        -> Result<(), String> {
        self.policy.set_sync_adapter_packages_provider(provider)
    }

    pub fn binder(&self) -> binder::Strong<dyn INativeLegacyPermissionManager> {
        self.binder.clone()
    }
}

struct AttributionPermissionChecker(Arc<dyn PermissionCallerAuthorizer>);

impl UidPermissionChecker for AttributionPermissionChecker {
    fn has_update_app_ops_stats(&self, uid: u32) -> Result<bool, String> {
        self.0
            .uid_has_permission(uid, "android.permission.UPDATE_APP_OPS_STATS")
    }
}

/// Process-local lifecycle surface returned to Package owner.
#[derive(Clone)]
pub struct PermissionPackageAdapter(
    Arc<PermissionManagerOwner>,
    binder::Strong<dyn INativePermissionManager>,
);

impl crate::native_permission_client::PackageInfoPermissionSource for PermissionPackageAdapter {
    fn is_permissions_review_required(&self, package_name: &str, user_id: u32)
        -> Result<bool, String> {
        self.0.is_permissions_review_required(package_name, user_id)
            .map_err(|error| error.to_string())
    }
    fn check_uid_permission(&self, uid: i32, permission_name: &str) -> binder::Result<i32> {
        self.1.r#checkUidPermission(uid, permission_name)
    }

    fn check_package_permission(
        &self,
        package_name: Option<&str>,
        permission_name: Option<&str>,
        user_id: i32,
    ) -> binder::Result<i32> {
        // Reuse the same manager entry and delegate; do not query the underlying
        // PermissionStore directly or clear the incoming identity here.
        self.1
            .r#checkPackagePermission(package_name, permission_name, user_id)
    }

    fn installed_permissions(&self, package_name: &str) -> Result<BTreeSet<String>, String> {
        self.0.installed_permissions(package_name).map_err(|error| error.to_string())
    }

    fn granted_permissions(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<BTreeSet<String>, String> {
        self.0.granted_permissions(package_name, user_id).map_err(|error| error.to_string())
    }
}

impl PermissionPackageAdapter {
    pub fn on_boot_system_package_removed(&self,
        request: owner::PermissionBootSystemPackageRemovalRequest) -> Result<(), PermissionOwnerError> {
        self.0.on_boot_system_package_removed(request)
    }
    /// Completes API-34 Permission `onSystemReady` with the real PermissionControllerManager.
    /// `callback_executor` must come from the same `PermissionThread::process_shared()` instance
    /// whose Handler constructed the manager.
    pub(in crate::native_permission_manager) fn attach_runtime_permission_controller_manager(
        &self,
        manager: Arc<dyn RuntimePermissionControllerManager>,
        callback_executor: Arc<dyn Executor>,
    ) -> Result<(), PermissionOwnerError> {
        self.0
            .attach_runtime_permission_controller_manager(manager, callback_executor)
    }

    pub(in crate::native_permission_manager) fn mark_package_reconciliation_complete(&self) -> Result<(), PermissionOwnerError> {
        self.0.mark_package_reconciliation_complete()
    }

    /// Prepares every Permission leaf from one unpublished atomic Package generation.
    ///
    /// Package must use this single receipt for a multi-package `SessionSetWork`; invoking the
    /// single-package API for individual leaves would advance the generation too early.
    pub fn prepare_package_install_settings_batch_transaction(
        &self,
        batch: PermissionPackageInstallBatchRequest,
    ) -> Result<PermissionPackageInstallBatchTransaction, PermissionOwnerError> {
        self.0
            .prepare_package_install_settings_batch_transaction(batch)
    }

    /// Runs Permission's one synchronous persistence phase for a complete Package batch.
    pub fn commit_package_install_batch_permission_state(
        &self,
        transaction: PermissionPackageInstallBatchTransaction,
        committed_package_generation: u64,
        committed_package_transaction_token: u64,
    ) -> Result<
        PersistedPermissionPackageInstallBatchTransaction,
        PermissionPackageInstallBatchPersistenceFailure,
    > {
        self.0.commit_package_install_batch_permission_state(
            transaction,
            committed_package_generation,
            committed_package_transaction_token,
        )
    }

    /// Publishes the one persisted Permission candidate for an atomic Package batch.
    pub fn acknowledge_package_install_settings_batch_transaction(
        &self,
        transaction: PersistedPermissionPackageInstallBatchTransaction,
        committed_package_generation: u64,
        committed_package_transaction_token: u64,
    ) -> Result<PermissionPackageInstallReport, PermissionOwnerError> {
        self.0
            .acknowledge_package_install_settings_batch_transaction(
                transaction,
                committed_package_generation,
                committed_package_transaction_token,
            )
    }

    /// Keeps the validated authority prefix when Package's later journal failed.
    pub fn keep_package_install_batch_prefix(&self,
        transaction: PermissionPackageInstallBatchTransaction,
        committed_package_generation: u64, committed_package_transaction_token: u64,
    ) -> Result<(), PermissionOwnerError> {
        self.0.keep_package_install_batch_prefix(transaction,
            committed_package_generation, committed_package_transaction_token)
    }

    pub fn backup_runtime_permissions(
        &self,
        user_id: u32,
    ) -> Result<Option<Vec<u8>>, PermissionOwnerError> {
        self.0.backup_runtime_permissions(user_id)
    }

    pub fn restore_runtime_permissions_backup(
        &self,
        backup: &[u8],
        user_id: u32,
    ) -> Result<(), PermissionOwnerError> {
        self.0.restore_runtime_permissions_backup(backup, user_id)
    }

    pub fn reconcile_package(
        &self,
        package: &PermissionPackageSnapshot,
        user_ids: &[u32],
        replace: bool,
    ) -> Result<(), PermissionOwnerError> {
        self.0.reconcile_package(package, user_ids, replace)
    }

    /// Registers Package scan declarations without changing or persisting UID grant state.
    pub fn register_package_declarations(
        &self,
        package: &PermissionPackageSnapshot,
        replace: bool,
    ) -> Result<(), PermissionOwnerError> {
        self.0.register_package_declarations(package, replace)
    }

    /// Runs the API-34 `updateAllPermissions` state pass after persisted state recovery.
    pub fn reconcile_package_state(
        &self,
        package: &PermissionPackageSnapshot,
        user_ids: &[u32],
    ) -> Result<(), PermissionOwnerError> {
        self.0.reconcile_package_state(package, user_ids)
    }

    pub fn begin_package_uninstall(
        &self,
        request: PermissionPackageUninstallPreRequest,
    ) -> Result<PermissionPackageUninstallTransaction, PermissionOwnerError> {
        self.0.begin_package_uninstall(request)
    }

    pub fn finish_package_uninstall(
        &self,
        transaction: PermissionPackageUninstallTransaction,
        request: PermissionPackageUninstallPostRequest,
    ) -> Result<(), PermissionOwnerError> {
        self.0.finish_package_uninstall(transaction, request)
    }

    pub fn keep_package_uninstall_prefix(
        &self,
        transaction: PermissionPackageUninstallTransaction,
        request: PermissionPackageUninstallPostRequest,
    ) -> Result<(), PermissionOwnerError> {
        self.0.keep_package_uninstall_prefix(transaction, request)
    }

    pub fn restore_delayed_runtime_permissions(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<(), PermissionOwnerError> {
        self.0
            .restore_delayed_runtime_permissions(package_name, user_id)
    }

}

/// Process-local permission facts returned to AppOps owner.
#[derive(Clone)]
pub struct PermissionAppOpsAdapter {
    owner: Arc<PermissionManagerOwner>,
    check_delegate: Arc<PermissionCheckDelegateState>,
}

/// The only definition fields AppOps' API-34 management path consumes.
///
/// This remains a Permission-local type because importing AppOps' trait type here would reverse
/// the established `AppOps -> Permission` Soong dependency. The final process host maps this
/// narrow value into AppOps' owner-specific projection without copying Permission state.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PermissionAppOpsDefinition {
    /// Whether the definition's base protection is `PROTECTION_DANGEROUS`.
    pub runtime: bool,
    /// Foreground permission's linked background permission, when currently defined.
    pub background_permission: Option<String>,
}

impl PermissionAppOpsAdapter {
    /// Captures the identity retained by AppOps at the exact Permission call boundary.
    ///
    /// `shouldCollectNotes` and REVOKED_COMPAT definition reads run under the incoming Binder
    /// identity. Role flag reads and REVOKED_COMPAT writes are deliberately called after AppOps
    /// clears it; this helper therefore must never clear or substitute identity itself.
    fn caller() -> PermissionCaller {
        PermissionCaller {
            uid: ThreadState::get_calling_uid(),
            pid: ThreadState::get_calling_pid(),
        }
    }

    pub fn check_uid_permission(
        &self,
        uid: u32,
        permission_name: &str,
    ) -> Result<i32, PermissionOwnerError> {
        let (uid, delegated) = self
            .check_delegate
            .delegated_uid_with_identity_clear(uid, permission_name);
        let _identity = delegated.then(BinderCallingIdentity::clear);
        self.owner.check_uid_permission(uid, permission_name)
    }

    pub fn app_op_permission_packages(
        &self,
        permission_name: &str,
    ) -> Result<Vec<String>, PermissionOwnerError> {
        self.owner.app_op_permission_packages(permission_name)
    }

    /// Mirrors AppOps' `PackageManager.getPermissionInfo` use under the current Binder identity.
    ///
    /// The system-server context uses `android` as its operation package. A missing/empty name
    /// is the same `NameNotFoundException` outcome AppOps catches in API 34, rather than a
    /// fabricated definition or an authorization bypass.
    pub fn permission_definition(
        &self,
        permission_name: &str,
    ) -> Result<Option<PermissionAppOpsDefinition>, PermissionOwnerError> {
        if permission_name.is_empty() {
            return Ok(None);
        }
        self.owner
            .permission_definition(
                Self::caller(),
                permission_name,
                SYSTEM_CONTEXT_OPERATION_PACKAGE,
            )
            .map(|definition| {
                definition.map(|definition| PermissionAppOpsDefinition {
                    runtime: definition.is_runtime(),
                    background_permission: definition.background_permission().map(str::to_owned),
                })
            })
    }

    /// Mirrors AppOps' system-context `PackageManager.checkPermission` call.
    ///
    /// API-34 `AppOpsService` is hosted by the system context (user 0), even when the UID whose
    /// mode changed belongs to another user. AppsFilter still receives the incoming Binder
    /// caller; the later REVOKED_COMPAT update is the only call that targets that UID's user.
    pub fn system_context_package_permission_granted(
        &self,
        permission_name: &str,
        package_name: &str,
    ) -> Result<bool, PermissionOwnerError> {
        if self
            .check_delegate
            .delegates_package_permission(package_name, permission_name)
        {
            let _identity = BinderCallingIdentity::clear();
            self.owner
                .check_package_permission(
                    PermissionCaller {
                        uid: owner::SYSTEM_UID,
                        pid: ThreadState::get_calling_pid(),
                    },
                    "com.android.shell",
                    permission_name,
                    SYSTEM_USER_ID,
                )
                .map(|result| result == crate::native_permission_state::state::PERMISSION_GRANTED)
        } else {
            self.owner
                .check_package_permission(
                    Self::caller(),
                    package_name,
                    permission_name,
                    SYSTEM_USER_ID,
                )
                .map(|result| result == crate::native_permission_state::state::PERMISSION_GRANTED)
        }
    }

    /// Mirrors `PackageManager.getPermissionFlags`.
    ///
    /// AppOps must clear the incoming Binder identity before invoking this method for role-grant
    /// preservation. This adapter captures that resulting identity; it never clears identity on
    /// the caller's behalf.
    pub fn permission_flags(
        &self,
        permission_name: &str,
        package_name: &str,
        user_id: u32,
    ) -> Result<u32, PermissionOwnerError> {
        self.owner
            .permission_flags(Self::caller(), package_name, permission_name, user_id)
    }

    /// Mirrors one AppOps `PackageManager.updatePermissionFlags` REVOKED_COMPAT mutation.
    ///
    /// AppOps clears and restores Binder identity around each individual call. Its system-server
    /// context targets a current API level, so the framework's `checkAdjustPolicyFlagPermission`
    /// argument is `true`; the system caller still retains its native authorization semantics.
    pub fn update_permission_flags(
        &self,
        permission_name: &str,
        package_name: &str,
        user_id: u32,
        mask: u32,
        values: u32,
    ) -> Result<(), PermissionOwnerError> {
        self.owner
            .update_permission_flags(
                Self::caller(),
                package_name,
                permission_name,
                user_id,
                mask,
                values,
                true,
            )
            .map(|_| ())
    }
}

/// Process-local UID/user lifecycle and permission facts returned to AMS/system_server.
#[derive(Clone)]
pub struct PermissionActivityManagerAdapter {
    owner: Arc<PermissionManagerOwner>,
    one_time: Arc<NativeOneTimePermissionSessions>,
    check_delegate: Arc<PermissionCheckDelegateState>,
}

impl PermissionActivityManagerAdapter {
    pub fn check_uid_permission(
        &self,
        uid: u32,
        permission_name: &str,
    ) -> Result<i32, PermissionOwnerError> {
        let (uid, delegated) = self
            .check_delegate
            .delegated_uid_with_identity_clear(uid, permission_name);
        let _identity = delegated.then(BinderCallingIdentity::clear);
        self.owner.check_uid_permission(uid, permission_name)
    }

    pub fn gids_for_uid(&self, uid: u32) -> Result<Vec<i32>, PermissionOwnerError> {
        self.owner.gids_for_uid(uid)
    }

    pub fn is_permissions_review_required(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<bool, PermissionOwnerError> {
        self.owner
            .is_permissions_review_required(package_name, user_id)
    }

    pub fn on_user_created(&self, user_id: u32) -> Result<(), PermissionOwnerError> {
        self.owner.on_user_created(user_id)
    }

    pub fn on_user_removed(&self, user_id: u32) -> Result<(), PermissionOwnerError> {
        self.one_time.on_user_removed(user_id);
        self.owner.on_user_removed(user_id)
    }

    pub fn on_uid_removed(&self, uid: u32) {
        self.one_time.on_uid_removed(uid);
    }

    /// Permission-owned half of AMS shell-identity delegation. AMS must perform API-34's
    /// shell/root and active-instrumentation checks before entering this local boundary.
    pub fn start_shell_permission_identity_delegation(
        &self,
        uid: u32,
        package_name: &str,
        permission_names: Option<Vec<String>>,
    ) -> Result<(), PermissionOwnerError> {
        self.check_delegate
            .start_shell_delegation(uid, package_name, permission_names)
    }

    pub fn stop_shell_permission_identity_delegation(&self) -> Result<(), PermissionOwnerError> {
        self.check_delegate.stop_shell_delegation()
    }

    pub fn delegated_shell_permissions(&self) -> Option<Vec<String>> {
        self.check_delegate.delegated_shell_permissions()
    }
}
