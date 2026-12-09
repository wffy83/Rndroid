// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Synchronous owner-specific Binder adapters for the Native PermissionController.
//!
//! These adapters only translate typed AIDL values at the owner boundary. Calls execute on the
//! current PermissionController Binder thread and create no Handler, Looper, executor, or thread.
//! Private Package/Permission/AppOps calls temporarily use the app process identity so an inbound
//! system_server callback is not delegated through endpoints restricted to PermissionController.

#[cfg(native_framework_libcore)]
use crate::native_binder_process_owner as native_binder_process;
#[cfg(native_services_image)]
use native_framework::native_binder_process;

#[cfg(native_services_image)]
use native_framework::native_appops_framework_client;
use super::{
    AppOpMutation, AppOpSnapshot, AppOpsOwnerClient, PackageOwnerClient,
    PackagePermissionSnapshot, PermissionMutation, PermissionOwnerClient, PermissionSnapshot,
    OneTimeSessionClient, OneTimeSessionConfigSource, OneTimeSessionParameters,
};
use super::runtime_backup::{
    RuntimePermissionBackupPackage, RuntimePermissionBackupPackageSource,
    RuntimePermissionBackupPermission, RuntimePermissionBackupPermissionSource,
    RuntimePermissionBackupSplit, RuntimePermissionRestoreMutation,
};
use super::service::{
    OneTimePermissionTimeoutDelivery, OneTimeSessionConfigReader, OneTimeTimeoutCaller,
    OneTimeTimeoutCallerAuthorizer,
};
use binder::{ParcelFileDescriptor, Strong};
use native_activity_manager_compat_aidl::aidl::android::app::IActivityManager::IActivityManager;
use native_appops_permission_controller_aidl::aidl::com::android::server::appop::nativeappops::OneTimeAppOpMutation::OneTimeAppOpMutation as AidlAppOpMutation;
use native_appops_permission_controller_aidl::aidl::com::android::server::appop::nativeappops::INativeAppOpsPermissionController::INativeAppOpsPermissionController;
use native_appops_permission_controller_aidl::aidl::com::android::server::appop::nativeappops::RuntimePermissionBackupAppOpMutation::RuntimePermissionBackupAppOpMutation as AidlAppOpsRuntimePermissionBackupAppOpMutation;
use native_binder_process::BinderCallingIdentity;
use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::INativePackagePermissionController::INativePackagePermissionController;
use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::RuntimePermissionBackupPackage::RuntimePermissionBackupPackage as AidlRuntimePermissionBackupPackage;
use native_permission_controller_backend_aidl::aidl::com::android::server::pm::nativepermission::INativePermissionControllerBackend::INativePermissionControllerBackend;
use native_permission_controller_backend_aidl::aidl::com::android::server::pm::nativepermission::INativePermissionManager::INativePermissionManager;
use native_permission_controller_backend_aidl::aidl::com::android::server::pm::nativepermission::OneTimePermissionMutation::OneTimePermissionMutation as AidlPermissionMutation;
use native_permission_controller_backend_aidl::aidl::com::android::server::pm::nativepermission::RuntimePermissionBackupAppOpState::RuntimePermissionBackupAppOpState as AidlPermissionRuntimePermissionBackupAppOpState;
use native_permission_controller_backend_aidl::aidl::com::android::server::pm::nativepermission::RuntimePermissionBackupPermissionState::RuntimePermissionBackupPermissionState as AidlRuntimePermissionBackupPermissionState;
use native_permission_controller_backend_aidl::aidl::com::android::server::pm::nativepermission::RuntimePermissionBackupRestoreMutation::RuntimePermissionBackupRestoreMutation as AidlRuntimePermissionBackupRestoreMutation;
use native_permission_controller_one_time_aidl::aidl::com::android::permissioncontroller::permission::nativeonetime::INativeOneTimePermissionController::INativeOneTimePermissionController;
use native_permission_controller_one_time_aidl::aidl::com::android::permissioncontroller::permission::nativeonetime::INativePermissionControllerPolicyCallback::INativePermissionControllerPolicyCallback;
use native_permission_controller_one_time_aidl::aidl::com::android::permissioncontroller::permission::nativeonetime::INativeRuntimePermissionBackupCallback::INativeRuntimePermissionBackupCallback;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

#[cfg(native_services_image)]
use native_framework::native_service_context_client;

/// The actual Service's attached base Context field. The image wrapper writes this field at
/// attachment; request delegates retain this same field, not another Context or manager cache.
pub type PermissionControllerBaseContext = Arc<Mutex<Option<native_service_context_client::ServiceContext>>>;

fn framework_app_op_snapshots(
    base: &PermissionControllerBaseContext,
    uid: u32,
    package_name: &str,
    permission_names: &[String],
) -> Result<Vec<AppOpSnapshot>, String> {
    let uid = binder_id(uid, "Android UID")?;
    let context = base.lock().map_err(|_| "Service Context field poisoned".to_owned())?
        .clone().ok_or_else(|| "Service base Context is not attached".to_owned())?;
    // No external call while holding the field lock. Context owns the original cached manager.
    let manager = context.app_ops().map_err(|error| error.to_string())?;
    let mut snapshots = Vec::new();
    for permission in permission_names {
        let Some((code, name)) = native_appops_framework_client::permission_to_op_entry(permission)
            .map_err(|error| binder_error("Framework permissionToOp", error))? else { continue; };
        let manager = manager.as_ref().ok_or_else(|| "AppOpsManager is null".to_owned())?;
        let mode = manager.unsafe_check_op_raw(code, uid, package_name)
            .map_err(|error| error.to_string())?;
        snapshots.push(AppOpSnapshot { permission_name: permission.clone(), op: name, mode });
    }
    Ok(snapshots)
}

const PERMISSION_GRANTED: i32 = 0;
const REVOKE_RUNTIME_PERMISSIONS: &str = "android.permission.REVOKE_RUNTIME_PERMISSIONS";
const PER_USER_RANGE: u32 = 100_000;
const APP_OP_MODE_ALLOWED: i32 = 0;
const APP_OP_MODE_FOREGROUND: i32 = 4;

/// Package-owner Binder client used by the one-time timeout executor.
pub struct NativePackageOwnerClient {
    service: Strong<dyn INativePackagePermissionController>,
}

impl NativePackageOwnerClient {
    /// Wraps an already-resolved Package owner Binder endpoint.
    pub fn new(service: Strong<dyn INativePackagePermissionController>) -> Self {
        Self { service }
    }
}

