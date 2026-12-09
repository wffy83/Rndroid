// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Binder facade published by the Native system-server host as `permissionmgr`.

use crate::native_permission_manager::owner::{
    PermissionCaller, PermissionManagerOwner, PermissionOwnerEffects, PermissionOwnerError,
    SHELL_UID, SYSTEM_UID,
};
use binder::{
    BinderFeatures, ExceptionCode, Interface, SpIBinder, Status, Strong,
    ThreadState,
};
use native_framework::framework_permission_aidl::aidl::android::content::AttributionSourceState::AttributionSourceState;
use native_framework::native_binder_process::{BinderCallingIdentity, BinderTransactionContext};
use crate::native_permission_attribution_service::PermissionAttributionRegistry;
use native_framework::native_permission_controller_backend_aidl::aidl::com::android::server::pm::nativepermission::INativeOnPermissionsChangeListener::{
    BnNativeOnPermissionsChangeListener, INativeOnPermissionsChangeListener,
};
use native_framework::native_permission_controller_backend_aidl::aidl::com::android::server::pm::nativepermission::INativePermissionManager::{
    INativePermissionManager,
};
use native_framework::native_permission_controller_backend_aidl::aidl::com::android::server::pm::nativepermission::NativePermissionDefinition::NativePermissionDefinition;
use native_framework::native_permission_controller_backend_aidl::aidl::com::android::server::pm::nativepermission::NativePermissionGroup::NativePermissionGroup;
use native_framework::native_permission_controller_backend_aidl::aidl::com::android::server::pm::nativepermission::NativeSplitPermission::NativeSplitPermission;
use crate::native_permission_state::state::{PermissionDefinition, PermissionType, PER_USER_RANGE};
use crate::native_permission_one_time_runtime::one_time::OneTimePermissionUserManager;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

pub const PERMISSIONMGR_SERVICE_NAME: &str = "permissionmgr";
pub const MANAGE_ONE_TIME_PERMISSION_SESSIONS: &str =
    "android.permission.MANAGE_ONE_TIME_PERMISSION_SESSIONS";
pub const OBSERVE_GRANT_REVOKE_PERMISSIONS: &str =
    "android.permission.OBSERVE_GRANT_REVOKE_PERMISSIONS";
const SHELL_PACKAGE_NAME: &str = "com.android.shell";

#[derive(Clone)]
struct ShellPermissionDelegate {
    uid: u32,
    package_name: String,
    /// `None` is API-34's "all permissions" delegation, not an empty permission set.
    permission_names: Option<Vec<String>>,
}

/// Required original constructor effects; production cannot opt out of shared cache semantics.
pub(in crate::native_permission_manager) fn prepare_permission_manager_caches() -> Result<(), String> {
    native_framework::native_package_framework_cache::invalidate_package_info_cache()?;
    native_framework::native_permission_framework_client::disable_package_name_permission_cache();
    Ok(())
}

/// API-34 `PermissionManagerService.CheckPermissionDelegate` state.
///
/// ActivityManager owns authorization of the shell/root caller and validation that the target is
/// a shell-started instrumentation. Permission owns the one process-global permission delegate
/// and the resulting check substitution. Keeping this state beside the public Binder facade makes
/// the public, Package/AMS-local, AppOps-local and `permission_checker` paths share one decision.
pub(in crate::native_permission_manager) struct PermissionCheckDelegateState {
    delegate: Mutex<Option<ShellPermissionDelegate>>,
}

impl PermissionCheckDelegateState {
    pub(in crate::native_permission_manager) fn new() -> Arc<Self> {
        Arc::new(Self {
            delegate: Mutex::new(None),
        })
    }

    pub(in crate::native_permission_manager) fn start_shell_delegation(
        &self,
        uid: u32,
        package_name: &str,
        permission_names: Option<Vec<String>>,
    ) -> Result<(), PermissionOwnerError> {
        let mut delegate = lock_unpoisoned(&self.delegate);
        if delegate
            .as_ref()
            .map_or(false, |existing| existing.uid != uid)
        {
            return Err(PermissionOwnerError::Security(
                "Shell can delegate permissions only to one UID at a time".to_owned(),
            ));
        }
        native_framework::native_package_framework_cache::invalidate_package_info_cache()
            .map_err(PermissionOwnerError::External)?;
        *delegate = Some(ShellPermissionDelegate {
            uid,
            package_name: package_name.to_owned(),
            permission_names,
        });
        Ok(())
    }

