// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/pm/permission/Permission.java
// Copyright (C) 2006 The Android Open Source Project

//! Permission-owned Binder backend for the Native PermissionController.
//!
//! Calls remain synchronous on the Binder thread. Accepted mutations enqueue the existing
//! Package Settings persistence event before publishing state under the same Permission write
//! lock; this module creates no Handler, Looper, executor, thread, file path, or writer.

#[cfg(not(native_services_image))]
extern crate self as native_permission_controller_backend;

use binder::{BinderFeatures, ExceptionCode, Interface, Status, Strong, ThreadState};
use native_framework::native_binder_process::BinderTransactionContext;
use native_permission_controller_backend_aidl::aidl::com::android::server::pm::nativepermission::INativePermissionControllerBackend::{
    BnNativePermissionControllerBackend, INativePermissionControllerBackend,
};
use native_permission_controller_backend_aidl::aidl::com::android::server::pm::nativepermission::OneTimePermissionMutation::OneTimePermissionMutation as AidlPermissionMutation;
use native_permission_controller_backend_aidl::aidl::com::android::server::pm::nativepermission::OneTimePermissionState::OneTimePermissionState as AidlPermissionState;
use native_permission_controller_backend_aidl::aidl::com::android::server::pm::nativepermission::RolePermissionState::RolePermissionState as AidlRolePermissionState;
use native_permission_controller_backend_aidl::aidl::com::android::server::pm::nativepermission::RolePermissionRelation::RolePermissionRelation as AidlRolePermissionRelation;
use native_permission_controller_backend_aidl::aidl::com::android::server::pm::nativepermission::RoleSplitPermission::RoleSplitPermission as AidlRoleSplitPermission;
use native_permission_controller_backend_aidl::aidl::com::android::server::pm::nativepermission::RuntimePermissionBackupAppOpMutation::RuntimePermissionBackupAppOpMutation as AidlRuntimePermissionBackupAppOpMutation;
use native_permission_controller_backend_aidl::aidl::com::android::server::pm::nativepermission::RuntimePermissionBackupAppOpState::RuntimePermissionBackupAppOpState as AidlRuntimePermissionBackupAppOpState;
use native_permission_controller_backend_aidl::aidl::com::android::server::pm::nativepermission::RuntimePermissionBackupPermissionState::RuntimePermissionBackupPermissionState as AidlRuntimePermissionBackupPermissionState;
use native_permission_controller_backend_aidl::aidl::com::android::server::pm::nativepermission::RuntimePermissionBackupRestoreMutation::RuntimePermissionBackupRestoreMutation as AidlRuntimePermissionBackupRestoreMutation;
use crate::native_permission_client::{RolePermissionPackageSnapshot, RolePermissionPackageSource};
use crate::native_permission_state::state::{
    PermissionMutationError, PermissionStateMutation, PermissionStore, RolePermissionMutationError,
    RolePermissionOperation, RuntimePermissionBackupPermissionState,
    FLAG_PERMISSION_AUTO_REVOKED, FLAG_PERMISSION_POLICY_FIXED,
    FLAG_PERMISSION_REVOKED_COMPAT, FLAG_PERMISSION_REVIEW_REQUIRED,
    FLAG_PERMISSION_SYSTEM_FIXED, FLAG_PERMISSION_USER_FIXED, FLAG_PERMISSION_USER_SET,
    PER_USER_RANGE,
};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, RwLock};

/// Package Settings' existing shared-`android.bg` queue operation required before an in-memory
/// commit.
pub trait RuntimePermissionWriteScheduler: Send + Sync + 'static {
    /// Enqueues one user's debounced runtime-permission write.
    fn schedule_write(&self, user_id: u32) -> Result<(), String>;
}

/// Existing PermissionManager FgThread/AMS effects invoked after controller state publication.
pub trait PermissionControllerEffects: Send + Sync + 'static {
    /// Preflights that a controller mutation has the package identity required by API-34's
    /// PermissionPolicy listener before Permission persistence/state can be committed.
    fn ensure_runtime_permission_listener_identity(
        &self,
        package_name: Option<&str>,
        user_id: u32,
        app_id: u32,
    ) -> Result<(), String> {
        let _ = (package_name, user_id, app_id);
        Err("PermissionPolicy runtime-state listener identity gate is not attached".to_owned())
    }
    /// Enqueues API-34 permission-change listener delivery for the complete Android UID.
    fn permissions_changed(&self, uid: u32) -> Result<(), String>;
    /// Enqueues PermissionPolicy's package/user runtime-state listener after a controller grant,
    /// revoke, or flag mutation for a package whose identity was revalidated by Package.
    fn runtime_permission_state_changed(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<(), String> {
        let _ = (package_name, user_id);
        Err("PermissionPolicy runtime-state listener effect is not attached".to_owned())
    }
    /// Enqueues API-34 ActivityManager process invalidation for a committed grant change.
    fn kill_uid_for_permission_change(
        &self,
        app_id: u32,
        user_id: i32,
        reason: &str,
    ) -> Result<(), String>;
}

/// Permission owner Binder facade used only by the Native PermissionController process.
pub struct NativePermissionControllerBackendService {
    store: Arc<RwLock<PermissionStore>>,
    persistence: Arc<dyn RuntimePermissionWriteScheduler>,
    role_packages: Arc<dyn RolePermissionPackageSource>,
    effects: Arc<dyn PermissionControllerEffects>,
    allowed_controller_app_id: u32,
}

impl NativePermissionControllerBackendService {
    /// Creates an unpublished service around an explicit owner scheduler.
    pub fn with_scheduler(
        store: Arc<RwLock<PermissionStore>>,
        persistence: Arc<dyn RuntimePermissionWriteScheduler>,
        role_packages: Arc<dyn RolePermissionPackageSource>,
        effects: Arc<dyn PermissionControllerEffects>,
        allowed_controller_app_id: u32,
    ) -> Result<Self, String> {
        if allowed_controller_app_id >= PER_USER_RANGE {
            return Err(format!(
                "PermissionController appId {allowed_controller_app_id} is outside Android range"
            ));
        }
        Ok(Self {
            store,
            persistence,
            role_packages,
            effects,
            allowed_controller_app_id,
        })
    }

    /// Wraps the owner facade without publishing a service name.
    pub fn into_binder(self) -> Strong<dyn INativePermissionControllerBackend> {
        BnNativePermissionControllerBackend::new_binder(self, BinderFeatures::default())
    }

    fn enforce_controller(&self) -> binder::Result<()> {
        let calling_uid = ThreadState::get_calling_uid();
        if calling_uid % PER_USER_RANGE == self.allowed_controller_app_id {
            Ok(())
        } else {
            Err(Status::new_exception_str(
                ExceptionCode::SECURITY,
                Some(format!(
                    "UID {calling_uid} is not the configured Native PermissionController"
                )),
            ))
        }
    }