impl PackageOwnerClient for NativePackageOwnerClient {
    fn one_time_package_snapshot(
        &self,
        user_id: u32,
        package_name: &str,
    ) -> Result<Option<PackagePermissionSnapshot>, String> {
        let user_id = binder_id(user_id, "Android user ID")?;
        // This private endpoint authorizes the PermissionController appId. The public callback
        // arrived from system_server, so do not delegate that inbound identity to Package.
        let _identity = BinderCallingIdentity::clear();
        self.service
            .r#getOneTimePackageSnapshot(user_id, package_name)
            .map_err(|error| binder_error("Package snapshot", error))?
            .map(|snapshot| {
                let uid = u32::try_from(snapshot.r#uid).map_err(|_| {
                    format!(
                        "Package snapshot returned negative Android UID {}",
                        snapshot.r#uid
                    )
                })?;
                Ok(PackagePermissionSnapshot {
                    package_name: snapshot.r#packageName,
                    uid,
                    target_sdk_version: snapshot.r#targetSdkVersion,
                    requested_permissions: snapshot.r#requestedPermissions,
                })
            })
            .transpose()
    }
}

/// Permission-owner Binder client used by the one-time timeout executor.
pub struct NativePermissionOwnerClient {
    service: Strong<dyn INativePermissionControllerBackend>,
}

impl NativePermissionOwnerClient {
    /// Wraps an already-resolved Permission owner Binder endpoint.
    pub fn new(service: Strong<dyn INativePermissionControllerBackend>) -> Self {
        Self { service }
    }
}

impl PermissionOwnerClient for NativePermissionOwnerClient {
    fn one_time_permission_snapshot(
        &self,
        user_id: u32,
        app_id: u32,
        package_name: &str,
        permission_names: &[String],
    ) -> Result<Vec<PermissionSnapshot>, String> {
        let user_id = binder_id(user_id, "Android user ID")?;
        let app_id = binder_id(app_id, "Android appId")?;
        let _identity = BinderCallingIdentity::clear();
        self.service
            .r#getOneTimePermissionSnapshot(user_id, app_id, package_name, permission_names)
            .map_err(|error| binder_error("Permission snapshot", error))
            .map(|snapshots| {
                snapshots
                    .into_iter()
                    .map(|snapshot| PermissionSnapshot {
                        name: snapshot.r#name,
                        declaring_package: snapshot.r#declaringPackage,
                        group: snapshot.r#group,
                        group_declaring_package: snapshot.r#groupDeclaringPackage,
                        background_permission: snapshot.r#backgroundPermission,
                        protection_level: snapshot.r#protectionLevel as u32,
                        definition_flags: snapshot.r#definitionFlags as u32,
                        granted: snapshot.r#granted,
                        flags: snapshot.r#flags as u32,
                    })
                    .collect()
            })
    }

    fn apply_one_time_permission_batch(
        &self,
        user_id: u32,
        app_id: u32,
        package_name: &str,
        mutations: &[PermissionMutation],
    ) -> Result<bool, String> {
        let user_id = binder_id(user_id, "Android user ID")?;
        let app_id = binder_id(app_id, "Android appId")?;
        let mutations = mutations
            .iter()
            .map(|mutation| AidlPermissionMutation {
                r#name: mutation.permission_name.clone(),
                r#expectedGranted: mutation.expected_granted,
                r#expectedFlags: mutation.expected_flags as i32,
                r#granted: mutation.granted,
                r#writeGrant: mutation.write_grant,
                r#flagMask: mutation.flag_mask as i32,
                r#flagValues: mutation.flag_values as i32,
            })
            .collect::<Vec<_>>();
        let _identity = BinderCallingIdentity::clear();
        self.service
            .r#applyOneTimePermissionBatch(user_id, app_id, package_name, &mutations)
            .map_err(|error| binder_error("Permission mutation", error))
    }
}

/// AppOps-owner Binder client used by the one-time timeout executor.
pub struct NativeAppOpsOwnerClient {
    service: Strong<dyn INativeAppOpsPermissionController>,
    base_context: PermissionControllerBaseContext,
}

impl NativeAppOpsOwnerClient {
    /// Wraps an already-resolved AppOps owner Binder endpoint.
    pub fn new(service: Strong<dyn INativeAppOpsPermissionController>, base_context: PermissionControllerBaseContext) -> Self {
        Self { service, base_context }
    }
}

impl AppOpsOwnerClient for NativeAppOpsOwnerClient {
    fn one_time_app_op_snapshot(
        &self,
        uid: u32,
        package_name: &str,
        permission_names: &[String],
    ) -> Result<Vec<AppOpSnapshot>, String> {
        framework_app_op_snapshots(&self.base_context, uid, package_name, permission_names)
    }

    fn apply_one_time_app_op_batch(
        &self,
        uid: u32,
        package_name: &str,
        mutations: &[AppOpMutation],
    ) -> Result<(), String> {
        let uid = binder_id(uid, "Android UID")?;
        let mutations = mutations
            .iter()
            .map(|mutation| AidlAppOpMutation {
                r#opName: mutation.op.clone(),
                r#expectedMode: mutation.expected_mode,
                r#mode: mutation.mode,
            })
            .collect::<Vec<_>>();
        let _identity = BinderCallingIdentity::clear();
        self.service
            .r#applyOneTimeAppOpBatch(uid, package_name, &mutations)
            .map_err(|error| binder_error("AppOps mutation", error))
    }
}

/// Package-owner Binder adapter for API-34 runtime-permission backup and staged restore.
///
/// The returned values are one-operation projections only. Package remains the owner of the
/// installed-package order, per-user UID, signing lineage, and the fresh delayed-restore
/// requery; this adapter neither caches a generation nor reconstructs those facts.
pub struct NativeRuntimePermissionBackupPackageClient {
    service: Strong<dyn INativePackagePermissionController>,
}

impl NativeRuntimePermissionBackupPackageClient {
    /// Wraps the image's already-verified Package private Binder capability.
    pub fn new(service: Strong<dyn INativePackagePermissionController>) -> Self {
        Self { service }
    }
}

impl RuntimePermissionBackupPackageSource for NativeRuntimePermissionBackupPackageClient {
    fn installed_packages_for_runtime_permission_backup(
        &self,
        user_id: u32,
    ) -> Result<Vec<RuntimePermissionBackupPackage>, String> {
        let user_id_aidl = binder_id(user_id, "Android user ID")?;
        // These private endpoints authorize PermissionController's app identity. The public
        // service request may have arrived from a system_server caller, which must not be
        // delegated to Package.
        let _identity = BinderCallingIdentity::clear();
        let snapshot = self
            .service
            .r#getRuntimePermissionBackupInstalledPackages(user_id_aidl)
            .map_err(|error| binder_error("Package runtime-permission backup snapshot", error))?;
        validate_runtime_permission_backup_reply(
            "Package runtime-permission backup snapshot",
            user_id,
            snapshot.userId,
            snapshot.r#packageGeneration,
        )?;
        snapshot
            .packages
            .into_iter()
            .map(|package| runtime_permission_backup_package_from_aidl(package, user_id, None))
            .collect()
    }