    pub(in crate::native_permission_manager) fn stop_shell_delegation(&self) -> Result<(), PermissionOwnerError> {
        let mut delegate = lock_unpoisoned(&self.delegate);
        if delegate.is_some() {
            native_framework::native_package_framework_cache::invalidate_package_info_cache()
                .map_err(PermissionOwnerError::External)?;
            *delegate = None;
        }
        Ok(())
    }

    /// Matches API-34's externally observable distinction: no delegate returns an empty list,
    /// while a delegate covering every permission returns `null`/`None`.
    pub(in crate::native_permission_manager) fn delegated_shell_permissions(&self) -> Option<Vec<String>> {
        match lock_unpoisoned(&self.delegate).as_ref() {
            None => Some(Vec::new()),
            Some(delegate) => delegate.permission_names.clone(),
        }
    }

    pub(in crate::native_permission_manager) fn delegates_package_permission(
        &self,
        package_name: &str,
        permission_name: &str,
    ) -> bool {
        lock_unpoisoned(&self.delegate)
            .as_ref()
            .map_or(false, |delegate| {
                delegate.package_name == package_name
                    && delegated_permission(delegate, permission_name)
            })
    }

    pub(in crate::native_permission_manager) fn delegated_uid(&self, uid: u32, permission_name: &str) -> u32 {
        self.delegated_uid_with_identity_clear(uid, permission_name)
            .0
    }

    pub(in crate::native_permission_manager) fn delegated_uid_with_identity_clear(
        &self,
        uid: u32,
        permission_name: &str,
    ) -> (u32, bool) {
        lock_unpoisoned(&self.delegate)
            .as_ref()
            .map_or((uid, false), |delegate| {
                if delegate.uid == uid && delegated_permission(delegate, permission_name) {
                    (SHELL_UID, true)
                } else {
                    (uid, false)
                }
            })
    }
}

impl crate::native_permission_attribution_service::UidPermissionDelegate for PermissionCheckDelegateState {
    fn delegated_uid(&self, uid: u32, permission: &str) -> u32 {
        PermissionCheckDelegateState::delegated_uid(self, uid, permission)
    }

    fn delegated_uid_with_identity_clear(&self, uid: u32, permission: &str) -> (u32, bool) {
        PermissionCheckDelegateState::delegated_uid_with_identity_clear(self, uid, permission)
    }
}

fn delegated_permission(delegate: &ShellPermissionDelegate, permission_name: &str) -> bool {
    delegate
        .permission_names
        .as_ref()
        .map_or(true, |permissions| {
            permissions
                .iter()
                .any(|permission| permission == permission_name)
        })
}

/// Existing process-main/`android.perm` owner pair; the Binder service creates neither thread.
pub trait OneTimePermissionSessions: Send + Sync {
    fn start_session(
        &self,
        package_name: &str,
        user_id: u32,
        timeout_millis: u64,
        killed_delay_millis: i64,
    ) -> Result<(), String>;
    fn stop_session(&self, package_name: &str, user_id: u32) -> Result<(), String>;
}

/// Host factory which supplies the real Package/AMS/Alarm/process-main/android.perm connectors.
pub trait OneTimePermissionUserManagerFactory: Send + Sync {
    fn create(&self, user_id: u32) -> Result<OneTimePermissionUserManager, String>;
}

/// API-34 lazy per-user manager registry. Construction occurs outside the registry lock to retain
/// the Package-before-Permission lock order; a racing loser is shut down by normal drop.
pub struct NativeOneTimePermissionSessions {
    factory: Arc<dyn OneTimePermissionUserManagerFactory>,
    managers: Mutex<BTreeMap<u32, Arc<OneTimePermissionUserManager>>>,
}

impl NativeOneTimePermissionSessions {
    pub(in crate::native_permission_manager) fn new(factory: Arc<dyn OneTimePermissionUserManagerFactory>) -> Self {
        Self {
            factory,
            managers: Mutex::new(BTreeMap::new()),
        }
    }

    fn manager(&self, user_id: u32) -> Result<Arc<OneTimePermissionUserManager>, String> {
        if let Some(manager) = lock_unpoisoned(&self.managers).get(&user_id).cloned() {
            return Ok(manager);
        }
        let candidate = Arc::new(self.factory.create(user_id)?);
        let mut managers = lock_unpoisoned(&self.managers);
        Ok(Arc::clone(managers.entry(user_id).or_insert(candidate)))
    }

    pub fn on_user_removed(&self, user_id: u32) {
        if let Some(manager) = lock_unpoisoned(&self.managers).remove(&user_id) {
            manager.shutdown();
        }
    }