    fn role_package(
        &self,
        user_id: u32,
        package_name: &str,
    ) -> binder::Result<Option<RolePermissionPackageSnapshot>> {
        self.role_packages
            .role_permission_package_snapshot(user_id, package_name)
            .map_err(|error| {
                illegal_state(format!("Package owner rejected Role snapshot: {error}"))
            })
    }

    /// Rechecks Package's current package/user/appId/requested-permission facts for every
    /// BackupHelper call. The controller's staged XML is never an identity authority.
    fn runtime_backup_package(
        &self,
        user_id: u32,
        uid: u32,
        package_name: &str,
        requested_permission_names: &[String],
    ) -> binder::Result<RolePermissionPackageSnapshot> {
        let package = self.role_package(user_id, package_name)?.ok_or_else(|| {
            illegal_state("Package no longer exists for runtime permission restore")
        })?;
        if package.app_id() >= PER_USER_RANGE {
            return Err(illegal_state(format!(
                "Package owner returned invalid appId {}",
                package.app_id()
            )));
        }
        let expected_uid = compose_uid(user_id, package.app_id())?;
        if uid != expected_uid {
            return Err(illegal_argument(format!(
                "Package {package_name} UID {uid} does not match current Package UID {expected_uid}"
            )));
        }
        let mut seen = BTreeSet::new();
        for permission_name in requested_permission_names {
            if permission_name.is_empty() || !seen.insert(permission_name) {
                return Err(illegal_argument(format!(
                    "runtime permission request list for {package_name} is malformed"
                )));
            }
            if !package.requests_permission(permission_name) {
                return Err(illegal_state(format!(
                    "Package {package_name} no longer requests {permission_name}"
                )));
            }
        }
        Ok(package)
    }

    /// Rechecks the exact PackageController timeout target before Permission reads or mutates
    /// UID-owned runtime state. A shared UID is not a package identity: only the package name
    /// retained by the one-time session may authorize its requested-permission set and listener
    /// callback.
    fn one_time_package(
        &self,
        user_id: u32,
        app_id: u32,
        package_name: &str,
        permission_names: &[String],
    ) -> binder::Result<RolePermissionPackageSnapshot> {
        if package_name.is_empty() {
            return Err(illegal_argument("empty one-time permission package name"));
        }
        let package = self
            .role_packages
            .role_permission_package_snapshot(user_id, package_name)
            .map_err(|error| {
                illegal_state(format!(
                    "Package owner rejected one-time permission snapshot: {error}"
                ))
            })?
            .ok_or_else(|| {
                illegal_state(format!(
                    "Package {package_name} no longer exists for one-time permission handling"
                ))
            })?;
        if package.app_id() >= PER_USER_RANGE {
            return Err(illegal_state(format!(
                "Package owner returned invalid appId {}",
                package.app_id()
            )));
        }
        if package.app_id() != app_id {
            return Err(illegal_state(format!(
                "Package {package_name} appId changed from {app_id} to {} during one-time permission handling",
                package.app_id()
            )));
        }
        let mut seen = BTreeSet::new();
        for permission_name in permission_names {
            if permission_name.is_empty() || !seen.insert(permission_name) {
                return Err(illegal_argument(format!(
                    "one-time permission request list for {package_name} is malformed"
                )));
            }
            if !package.requests_permission(permission_name) {
                return Err(illegal_state(format!(
                    "Package {package_name} no longer requests {permission_name}"
                )));
            }
        }
        Ok(package)
    }

    fn apply_role_operation(
        &self,
        user_id: u32,
        package_name: &str,
        package: &RolePermissionPackageSnapshot,
        permission_name: &str,
        operation: RolePermissionOperation,
    ) -> binder::Result<bool> {
        if package.app_id() >= PER_USER_RANGE {
            return Err(illegal_state(format!(
                "Package owner returned invalid appId {}",
                package.app_id()
            )));
        }
        self.effects
            .ensure_runtime_permission_listener_identity(
                Some(package_name),
                user_id,
                package.app_id(),
            )
            .map_err(illegal_state)?;
        let mut store = self
            .store
            .write()
            .map_err(|_| illegal_state("Permission mutation write lock poisoned"))?;
        let changed = store
            .role_permission_operation_would_change(
                user_id,
                package.app_id(),
                permission_name,
                operation,
            )
            .map_err(role_mutation_status)?;
        if !changed {
            return Ok(false);
        }
        self.persistence.schedule_write(user_id).map_err(|error| {
            illegal_state(format!(
                "Role permission state was not changed because android.bg rejected persistence: {error}"
            ))
        })?;
        let permission_has_gids = store
            .registry()
            .permission(permission_name)
            .map_or(false, |definition| definition.has_gids());
        let changed = store
            .apply_role_permission_operation(user_id, package.app_id(), permission_name, operation)
            .map_err(role_mutation_status)?;
        drop(store);
        if changed {
            self.publish_permission_change(
                user_id,
                package.app_id(),
                Some(package_name),
                match operation {
                    RolePermissionOperation::Revoke { .. } => Some("permission revoke"),
                    RolePermissionOperation::Grant { .. } if permission_has_gids => {
                        Some("permission GIDs changed")
                    }
                    _ => None,
                },
            )?;
        }
        Ok(changed)
    }

    fn publish_permission_change(
        &self,
        user_id: u32,
        app_id: u32,
        package_name: Option<&str>,
        kill_reason: Option<&str>,
    ) -> binder::Result<()> {
        let uid = compose_uid(user_id, app_id)?;
        self.effects.permissions_changed(uid).map_err(|error| {
            illegal_state(format!(
                "Permission listener queue rejected change: {error}"
            ))
        })?;
        if let Some(package_name) = package_name {
            self.effects
                .runtime_permission_state_changed(package_name, user_id)
                .map_err(|error| {
                    illegal_state(format!(
                        "PermissionPolicy runtime-state listener queue rejected change: {error}"
                    ))
                })?;
        }
        if let Some(reason) = kill_reason {
            self.effects
                .kill_uid_for_permission_change(app_id, user_id as i32, reason)
                .map_err(|error| {
                    illegal_state(format!(
                        "Permission UID kill queue rejected change: {error}"
                    ))
                })?;
        }
        Ok(())
    }
}

impl Interface for NativePermissionControllerBackendService {}