    fn runtime_permission_backup_package(
        &self,
        user_id: u32,
        package_name: &str,
    ) -> Result<Option<RuntimePermissionBackupPackage>, String> {
        if package_name.is_empty() {
            return Err(
                "runtime-permission backup Package requery has an empty package name".to_owned(),
            );
        }
        let user_id_aidl = binder_id(user_id, "Android user ID")?;
        let _identity = BinderCallingIdentity::clear();
        let requery = self
            .service
            .r#getRuntimePermissionBackupPackage(user_id_aidl, package_name)
            .map_err(|error| binder_error("Package runtime-permission backup requery", error))?;
        validate_runtime_permission_backup_reply(
            "Package runtime-permission backup requery",
            user_id,
            requery.userId,
            requery.r#packageGeneration,
        )?;
        requery
            .packageInfo
            .map(|package| {
                runtime_permission_backup_package_from_aidl(package, user_id, Some(package_name))
            })
            .transpose()
    }
}

/// PermissionController's temporary AppOps fact for one mapped requested permission.
///
/// This is not state owned by PermissionController: it exists only while joining a single
/// synchronous BackupHelper operation and is immediately passed back to the authoritative
/// Permission/AppOps endpoints on restore.
#[derive(Clone)]
struct RuntimePermissionBackupAppOpFact {
    permission_name: String,
    op_name: String,
    raw_mode: i32,
    app_op_allowed: bool,
}

/// Combined Permission/AppOps Binder adapter for API-34 runtime-permission backup and restore.
///
/// Permission owns the visible runtime group snapshot, split rules, stale Permission commit,
/// persistence/listener/UID-kill order, and the resulting AppOps requests. AppOps owns mapping,
/// raw/effective-mode facts, package revalidation, persistence, watchers, and stale-mode batch
/// application. This client only joins the two source-required projections for the lifetime of
/// the call.
pub struct NativeRuntimePermissionBackupPermissionClient {
    permission_service: Strong<dyn INativePermissionControllerBackend>,
    app_ops_service: Strong<dyn INativeAppOpsPermissionController>,
    base_context: PermissionControllerBaseContext,
}

impl NativeRuntimePermissionBackupPermissionClient {
    /// Wraps the image's already-verified Permission and AppOps private Binder capabilities.
    pub fn new(
        permission_service: Strong<dyn INativePermissionControllerBackend>,
        app_ops_service: Strong<dyn INativeAppOpsPermissionController>,
        base_context: PermissionControllerBaseContext,
    ) -> Self {
        Self {
            permission_service,
            app_ops_service,
            base_context,
        }
    }

    fn app_op_snapshot(
        &self,
        package: &RuntimePermissionBackupPackage,
    ) -> Result<Vec<RuntimePermissionBackupAppOpFact>, String> {
        framework_app_op_snapshots(&self.base_context, package.uid, &package.package_name,
            &package.requested_permissions).map(|states| states.into_iter().map(|state| {
                RuntimePermissionBackupAppOpFact {
                    permission_name: state.permission_name,
                    op_name: state.op,
                    raw_mode: state.mode,
                    app_op_allowed: matches!(state.mode, APP_OP_MODE_ALLOWED | APP_OP_MODE_FOREGROUND),
                }
            }).collect())
    }
}

impl RuntimePermissionBackupPermissionSource for NativeRuntimePermissionBackupPermissionClient {
    fn runtime_permission_backup_splits(
        &self,
    ) -> Result<Vec<RuntimePermissionBackupSplit>, String> {
        let _identity = BinderCallingIdentity::clear();
        self.permission_service
            .r#getRuntimePermissionBackupSplitPermissions()
            .map_err(|error| binder_error("Permission runtime-permission split rules", error))
            .map(|splits| {
                splits
                    .into_iter()
                    .map(|split| RuntimePermissionBackupSplit {
                        split_permission: split.r#splitPermission,
                        target_sdk: split.r#targetSdk,
                        new_permissions: split.r#newPermissions,
                    })
                    .collect()
            })
    }