    pub fn on_uid_removed(&self, uid: u32) {
        if let Some(manager) = lock_unpoisoned(&self.managers)
            .get(&(uid / PER_USER_RANGE))
            .cloned()
        {
            manager.on_uid_removed(uid);
        }
    }
}

impl OneTimePermissionSessions for NativeOneTimePermissionSessions {
    fn start_session(
        &self,
        package_name: &str,
        user_id: u32,
        timeout_millis: u64,
        killed_delay_millis: i64,
    ) -> Result<(), String> {
        let timeout_millis = i64::try_from(timeout_millis)
            .map_err(|_| "one-time timeout exceeds signed duration range".to_owned())?;
        if killed_delay_millis < -1 {
            return Err("invalid one-time killed delay".to_owned());
        }
        self.manager(user_id)?
            .start_session(package_name, timeout_millis, killed_delay_millis)
            .map(|_| ())
    }

    fn stop_session(&self, package_name: &str, user_id: u32) -> Result<(), String> {
        if let Some(manager) = lock_unpoisoned(&self.managers).get(&user_id).cloned() {
            manager.stop_session(package_name);
        }
        Ok(())
    }
}

/// Host adapter to the already-existing AOSP foreground Handler.
pub trait PermissionChangeQueue: Send + Sync {
    fn enqueue_permissions_changed(
        &self,
        uid: u32,
        listeners: PermissionChangeListeners,
    ) -> Result<(), String>;

    fn enqueue_runtime_permission_state_changed(
        &self,
        package_name: String,
        user_id: u32,
        listener: Arc<dyn crate::native_permission_manager::permission_policy::PermissionPolicyRuntimePermissionListener>,
    ) -> Result<(), String>;
}

/// Process-local consumer of PermissionManager's API-34 permissions-change callback.
///
/// The callback is inserted into the same listener registry as the public Binder API and is
/// dispatched by the same process-shared `FgThread` Handler.  This trait owns no queue or state;
/// it only avoids routing an in-process system-server edge through ServiceManager.
pub trait PermissionChangeObserver: Send + Sync {
    fn permissions_changed(&self, uid: u32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure>;
}

struct LocalPermissionChangeListener {
    observer: Arc<dyn PermissionChangeObserver>,
}

impl Interface for LocalPermissionChangeListener {}

impl INativeOnPermissionsChangeListener for LocalPermissionChangeListener {
    fn r#onPermissionsChanged(&self, uid: i32) -> binder::Result<()> {
        let uid = u32::try_from(uid).map_err(|_| {
            Status::new_exception_str(
                ExceptionCode::ILLEGAL_ARGUMENT,
                Some("Permission callback supplied a negative Android UID"),
            )
        })?;
        self.observer
            .permissions_changed(uid)
            .map_err(native_framework::native_binder_death::failure::callback_failure_to_status)
    }
}

/// Exact registration in PermissionManager's existing listener registry.
pub struct PermissionChangeRegistration {
    registry: Arc<PermissionListenerRegistry>,
    listener: Strong<dyn INativeOnPermissionsChangeListener>,
}

impl Drop for PermissionChangeRegistration {
    fn drop(&mut self) {
        let _ = self.registry.remove(&self.listener.as_binder());
    }
}

/// Narrow Permission-owned source for process-local API-34 permission listeners.
#[derive(Clone)]
pub struct NativePermissionChangeSource {
    effects: Arc<NativePermissionManagerEffects>,
}

impl NativePermissionChangeSource {
    pub fn register(
        &self,
        observer: Arc<dyn PermissionChangeObserver>,
    ) -> Result<PermissionChangeRegistration, String> {
        let listener = BnNativeOnPermissionsChangeListener::new_binder(
            LocalPermissionChangeListener { observer: observer.clone() },
            BinderFeatures::default(),
        );
        self.effects
            .listeners
            .add_with_observer(&listener, Some(observer))
            .map_err(|error| format!("Permission listener registration failed: {error:?}"))?;
        Ok(PermissionChangeRegistration {
            registry: self.effects.listeners(),
            listener,
        })
    }
}

/// Combines ActivityManager kill effects with the service listener registry.
///
/// The host must inject this exact value into `PermissionManagerOwner`; otherwise construction of
/// a public service should be rejected by the host. Listener delivery stays on the existing
/// foreground Handler and never occurs while Permission state is locked.
pub struct NativePermissionManagerEffects {
    downstream: Arc<dyn PermissionOwnerEffects>,
    foreground_queue: Arc<dyn PermissionChangeQueue>,
    listeners: Arc<PermissionListenerRegistry>,
}