impl INativePermissionControllerBackend for NativePermissionControllerBackendService {
    fn r#getOneTimePermissionSnapshot(
        &self,
        user_id: i32,
        app_id: i32,
        package_name: &str,
        permission_names: &[String],
    ) -> binder::Result<Vec<AidlPermissionState>> {
        let _transaction = BinderTransactionContext::capture();
        self.enforce_controller()?;
        let (user_id, app_id) = parse_ids(user_id, app_id)?;
        self.one_time_package(user_id, app_id, package_name, permission_names)?;
        let store = self
            .store
            .read()
            .map_err(|_| illegal_state("Permission snapshot read lock poisoned"))?;
        Ok(store
            .permission_controller_snapshot(user_id, app_id, permission_names)
            .into_iter()
            .map(|snapshot| {
                let definition = snapshot.definition();
                AidlPermissionState {
                    r#name: definition.name().to_owned(),
                    r#declaringPackage: definition.package_name().to_owned(),
                    r#group: definition.group().map(str::to_owned),
                    r#groupDeclaringPackage: snapshot.group_declaring_package().map(str::to_owned),
                    r#backgroundPermission: definition.background_permission().map(str::to_owned),
                    r#protectionLevel: definition.protection_level() as i32,
                    r#definitionFlags: definition.flags() as i32,
                    r#granted: snapshot.is_granted(),
                    r#flags: snapshot.flags() as i32,
                }
            })
            .collect())
    }

    fn r#applyOneTimePermissionBatch(
        &self,
        user_id: i32,
        app_id: i32,
        package_name: &str,
        mutations: &[AidlPermissionMutation],
    ) -> binder::Result<bool> {
        let _transaction = BinderTransactionContext::capture();
        self.enforce_controller()?;
        let (user_id, app_id) = parse_ids(user_id, app_id)?;
        let permission_names = mutations
            .iter()
            .map(|mutation| mutation.r#name.clone())
            .collect::<Vec<_>>();
        self.one_time_package(user_id, app_id, package_name, &permission_names)?;
        // Preflight the exact package/user listener before persistence or in-memory publication.
        // The package was revalidated above; shared-UID membership is never used to synthesize it.
        self.effects
            .ensure_runtime_permission_listener_identity(Some(package_name), user_id, app_id)
            .map_err(illegal_state)?;
        let effect_receipts = mutations
            .iter()
            .map(|mutation| {
                (
                    mutation.r#name.clone(),
                    mutation.r#expectedGranted,
                    mutation.r#granted,
                    mutation.r#writeGrant,
                )
            })
            .collect::<Vec<_>>();
        let mutations = mutations
            .iter()
            .map(|mutation| {
                PermissionStateMutation::new(
                    mutation.r#name.clone(),
                    mutation.r#expectedGranted,
                    mutation.r#expectedFlags as u32,
                    mutation.r#granted,
                    mutation.r#writeGrant,
                    mutation.r#flagMask as u32,
                    mutation.r#flagValues as u32,
                )
            })
            .collect::<Vec<_>>();
        let revoked = effect_receipts
            .iter()
            .any(|(_, expected, granted, writes_grant)| *writes_grant && *expected && !*granted);
        let mut store = self
            .store
            .write()
            .map_err(|_| illegal_state("Permission mutation write lock poisoned"))?;
        let changed = store
            .permission_controller_mutations_would_change(user_id, app_id, &mutations)
            .map_err(mutation_status)?;
        if !changed {
            return Ok(false);
        }
        self.persistence.schedule_write(user_id).map_err(|error| {
            illegal_state(format!(
                "Permission state was not changed because android.bg rejected persistence: {error}"
            ))
        })?;
        let granted_gid_permission =
            effect_receipts
                .iter()
                .any(|(permission_name, expected, granted, writes_grant)| {
                    *writes_grant
                        && !*expected
                        && *granted
                        && store
                            .registry()
                            .permission(permission_name)
                            .map_or(false, |definition| definition.has_gids())
                });
        let changed = store
            .apply_permission_controller_mutations(user_id, app_id, &mutations)
            .map_err(mutation_status)?;
        drop(store);
        if changed {
            self.publish_permission_change(
                user_id,
                app_id,
                Some(package_name),
                if revoked {
                    Some("one-time permission revoked")
                } else if granted_gid_permission {
                    Some("permission GIDs changed")
                } else {
                    None
                },
            )?;
        }
        Ok(changed)
    }

    fn r#getRuntimePermissionBackupPermissionSnapshot(
        &self,
        user_id: i32,
        uid: i32,
        package_name: &str,
        requested_permission_names: &[String],
    ) -> binder::Result<Vec<AidlRuntimePermissionBackupPermissionState>> {
        let _transaction = BinderTransactionContext::capture();
        self.enforce_controller()?;
        let user_id = parse_user_id(user_id)?;
        let uid = parse_uid(uid)?;
        let package =
            self.runtime_backup_package(user_id, uid, package_name, requested_permission_names)?;
        let store = self
            .store
            .read()
            .map_err(|_| illegal_state("Permission backup snapshot read lock poisoned"))?;
        Ok(store
            .runtime_permission_backup_snapshot(
                user_id,
                package.app_id(),
                package.target_sdk_version(),
                requested_permission_names,
            )
            .into_iter()
            .map(|state| AidlRuntimePermissionBackupPermissionState {
                r#permissionName: state.name().to_owned(),
                r#groupName: state.group_name().to_owned(),
                r#background: state.is_background(),
                r#granted: state.is_granted(),
                r#flags: state.flags() as i32,
            })
            .collect())
    }

    fn r#getRuntimePermissionBackupSplitPermissions(
        &self,
    ) -> binder::Result<Vec<AidlRoleSplitPermission>> {
        // This is the same ordered `PermissionManager.getSplitPermissions()` authority exposed
        // to RoleController; BackupHelper consumes no independent split-rule state.
        self.r#getRoleSplitPermissions()
    }

    fn r#applyRuntimePermissionBackupRestore(
        &self,
        user_id: i32,
        uid: i32,
        package_name: &str,
        requested_permission_names: &[String],
        mutations: &[AidlRuntimePermissionBackupRestoreMutation],
        app_op_states: &[AidlRuntimePermissionBackupAppOpState],
    ) -> binder::Result<Vec<AidlRuntimePermissionBackupAppOpMutation>> {
        let _transaction = BinderTransactionContext::capture();
        self.enforce_controller()?;
        let user_id = parse_user_id(user_id)?;
        let uid = parse_uid(uid)?;
        let package =
            self.runtime_backup_package(user_id, uid, package_name, requested_permission_names)?;
        self.effects
            .ensure_runtime_permission_listener_identity(
                Some(package_name),
                user_id,
                package.app_id(),
            )
            .map_err(illegal_state)?;
        let mut store = self
            .store
            .write()
            .map_err(|_| illegal_state("Permission backup restore write lock poisoned"))?;
        let snapshot = store.runtime_permission_backup_snapshot(
            user_id,
            package.app_id(),
            package.target_sdk_version(),
            requested_permission_names,
        );
        let plan = plan_runtime_permission_backup_restore(
            &store,
            package.target_sdk_version(),
            package.is_instant_app(),
            snapshot,
            mutations,
            app_op_states,
        )?;
        let changed = store
            .permission_controller_mutations_would_change(
                user_id,
                package.app_id(),
                &plan.permission_mutations,
            )
            .map_err(mutation_status)?;
        if changed {
            self.persistence.schedule_write(user_id).map_err(|error| {
                illegal_state(format!(
                    "Permission restore was not changed because android.bg rejected persistence: {error}"
                ))
            })?;
            store
                .apply_permission_controller_mutations(
                    user_id,
                    package.app_id(),
                    &plan.permission_mutations,
                )
                .map_err(mutation_status)?;
        }
        drop(store);
        if changed {
            self.publish_permission_change(
                user_id,
                package.app_id(),
                Some(package_name),
                if plan.revoked {
                    Some("permission revoke")
                } else if plan.granted_gid_permission {
                    Some("permission GIDs changed")
                } else {
                    None
                },
            )?;
        }
        // Permission returns a request only. PermissionController must pass this verbatim to
        // AppOps' stale-checked batch before considering its staged record consumed.
        Ok(plan.app_op_mutations)
    }

    fn r#getRolePermissionSnapshot(
        &self,
        user_id: i32,
        package_name: &str,
        permission_names: &[String],
    ) -> binder::Result<Vec<AidlRolePermissionState>> {
        let _transaction = BinderTransactionContext::capture();
        self.enforce_controller()?;
        let user_id = parse_user_id(user_id)?;
        let Some(package) = self.role_package(user_id, package_name)? else {
            return Ok(Vec::new());
        };
        if package.app_id() >= PER_USER_RANGE {
            return Err(illegal_state(format!(
                "Package owner returned invalid appId {}",
                package.app_id()
            )));
        }
        let store = self
            .store
            .read()
            .map_err(|_| illegal_state("Permission snapshot read lock poisoned"))?;
        Ok(store
            .permission_controller_snapshot(user_id, package.app_id(), permission_names)
            .into_iter()
            .map(|snapshot| {
                let definition = snapshot.definition();
                AidlRolePermissionState {
                    r#name: definition.name().to_owned(),
                    r#backgroundPermission: definition.background_permission().map(str::to_owned),
                    r#protectionLevel: definition.protection_level() as i32,
                    r#definitionFlags: definition.flags() as i32,
                    r#granted: snapshot.is_granted(),
                    r#flags: snapshot.flags() as i32,
                }
            })
            .collect())
    }

    fn r#getRoleSplitPermissions(&self) -> binder::Result<Vec<AidlRoleSplitPermission>> {
        let _transaction = BinderTransactionContext::capture();
        self.enforce_controller()?;
        let store = self
            .store
            .read()
            .map_err(|_| illegal_state("Permission split-policy read lock poisoned"))?;
        Ok(store
            .split_permissions()
            .iter()
            .map(|split| AidlRoleSplitPermission {
                r#splitPermission: split.split_permission().to_owned(),
                r#newPermissions: split.new_permissions().to_vec(),
                r#targetSdk: split.target_sdk(),
            })
            .collect())
    }

    fn r#getRolePermissionRelations(&self) -> binder::Result<Vec<AidlRolePermissionRelation>> {
        let _transaction = BinderTransactionContext::capture();
        self.enforce_controller()?;
        let store = self
            .store
            .read()
            .map_err(|_| illegal_state("Permission relation read lock poisoned"))?;
        Ok(store
            .role_permission_relations()
            .into_iter()
            .map(|(foreground, background)| AidlRolePermissionRelation {
                r#foregroundPermission: foreground,
                r#backgroundPermission: background,
            })
            .collect())
    }

    fn r#grantRolePermission(
        &self,
        user_id: i32,
        package_name: &str,
        permission_name: &str,
    ) -> binder::Result<bool> {
        let _transaction = BinderTransactionContext::capture();
        self.enforce_controller()?;
        let user_id = parse_user_id(user_id)?;
        let Some(package) = self.role_package(user_id, package_name)? else {
            return Ok(false);
        };
        self.apply_role_operation(
            user_id,
            package_name,
            &package,
            permission_name,
            RolePermissionOperation::Grant {
                target_sdk_version: package.target_sdk_version(),
                instant_app: package.is_instant_app(),
                requested: package.requests_permission(permission_name),
            },
        )
    }

    fn r#revokeRolePermission(
        &self,
        user_id: i32,
        package_name: &str,
        permission_name: &str,
    ) -> binder::Result<bool> {
        let _transaction = BinderTransactionContext::capture();
        self.enforce_controller()?;
        let user_id = parse_user_id(user_id)?;
        let Some(package) = self.role_package(user_id, package_name)? else {
            return Ok(false);
        };
        self.apply_role_operation(
            user_id,
            package_name,
            &package,
            permission_name,
            RolePermissionOperation::Revoke {
                target_sdk_version: package.target_sdk_version(),
                requested: package.requests_permission(permission_name),
                caller_is_system: self.allowed_controller_app_id == 1000,
            },
        )
    }

    fn r#updateRolePermissionFlags(
        &self,
        user_id: i32,
        package_name: &str,
        permission_name: &str,
        flag_mask: i32,
        flag_values: i32,
    ) -> binder::Result<bool> {
        let _transaction = BinderTransactionContext::capture();
        self.enforce_controller()?;
        let user_id = parse_user_id(user_id)?;
        let Some(package) = self.role_package(user_id, package_name)? else {
            return Ok(false);
        };
        self.apply_role_operation(
            user_id,
            package_name,
            &package,
            permission_name,
            RolePermissionOperation::UpdateFlags {
                requested: package.requests_permission(permission_name),
                mask: u32::from_ne_bytes(flag_mask.to_ne_bytes()),
                values: u32::from_ne_bytes(flag_values.to_ne_bytes()),
            },
        )
    }

    fn r#setRoleSystemRestrictionExempt(
        &self,
        user_id: i32,
        package_name: &str,
        permission_name: &str,
        exempt: bool,
    ) -> binder::Result<bool> {
        let _transaction = BinderTransactionContext::capture();
        self.enforce_controller()?;
        let user_id = parse_user_id(user_id)?;
        let Some(package) = self.role_package(user_id, package_name)? else {
            return Ok(false);
        };
        self.apply_role_operation(
            user_id,
            package_name,
            &package,
            permission_name,
            RolePermissionOperation::SetSystemRestrictionExempt {
                target_sdk_version: package.target_sdk_version(),
                requested: package.requests_permission(permission_name),
                exempt,
            },
        )
    }
}