    fn runtime_permission_backup_snapshot(
        &self,
        user_id: u32,
        package: &RuntimePermissionBackupPackage,
    ) -> Result<Vec<RuntimePermissionBackupPermission>, String> {
        let user_id = runtime_permission_backup_user_id(user_id, package)?;
        let uid = runtime_permission_backup_uid(package)?;
        let _identity = BinderCallingIdentity::clear();
        let permission_states = self
            .permission_service
            .r#getRuntimePermissionBackupPermissionSnapshot(
                user_id,
                uid,
                &package.package_name,
                &package.requested_permissions,
            )
            .map_err(|error| {
                binder_error("Permission runtime-permission backup snapshot", error)
            })?;
        drop(_identity);
        let app_op_states = self.app_op_snapshot(package)?;
        join_runtime_permission_backup_snapshots(package, permission_states, app_op_states)
    }

    fn apply_runtime_permission_restore(
        &self,
        user_id: u32,
        package: &RuntimePermissionBackupPackage,
        mutations: &[RuntimePermissionRestoreMutation],
    ) -> Result<(), String> {
        let user_id = runtime_permission_backup_user_id(user_id, package)?;
        let uid = runtime_permission_backup_uid(package)?;

        // The backup snapshot that produced `mutations` is deliberately not retained as an
        // AppOps precondition. AppPermissionGroup reads the raw mode while persisting; do the
        // same immediately before Permission plans the commit, then let AppOps reject a later
        // stale raw mode atomically.
        let app_op_states = self.app_op_snapshot(package)?;
        let app_op_states = app_op_states
            .into_iter()
            .map(|state| AidlPermissionRuntimePermissionBackupAppOpState {
                r#permissionName: state.permission_name,
                r#opName: state.op_name,
                r#rawMode: state.raw_mode,
                r#appOpAllowed: state.app_op_allowed,
            })
            .collect::<Vec<_>>();
        let mutations = mutations
            .iter()
            .map(|mutation| AidlRuntimePermissionBackupRestoreMutation {
                r#permissionName: mutation.permission_name.clone(),
                r#groupName: mutation.group_name.clone(),
                r#background: mutation.background,
                r#expectedGranted: mutation.expected_granted,
                r#expectedFlags: mutation.expected_flags as i32,
                r#granted: mutation.granted,
                r#userSet: mutation.user_set,
                r#userFixed: mutation.user_fixed,
                r#wasReviewed: mutation.clear_review_required,
            })
            .collect::<Vec<_>>();
        let _identity = BinderCallingIdentity::clear();
        let app_op_requests = self
            .permission_service
            .r#applyRuntimePermissionBackupRestore(
                user_id,
                uid,
                &package.package_name,
                &package.requested_permissions,
                &mutations,
                &app_op_states,
            )
            .map_err(|error| binder_error("Permission runtime-permission restore", error))?;
        let mut seen_ops = BTreeSet::new();
        let app_op_requests = app_op_requests
            .into_iter()
            .map(|request| {
                if request.r#opName.is_empty() || !seen_ops.insert(request.r#opName.clone()) {
                    return Err(
                        "Permission returned a duplicate or empty runtime-permission AppOps request"
                            .to_owned(),
                    );
                }
                Ok(AidlAppOpsRuntimePermissionBackupAppOpMutation {
                    r#opName: request.r#opName,
                    r#expectedRawMode: request.r#expectedRawMode,
                    r#mode: request.r#mode,
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        if app_op_requests.is_empty() {
            return Ok(());
        }
        // Preserve Permission's returned vector order verbatim. The AppOps owner performs the
        // all-or-nothing raw-mode comparison, delayed persistence, watcher delivery, and state
        // publication after Permission's own persistence/listener/UID-kill sequence.
        self.app_ops_service
            .r#applyRuntimePermissionBackupAppOpBatch(uid, &package.package_name, &app_op_requests)
            .map_err(|error| binder_error("AppOps runtime-permission restore", error))
    }
}

fn validate_runtime_permission_backup_reply(
    operation: &str,
    expected_user_id: u32,
    returned_user_id: i32,
    generation: i64,
) -> Result<(), String> {
    let returned_user_id = u32::try_from(returned_user_id).map_err(|_| {
        format!("{operation} returned a negative Android user ID {returned_user_id}")
    })?;
    if returned_user_id != expected_user_id {
        return Err(format!(
            "{operation} returned Android user {returned_user_id}, not requested user {expected_user_id}"
        ));
    }
    if generation <= 0 {
        return Err(format!("{operation} returned no live Package generation"));
    }
    Ok(())
}

fn runtime_permission_backup_package_from_aidl(
    package: AidlRuntimePermissionBackupPackage,
    user_id: u32,
    expected_package_name: Option<&str>,
) -> Result<RuntimePermissionBackupPackage, String> {
    let uid = u32::try_from(package.r#uid).map_err(|_| {
        format!(
            "Package runtime-permission backup returned negative Android UID {}",
            package.r#uid
        )
    })?;
    if package.r#packageName.is_empty() {
        return Err("Package runtime-permission backup returned an empty package name".to_owned());
    }
    if uid / PER_USER_RANGE != user_id {
        return Err(format!(
            "Package runtime-permission backup returned UID {uid} outside Android user {user_id}"
        ));
    }
    if let Some(expected_package_name) = expected_package_name {
        if package.r#packageName != expected_package_name {
            return Err(format!(
                "Package runtime-permission backup requery returned {}, not requested package {expected_package_name}",
                package.r#packageName
            ));
        }
    }
    if package.r#requestedPermissions.iter().any(String::is_empty) {
        return Err(format!(
            "Package runtime-permission backup returned an empty requested permission for {}",
            package.r#packageName
        ));
    }
    let current_certificate_digests = package
        .r#currentCertificateDigests
        .into_iter()
        .map(|digest| digest.sha256)
        .collect::<Vec<Vec<u8>>>();
    let past_certificate_digests = package
        .r#pastCertificateDigests
        .into_iter()
        .map(|digest| digest.sha256)
        .collect::<Vec<Vec<u8>>>();
    // PackageInfoUtils returns a non-null SigningInfo for GET_SIGNING_CERTIFICATES only when
    // Package has signing details to report. The private endpoint intentionally carries those
    // exact current/history digest rows instead of an independently inferred boolean.
    let signing_info_present =
        !current_certificate_digests.is_empty() || !past_certificate_digests.is_empty();
    Ok(RuntimePermissionBackupPackage {
        package_name: package.r#packageName,
        uid,
        target_sdk_version: package.r#targetSdkVersion,
        system: package.system,
        signing_info_present,
        requested_permissions: package.r#requestedPermissions,
        current_certificate_digests,
        past_certificate_digests,
    })
}

fn runtime_permission_backup_user_id(
    user_id: u32,
    package: &RuntimePermissionBackupPackage,
) -> Result<i32, String> {
    if package.uid / PER_USER_RANGE != user_id {
        return Err(format!(
            "runtime-permission backup package {} UID {} does not belong to Android user {user_id}",
            package.package_name, package.uid
        ));
    }
    binder_id(user_id, "Android user ID")
}

fn runtime_permission_backup_uid(package: &RuntimePermissionBackupPackage) -> Result<i32, String> {
    binder_id(package.uid, "Android UID")
}