impl NativePermissionManagerEffects {
    pub(in crate::native_permission_manager) fn new(
        downstream: Arc<dyn PermissionOwnerEffects>,
        foreground_queue: Arc<dyn PermissionChangeQueue>,
    ) -> Self {
        Self {
            downstream,
            foreground_queue,
            listeners: PermissionListenerRegistry::new(),
        }
    }

    fn listeners(&self) -> Arc<PermissionListenerRegistry> {
        Arc::clone(&self.listeners)
    }

    pub(in crate::native_permission_manager) fn change_source(self: &Arc<Self>) -> NativePermissionChangeSource {
        NativePermissionChangeSource {
            effects: Arc::clone(self),
        }
    }
}

impl PermissionOwnerEffects for NativePermissionManagerEffects {
    fn kill_uid_for_permission_change(
        &self,
        app_id: u32,
        user_id: i32,
        reason: &str,
    ) -> Result<(), String> {
        self.downstream
            .kill_uid_for_permission_change(app_id, user_id, reason)
    }

    fn permissions_changed(&self, uid: u32) -> Result<(), String> {
        if self.listeners.callbacks.registered_callback_count() == 0 { return Ok(()); }
        let listeners = PermissionChangeListeners(self.listeners.callbacks.clone());
        self.foreground_queue
            .enqueue_permissions_changed(uid, listeners)
    }

    fn permission_definitions_changed(&self, async_write: bool) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.downstream.permission_definitions_changed(async_write)
    }
}

pub struct NativePermissionManagerService {
    owner: Arc<PermissionManagerOwner>,
    authorizer: Arc<dyn crate::native_permission_manager::owner::PermissionCallerAuthorizer>,
    one_time: Arc<dyn OneTimePermissionSessions>,
    attribution: Arc<PermissionAttributionRegistry>,
    listeners: Arc<PermissionListenerRegistry>,
    check_delegate: Arc<PermissionCheckDelegateState>,
}

impl NativePermissionManagerService {
    pub(in crate::native_permission_manager) fn new(
        owner: Arc<PermissionManagerOwner>,
        authorizer: Arc<dyn crate::native_permission_manager::owner::PermissionCallerAuthorizer>,
        one_time: Arc<dyn OneTimePermissionSessions>,
        attribution: Arc<PermissionAttributionRegistry>,
        effects: &NativePermissionManagerEffects,
        check_delegate: Arc<PermissionCheckDelegateState>,
    ) -> Self {
        Self {
            owner,
            authorizer,
            one_time,
            attribution,
            listeners: effects.listeners(),
            check_delegate,
        }
    }

    /// Returns an unpublished service. ServiceManager registration remains system-server-host
    /// lifecycle, so a half-constructed Permission authority cannot become visible.
    pub(in crate::native_permission_manager) fn into_binder(self) -> Strong<dyn INativePermissionManager> {
        native_framework::native_permission_framework_client::create_permission_manager_binder(
            Arc::new(self))
    }

    fn caller() -> PermissionCaller {
        PermissionCaller {
            uid: ThreadState::get_calling_uid(),
            pid: ThreadState::get_calling_pid(),
        }
    }

    fn enforce_one_time(&self, caller: PermissionCaller) -> binder::Result<()> {
        if caller.uid == 0 || caller.uid % PER_USER_RANGE == 1_000 {
            return Ok(());
        }
        match self
            .authorizer
            .uid_has_permission(caller.uid, MANAGE_ONE_TIME_PERMISSION_SESSIONS)
        {
            Ok(true) => Ok(()),
            Ok(false) => Err(Status::new_exception_str(
                ExceptionCode::SECURITY,
                Some(format!(
                    "uid {} lacks {MANAGE_ONE_TIME_PERMISSION_SESSIONS}",
                    caller.uid
                )),
            )),
            Err(error) => Err(illegal_state(error)),
        }
    }
}

impl Interface for NativePermissionManagerService {}

impl INativePermissionManager for NativePermissionManagerService {
    fn r#getPermissionGroup(&self, group_name: &str)
        -> binder::Result<Option<NativePermissionGroup>>
    {
        let _transaction = BinderTransactionContext::capture();
        self.owner.permission_group(Self::caller(), group_name)
            .map(|group| group.map(|group| NativePermissionGroup {
                r#name: group.name().to_owned(),
                r#declaringPackage: group.package_name().to_owned(),
            }))
            .map_err(owner_status)
    }