const APP_OP_MODE_ALLOWED: i32 = 0;
const APP_OP_MODE_IGNORED: i32 = 1;
const APP_OP_MODE_FOREGROUND: i32 = 4;
const RUNTIME_BACKUP_MUTABLE_FLAG_MASK: u32 = FLAG_PERMISSION_USER_SET
    | FLAG_PERMISSION_USER_FIXED
    | FLAG_PERMISSION_REVOKED_COMPAT
    | FLAG_PERMISSION_REVIEW_REQUIRED
    | FLAG_PERMISSION_AUTO_REVOKED;

#[derive(Clone)]
struct RuntimeBackupAppOp {
    op_name: String,
    raw_mode: i32,
}

#[derive(Clone)]
struct RuntimeBackupModel {
    order: usize,
    name: String,
    group_name: String,
    background: bool,
    initial_granted: bool,
    initial_flags: u32,
    granted: bool,
    flags: u32,
    instant_permission: bool,
    declares_background: bool,
    background_permission: Option<String>,
    foreground_permissions: Vec<String>,
    app_op: Option<RuntimeBackupAppOp>,
    app_op_allowed: bool,
}

impl RuntimeBackupModel {
    fn is_system_fixed(&self) -> bool {
        self.flags & FLAG_PERMISSION_SYSTEM_FIXED != 0
    }