fn join_runtime_permission_backup_snapshots(
    package: &RuntimePermissionBackupPackage,
    permission_states: Vec<AidlRuntimePermissionBackupPermissionState>,
    app_op_states: Vec<RuntimePermissionBackupAppOpFact>,
) -> Result<Vec<RuntimePermissionBackupPermission>, String> {
    let requested = package
        .requested_permissions
        .iter()
        .collect::<BTreeSet<_>>();
    let mut app_ops_by_permission = BTreeMap::new();
    for state in app_op_states {
        if app_ops_by_permission
            .insert(state.permission_name.clone(), state)
            .is_some()
        {
            return Err("AppOps returned duplicate runtime-permission backup facts".to_owned());
        }
    }

    let mut seen_permissions = BTreeSet::new();
    for state in &permission_states {
        if state.r#permissionName.is_empty()
            || state.r#groupName.is_empty()
            || !requested.contains(&state.r#permissionName)
            || !seen_permissions.insert(state.r#permissionName.clone())
        {
            return Err(format!(
                "Permission returned a duplicate, empty, or unrequested runtime-permission backup state for {}",
                package.package_name
            ));
        }
    }

    let mut foreground_app_ops_by_group =
        BTreeMap::<String, Vec<RuntimePermissionBackupAppOpFact>>::new();
    for state in &permission_states {
        if !state.r#background {
            if let Some(app_op) = app_ops_by_permission.get(&state.r#permissionName) {
                foreground_app_ops_by_group
                    .entry(state.r#groupName.clone())
                    .or_default()
                    .push(app_op.clone());
            }
        }
    }

    permission_states
        .into_iter()
        .map(|state| {
            let direct_app_op = app_ops_by_permission.get(&state.r#permissionName).cloned();
            if state.r#background {
                // Permission.affectsAppOp() is true for every linked background member. During
                // AppPermissionGroup construction its effective allowed predicate is its direct
                // mapping (if any) OR an associated foreground raw MODE_ALLOWED mapping.
                let foreground_app_ops = foreground_app_ops_by_group
                    .get(&state.r#groupName)
                    .map(Vec::as_slice)
                    .unwrap_or_default();
                if direct_app_op.is_none() && foreground_app_ops.is_empty() {
                    return Err(format!(
                        "Permission background state {} has no AppOps fact for its foreground group {}",
                        state.r#permissionName, state.r#groupName
                    ));
                }
                let app_op_allowed = direct_app_op
                    .as_ref()
                    .map(|app_op| app_op.app_op_allowed)
                    .unwrap_or(false)
                    || foreground_app_ops
                        .iter()
                        .any(|app_op| app_op.raw_mode == APP_OP_MODE_ALLOWED);
                Ok(RuntimePermissionBackupPermission {
                    permission_name: state.r#permissionName,
                    group_name: state.r#groupName,
                    background: true,
                    granted: state.r#granted,
                    flags: state.r#flags as u32,
                    affects_app_op: true,
                    app_op_allowed,
                })
            } else if let Some(app_op) = direct_app_op {
                Ok(RuntimePermissionBackupPermission {
                    permission_name: state.r#permissionName,
                    group_name: state.r#groupName,
                    background: false,
                    granted: state.r#granted,
                    flags: state.r#flags as u32,
                    affects_app_op: true,
                    app_op_allowed: app_op.app_op_allowed,
                })
            } else {
                Ok(RuntimePermissionBackupPermission {
                    permission_name: state.r#permissionName,
                    group_name: state.r#groupName,
                    background: false,
                    granted: state.r#granted,
                    flags: state.r#flags as u32,
                    affects_app_op: false,
                    app_op_allowed: false,
                })
            }
        })
        .collect()
}

/// PermissionManager Binder client for the start/stop side of one-time group persistence.
pub struct NativeOneTimeSessionClient {
    service: Strong<dyn INativePermissionManager>,
}

impl NativeOneTimeSessionClient {
    /// Wraps Permission's existing `permissionmgr` Binder endpoint.
    pub fn new(service: Strong<dyn INativePermissionManager>) -> Self {
        Self { service }
    }
}

impl OneTimeSessionClient for NativeOneTimeSessionClient {
    fn start_session(
        &self,
        user_id: u32,
        package_name: &str,
        parameters: OneTimeSessionParameters,
    ) -> Result<(), String> {
        let user_id = binder_id(user_id, "Android user ID")?;
        // The AppPermissionGroup caller owns the single read-and-start identity scope.
        self.service
            .r#startOneTimePermissionSession(
                package_name,
                user_id,
                parameters.timeout_millis,
                parameters.killed_delay_millis,
            )
            .map_err(|error| binder_error("start one-time session", error))
    }

    fn stop_session(&self, user_id: u32, package_name: &str) -> Result<(), String> {
        let user_id = binder_id(user_id, "Android user ID")?;
        self.service
            .r#stopOneTimePermissionSession(package_name, user_id)
            .map_err(|error| binder_error("stop one-time session", error))
    }
}

/// Adapter to the PermissionController-owned Utils DeviceConfig reader.
pub struct NativeOneTimeSessionConfigSource {
    reader: Arc<dyn OneTimeSessionConfigReader>,
}

impl NativeOneTimeSessionConfigSource {
    /// Requires the concrete permissions-namespace DeviceConfig reader at composition time.
    pub fn new(reader: Arc<dyn OneTimeSessionConfigReader>) -> Self {
        Self { reader }
    }
}

impl OneTimeSessionConfigSource for NativeOneTimeSessionConfigSource {
    fn session_parameters(&self) -> Result<OneTimeSessionParameters, String> {
        // The AppPermissionGroup caller owns clearance across this read and session start.
        self.reader.read_session_parameters()
    }
}

/// ActivityManager/Permission check of the incoming `IPermissionController`-equivalent caller.
pub struct NativeOneTimeTimeoutCallerAuthorizer {
    service: Strong<dyn IActivityManager>,
}

impl NativeOneTimeTimeoutCallerAuthorizer {
    /// Wraps ActivityManager's existing PID/UID authorization path; no allowlist is retained.
    pub fn new(service: Strong<dyn IActivityManager>) -> Self {
        Self { service }
    }
}

impl OneTimeTimeoutCallerAuthorizer for NativeOneTimeTimeoutCallerAuthorizer {
    fn may_notify_one_time_timeout(&self, caller: OneTimeTimeoutCaller) -> Result<bool, String> {
        let uid = binder_id(caller.uid, "calling Android UID")?;
        self.service
            .r#checkPermission(Some(REVOKE_RUNTIME_PERMISSIONS), caller.pid, uid)
            .map_err(|error| binder_error("one-time timeout caller authorization", error))
            .map(|result| result == PERMISSION_GRANTED)
    }
}

/// Typed client for the API-34 runtime-permission portion of the PermissionController endpoint.
///
/// The component itself is bound as the manager's service user. Every runtime-permission method
/// carries the independently selected target user, exactly as `IPermissionController` does. This
/// adapter deliberately does not clear Binder identity: Java's manager sends these operations
/// under its current system-server context, while only the delayed-restore completion callback
/// clears identity at its executor boundary.
pub struct NativeRuntimePermissionControllerClient {
    service: Strong<dyn INativeOneTimePermissionController>,
}

impl NativeRuntimePermissionControllerClient {
    /// Wraps the resolved PermissionController component endpoint.
    pub fn new(service: Strong<dyn INativeOneTimePermissionController>) -> Self {
        Self { service }
    }

    /// Sends the remote write end for `getRuntimePermissionBackup`.
    pub fn get_runtime_permission_backup(
        &self,
        user_id: u32,
        pipe: &ParcelFileDescriptor,
    ) -> Result<(), String> {
        self.service
            .r#getRuntimePermissionBackup(binder_id(user_id, "Android user ID")?, pipe)
            .map_err(|error| binder_error("PermissionController runtime-permission backup", error))
    }

    /// Sends the remote read end for `stageAndApplyRuntimePermissionsBackup`.
    pub fn stage_and_apply_runtime_permissions_backup(
        &self,
        user_id: u32,
        pipe: &ParcelFileDescriptor,
    ) -> Result<(), String> {
        self.service
            .r#stageAndApplyRuntimePermissionsBackup(binder_id(user_id, "Android user ID")?, pipe)
            .map_err(|error| {
                binder_error(
                    "PermissionController staged runtime-permission restore",
                    error,
                )
            })
    }

    /// Sends the typed one-shot completion Binder for delayed staged restore.
    pub fn apply_staged_runtime_permission_backup(
        &self,
        package_name: &str,
        user_id: u32,
        callback: &Strong<dyn INativeRuntimePermissionBackupCallback>,
    ) -> Result<(), String> {
        self.service
            .r#applyStagedRuntimePermissionBackup(
                package_name,
                binder_id(user_id, "Android user ID")?,
                callback,
            )
            .map_err(|error| {
                binder_error(
                    "PermissionController apply staged runtime-permission restore",
                    error,
                )
            })
    }

    /// Starts the app-owned default-permission grant/upgrade and transfers one callback.
    pub fn grant_or_upgrade_default_runtime_permissions(
        &self,
        callback: &Strong<dyn INativePermissionControllerPolicyCallback>,
    ) -> Result<(), String> {
        self.service
            .r#grantOrUpgradeDefaultRuntimePermissions(callback)
            .map_err(|error| {
                binder_error(
                    "PermissionController default runtime-permission grant/upgrade",
                    error,
                )
            })
    }

    /// Starts the app-owned user-sensitive flag update for the component's Android user.
    pub fn update_user_sensitive_for_app(
        &self,
        uid: i32,
        callback: &Strong<dyn INativePermissionControllerPolicyCallback>,
    ) -> Result<(), String> {
        self.service
            .r#updateUserSensitiveForApp(uid, callback)
            .map_err(|error| {
                binder_error(
                    "PermissionController user-sensitive permission flag update",
                    error,
                )
            })
    }
}

/// User-scoped Binder client corresponding to the Native PermissionController timeout endpoint.
pub struct NativeOneTimePermissionControllerClient {
    service: Strong<dyn INativeOneTimePermissionController>,
}

impl NativeOneTimePermissionControllerClient {
    /// Wraps the component Binder already resolved for one Android user.
    pub fn new(service: Strong<dyn INativeOneTimePermissionController>) -> Self {
        Self { service }
    }

    /// Sends the package-only callback defined by `IPermissionController` and this owner AIDL.
    pub fn notify_one_time_permission_session_timeout(
        &self,
        package_name: &str,
    ) -> Result<(), String> {
        self.service
            .r#notifyOneTimePermissionSessionTimeout(package_name)
            .map_err(|error| binder_error("PermissionController one-time timeout", error))
    }
}

/// In-process adapter for a single user-specific PermissionController component binding.
///
/// The stored `Strong` is released with this value; it does not cache a cross-user service or
/// reconnect after binder death. The host must resolve a fresh user binding for a later session.
pub struct UserScopedOneTimePermissionControllerClient {
    user_id: u32,
    client: NativeOneTimePermissionControllerClient,
}

impl UserScopedOneTimePermissionControllerClient {
    /// Retains the endpoint resolved for exactly `user_id` by the component host.
    pub fn new(user_id: u32, service: Strong<dyn INativeOneTimePermissionController>) -> Self {
        Self {
            user_id,
            client: NativeOneTimePermissionControllerClient::new(service),
        }
    }
}

impl OneTimePermissionTimeoutDelivery for UserScopedOneTimePermissionControllerClient {
    fn notify_one_time_permission_session_timeout(
        &self,
        user_id: u32,
        package_name: &str,
    ) -> Result<(), String> {
        if user_id != self.user_id {
            return Err(format!(
                "PermissionController endpoint is bound for user {}, not user {user_id}",
                self.user_id
            ));
        }
        self.client
            .notify_one_time_permission_session_timeout(package_name)
    }
}

fn binder_id(value: u32, label: &str) -> Result<i32, String> {
    i32::try_from(value).map_err(|_| format!("{label} {value} does not fit the AIDL int range"))
}

fn binder_error(operation: &str, error: binder::Status) -> String {
    format!("{operation} Binder call failed: {error:?}")
}

#[cfg(test)]
mod tests {

    use super::*;
    use super::super::ONE_TIME_PERMISSION_REVOKED_REASON;
    use binder::{BinderFeatures, Interface};
    use native_appops_permission_controller_aidl::aidl::com::android::server::appop::nativeappops::INativeAppOpsPermissionController::BnNativeAppOpsPermissionController;
    use native_appops_permission_controller_aidl::aidl::com::android::server::appop::nativeappops::RoleAppOpState::RoleAppOpState as AidlRoleAppOpState;
    use native_appops_permission_controller_aidl::aidl::com::android::server::appop::nativeappops::RuntimePermissionBackupAppOpMutation::RuntimePermissionBackupAppOpMutation as AidlAppOpsRuntimePermissionBackupAppOpMutation;
    use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::INativePackagePermissionController::BnNativePackagePermissionController;
    use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::OneTimePackageSnapshot::OneTimePackageSnapshot as AidlPackageSnapshot;
    use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::RoleComponentQuery::RoleComponentQuery as AidlRoleComponentQuery;
    use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::RoleComponentSnapshot::RoleComponentSnapshot as AidlRoleComponentSnapshot;
    use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::RolePackageSnapshot::RolePackageSnapshot as AidlRolePackageSnapshot;
    use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::RuntimePermissionBackupRequery::RuntimePermissionBackupRequery as AidlRuntimePermissionBackupRequery;
    use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::RuntimePermissionBackupSnapshot::RuntimePermissionBackupSnapshot as AidlRuntimePermissionBackupSnapshot;
    use native_permission_controller_backend_aidl::aidl::com::android::server::pm::nativepermission::INativePermissionControllerBackend::BnNativePermissionControllerBackend;
    use native_permission_controller_backend_aidl::aidl::com::android::server::pm::nativepermission::OneTimePermissionState::OneTimePermissionState as AidlPermissionState;
    use native_permission_controller_backend_aidl::aidl::com::android::server::pm::nativepermission::RolePermissionState::RolePermissionState as AidlRolePermissionState;
    use native_permission_controller_backend_aidl::aidl::com::android::server::pm::nativepermission::RolePermissionRelation::RolePermissionRelation as AidlRolePermissionRelation;
    use native_permission_controller_backend_aidl::aidl::com::android::server::pm::nativepermission::RoleSplitPermission::RoleSplitPermission as AidlRoleSplitPermission;
    use native_permission_controller_backend_aidl::aidl::com::android::server::pm::nativepermission::RuntimePermissionBackupAppOpMutation::RuntimePermissionBackupAppOpMutation as AidlPermissionRuntimePermissionBackupAppOpMutation;
    use native_permission_controller_backend_aidl::aidl::com::android::server::pm::nativepermission::RuntimePermissionBackupAppOpState::RuntimePermissionBackupAppOpState as AidlPermissionRuntimePermissionBackupAppOpState;
    use native_permission_controller_backend_aidl::aidl::com::android::server::pm::nativepermission::RuntimePermissionBackupPermissionState::RuntimePermissionBackupPermissionState as AidlRuntimePermissionBackupPermissionState;
    use native_permission_controller_backend_aidl::aidl::com::android::server::pm::nativepermission::RuntimePermissionBackupRestoreMutation::RuntimePermissionBackupRestoreMutation as AidlRuntimePermissionBackupRestoreMutation;
    use std::sync::{Arc, Mutex};

    struct FakePackageService;

    impl Interface for FakePackageService {}

    impl INativePackagePermissionController for FakePackageService {
        fn r#getOneTimePackageSnapshot(
            &self,
            user_id: i32,
            package_name: &str,
        ) -> binder::Result<Option<AidlPackageSnapshot>> {
            assert_eq!(user_id, 12);
            Ok(Some(AidlPackageSnapshot {
                r#packageName: package_name.to_owned(),
                r#uid: 1_210_123,
                r#targetSdkVersion: 34,
                r#requestedPermissions: vec![
                    "android.permission.CAMERA".to_owned(),
                    "android.permission.RECORD_AUDIO".to_owned(),
                ],
            }))
        }

        fn r#getRolePackageSnapshot(
            &self,
            _user_id: i32,
            _package_name: &str,
        ) -> binder::Result<Option<AidlRolePackageSnapshot>> {
            Ok(None)
        }

        fn r#queryRoleComponents(
            &self,
            _query: &AidlRoleComponentQuery,
        ) -> binder::Result<Vec<AidlRoleComponentSnapshot>> {
            Ok(Vec::new())
        }

        fn r#getRuntimePermissionBackupInstalledPackages(
            &self,
            user_id: i32,
        ) -> binder::Result<AidlRuntimePermissionBackupSnapshot> {
            Ok(AidlRuntimePermissionBackupSnapshot {
                r#packageGeneration: 1,
                userId: user_id,
                packages: Vec::new(),
            })
        }

        fn r#getRuntimePermissionBackupPackage(
            &self,
            user_id: i32,
            _package_name: &str,
        ) -> binder::Result<AidlRuntimePermissionBackupRequery> {
            Ok(AidlRuntimePermissionBackupRequery {
                r#packageGeneration: 1,
                userId: user_id,
                packageInfo: None,
            })
        }
    }

    #[test]
    fn package_client_maps_the_typed_owner_snapshot() {
        let service = BnNativePackagePermissionController::new_binder(
            FakePackageService,
            BinderFeatures::default(),
        );
        let snapshot = NativePackageOwnerClient::new(service)
            .one_time_package_snapshot(12, "com.example.app")
            .unwrap()
            .unwrap();
        assert_eq!(snapshot.package_name, "com.example.app");
        assert_eq!(snapshot.uid, 1_210_123);
        assert_eq!(snapshot.target_sdk_version, 34);
        assert_eq!(
            snapshot.requested_permissions,
            [
                "android.permission.CAMERA",
                "android.permission.RECORD_AUDIO"
            ]
        );
    }

    #[derive(Default)]
    struct PermissionCalls {
        snapshot: Option<(i32, i32, String, Vec<String>)>,
        mutation: Option<(
            i32,
            i32,
            String,
            Vec<(String, bool, i32, bool, bool, i32, i32)>,
        )>,
    }

    struct FakePermissionService {
        calls: Arc<Mutex<PermissionCalls>>,
    }

    impl Interface for FakePermissionService {}

    impl INativePermissionControllerBackend for FakePermissionService {
        fn r#getOneTimePermissionSnapshot(
            &self,
            user_id: i32,
            app_id: i32,
            package_name: &str,
            permission_names: &[String],
        ) -> binder::Result<Vec<AidlPermissionState>> {
            self.calls.lock().unwrap().snapshot = Some((
                user_id,
                app_id,
                package_name.to_owned(),
                permission_names.to_vec(),
            ));
            Ok(vec![AidlPermissionState {
                r#name: "android.permission.CAMERA".to_owned(),
                r#declaringPackage: "android".to_owned(),
                r#group: Some("android.permission-group.CAMERA".to_owned()),
                r#groupDeclaringPackage: Some("android".to_owned()),
                r#backgroundPermission: Some("android.permission.BACKGROUND_CAMERA".to_owned()),
                r#protectionLevel: 0x8000_0001_u32 as i32,
                r#definitionFlags: 0x8000_0002_u32 as i32,
                r#granted: true,
                r#flags: 0x8001_0001_u32 as i32,
            }])
        }

        fn r#applyOneTimePermissionBatch(
            &self,
            user_id: i32,
            app_id: i32,
            package_name: &str,
            mutations: &[AidlPermissionMutation],
        ) -> binder::Result<bool> {
            self.calls.lock().unwrap().mutation = Some((
                user_id,
                app_id,
                package_name.to_owned(),
                mutations
                    .iter()
                    .map(|mutation| {
                        (
                            mutation.r#name.clone(),
                            mutation.r#expectedGranted,
                            mutation.r#expectedFlags,
                            mutation.r#granted,
                            mutation.r#writeGrant,
                            mutation.r#flagMask,
                            mutation.r#flagValues,
                        )
                    })
                    .collect(),
            ));
            Ok(true)
        }

        fn r#getRuntimePermissionBackupPermissionSnapshot(
            &self,
            _user_id: i32,
            _uid: i32,
            _package_name: &str,
            _requested_permission_names: &[String],
        ) -> binder::Result<Vec<AidlRuntimePermissionBackupPermissionState>> {
            Ok(Vec::new())
        }

        fn r#getRuntimePermissionBackupSplitPermissions(
            &self,
        ) -> binder::Result<Vec<AidlRoleSplitPermission>> {
            Ok(Vec::new())
        }

        fn r#applyRuntimePermissionBackupRestore(
            &self,
            _user_id: i32,
            _uid: i32,
            _package_name: &str,
            _requested_permission_names: &[String],
            _mutations: &[AidlRuntimePermissionBackupRestoreMutation],
            _app_op_states: &[AidlPermissionRuntimePermissionBackupAppOpState],
        ) -> binder::Result<Vec<AidlPermissionRuntimePermissionBackupAppOpMutation>> {
            Ok(Vec::new())
        }

        fn r#getRolePermissionSnapshot(
            &self,
            _user_id: i32,
            _package_name: &str,
            _permission_names: &[String],
        ) -> binder::Result<Vec<AidlRolePermissionState>> {
            Ok(Vec::new())
        }

        fn r#getRoleSplitPermissions(&self) -> binder::Result<Vec<AidlRoleSplitPermission>> {
            Ok(Vec::new())
        }

        fn r#getRolePermissionRelations(&self) -> binder::Result<Vec<AidlRolePermissionRelation>> {
            Ok(Vec::new())
        }

        fn r#grantRolePermission(
            &self,
            _user_id: i32,
            _package_name: &str,
            _permission_name: &str,
        ) -> binder::Result<bool> {
            Ok(false)
        }

        fn r#revokeRolePermission(
            &self,
            _user_id: i32,
            _package_name: &str,
            _permission_name: &str,
        ) -> binder::Result<bool> {
            Ok(false)
        }

        fn r#updateRolePermissionFlags(
            &self,
            _user_id: i32,
            _package_name: &str,
            _permission_name: &str,
            _flag_mask: i32,
            _flag_values: i32,
        ) -> binder::Result<bool> {
            Ok(false)
        }

        fn r#setRoleSystemRestrictionExempt(
            &self,
            _user_id: i32,
            _package_name: &str,
            _permission_name: &str,
            _exempt: bool,
        ) -> binder::Result<bool> {
            Ok(false)
        }
    }

    #[test]
    fn permission_client_preserves_unsigned_bits_and_exact_mutations() {
        let calls = Arc::new(Mutex::new(PermissionCalls::default()));
        let service = BnNativePermissionControllerBackend::new_binder(
            FakePermissionService {
                calls: Arc::clone(&calls),
            },
            BinderFeatures::default(),
        );
        let client = NativePermissionOwnerClient::new(service);
        let names = vec!["android.permission.CAMERA".to_owned()];
        let snapshots = client
            .one_time_permission_snapshot(12, 10_123, "com.example.app", &names)
            .unwrap();
        assert_eq!(snapshots.len(), 1);
        assert_eq!(snapshots[0].protection_level, 0x8000_0001);
        assert_eq!(snapshots[0].definition_flags, 0x8000_0002);
        assert_eq!(snapshots[0].flags, 0x8001_0001);

        let mutation = PermissionMutation {
            permission_name: "android.permission.CAMERA".to_owned(),
            expected_granted: true,
            expected_flags: 0x8001_0001,
            granted: false,
            write_grant: true,
            flag_mask: 0x8003_0003,
            flag_values: 0x8000_0001,
            revoke_reason: ONE_TIME_PERMISSION_REVOKED_REASON,
        };
        assert!(client
            .apply_one_time_permission_batch(12, 10_123, "com.example.app", &[mutation])
            .unwrap());

        let calls = calls.lock().unwrap();
        assert_eq!(
            calls.snapshot,
            Some((12, 10_123, "com.example.app".to_owned(), names))
        );
        assert_eq!(
            calls.mutation,
            Some((
                12,
                10_123,
                "com.example.app".to_owned(),
                vec![(
                    "android.permission.CAMERA".to_owned(),
                    true,
                    0x8001_0001_u32 as i32,
                    false,
                    true,
                    0x8003_0003_u32 as i32,
                    0x8000_0001_u32 as i32,
                )],
            ))
        );
    }

    #[derive(Default)]
    struct AppOpsCalls {
        mutation: Option<(i32, String, Vec<(String, i32, i32)>)>,
    }

    struct FakeAppOpsService {
        calls: Arc<Mutex<AppOpsCalls>>,
    }

    impl Interface for FakeAppOpsService {}

    impl INativeAppOpsPermissionController for FakeAppOpsService {
        fn r#applyOneTimeAppOpBatch(
            &self,
            uid: i32,
            package_name: &str,
            mutations: &[AidlAppOpMutation],
        ) -> binder::Result<()> {
            self.calls.lock().unwrap().mutation = Some((
                uid,
                package_name.to_owned(),
                mutations
                    .iter()
                    .map(|mutation| {
                        (
                            mutation.r#opName.clone(),
                            mutation.r#expectedMode,
                            mutation.r#mode,
                        )
                    })
                    .collect(),
            ));
            Ok(())
        }

        fn r#applyRuntimePermissionBackupAppOpBatch(
            &self,
            _uid: i32,
            _package_name: &str,
            _mutations: &[AidlAppOpsRuntimePermissionBackupAppOpMutation],
        ) -> binder::Result<()> {
            Ok(())
        }

        fn r#getRoleAppOp(
            &self,
            _uid: i32,
            _package_name: &str,
            _op_name: &str,
        ) -> binder::Result<Option<AidlRoleAppOpState>> {
            Ok(None)
        }

        fn r#setRoleUidMode(
            &self,
            _uid: i32,
            _package_name: &str,
            _op_name: &str,
            _mode: i32,
        ) -> binder::Result<bool> {
            Ok(false)
        }

        fn r#setRolePackageMode(
            &self,
            _uid: i32,
            _package_name: &str,
            _op_name: &str,
            _mode: i32,
        ) -> binder::Result<bool> {
            Ok(false)
        }
    }

    #[test]
    fn appops_client_preserves_typed_snapshot_and_optimistic_mutations() {
        let calls = Arc::new(Mutex::new(AppOpsCalls::default()));
        let service = BnNativeAppOpsPermissionController::new_binder(
            FakeAppOpsService {
                calls: Arc::clone(&calls),
            },
            BinderFeatures::default(),
        );
        let client = NativeAppOpsOwnerClient::new(service, Arc::new(Mutex::new(None)));
        let permissions = vec!["android.permission.CAMERA".to_owned()];
        let error = client
            .one_time_app_op_snapshot(10_123, "com.example", &permissions)
            .unwrap_err();
        assert!(error.contains("base Context is not attached"));

        client
            .apply_one_time_app_op_batch(
                10_123,
                "com.example",
                &[AppOpMutation {
                    op: "android:camera".to_owned(),
                    expected_mode: 4,
                    mode: 1,
                }],
            )
            .unwrap();
        let calls = calls.lock().unwrap();
        assert_eq!(
            calls.mutation,
            Some((
                10_123,
                "com.example".to_owned(),
                vec![("android:camera".to_owned(), 4, 1)]
            ))
        );
    }
}