    fn r#getPermissionGroups(&self) -> binder::Result<Vec<NativePermissionGroup>> {
        let _transaction = BinderTransactionContext::capture();
        self.owner
            .all_permission_groups(Self::caller())
            .map(|groups| {
                groups
                    .into_iter()
                    .map(|group| NativePermissionGroup {
                        r#name: group.name().to_owned(),
                        r#declaringPackage: group.package_name().to_owned(),
                    })
                    .collect()
            })
            .map_err(owner_status)
    }

    fn r#getPermissionDefinition(
        &self,
        permission_name: &str,
        operation_package_name: &str,
    ) -> binder::Result<Option<NativePermissionDefinition>> {
        let _transaction = BinderTransactionContext::capture();
        self.owner
            .permission_definition(Self::caller(), permission_name, operation_package_name)
            .map(|definition| definition.map(aidl_definition))
            .map_err(owner_status)
    }

    fn r#queryPermissionDefinitions(
        &self,
        group_name: Option<&str>,
    ) -> binder::Result<Vec<NativePermissionDefinition>> {
        let _transaction = BinderTransactionContext::capture();
        self.owner
            .permissions_by_group(Self::caller(), group_name)
            .map(|definitions| definitions.into_iter().map(aidl_definition).collect())
            .map_err(owner_status)
    }

    fn r#checkPackagePermission(
        &self,
        package_name: Option<&str>,
        permission_name: Option<&str>,
        user_id: i32,
    ) -> binder::Result<i32> {
        let _transaction = BinderTransactionContext::capture();
        // PermissionManagerService.checkPermission retains its compatibility null result
        // before consulting the shell delegate. A negative user cannot exist in UserManager.
        let (Some(package_name), Some(permission_name)) = (package_name, permission_name) else {
            return Ok(crate::native_permission_state::state::PERMISSION_DENIED);
        };
        let Ok(user_id) = u32::try_from(user_id) else {
            return Ok(crate::native_permission_state::state::PERMISSION_DENIED);
        };
        if self
            .check_delegate
            .delegates_package_permission(package_name, permission_name)
        {
            let _identity = BinderCallingIdentity::clear();
            self.owner
                .check_package_permission(
                    PermissionCaller {
                        uid: SYSTEM_UID,
                        pid: ThreadState::get_calling_pid(),
                    },
                    SHELL_PACKAGE_NAME,
                    permission_name,
                    user_id,
                )
                .map_err(owner_status)
        } else {
            self.owner
                .check_package_permission(Self::caller(), package_name, permission_name, user_id)
                .map_err(owner_status)
        }
    }

    fn r#checkUidPermission(&self, uid: i32, permission_name: &str) -> binder::Result<i32> {
        let _transaction = BinderTransactionContext::capture();
        let (uid, delegated) = self
            .check_delegate
            .delegated_uid_with_identity_clear(parse_uid(uid)?, permission_name);
        let _identity = delegated.then(BinderCallingIdentity::clear);
        self.owner
            .check_uid_permission(uid, permission_name)
            .map_err(owner_status)
    }

    fn r#getGidsForUid(&self, uid: i32) -> binder::Result<Vec<i32>> {
        let _transaction = BinderTransactionContext::capture();
        self.owner
            .gids_for_uid(parse_uid(uid)?)
            .map_err(owner_status)
    }

    fn r#getAppOpPermissionPackages(&self, permission_name: &str) -> binder::Result<Vec<String>> {
        let _transaction = BinderTransactionContext::capture();
        self.owner
            .app_op_permission_packages(permission_name)
            .map_err(owner_status)
    }

    fn r#getSplitPermissions(&self) -> binder::Result<Vec<NativeSplitPermission>> {
        let _transaction = BinderTransactionContext::capture();
        // PermissionManagerServiceImpl.getSplitPermissionInfos reads SystemConfig, not the
        // mutable permission/grant store. In particular this query precedes Package scanning.
        let config = crate::native_system_config::android_system_config()
            .map_err(|error| illegal_state(format!("SystemConfig split permissions: {error}")))?;
        Ok(config.permissions()
            .split_permissions()
            .iter()
            .map(|split| NativeSplitPermission {
                r#splitPermission: split.split_permission().to_owned(),
                r#newPermissions: split.new_permissions().to_vec(),
                r#targetSdk: split.target_sdk(),
            })
            .collect())
    }

    fn r#addDynamicPermission(
        &self,
        permission_name: &str,
        protection_level: i32,
        flags: i32,
        group_name: Option<&str>,
        non_localized_label: &str,
        non_localized_description: Option<&str>,
        async_write: bool,
    ) -> binder::Result<bool> {
        let _transaction = BinderTransactionContext::capture();
        self.owner
            .add_dynamic_permission(
                Self::caller(),
                permission_name,
                protection_level as u32,
                flags as u32,
                group_name.map(str::to_owned),
                non_localized_label.to_owned(),
                non_localized_description.map(str::to_owned),
                async_write,
            )
            .map_err(owner_status)
    }

    fn r#removeDynamicPermission(&self, permission_name: &str) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        self.owner
            .remove_dynamic_permission(Self::caller(), permission_name)
            .map(|_| ())
            .map_err(owner_status)
    }

    fn r#getPermissionFlags(
        &self,
        package_name: &str,
        permission_name: &str,
        user_id: i32,
    ) -> binder::Result<i32> {
        let _transaction = BinderTransactionContext::capture();
        // The original user-existence gate returns zero for signed user sentinels, including
        // USER_ALL from system notification permission checks. This query reads one user only.
        let Ok(user_id) = u32::try_from(user_id) else {
            return Ok(0);
        };
        self.owner
            .permission_flags(
                Self::caller(),
                package_name,
                permission_name,
                user_id,
            )
            .map(|flags| flags as i32)
            .map_err(owner_status)
    }

    fn r#updatePermissionFlags(
        &self,
        package_name: &str,
        permission_name: &str,
        user_id: i32,
        flag_mask: i32,
        flag_values: i32,
        check_adjust_policy_permission: bool,
    ) -> binder::Result<bool> {
        let _transaction = BinderTransactionContext::capture();
        self.owner
            .update_permission_flags(
                Self::caller(),
                package_name,
                permission_name,
                parse_user(user_id)?,
                flag_mask as u32,
                flag_values as u32,
                check_adjust_policy_permission,
            )
            .map_err(owner_status)
    }

    fn r#grantRuntimePermission(
        &self,
        package_name: &str,
        permission_name: &str,
        user_id: i32,
    ) -> binder::Result<bool> {
        let _transaction = BinderTransactionContext::capture();
        self.owner
            .grant_runtime_permission(
                Self::caller(),
                package_name,
                permission_name,
                parse_user(user_id)?,
            )
            .map_err(owner_status)
    }

    fn r#updatePermissionFlagsForAllApps(
        &self,
        user_id: i32,
        flag_mask: i32,
        flag_values: i32,
    ) -> binder::Result<bool> {
        let _transaction = BinderTransactionContext::capture();
        self.owner
            .update_permission_flags_for_all_apps(
                Self::caller(),
                parse_user(user_id)?,
                flag_mask as u32,
                flag_values as u32,
            )
            .map_err(owner_status)
    }

    fn r#revokeRuntimePermission(
        &self,
        package_name: &str,
        permission_name: &str,
        user_id: i32,
        reason: Option<&str>,
    ) -> binder::Result<bool> {
        let _transaction = BinderTransactionContext::capture();
        self.owner
            .revoke_runtime_permission(
                Self::caller(),
                package_name,
                permission_name,
                parse_user(user_id)?,
                reason,
            )
            .map_err(owner_status)
    }

    fn r#shouldShowRequestPermissionRationale(
        &self,
        package_name: &str,
        permission_name: &str,
        user_id: i32,
    ) -> binder::Result<bool> {
        let _transaction = BinderTransactionContext::capture();
        self.owner
            .should_show_request_permission_rationale(
                Self::caller(),
                package_name,
                permission_name,
                parse_user(user_id)?,
            )
            .map_err(owner_status)
    }

    fn r#isPermissionRevokedByPolicy(
        &self,
        package_name: &str,
        permission_name: &str,
        user_id: i32,
    ) -> binder::Result<bool> {
        let _transaction = BinderTransactionContext::capture();
        self.owner
            .is_permission_revoked_by_policy(
                Self::caller(),
                package_name,
                permission_name,
                parse_user(user_id)?,
            )
            .map_err(owner_status)
    }

    fn r#getAllowlistedRestrictedPermissions(
        &self,
        package_name: &str,
        allowlist_flags: i32,
        user_id: i32,
    ) -> binder::Result<Vec<String>> {
        let _transaction = BinderTransactionContext::capture();
        self.owner
            .restricted_allowlist(
                Self::caller(),
                package_name,
                parse_user(user_id)?,
                allowlist_flags as u32,
            )
            .map_err(owner_status)
    }

    fn r#setAllowlistedRestrictedPermission(
        &self,
        package_name: &str,
        permission_name: &str,
        allowlist_flags: i32,
        user_id: i32,
        allowlisted: bool,
    ) -> binder::Result<bool> {
        let _transaction = BinderTransactionContext::capture();
        self.owner
            .set_restricted_allowlisted(
                Self::caller(),
                package_name,
                permission_name,
                parse_user(user_id)?,
                allowlist_flags as u32,
                allowlisted,
            )
            .map_err(owner_status)
    }

    fn r#getAutoRevokeExemptionRequestedPackages(
        &self,
        user_id: i32,
    ) -> binder::Result<Vec<String>> {
        let _transaction = BinderTransactionContext::capture();
        self.owner
            .auto_revoke_packages(
                Self::caller(),
                parse_user(user_id)?,
                crate::native_permission_manager::owner::AUTO_REVOKE_DISCOURAGED,
            )
            .map_err(owner_status)
    }

    fn r#getAutoRevokeExemptionGrantedPackages(&self, user_id: i32) -> binder::Result<Vec<String>> {
        let _transaction = BinderTransactionContext::capture();
        self.owner
            .auto_revoke_packages(
                Self::caller(),
                parse_user(user_id)?,
                crate::native_permission_manager::owner::AUTO_REVOKE_DISALLOWED,
            )
            .map_err(owner_status)
    }

    fn r#setAutoRevokeExempted(
        &self,
        package_name: &str,
        user_id: i32,
        exempted: bool,
    ) -> binder::Result<bool> {
        let _transaction = BinderTransactionContext::capture();
        self.owner
            .set_auto_revoke_exempted(Self::caller(), package_name, parse_user(user_id)?, exempted)
            .map_err(owner_status)
    }

    fn r#isAutoRevokeExempted(&self, package_name: &str, user_id: i32) -> binder::Result<bool> {
        let _transaction = BinderTransactionContext::capture();
        self.owner
            .is_auto_revoke_exempted(Self::caller(), package_name, parse_user(user_id)?)
            .map_err(owner_status)
    }

    fn r#startOneTimePermissionSession(
        &self,
        package_name: &str,
        user_id: i32,
        timeout_millis: i64,
        killed_delay_millis: i64,
    ) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        let caller = Self::caller();
        self.enforce_one_time(caller)?;
        let _identity = BinderCallingIdentity::clear();
        self.one_time
            .start_session(
                package_name,
                parse_user(user_id)?,
                parse_duration(timeout_millis)?,
                parse_killed_delay(killed_delay_millis)?,
            )
            .map_err(illegal_state)
    }

    fn r#stopOneTimePermissionSession(
        &self,
        package_name: &str,
        user_id: i32,
    ) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        self.enforce_one_time(Self::caller())?;
        let _identity = BinderCallingIdentity::clear();
        self.one_time
            .stop_session(package_name, parse_user(user_id)?)
            .map_err(illegal_state)
    }

    fn r#registerAttributionSource(
        &self,
        attribution_source: &AttributionSourceState,
    ) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        self.attribution
            .register(ThreadState::get_calling_uid(), attribution_source)
            .map_err(|error| match error {
                crate::native_permission_attribution_service::PermissionAttributionError::Security(_) => {
                    Status::new_exception_str(ExceptionCode::SECURITY, Some(error.to_string()))
                }
                crate::native_permission_attribution_service::PermissionAttributionError::Environment(
                    _,
                ) => illegal_state(error.to_string()),
            })
    }

    fn r#isRegisteredAttributionSource(
        &self,
        attribution_source: &AttributionSourceState,
    ) -> binder::Result<bool> {
        let _transaction = BinderTransactionContext::capture();
        self.attribution
            .is_registered(attribution_source)
            .map_err(|error| illegal_state(error.to_string()))
    }

    fn r#addOnPermissionsChangeListener(
        &self,
        listener: &Strong<dyn INativeOnPermissionsChangeListener>,
    ) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        let caller = Self::caller();
        match self
            .authorizer
            .uid_has_permission(caller.uid, OBSERVE_GRANT_REVOKE_PERMISSIONS)
        {
            Ok(true) => self.listeners.add(listener),
            Ok(false) => Err(Status::new_exception_str(
                ExceptionCode::SECURITY,
                Some(format!(
                    "uid {} lacks {OBSERVE_GRANT_REVOKE_PERMISSIONS}",
                    caller.uid
                )),
            )),
            Err(error) => Err(illegal_state(error)),
        }
    }

    fn r#removeOnPermissionsChangeListener(
        &self,
        listener: &Strong<dyn INativeOnPermissionsChangeListener>,
    ) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        if self
            .owner
            .is_instant_app_uid(ThreadState::get_calling_uid())
            .map_err(owner_status)?
        {
            return Err(Status::new_exception_str(
                ExceptionCode::SECURITY,
                Some("Instant applications cannot remove permission listeners"),
            ));
        }
        self.listeners.remove(&listener.as_binder())
    }
}