    fn affects_app_op(&self) -> bool {
        self.app_op.is_some() || !self.foreground_permissions.is_empty()
    }

    fn granted_including_app_op(&self) -> bool {
        self.granted
            && (!self.affects_app_op() || self.app_op_allowed)
            && self.flags & FLAG_PERMISSION_REVIEW_REQUIRED == 0
    }
}

struct RuntimeBackupRestorePlan {
    permission_mutations: Vec<PermissionStateMutation>,
    app_op_mutations: Vec<AidlRuntimePermissionBackupAppOpMutation>,
    revoked: bool,
    granted_gid_permission: bool,
}

fn runtime_backup_models(
    store: &PermissionStore,
    snapshot: Vec<RuntimePermissionBackupPermissionState>,
    app_op_states: &[AidlRuntimePermissionBackupAppOpState],
) -> binder::Result<BTreeMap<String, RuntimeBackupModel>> {
    let mut models = BTreeMap::new();
    for (order, state) in snapshot.into_iter().enumerate() {
        let definition = store.registry().permission(state.name()).ok_or_else(|| {
            illegal_state(format!(
                "Permission definition disappeared for {}",
                state.name()
            ))
        })?;
        if models
            .insert(
                state.name().to_owned(),
                RuntimeBackupModel {
                    order,
                    name: state.name().to_owned(),
                    group_name: state.group_name().to_owned(),
                    background: state.is_background(),
                    initial_granted: state.is_granted(),
                    initial_flags: state.flags(),
                    granted: state.is_granted(),
                    flags: state.flags(),
                    instant_permission: definition.is_instant(),
                    declares_background: definition.background_permission().is_some(),
                    background_permission: None,
                    foreground_permissions: Vec::new(),
                    app_op: None,
                    app_op_allowed: false,
                },
            )
            .is_some()
        {
            return Err(illegal_state(
                "Permission backup snapshot contains duplicate names",
            ));
        }
    }

    let mut seen_app_op_permissions = BTreeSet::new();
    for state in app_op_states {
        if state.r#permissionName.is_empty()
            || state.r#opName.is_empty()
            || !seen_app_op_permissions.insert(state.r#permissionName.clone())
        {
            return Err(illegal_argument(
                "runtime-permission AppOps snapshot is malformed",
            ));
        }
        if state.r#appOpAllowed
            != matches!(
                state.r#rawMode,
                APP_OP_MODE_ALLOWED | APP_OP_MODE_FOREGROUND
            )
        {
            return Err(illegal_argument(format!(
                "AppOps allowed predicate does not match raw mode for {}",
                state.r#permissionName
            )));
        }
        if let Some(model) = models.get_mut(&state.r#permissionName) {
            model.app_op = Some(RuntimeBackupAppOp {
                op_name: state.r#opName.clone(),
                raw_mode: state.r#rawMode,
            });
            model.app_op_allowed = state.r#appOpAllowed;
        }
    }

    let relations = models
        .values()
        .filter_map(|model| {
            let background = store
                .registry()
                .permission(&model.name)
                .and_then(|definition| definition.background_permission())?;
            let background_model = models.get(background)?;
            (!model.background
                && background_model.background
                && background_model.group_name == model.group_name)
                .then(|| (model.name.clone(), background.to_owned()))
        })
        .collect::<Vec<_>>();
    for (foreground, background) in relations {
        models
            .get_mut(&foreground)
            .expect("relation foreground was collected from models")
            .background_permission = Some(background.clone());
        models
            .get_mut(&background)
            .expect("relation background was collected from models")
            .foreground_permissions
            .push(foreground);
    }

    let backgrounds = models
        .values()
        .filter(|model| model.background)
        .map(|model| model.name.clone())
        .collect::<Vec<_>>();
    for background in backgrounds {
        let allowed = models
            .get(&background)
            .expect("background was collected from models")
            .foreground_permissions
            .iter()
            .filter_map(|foreground| models.get(foreground))
            .filter_map(|foreground| foreground.app_op.as_ref())
            // `AppPermissionGroup` gives a linked background member background access only for
            // an exact MODE_ALLOWED foreground raw mode, not MODE_FOREGROUND.
            .any(|app_op| app_op.raw_mode == APP_OP_MODE_ALLOWED);
        models
            .get_mut(&background)
            .expect("background was collected from models")
            .app_op_allowed = allowed;
    }
    Ok(models)
}

fn plan_runtime_permission_backup_restore(
    store: &PermissionStore,
    target_sdk_version: i32,
    instant_app: bool,
    snapshot: Vec<RuntimePermissionBackupPermissionState>,
    staged: &[AidlRuntimePermissionBackupRestoreMutation],
    app_op_states: &[AidlRuntimePermissionBackupAppOpState],
) -> binder::Result<RuntimeBackupRestorePlan> {
    let mut models = runtime_backup_models(store, snapshot, app_op_states)?;
    let mut group_fixed = BTreeMap::<(String, bool), bool>::new();
    for model in models.values() {
        let fixed =
            model.flags & (FLAG_PERMISSION_POLICY_FIXED | FLAG_PERMISSION_SYSTEM_FIXED) != 0;
        group_fixed
            .entry((model.group_name.clone(), model.background))
            .and_modify(|value| *value |= fixed)
            .or_insert(fixed);
    }

    let mut seen = BTreeSet::new();
    let mut saw_background = false;
    for mutation in staged {
        if mutation.r#permissionName.is_empty()
            || mutation.r#groupName.is_empty()
            || !seen.insert(mutation.r#permissionName.clone())
        {
            return Err(illegal_argument(
                "runtime permission restore contains a duplicate or empty name",
            ));
        }
        if saw_background && !mutation.r#background {
            return Err(illegal_argument(
                "runtime permission restore must order foreground mutations before background mutations",
            ));
        }
        saw_background |= mutation.r#background;
        let model = models.get(&mutation.r#permissionName).ok_or_else(|| {
            illegal_state(format!(
                "runtime permission {} is no longer a visible BackupHelper permission",
                mutation.r#permissionName
            ))
        })?;
        if model.group_name != mutation.r#groupName || model.background != mutation.r#background {
            return Err(illegal_state(format!(
                "runtime permission {} changed group/background membership",
                mutation.r#permissionName
            )));
        }
        let expected_flags = mutation.r#expectedFlags as u32;
        if model.initial_granted != mutation.r#expectedGranted
            || model.initial_flags != expected_flags
        {
            return Err(illegal_state(format!(
                "runtime permission {} changed after PermissionController snapshot",
                mutation.r#permissionName
            )));
        }
    }

    for mutation in staged {
        let model = models
            .get_mut(&mutation.r#permissionName)
            .expect("validated staged permission is present");
        if mutation.r#wasReviewed {
            model.flags &= !FLAG_PERMISSION_REVIEW_REQUIRED;
        }
        let fixed = group_fixed
            .get(&(model.group_name.clone(), model.background))
            .copied()
            .unwrap_or(false);
        let can_restore = !fixed && model.initial_flags & FLAG_PERMISSION_USER_SET == 0;
        if can_restore {
            if target_sdk_version <= 22 {
                // Legacy applications keep the raw Permission grant; BackupHelper manipulates
                // the AppOp compatibility state and then restores only USER_SET.
                if model.initial_granted {
                    if mutation.r#granted {
                        model.flags &= !FLAG_PERMISSION_REVOKED_COMPAT;
                        model.flags &= !FLAG_PERMISSION_REVIEW_REQUIRED;
                        if model.affects_app_op() {
                            model.app_op_allowed = true;
                        }
                    } else {
                        model.flags |= FLAG_PERMISSION_REVOKED_COMPAT;
                        if model.affects_app_op() {
                            model.app_op_allowed = false;
                        }
                    }
                }
                set_flag(
                    &mut model.flags,
                    FLAG_PERMISSION_USER_SET,
                    mutation.r#userSet,
                );
            } else {
                // `Permission.isGrantingAllowed()` rejects a non-instant grant for an instant
                // application, but BackupHelper's subsequent `perm.setUserSet()` still runs.
                let applies_grant = !mutation.r#granted || !instant_app || model.instant_permission;
                if applies_grant {
                    model.granted = mutation.r#granted;
                    if model.affects_app_op() {
                        model.app_op_allowed = mutation.r#granted;
                    }
                    set_flag(
                        &mut model.flags,
                        FLAG_PERMISSION_USER_FIXED,
                        mutation.r#userFixed,
                    );
                    if mutation.r#granted {
                        model.flags &= !FLAG_PERMISSION_REVIEW_REQUIRED;
                    }
                }
                set_flag(
                    &mut model.flags,
                    FLAG_PERMISSION_USER_SET,
                    mutation.r#userSet,
                );
            }
        }
        // `AppPermissionGroup.persistChanges(..., affectedPermissions)` clears AUTO_REVOKED for
        // every affected record, including fixed and user-set records.
        model.flags &= !FLAG_PERMISSION_AUTO_REVOKED;
    }

    let mut group_granted = BTreeMap::<(String, bool), bool>::new();
    for model in models.values() {
        if model.granted_including_app_op() {
            // A foreground group's `areRuntimePermissionsGranted()` recursively includes its
            // background subgroup; the background group is checked independently below.
            group_granted
                .entry((model.group_name.clone(), false))
                .and_modify(|value| *value = true)
                .or_insert(true);
            if model.background {
                group_granted
                    .entry((model.group_name.clone(), true))
                    .and_modify(|value| *value = true)
                    .or_insert(true);
            }
        }
    }
    for name in &seen {
        let model = models
            .get_mut(name)
            .expect("affected permission was validated above");
        if group_granted
            .get(&(model.group_name.clone(), model.background))
            .copied()
            .unwrap_or(false)
        {
            model.flags &= !FLAG_PERMISSION_USER_FIXED;
        }
    }

    let mut permission_mutations = Vec::with_capacity(staged.len());
    let mut revoked = false;
    let mut granted_gid_permission = false;
    for mutation in staged {
        let model = models
            .get(&mutation.r#permissionName)
            .expect("validated staged permission is present");
        let flag_mask = (model.initial_flags ^ model.flags) & RUNTIME_BACKUP_MUTABLE_FLAG_MASK;
        permission_mutations.push(PermissionStateMutation::new(
            model.name.clone(),
            model.initial_granted,
            model.initial_flags,
            model.granted,
            model.initial_granted != model.granted,
            flag_mask,
            model.flags & flag_mask,
        ));
        revoked |= model.initial_granted && !model.granted;
        granted_gid_permission |= !model.initial_granted
            && model.granted
            && store
                .registry()
                .permission(&model.name)
                .map_or(false, |definition| definition.has_gids());
    }

    let mut ordered_models = models.values().cloned().collect::<Vec<_>>();
    ordered_models.sort_by_key(|model| model.order);
    let mut app_op_modes = BTreeMap::<String, (i32, i32)>::new();
    let mut app_op_order = Vec::new();
    for model in ordered_models {
        if model.background {
            continue;
        }
        let Some(app_op) = model.app_op.as_ref() else {
            continue;
        };
        let directly_affected = seen.contains(&model.name) && !model.is_system_fixed();
        let background_affected = model.background_permission.as_ref().map_or(false, |name| {
            models.get(name).map_or(false, |background| {
                seen.contains(name) && !background.is_system_fixed()
            })
        });
        if !directly_affected && !background_affected {
            continue;
        }
        let desired_mode = if !model.app_op_allowed {
            APP_OP_MODE_IGNORED
        } else if model.declares_background {
            if model.background_permission.as_ref().map_or(false, |name| {
                models
                    .get(name)
                    .map_or(false, |background| background.app_op_allowed)
            }) {
                APP_OP_MODE_ALLOWED
            } else {
                APP_OP_MODE_FOREGROUND
            }
        } else {
            APP_OP_MODE_ALLOWED
        };
        if app_op.raw_mode == desired_mode {
            continue;
        }
        match app_op_modes.get_mut(&app_op.op_name) {
            Some((expected, mode)) => {
                if *expected != app_op.raw_mode {
                    return Err(illegal_state(format!(
                        "AppOps returned inconsistent raw modes for {}",
                        app_op.op_name
                    )));
                }
                *mode = desired_mode;
            }
            None => {
                app_op_order.push(app_op.op_name.clone());
                app_op_modes.insert(app_op.op_name.clone(), (app_op.raw_mode, desired_mode));
            }
        }
    }
    let app_op_mutations = app_op_order
        .into_iter()
        .filter_map(|op_name| {
            app_op_modes
                .remove(&op_name)
                .map(
                    |(expected_raw_mode, mode)| AidlRuntimePermissionBackupAppOpMutation {
                        r#opName: op_name,
                        r#expectedRawMode: expected_raw_mode,
                        mode,
                    },
                )
        })
        .collect();
    Ok(RuntimeBackupRestorePlan {
        permission_mutations,
        app_op_mutations,
        revoked,
        granted_gid_permission,
    })
}