/// Captured list identity, not a premature snapshot of its registration membership.
pub struct PermissionChangeListeners(pub(in crate::native_permission_manager) Arc<native_framework::native_remote_callback_list::RemoteCallbackList>);

pub(in crate::native_permission_manager) struct PermissionListenerDelivery {
    pub(in crate::native_permission_manager) listener: Strong<dyn INativeOnPermissionsChangeListener>,
    pub(in crate::native_permission_manager) observer: Option<Arc<dyn PermissionChangeObserver>>,
}

struct PermissionListenerRegistry {
    callbacks: Arc<native_framework::native_remote_callback_list::RemoteCallbackList>,
}

impl PermissionListenerRegistry {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            callbacks: native_framework::native_remote_callback_list::RemoteCallbackList::new(),
        })
    }

    fn add(
        self: &Arc<Self>,
        listener: &Strong<dyn INativeOnPermissionsChangeListener>,
    ) -> binder::Result<()> {
        self.add_with_observer(listener, None)
    }

    fn add_with_observer(self: &Arc<Self>, listener: &Strong<dyn INativeOnPermissionsChangeListener>,
        observer: Option<Arc<dyn PermissionChangeObserver>>) -> binder::Result<()> {
        let delivery = Arc::new(PermissionListenerDelivery { listener: listener.clone(), observer });
        let _ = self.callbacks.register_with_cookie(listener.as_binder(), Some(delivery))?;
        Ok(())
    }

    fn remove(&self, binder: &SpIBinder) -> binder::Result<()> {
        self.callbacks.unregister(binder).map(|_| ())
    }
}

fn aidl_definition(definition: PermissionDefinition) -> NativePermissionDefinition {
    NativePermissionDefinition {
        r#name: definition.name().to_owned(),
        r#declaringPackage: definition.package_name().to_owned(),
        r#permissionType: match definition.permission_type() {
            PermissionType::Manifest => 0,
            PermissionType::Config => 1,
            PermissionType::Dynamic => 2,
        },
        r#protectionLevel: definition.protection_level() as i32,
        r#flags: definition.flags() as i32,
        r#groupName: definition.group().map(str::to_owned),
        r#backgroundPermission: definition.background_permission().map(str::to_owned),
        r#nonLocalizedLabel: definition.non_localized_label().map(str::to_owned),
        r#nonLocalizedDescription: definition.non_localized_description().map(str::to_owned),
        r#declaringAppId: definition.uid() as i32,
    }
}

pub(in crate::native_permission_manager) fn owner_status(error: PermissionOwnerError) -> Status {
    let message = error.to_string();
    match error {
        PermissionOwnerError::Callback(error) => {
            native_framework::native_binder_death::failure::callback_failure_to_status(error)
        }
        PermissionOwnerError::InvalidArgument(_) | PermissionOwnerError::UnknownPackage(_) => {
            Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT, Some(message))
        }
        PermissionOwnerError::Security(_) => {
            Status::new_exception_str(ExceptionCode::SECURITY, Some(message))
        }
        PermissionOwnerError::External(_) => illegal_state(message),
    }
}

fn parse_user(user_id: i32) -> binder::Result<u32> {
    u32::try_from(user_id).map_err(|_| illegal_argument("negative Android user ID"))
}

fn parse_uid(uid: i32) -> binder::Result<u32> {
    u32::try_from(uid).map_err(|_| illegal_argument("negative Android UID"))
}

fn parse_duration(duration: i64) -> binder::Result<u64> {
    u64::try_from(duration).map_err(|_| illegal_argument("negative duration"))
}

/// `PermissionManager.startOneTimePermissionSession` reserves `-1` for the live DeviceConfig
/// killed-app delay. Other negative values are not valid durations.
fn parse_killed_delay(killed_delay_millis: i64) -> binder::Result<i64> {
    if killed_delay_millis == -1 || killed_delay_millis >= 0 {
        Ok(killed_delay_millis)
    } else {
        Err(illegal_argument("invalid one-time killed delay"))
    }
}

fn illegal_argument(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT, Some(message.into()))
}

fn illegal_state(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(message.into()))
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}