fn set_flag(flags: &mut u32, flag: u32, value: bool) {
    if value {
        *flags |= flag;
    } else {
        *flags &= !flag;
    }
}

fn parse_user_id(user_id: i32) -> binder::Result<u32> {
    u32::try_from(user_id).map_err(|_| illegal_argument("negative Android user ID"))
}

fn parse_uid(uid: i32) -> binder::Result<u32> {
    u32::try_from(uid).map_err(|_| illegal_argument("negative Android UID"))
}

fn parse_ids(user_id: i32, app_id: i32) -> binder::Result<(u32, u32)> {
    let user_id =
        u32::try_from(user_id).map_err(|_| illegal_argument("negative Android user ID"))?;
    let app_id = u32::try_from(app_id).map_err(|_| illegal_argument("negative Android appId"))?;
    if app_id >= PER_USER_RANGE {
        return Err(illegal_argument(format!(
            "Android appId {app_id} is outside the per-user range"
        )));
    }
    Ok((user_id, app_id))
}

fn compose_uid(user_id: u32, app_id: u32) -> binder::Result<u32> {
    user_id
        .checked_mul(PER_USER_RANGE)
        .and_then(|base| base.checked_add(app_id))
        .filter(|uid| *uid <= i32::MAX as u32)
        .ok_or_else(|| illegal_argument("Android user/appId pair exceeds the signed UID range"))
}

fn mutation_status(error: PermissionMutationError) -> Status {
    match error {
        PermissionMutationError::DuplicatePermission(_)
        | PermissionMutationError::UnknownRuntimePermission(_)
        | PermissionMutationError::InvalidFlagMask { .. } => illegal_argument(error.to_string()),
        PermissionMutationError::StaleState { .. }
        | PermissionMutationError::SystemFixedGrant(_) => illegal_state(error.to_string()),
    }
}

fn role_mutation_status(error: RolePermissionMutationError) -> Status {
    match error {
        RolePermissionMutationError::UnknownPermission(_)
        | RolePermissionMutationError::InvalidFlagMask { .. } => {
            illegal_argument(error.to_string())
        }
        RolePermissionMutationError::NonChangeablePermission(_)
        | RolePermissionMutationError::PermissionNotRequested(_)
        | RolePermissionMutationError::NonInstantPermission(_)
        | RolePermissionMutationError::SystemFixedRevoke(_) => {
            Status::new_exception_str(ExceptionCode::SECURITY, Some(error.to_string()))
        }
    }
}

fn illegal_argument(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT, Some(message.into()))
}

fn illegal_state(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(message.into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native_permission_state::state::{
        PermissionDefinition, PermissionGroupDefinition, PermissionType, SplitPermissionInfo,
        FLAG_PERMISSION_GRANTED_BY_ROLE, FLAG_PERMISSION_ONE_TIME,
        FLAG_PERMISSION_RESTRICTION_SYSTEM_EXEMPT, FLAG_PERMISSION_USER_SET,
        PERMISSION_INFO_FLAG_HARD_RESTRICTED, PROTECTION_DANGEROUS,
    };
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    const CAMERA: &str = "android.permission.CAMERA";
    const PACKAGE: &str = "com.example.camera";

    struct FakeRolePackages;

    impl RolePermissionPackageSource for FakeRolePackages {
        fn role_permission_package_snapshot(
            &self,
            user_id: u32,
            package_name: &str,
        ) -> Result<Option<RolePermissionPackageSnapshot>, String> {
            Ok((user_id == 0 && package_name == PACKAGE).then(|| {
                RolePermissionPackageSnapshot::new(10_123, 34, false, [CAMERA.to_owned()])
            }))
        }
    }

    struct RecordingScheduler {
        calls: AtomicUsize,
        reject: AtomicBool,
    }

    impl RuntimePermissionWriteScheduler for RecordingScheduler {
        fn schedule_write(&self, _user_id: u32) -> Result<(), String> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if self.reject.load(Ordering::SeqCst) {
                Err("queue closed".to_owned())
            } else {
                Ok(())
            }
        }
    }

    struct AcceptingEffects;

    impl PermissionControllerEffects for AcceptingEffects {
        fn ensure_runtime_permission_listener_identity(
            &self,
            _package_name: Option<&str>,
            _user_id: u32,
            _app_id: u32,
        ) -> Result<(), String> {
            Ok(())
        }

        fn permissions_changed(&self, _uid: u32) -> Result<(), String> {
            Ok(())
        }

        fn runtime_permission_state_changed(
            &self,
            _package_name: &str,
            _user_id: u32,
        ) -> Result<(), String> {
            Ok(())
        }

        fn kill_uid_for_permission_change(
            &self,
            _app_id: u32,
            _user_id: i32,
            _reason: &str,
        ) -> Result<(), String> {
            Ok(())
        }
    }

    fn service(
        scheduler: Arc<RecordingScheduler>,
    ) -> (
        NativePermissionControllerBackendService,
        Arc<RwLock<PermissionStore>>,
    ) {
        let mut registry = crate::native_permission_state::state::PermissionRegistry::default();
        registry.add_permission_group(PermissionGroupDefinition::new(
            "android.permission-group.CAMERA",
            "android",
        ));
        registry.add_permission(
            PermissionDefinition::new(
                CAMERA,
                "android",
                PermissionType::Manifest,
                PROTECTION_DANGEROUS,
                PERMISSION_INFO_FLAG_HARD_RESTRICTED,
                1000,
            )
            .with_group(Some("android.permission-group.CAMERA".to_owned())),
        );
        let mut store = PermissionStore::new(registry, BTreeMap::new(), Vec::new());
        store.set_split_permissions(vec![SplitPermissionInfo::new(
            "android.permission.OLD_CAMERA",
            vec![CAMERA.to_owned()],
            30,
        )]);
        store
            .user_state_mut(0)
            .uid_state_mut(10_123)
            .put_permission(
                CAMERA,
                true,
                FLAG_PERMISSION_ONE_TIME | FLAG_PERMISSION_USER_SET,
            );
        let store = Arc::new(RwLock::new(store));
        let calling_app_id = ThreadState::get_calling_uid() % PER_USER_RANGE;
        (
            NativePermissionControllerBackendService::with_scheduler(
                Arc::clone(&store),
                scheduler,
                Arc::new(FakeRolePackages),
                Arc::new(AcceptingEffects),
                calling_app_id,
            )
            .unwrap(),
            store,
        )
    }

    fn revoke_mutation(expected_flags: u32) -> AidlPermissionMutation {
        AidlPermissionMutation {
            r#name: CAMERA.to_owned(),
            r#expectedGranted: true,
            r#expectedFlags: expected_flags as i32,
            r#granted: false,
            r#writeGrant: true,
            r#flagMask: (FLAG_PERMISSION_ONE_TIME | FLAG_PERMISSION_USER_SET) as i32,
            r#flagValues: 0,
        }
    }

    #[test]
    fn typed_snapshot_and_accepted_batch_schedule_before_state_publication() {
        let scheduler = Arc::new(RecordingScheduler {
            calls: AtomicUsize::new(0),
            reject: AtomicBool::new(false),
        });
        let (service, store) = service(Arc::clone(&scheduler));
        let snapshot = service
            .r#getOneTimePermissionSnapshot(0, 10_123, PACKAGE, &[CAMERA.to_owned()])
            .unwrap();
        assert_eq!(snapshot.len(), 1);
        assert_eq!(snapshot[0].r#name, CAMERA);
        assert_eq!(
            snapshot[0].r#groupDeclaringPackage.as_deref(),
            Some("android")
        );
        assert!(snapshot[0].r#granted);

        let old_flags = FLAG_PERMISSION_ONE_TIME | FLAG_PERMISSION_USER_SET;
        assert!(service
            .r#applyOneTimePermissionBatch(0, 10_123, PACKAGE, &[revoke_mutation(old_flags)])
            .unwrap());
        assert_eq!(scheduler.calls.load(Ordering::SeqCst), 1);
        assert!(store
            .read()
            .unwrap()
            .user_state(0)
            .unwrap()
            .uid_state(10_123)
            .unwrap()
            .permission_state(CAMERA)
            .is_none());
    }

    #[test]
    fn stale_or_closed_persistence_rejection_never_partially_changes_state() {
        let scheduler = Arc::new(RecordingScheduler {
            calls: AtomicUsize::new(0),
            reject: AtomicBool::new(false),
        });
        let (service, store) = service(Arc::clone(&scheduler));
        assert_eq!(
            service
                .r#applyOneTimePermissionBatch(0, 10_123, PACKAGE, &[revoke_mutation(0)])
                .unwrap_err()
                .exception_code(),
            ExceptionCode::ILLEGAL_STATE
        );
        assert_eq!(scheduler.calls.load(Ordering::SeqCst), 0);

        scheduler.reject.store(true, Ordering::SeqCst);
        let old_flags = FLAG_PERMISSION_ONE_TIME | FLAG_PERMISSION_USER_SET;
        assert_eq!(
            service
                .r#applyOneTimePermissionBatch(0, 10_123, PACKAGE, &[revoke_mutation(old_flags)],)
                .unwrap_err()
                .exception_code(),
            ExceptionCode::ILLEGAL_STATE
        );
        let state = store
            .read()
            .unwrap()
            .user_state(0)
            .unwrap()
            .uid_state(10_123)
            .unwrap()
            .permission_state(CAMERA)
            .unwrap()
            .clone();
        assert!(state.is_granted());
        assert_eq!(state.flags(), old_flags);
    }

    #[test]
    fn role_operations_are_sequential_and_use_current_package_and_permission_state() {
        let scheduler = Arc::new(RecordingScheduler {
            calls: AtomicUsize::new(0),
            reject: AtomicBool::new(false),
        });
        let (service, store) = service(Arc::clone(&scheduler));

        let split = service.r#getRoleSplitPermissions().unwrap();
        assert_eq!(split.len(), 1);
        assert_eq!(split[0].r#splitPermission, "android.permission.OLD_CAMERA");
        assert_eq!(split[0].r#newPermissions, [CAMERA]);
        assert_eq!(split[0].r#targetSdk, 30);

        let snapshot = service
            .r#getRolePermissionSnapshot(0, PACKAGE, &[CAMERA.to_owned()])
            .unwrap();
        assert_eq!(snapshot.len(), 1);
        assert!(snapshot[0].r#granted);
        assert_eq!(
            snapshot[0].r#definitionFlags as u32,
            PERMISSION_INFO_FLAG_HARD_RESTRICTED
        );

        assert!(service.r#revokeRolePermission(0, PACKAGE, CAMERA).unwrap());
        assert!(!service.r#grantRolePermission(0, PACKAGE, CAMERA).unwrap());
        assert!(service
            .r#setRoleSystemRestrictionExempt(0, PACKAGE, CAMERA, true)
            .unwrap());
        assert!(service.r#grantRolePermission(0, PACKAGE, CAMERA).unwrap());
        assert!(service
            .r#updateRolePermissionFlags(
                0,
                PACKAGE,
                CAMERA,
                FLAG_PERMISSION_GRANTED_BY_ROLE as i32,
                FLAG_PERMISSION_GRANTED_BY_ROLE as i32,
            )
            .unwrap());
        assert_eq!(scheduler.calls.load(Ordering::SeqCst), 4);

        let state = store
            .read()
            .unwrap()
            .user_state(0)
            .unwrap()
            .uid_state(10_123)
            .unwrap()
            .permission_state(CAMERA)
            .unwrap()
            .clone();
        assert!(state.is_granted());
        assert_ne!(state.flags() & FLAG_PERMISSION_RESTRICTION_SYSTEM_EXEMPT, 0);
        assert_ne!(state.flags() & FLAG_PERMISSION_GRANTED_BY_ROLE, 0);

        assert_eq!(
            service
                .r#updateRolePermissionFlags(0, PACKAGE, CAMERA, i32::MIN, i32::MIN)
                .unwrap_err()
                .exception_code(),
            ExceptionCode::ILLEGAL_ARGUMENT
        );
        assert!(store
            .read()
            .unwrap()
            .user_state(0)
            .unwrap()
            .uid_state(10_123)
            .unwrap()
            .permission_state(CAMERA)
            .unwrap()
            .is_granted());
    }

    #[test]
    fn binder_facade_rejects_wrong_controller_app_id_and_invalid_ids() {
        let scheduler = Arc::new(RecordingScheduler {
            calls: AtomicUsize::new(0),
            reject: AtomicBool::new(false),
        });
        let (service, _) = service(Arc::clone(&scheduler));
        assert_eq!(
            service
                .r#getOneTimePermissionSnapshot(-1, 10_123, PACKAGE, &[])
                .unwrap_err()
                .exception_code(),
            ExceptionCode::ILLEGAL_ARGUMENT
        );

        let calling_app_id = ThreadState::get_calling_uid() % PER_USER_RANGE;
        let rejected = NativePermissionControllerBackendService::with_scheduler(
            Arc::new(RwLock::new(PermissionStore::default())),
            scheduler,
            Arc::new(FakeRolePackages),
            Arc::new(AcceptingEffects),
            (calling_app_id + 1) % PER_USER_RANGE,
        )
        .unwrap();
        assert_eq!(
            rejected
                .r#getOneTimePermissionSnapshot(0, 10_123, PACKAGE, &[])
                .unwrap_err()
                .exception_code(),
            ExceptionCode::SECURITY
        );
    }
}
