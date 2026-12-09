// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Package-owned Permission and PermissionController fact projections.
//!
//! These adapters read the live Package snapshot and expose only owner-specific immutable facts.
//! Runtime-permission file scheduling and persistence remain in Package Settings' dedicated
//! `android.bg`/PackageHandler projection, not in this module.

use super::{PackagePermissionPolicyProjection, PackageSnapshotAuthority};
use binder::{BinderFeatures, ExceptionCode, Interface, Status, Strong, ThreadState};
use native_framework::native_binder_process::BinderTransactionContext;
use crate::native_permission_client::{
    OneTimePackageUidSource, RolePermissionPackageSnapshot, RolePermissionPackageSource,
};
use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::INativePackagePermissionController::{
    BnNativePackagePermissionController, INativePackagePermissionController,
};
use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::OneTimePackageSnapshot::OneTimePackageSnapshot as AidlOneTimePackageSnapshot;
use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::RoleBooleanMetaData::RoleBooleanMetaData as AidlRoleBooleanMetaData;
use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::RoleComponentKind::RoleComponentKind as AidlRoleComponentKind;
use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::RoleComponentQuery::RoleComponentQuery as AidlRoleComponentQuery;
use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::RoleComponentSnapshot::RoleComponentSnapshot as AidlRoleComponentSnapshot;
use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::RolePackageSnapshot::RolePackageSnapshot as AidlRolePackageSnapshot;
use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::RuntimePermissionBackupPackage::RuntimePermissionBackupPackage as AidlRuntimePermissionBackupPackage;
use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::RuntimePermissionBackupRequery::RuntimePermissionBackupRequery as AidlRuntimePermissionBackupRequery;
use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::RuntimePermissionBackupSigningDigest::RuntimePermissionBackupSigningDigest as AidlRuntimePermissionBackupSigningDigest;
use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::RuntimePermissionBackupSnapshot::RuntimePermissionBackupSnapshot as AidlRuntimePermissionBackupSnapshot;
use crate::native_package_state::component_resolver::{
    ComponentQuery, ComponentResolver, IntentData, IntentQuery, ResolvedComponent,
};
use crate::native_package_state::manifest::ComponentKind;
use std::sync::Arc;
/// Package-owned immutable facts consumed by one PermissionController timeout transaction.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OneTimePermissionPackageSnapshot {
    package_name: String,
    uid: u32,
    target_sdk_version: i32,
    requested_permissions: Vec<String>,
}

impl OneTimePermissionPackageSnapshot {
    /// Exact installed package name.
    pub fn package_name(&self) -> &str {
        &self.package_name
    }

    /// Full per-user Android UID.
    pub fn uid(&self) -> u32 {
        self.uid
    }

    /// Manifest target SDK used by legacy runtime-permission behavior.
    pub fn target_sdk_version(&self) -> i32 {
        self.target_sdk_version
    }

    /// Requested permissions in PackageInfo declaration order.
    pub fn requested_permissions(&self) -> &[String] {
        &self.requested_permissions
    }
}

/// Package/ApplicationInfo snapshot consumed by RoleController qualification and grants.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RolePackageSnapshot {
    package_name: String,
    uid: u32,
    target_sdk_version: i32,
    requested_permissions: Vec<String>,
    factory_requested_permissions: Option<Vec<String>>,
    system: bool,
    updated_system_app: bool,
    enabled: bool,
    instant_app: bool,
    declares_non_dynamic_shared_library: bool,
}

impl PackageSnapshotAuthority {
    /// ComputerEngine.getInstalledPackagesBody for DEFAULT_PACKAGE_INFO_QUERY_FLAGS and
    /// USER_SYSTEM. Caller/User/updateFlags/cross-user checks belong to the facade above it.
    pub fn default_permission_packages_body(&self,
        permissions: &dyn crate::native_permission_client::PackageInfoPermissionSource, match_any_user: bool,
        package_name: Option<&str>)
        -> Result<Vec<native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
            NativeDefaultPermissionPackage::NativeDefaultPermissionPackage>, String>
    {
        use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
            NativeDefaultPermissionPackage::NativeDefaultPermissionPackage;
        let caller = i32::try_from(BinderTransactionContext::capture().calling_uid())
            .map_err(|_| "Default package list caller UID exceeds signed range".to_owned())?;
        // Retain one immutable Computer view, but never the live Package read lock across
        // Permission callbacks: grantedPermissions re-enters the same Package authority.
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot lock poisoned for default package list".to_owned())?
            .clone();
        let resolved_name = package_name
            .map(|name| snapshot.resolve_internal_package_name(name, None, caller))
            .transpose()?;
        let manifests = snapshot.manifests.as_ref().ok_or_else(|| {
            "Package manifest authority unavailable for default package list".to_owned()
        })?;
        let visibility = snapshot.visibility().map_err(|error| error.to_string())?;
        let mut result = Vec::new();
        // MATCH_UNINSTALLED selects Settings order, not the active manifest/Role list.
        // APEX containers are absent from this APK Settings/manifests projection.
        // The single-package entry resolves once and selects its Setting directly. Both
        // original bodies then perform the same flags-specific PackageInfo generation.
        let packages: Box<
            dyn Iterator<Item = (&str, &crate::native_package_state::settings::PackageSettingRecord)> + '_,
        > = match resolved_name.as_deref() {
            Some(name) => Box::new(
                snapshot
                    .settings
                    .package(name)
                    .into_iter()
                    .map(move |setting| (name, setting)),
            ),
            None => Box::new(snapshot.settings.packages_in_array_map_order()),
        };
        for (name, setting) in packages {
            if snapshot
                .active_apex_manifests
                .as_ref()
                .and_then(|apex| apex.package(name))
                .is_some()
            {
                continue;
            }
            if snapshot.filter_shared_library_metadata(name, caller, 0)?
                || visibility
                    .filter_app_access(name, caller, 0, false)
                    .map_err(|error| error.to_string())?
            {
                continue;
            }
            // generatePackageInfo repeats existence/visibility before Permission callbacks.
            if !snapshot.user_states.contains_user(0)
                || visibility
                    .filter_app_access(name, caller, 0, false)
                    .map_err(|error| error.to_string())?
            {
                continue;
            }
            let state = snapshot.user_states.state(0, name).unwrap_or_default();
            let app_id = i32::try_from(setting.app_id())
                .map_err(|_| "Default package list appId exceeds signed range".to_owned())?;
            let mut info = NativeDefaultPermissionPackage {
                packageName: name.to_owned(),
                appId: app_id,
                system: setting.is_system(),
                updatedSystemApp: setting.is_updated_system_app(),
                privileged: setting.is_privileged(),
                ..NativeDefaultPermissionPackage::default()
            };
            if let Some(manifest) = manifests.package(name) {
                if !manifest.permission_definitions.is_empty() {
                    permissions.installed_permissions(name)?;
                }
                if !manifest.requested_permissions.is_empty() {
                    permissions.granted_permissions(name, 0)?;
                }
                // MATCH_UNINSTALLED permits hidden installed apps, while the system flag
                // adds MATCH_ANY_USER. Non-system uninstalled packages remain unavailable.
                if !state.installed && !setting.is_system() && !match_any_user {
                    continue;
                }
                info.packageName = if manifest.static_shared_library_name.is_some() {
                    manifest.manifest_package_name.clone()
                } else {
                    manifest.package_name.clone()
                };
                info.targetSdkVersion = manifest.target_sdk_version;
                info.requestedPermissions =
                    (!manifest.requested_permissions.is_empty()).then(|| {
                        manifest
                            .requested_permissions
                            .names()
                            .iter()
                            .cloned()
                            .map(Some)
                            .collect()
                    });
                info.persistent = manifest.persistent;
                let platform = snapshot
                    .settings
                    .package("android")
                    .ok_or_else(|| "Platform signing authority unavailable".to_owned())?;
                info.platformSigned =
                    name == "android" || platform.signatures_match_exactly(setting);
            } else {
                // Original settings-only PackageInfo has a default ApplicationInfo (SDK0,
                // null requested permissions); persisted flags still include PERSISTENT.
                if !state.installed && !setting.is_system() && !match_any_user {
                    continue;
                }
                info.persistent = setting.public_flags() & 8 != 0;
                info.platformSigned = setting.private_flags() & (1 << 20) != 0;
            }
            result.push(info);
        }
        Ok(result)
    }

    /// PackageManagerInternal.isResolveActivityComponent reads the same PMS identity,
    /// without component-enabled, user or package-availability filtering.
    pub fn default_permission_is_resolve_activity_component(
        &self,
        package_name: &str,
        class_name: &str,
    ) -> Result<bool, String> {
        let snapshot = self.snapshot.read().map_err(|_| {
            "Package snapshot lock poisoned during resolver identity query".to_owned()
        })?;
        snapshot
            .resolver_identity
            .as_ref()
            .ok_or_else(|| "Package resolver identity is not attached".to_owned())?
            .is_component(package_name, class_name)
    }

    /// Original PMS internal query, distinct from ApplicationInfo's current-key flag.
    /// Resolve the name with the live caller, without installed/AppsFilter gates.
    pub fn default_permission_is_platform_signed(
        &self,
        package_name: &str,
    ) -> Result<bool, String> {
        let caller = BinderTransactionContext::capture();
        let calling_uid = i32::try_from(caller.calling_uid())
            .map_err(|_| "Platform signature caller UID exceeds signed range".to_owned())?;
        let snapshot = self.snapshot.read().map_err(|_| {
            "Package snapshot lock poisoned during platform signature query".to_owned()
        })?;
        let package_name =
            snapshot.resolve_internal_package_name(package_name, None, calling_uid)?;
        let Some(package) = snapshot.settings.package(&package_name) else { return Ok(false); };
        let platform = snapshot
            .settings
            .package("android")
            .ok_or_else(|| "Platform signing authority unavailable".to_owned())?;
        Ok(package.is_platform_signed_by(platform))
    }

    /// PackageManagerInternal.getDisabledSystemPackageName: the disabled parsed package's
    /// name, not a factory PackageInfo or its requested permissions.
    pub fn default_permission_disabled_system_package_name(
        &self,
        package_name: &str,
    ) -> Result<Option<String>, String> {
        let snapshot = self.snapshot.read().map_err(|_| {
            "Package snapshot lock poisoned during disabled-package query".to_owned()
        })?;
        if snapshot
            .settings
            .disabled_system_package(package_name)
            .is_none()
        {
            return Ok(None);
        }
        let manifests = snapshot.disabled_system_manifests.as_ref().ok_or_else(|| {
            "Default-permission disabled-package name authority is unavailable".to_owned()
        })?;
        Ok(manifests
            .package(package_name)
            .map(|package| package.package_name.clone()))
    }

    /// Returns the Package-owned input for one PermissionController timeout.
    ///
    /// `None` means the package is unknown or not installed for the user. Missing manifest
    /// authority for an otherwise active package is an owner-readiness failure, not absence.
    pub fn one_time_permission_package_snapshot(
        &self,
        user_id: u32,
        package_name: &str,
    ) -> Result<Option<OneTimePermissionPackageSnapshot>, String> {
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        let Some(setting) = snapshot.settings.package(package_name) else {
            return Ok(None);
        };
        if snapshot.packages.package(package_name).is_none()
            || !snapshot
                .user_states
                .state(user_id, package_name)
                .map_or(false, |state| state.installed)
        {
            return Ok(None);
        }
        let manifests = snapshot.manifests.as_ref().ok_or_else(|| {
            "Package manifest authority is not complete for PermissionController".to_owned()
        })?;
        let manifest = manifests.package(package_name).ok_or_else(|| {
            format!(
                "active package {package_name:?} has no reconciled manifest for PermissionController"
            )
        })?;
        let uid = user_id
            .checked_mul(crate::native_package_state::package_list::PER_USER_RANGE)
            .and_then(|base| base.checked_add(setting.app_id()))
            .ok_or_else(|| format!("UID overflow for user {user_id} package {package_name:?}"))?;
        Ok(Some(OneTimePermissionPackageSnapshot {
            package_name: package_name.to_owned(),
            uid,
            target_sdk_version: manifest.target_sdk_version,
            requested_permissions: manifest.requested_permissions.names().to_vec(),
        }))
    }

    /// Returns Package-owned facts used by Android 14 Role qualification and privilege changes.
    pub fn role_package_snapshot(
        &self,
        calling_uid: i32,
        user_id: u32,
        package_name: &str,
    ) -> Result<Option<RolePackageSnapshot>, String> {
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        let Some(setting) = snapshot.settings.package(package_name) else {
            return Ok(None);
        };
        if snapshot.packages.package(package_name).is_none() {
            return Ok(None);
        }
        let manifests = snapshot.manifests.as_ref().ok_or_else(|| {
            "Package manifest authority is not complete for RoleController".to_owned()
        })?;
        let apps_filter = snapshot.apps_filter.as_ref().ok_or_else(|| {
            "Package AppsFilter authority is not complete for RoleController".to_owned()
        })?;
        if apps_filter.should_filter_application(calling_uid, package_name, user_id) {
            return Ok(None);
        }
        let Some(user_state) = snapshot.user_states.registry(user_id) else {
            return Ok(None);
        };
        let state = user_state.state(package_name);
        if !state.installed || user_state.is_hidden(package_name) {
            return Ok(None);
        }
        let manifest = manifests.package(package_name).ok_or_else(|| {
            format!("active package {package_name:?} has no reconciled Role manifest")
        })?;
        let factory_requested_permissions = if setting.is_updated_system_app() {
            if snapshot
                .settings
                .disabled_system_package(package_name)
                .is_none()
            {
                return Err(format!(
                    "updated system package {package_name:?} has no disabled factory setting"
                ));
            }
            let disabled_manifests =
                snapshot.disabled_system_manifests.as_ref().ok_or_else(|| {
                    "disabled system manifest authority is not complete for RoleController"
                        .to_owned()
                })?;
            Some(
                disabled_manifests
                    .package(package_name)
                    .ok_or_else(|| {
                        format!("updated system package {package_name:?} has no factory manifest")
                    })?
                    .requested_permissions
                    .names()
                    .to_vec(),
            )
        } else {
            None
        };
        let uid = user_id
            .checked_mul(crate::native_package_state::package_list::PER_USER_RANGE)
            .and_then(|base| base.checked_add(setting.app_id()))
            .ok_or_else(|| format!("UID overflow for user {user_id} package {package_name:?}"))?;
        Ok(Some(RolePackageSnapshot {
            package_name: package_name.to_owned(),
            uid,
            target_sdk_version: manifest.target_sdk_version,
            requested_permissions: manifest.requested_permissions.names().to_vec(),
            factory_requested_permissions,
            system: setting.is_system(),
            updated_system_app: setting.is_updated_system_app(),
            enabled: user_state
                .is_application_enabled(package_name, manifest.application_enabled.unwrap_or(true)),
            instant_app: state.instant_app,
            declares_non_dynamic_shared_library: manifest.sdk_library_name.is_some()
                || manifest.static_shared_library_name.is_some(),
        }))
    }

    /// Runs one Role component query in Package's shared D03 resolver.
    pub fn role_component_query(
        &self,
        query: &ComponentQuery,
    ) -> Result<Vec<ResolvedComponent>, String> {
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        let manifests = snapshot.manifests.as_ref().ok_or_else(|| {
            "Package manifest authority is not complete for RoleController".to_owned()
        })?;
        let apps_filter = snapshot.apps_filter.as_ref().ok_or_else(|| {
            "Package AppsFilter authority is not complete for RoleController".to_owned()
        })?;
        Ok(ComponentResolver::new(
            &snapshot.settings,
            manifests,
            &snapshot.user_states,
            apps_filter,
        )
        .query(query))
    }
}

/// Package owner Binder facade used only by the Native PermissionController process.
pub struct PackagePermissionControllerService {
    authority: PackageSnapshotAuthority,
    runtime_permissions: Option<Arc<PackagePermissionPolicyProjection>>,
    allowed_controller_app_id: u32,
    metadata_sources: super::package_binder::MetadataSources,
    #[cfg(target_os = "android")]
    preferred_activities: Option<super::preferred_activity_decision::PackagePreferredActivities>,
}

impl PackagePermissionControllerService {
    /// Creates the production unpublished service restricted to the installed
    /// PermissionController appId and backed by Package Settings' recovered persistence owner.
    #[cfg(target_os = "android")]
    pub(super) fn new(
        authority: PackageSnapshotAuthority,
        runtime_permissions: Arc<PackagePermissionPolicyProjection>,
        allowed_controller_app_id: u32,
        metadata_sources: super::package_binder::MetadataSources,
        preferred_activities: super::preferred_activity_decision::PackagePreferredActivities,
    ) -> Result<Self, String> {
        if allowed_controller_app_id >= crate::native_package_state::package_list::PER_USER_RANGE {
            return Err(format!(
                "PermissionController appId {allowed_controller_app_id} is outside Android range"
            ));
        }
        Ok(Self {
            authority,
            runtime_permissions: Some(runtime_permissions),
            allowed_controller_app_id,
            metadata_sources,
            preferred_activities: Some(preferred_activities),
        })
    }

    #[cfg(test)]
    fn new_without_runtime_permissions_for_test(
        authority: PackageSnapshotAuthority,
        allowed_controller_app_id: u32,
    ) -> Result<Self, String> {
        if allowed_controller_app_id >= crate::native_package_state::package_list::PER_USER_RANGE {
            return Err(format!(
                "PermissionController appId {allowed_controller_app_id} is outside Android range"
            ));
        }
        Ok(Self {
            authority,
            runtime_permissions: None,
            allowed_controller_app_id,
            metadata_sources: Arc::new(std::sync::Mutex::new(None)),
            #[cfg(target_os = "android")]
            preferred_activities: None,
        })
    }

    /// Wraps the owner facade without publishing a service name.
    pub fn into_binder(self) -> Strong<dyn INativePackagePermissionController> {
        BnNativePackagePermissionController::new_binder(self, BinderFeatures::default())
    }

    fn metadata(&self) -> binder::Result<super::package_binder::PackageMetadataQuerySources> {
        self.metadata_sources
            .lock()
            .map_err(|_| illegal_state("Package metadata source lock poisoned".to_owned()))?
            .clone()
            .ok_or_else(|| illegal_state("Package metadata sources missing".to_owned()))
    }

    fn enforce_runtime_permission_version_access(&self, operation: &str) -> binder::Result<()> {
        // Same original system Context as the public Package facade. No attachment lock
        // spans Context/Permission callbacks, and the real Binder identity is not cleared.
        let sources = self.metadata()?;
        if (sources.check_calling_or_self_permission)(
            "android.permission.ADJUST_RUNTIME_PERMISSIONS_POLICY",
        )? != 0
            && (sources.check_calling_or_self_permission)(
                "android.permission.UPGRADE_RUNTIME_PERMISSIONS",
            )? != 0
        {
            return Err(Status::new_exception_str(ExceptionCode::SECURITY, Some(format!(
                "{operation} requires android.permission.ADJUST_RUNTIME_PERMISSIONS_POLICY or android.permission.UPGRADE_RUNTIME_PERMISSIONS"))));
        }
        Ok(())
    }

    fn enforce_controller(&self) -> binder::Result<()> {
        let calling_uid = ThreadState::get_calling_uid();
        let calling_app_id = calling_uid % crate::native_package_state::package_list::PER_USER_RANGE;
        if calling_app_id == self.allowed_controller_app_id {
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
}

impl Interface for PackagePermissionControllerService {}

fn runtime_permission_backup_package_to_aidl(
    package: &super::PackageRuntimePermissionBackupPackageFacts,
) -> binder::Result<AidlRuntimePermissionBackupPackage> {
    Ok(AidlRuntimePermissionBackupPackage {
        r#packageName: package.package_name().to_owned(),
        uid: i32::try_from(package.uid()).map_err(|_| {
            Status::new_exception_str(
                ExceptionCode::ILLEGAL_STATE,
                Some("runtime-permission backup Package UID exceeds signed Android range"),
            )
        })?,
        r#targetSdkVersion: package.target_sdk_version(),
        system: package.system(),
        r#requestedPermissions: package.requested_permissions().to_vec(),
        r#currentCertificateDigests: package
            .current_certificate_digests()
            .iter()
            .cloned()
            .map(|sha256| AidlRuntimePermissionBackupSigningDigest { sha256 })
            .collect(),
        r#pastCertificateDigests: package
            .past_certificate_digests()
            .iter()
            .cloned()
            .map(|sha256| AidlRuntimePermissionBackupSigningDigest { sha256 })
            .collect(),
    })
}

fn runtime_permission_backup_generation_to_aidl(generation: u64) -> binder::Result<i64> {
    i64::try_from(generation).map_err(|_| {
        Status::new_exception_str(
            ExceptionCode::ILLEGAL_STATE,
            Some("runtime-permission backup Package generation exceeds signed Binder range"),
        )
    })
}

impl INativePackagePermissionController for PackagePermissionControllerService {
    fn r#getOneTimePackageSnapshot(
        &self,
        user_id: i32,
        package_name: &str,
    ) -> binder::Result<Option<AidlOneTimePackageSnapshot>> {
        let _transaction = BinderTransactionContext::capture();
        self.enforce_controller()?;
        let user_id = u32::try_from(user_id).map_err(|_| {
            Status::new_exception_str(
                ExceptionCode::ILLEGAL_ARGUMENT,
                Some("negative Android user ID"),
            )
        })?;
        self.authority
            .one_time_permission_package_snapshot(user_id, package_name)
            .map_err(|error| Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(error)))?
            .map(|snapshot| {
                Ok(AidlOneTimePackageSnapshot {
                    r#packageName: snapshot.package_name,
                    r#uid: i32::try_from(snapshot.uid).map_err(|_| {
                        Status::new_exception_str(
                            ExceptionCode::ILLEGAL_STATE,
                            Some("Package UID exceeds signed Android range"),
                        )
                    })?,
                    r#targetSdkVersion: snapshot.target_sdk_version,
                    r#requestedPermissions: snapshot.requested_permissions,
                })
            })
            .transpose()
    }

    fn r#getRuntimePermissionBackupInstalledPackages(
        &self,
        user_id: i32,
    ) -> binder::Result<AidlRuntimePermissionBackupSnapshot> {
        let _transaction = BinderTransactionContext::capture();
        self.enforce_controller()?;
        let user_id = parse_user_id(user_id)?;
        let snapshot = self
            .authority
            .runtime_permission_backup_installed_packages(user_id)
            .map_err(illegal_state)?;
        Ok(AidlRuntimePermissionBackupSnapshot {
            r#packageGeneration: runtime_permission_backup_generation_to_aidl(
                snapshot.package_generation(),
            )?,
            userId: i32::try_from(snapshot.user_id()).map_err(|_| {
                illegal_state(
                    "runtime-permission backup user ID exceeds signed Android range".to_owned(),
                )
            })?,
            packages: snapshot
                .packages()
                .iter()
                .map(runtime_permission_backup_package_to_aidl)
                .collect::<binder::Result<Vec<_>>>()?,
        })
    }

    fn r#getRuntimePermissionBackupPackage(
        &self,
        user_id: i32,
        package_name: &str,
    ) -> binder::Result<AidlRuntimePermissionBackupRequery> {
        let _transaction = BinderTransactionContext::capture();
        self.enforce_controller()?;
        let user_id = parse_user_id(user_id)?;
        let requery = self
            .authority
            .runtime_permission_backup_package(user_id, package_name)
            .map_err(illegal_state)?;
        Ok(AidlRuntimePermissionBackupRequery {
            r#packageGeneration: runtime_permission_backup_generation_to_aidl(
                requery.package_generation(),
            )?,
            userId: i32::try_from(requery.user_id()).map_err(|_| {
                illegal_state(
                    "runtime-permission restore user ID exceeds signed Android range".to_owned(),
                )
            })?,
            packageInfo: requery
                .package()
                .map(runtime_permission_backup_package_to_aidl)
                .transpose()?,
        })
    }

    fn r#getRuntimePermissionsVersion(&self, user_id: i32) -> binder::Result<i32> {
        let _transaction = BinderTransactionContext::capture();
        let user_id = parse_user_id(user_id)?;
        self.enforce_runtime_permission_version_access("getRuntimePermissionVersion")?;
        let runtime_permissions = self.runtime_permissions.as_ref().ok_or_else(|| {
            illegal_state(
                "Package PermissionController Binder has no runtime-permission persistence owner"
                    .to_owned(),
            )
        })?;
        runtime_permissions
            .runtime_permissions_version(user_id)
            .map_err(illegal_state)
    }

    fn r#setRuntimePermissionsVersion(&self, version: i32, user_id: i32) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        if version < 0 {
            return Err(Status::new_exception_str(
                ExceptionCode::ILLEGAL_ARGUMENT,
                Some("runtime-permission new version must be nonnegative"),
            ));
        }
        let user_id = parse_user_id(user_id)?;
        self.enforce_runtime_permission_version_access("setRuntimePermissionVersion")?;
        self.runtime_permissions
            .as_ref()
            .ok_or_else(|| {
                illegal_state(
                    "Package PermissionController Binder has no runtime-permission persistence owner"
                        .to_owned(),
                )
            })?
            .set_runtime_permissions_version(user_id, version)
            .map_err(illegal_state)
    }

    fn r#isDeviceUpgrading(&self) -> binder::Result<bool> {
        let _transaction = BinderTransactionContext::capture();
        // PMS allows even instant applications; do not substitute a controller-appId gate.
        self.authority.is_device_upgrading().map_err(illegal_state)
    }

    fn r#getRolePackageSnapshot(
        &self,
        user_id: i32,
        package_name: &str,
    ) -> binder::Result<Option<AidlRolePackageSnapshot>> {
        let _transaction = BinderTransactionContext::capture();
        self.enforce_controller()?;
        let user_id = parse_user_id(user_id)?;
        let calling_uid = i32::try_from(ThreadState::get_calling_uid()).map_err(|_| {
            Status::new_exception_str(
                ExceptionCode::ILLEGAL_STATE,
                Some("Binder caller UID exceeds signed Android range"),
            )
        })?;
        self.authority
            .role_package_snapshot(calling_uid, user_id, package_name)
            .map_err(illegal_state)?
            .map(role_package_to_aidl)
            .transpose()
    }

    fn r#queryRoleComponents(
        &self,
        query: &AidlRoleComponentQuery,
    ) -> binder::Result<Vec<AidlRoleComponentSnapshot>> {
        let _transaction = BinderTransactionContext::capture();
        self.enforce_controller()?;
        let user_id = parse_user_id(query.r#userId)?;
        let calling_uid = i32::try_from(ThreadState::get_calling_uid()).map_err(|_| {
            Status::new_exception_str(
                ExceptionCode::ILLEGAL_STATE,
                Some("Binder caller UID exceeds signed Android range"),
            )
        })?;
        let kind = match query.r#kind {
            AidlRoleComponentKind::ACTIVITY => ComponentKind::Activity,
            AidlRoleComponentKind::BROADCAST_RECEIVER => ComponentKind::Receiver,
            AidlRoleComponentKind::SERVICE => ComponentKind::Service,
            AidlRoleComponentKind::CONTENT_PROVIDER => ComponentKind::Provider,
            value => {
                return Err(Status::new_exception_str(
                    ExceptionCode::ILLEGAL_ARGUMENT,
                    Some(format!("unknown Role component kind {}", value.0)),
                ))
            }
        };
        let data_scheme = query.r#dataScheme.clone();
        let sources = self.metadata()?;
        if !sources.users.exists(user_id).map_err(illegal_state)? {
            return Ok(Vec::new());
        }
        let operation = match kind {
            ComponentKind::Activity => "query intent activities",
            ComponentKind::Receiver => "query intent receivers",
            ComponentKind::Service => "query intent services",
            ComponentKind::Provider => "query intent content providers",
        };
        super::package_binder::NativePackageManagerService::enforce_provider_user_permission(
            &sources, calling_uid, user_id, operation)?;
        use crate::native_package_state::component_resolver::{
            MATCH_DIRECT_BOOT_AWARE, MATCH_DIRECT_BOOT_UNAWARE, MATCH_SYSTEM_ONLY,
        };
        let mut flags = u32::from_ne_bytes(query.r#flags.to_ne_bytes());
        if flags & (MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE) == 0 {
            flags |= MATCH_DIRECT_BOOT_AWARE;
            if (sources.user_is_unlocking_or_unlocked)(user_id).map_err(illegal_state)? {
                flags |= MATCH_DIRECT_BOOT_UNAWARE;
            }
        }
        if kind == ComponentKind::Activity
            && self.authority.safe_mode.load(std::sync::atomic::Ordering::Relaxed)
        {
            flags |= MATCH_SYSTEM_ONLY;
        }
        let state_query = ComponentQuery {
            intent: IntentQuery {
                action: Some(query.r#action.clone()),
                categories: query.r#categories.iter().cloned().collect(),
                data: IntentData {
                    mime_type: query.r#dataType.clone(),
                    scheme: data_scheme.clone(),
                    scheme_specific_part: data_scheme.map(|_| String::new()),
                    has_uri: query.r#dataScheme.is_some(),
                    ..IntentData::default()
                },
                package_name: query.r#packageName.clone(),
                component: None,
                exclude_stopped_packages: false,
            },
            kind,
            flags,
            user_id,
            calling_uid,
        };
        self.authority
            .role_component_query(&state_query)
            .map_err(illegal_state)?
            .into_iter()
            .filter(|entry| kind != ComponentKind::Activity || user_id == 0
                || entry.component_flags & 0x2000_0000 == 0)
            .map(role_component_to_aidl)
            .collect()
    }

    fn r#replaceRolePreferredActivity(
        &self,
        user_id: i32,
        action: &str,
        categories: &[String],
        data_scheme: Option<&str>,
        match_category: i32,
        candidates: &[String],
        component: &str,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        self.enforce_controller()?;
        let user = parse_user_id(user_id)?;
        let sources = self.metadata()?;
        let uid = transaction.calling_uid();
        let check_permission = |permission: &str| -> binder::Result<()> {
            if (sources.check_calling_or_self_permission)(permission)? == 0 {
                return Ok(());
            }
            Err(Status::new_exception_str(ExceptionCode::SECURITY, Some(format!(
                "replace preferred activity for user {user}: UID {uid} requires {permission}"
            ))))
        };
        if uid / crate::native_package_state::package_list::PER_USER_RANGE != user
            && !matches!(uid, 0 | 1000)
        {
            check_permission("android.permission.INTERACT_ACROSS_USERS_FULL")?;
        }
        check_permission("android.permission.SET_PREFERRED_APPLICATIONS")?;
        if !sources.users.exists(user).map_err(illegal_state)? {
            return Ok(());
        }
        #[cfg(target_os = "android")]
        {
            use native_framework::native_intent::{ComponentName, IntentFilter};

            let parse_component = |name: &str| {
                ComponentName::unflatten(name).ok_or_else(|| Status::new_exception_str(
                    ExceptionCode::ILLEGAL_ARGUMENT,
                    Some(format!("Invalid preferred activity component {name:?}")),
                ))
            };
            let component = parse_component(component)?;
            let candidates = candidates.iter().map(|name| parse_component(name))
                .collect::<binder::Result<Vec<_>>>()?;
            let mut filter = IntentFilter::default();
            filter.actions.insert(action.to_owned());
            for category in categories {
                filter.categories.insert(category.clone());
            }
            filter.schemes.extend(data_scheme.map(str::to_owned));
            self.preferred_activities.as_ref()
                .ok_or_else(|| illegal_state("Package preferred activity owner missing".to_owned()))?
                .replace_role_preferred_activity(user, &filter, match_category, &candidates,
                    &component)
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = (action, categories, data_scheme, match_category, candidates, component);
            Err(illegal_state("Package preferred activity owner missing".to_owned()))
        }
    }
}

fn parse_user_id(user_id: i32) -> binder::Result<u32> {
    u32::try_from(user_id).map_err(|_| {
        Status::new_exception_str(
            ExceptionCode::ILLEGAL_ARGUMENT,
            Some("negative Android user ID"),
        )
    })
}

fn illegal_state(error: String) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(error))
}

fn role_package_to_aidl(snapshot: RolePackageSnapshot) -> binder::Result<AidlRolePackageSnapshot> {
    let has_factory_package = snapshot.factory_requested_permissions.is_some();
    Ok(AidlRolePackageSnapshot {
        r#packageName: snapshot.package_name,
        r#uid: i32::try_from(snapshot.uid).map_err(|_| {
            Status::new_exception_str(
                ExceptionCode::ILLEGAL_STATE,
                Some("Package UID exceeds signed Android range"),
            )
        })?,
        r#targetSdkVersion: snapshot.target_sdk_version,
        r#requestedPermissions: snapshot.requested_permissions,
        r#hasFactoryPackage: has_factory_package,
        r#factoryRequestedPermissions: snapshot.factory_requested_permissions.unwrap_or_default(),
        r#system: snapshot.system,
        r#updatedSystemApp: snapshot.updated_system_app,
        r#enabled: snapshot.enabled,
        r#instantApp: snapshot.instant_app,
        r#declaresNonDynamicSharedLibrary: snapshot.declares_non_dynamic_shared_library,
    })
}

fn role_component_to_aidl(
    component: ResolvedComponent,
) -> binder::Result<AidlRoleComponentSnapshot> {
    Ok(AidlRoleComponentSnapshot {
        r#priority: component.priority,
        r#packageName: component.package_name,
        r#className: component.class_name,
        r#uid: i32::try_from(component.uid).map_err(|_| {
            Status::new_exception_str(
                ExceptionCode::ILLEGAL_STATE,
                Some("component UID exceeds signed Android range"),
            )
        })?,
        r#targetSdkVersion: component.target_sdk_version,
        r#componentFlags: i32::from_ne_bytes(component.component_flags.to_ne_bytes()),
        r#permission: component.permission,
        r#booleanMetaData: component
            .boolean_meta_data
            .into_iter()
            .map(|(name, value)| AidlRoleBooleanMetaData {
                name,
                r#hasBooleanValue: value.is_some(),
                r#value: value.unwrap_or(false),
            })
            .collect(),
        r#exported: component.exported,
        r#directBootAware: component.direct_boot_aware,
        r#handlesAllWebData: component.handles_all_web_data,
    })
}

impl OneTimePackageUidSource for PackageSnapshotAuthority {
    fn package_uid(&self, user_id: u32, package_name: &str) -> Result<Option<u32>, String> {
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        let Some(setting) = snapshot.settings.package(package_name) else {
            return Ok(None);
        };
        if !snapshot
            .user_states
            .state(user_id, package_name)
            .map_or(false, |state| state.installed)
        {
            return Ok(None);
        }
        let uid = user_id
            .checked_mul(crate::native_package_state::package_list::PER_USER_RANGE)
            .and_then(|base| base.checked_add(setting.app_id()))
            .ok_or_else(|| format!("UID overflow for user {user_id} package {package_name:?}"))?;
        Ok(Some(uid))
    }
}

impl RolePermissionPackageSource for PackageSnapshotAuthority {
    fn role_permission_package_snapshot(
        &self,
        user_id: u32,
        package_name: &str,
    ) -> Result<Option<RolePermissionPackageSnapshot>, String> {
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        let Some(setting) = snapshot.settings.package(package_name) else {
            return Ok(None);
        };
        if snapshot.packages.package(package_name).is_none() {
            return Ok(None);
        }
        let Some(user_state) = snapshot.user_states.registry(user_id) else {
            return Ok(None);
        };
        let package_user_state = user_state.state(package_name);
        if !package_user_state.installed {
            return Ok(None);
        }
        let manifests = snapshot.manifests.as_ref().ok_or_else(|| {
            "Package manifest authority is not complete for Permission mutations".to_owned()
        })?;
        let manifest = manifests.package(package_name).ok_or_else(|| {
            format!("active package {package_name:?} has no reconciled Permission manifest")
        })?;
        Ok(Some(RolePermissionPackageSnapshot::new(
            setting.app_id(),
            manifest.target_sdk_version,
            package_user_state.instant_app,
            manifest.requested_permissions.names().to_vec(),
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{PackageManagerNativeService, PackageSnapshot};
    use crate::native_package_state::apps_filter::{AppsFilterConfig, AppsFilterState};
    use crate::native_package_state::features::FeatureRegistry;
    use crate::native_package_state::manifest::{
        IntentFilter, ManifestComponent, PackageManifest, PackageManifestRegistry,
    };
    use crate::native_package_state::package_list::PackageRegistry;
    use crate::native_package_state::settings::PackageSettingsRegistry;
    use crate::native_package_state::visibility::PackageVisibilityState;
    fn package_authority() -> PackageSnapshotAuthority {
        let packages = PackageRegistry::parse(
            concat!(
                "com.example.plain 10043 0 /data/plain default:targetSdkVersion=34 none 0 1 0 @system\n",
                "com.example.shared.one 10050 0 /data/shared1 default:targetSdkVersion=34 none 0 1 0 @system\n",
                "com.example.shared.two 10050 0 /data/shared2 default:targetSdkVersion=34 none 0 1 0 @system\n",
                "com.example.updated 10060 0 /data/updated default:targetSdkVersion=34 none 0 1 0 @system\n",
            )
            .as_bytes(),
        )
        .unwrap();
        let settings = PackageSettingsRegistry::parse(
            br#"<packages>
                <package name="com.example.plain" codePath="/data/plain"
                    publicFlags="0" privateFlags="0" userId="10043"/>
                <package name="com.example.shared.one" codePath="/data/shared1"
                    publicFlags="0" privateFlags="0" sharedUserId="10050"/>
                <package name="com.example.shared.two" codePath="/data/shared2"
                    publicFlags="0" privateFlags="0" sharedUserId="10050"/>
                <package name="com.example.updated" codePath="/data/updated"
                    publicFlags="129" privateFlags="0" userId="10060"/>
                <updated-package name="com.example.updated" codePath="/system/app/Updated"
                    publicFlags="1" privateFlags="0" userId="10060"/>
                <shared-user name="com.example.shared" userId="10050"/>
            </packages>"#
                .as_slice(),
        )
        .unwrap();
        let mut manifests = PackageManifestRegistry::default();
        for (package_name, _) in settings.packages() {
            let mut manifest = PackageManifest {
                package_name: package_name.to_owned(),
                target_sdk_version: 34,
                ..PackageManifest::default()
            };
            if package_name == "com.example.plain" {
                manifest.requested_permissions.push("android.permission.CAMERA".to_owned(), 0);
                manifest.requested_permissions.push("android.permission.RECORD_AUDIO".to_owned(), 0);
                let mut filter = IntentFilter {
                    priority: 7,
                    ..IntentFilter::default()
                };
                filter.actions.insert("com.example.ROLE".to_owned());
                filter
                    .categories
                    .insert("android.intent.category.DEFAULT".to_owned());
                manifest.components.push(ManifestComponent {
                    kind: ComponentKind::Activity,
                    class_name: "com.example.plain.RoleActivity".to_owned(),
                    process_name: "com.example.plain".into(),
                    enabled: true,
                    direct_boot_aware: false,
                    flags: 0x20,
                    activity_theme_resource_id: 0,
                    activity_launch_mode: 0,
                    activity_soft_input_mode: 0,
                    activity_config_changes: 0x3,
                    activity_color_mode: 0,
                    activity_ui_options: 0,
                    activity_required_display_category: None,
                    activity_document_launch_mode: 0,
                    activity_max_recents: 8,
                    activity_persistable_mode: 0,
                    activity_screen_orientation: -1,
                    activity_resize_mode: 4,
                    activity_lock_task_launch_mode: 0,
                    activity_requested_vr_component: None,
                    activity_task_affinity: None,
                    activity_target_activity: None,
                    activity_rotation_animation: -1,
                    activity_private_flags: 0,
                    activity_icon_resource_id: 0,
                    activity_window_layout: None, activity_max_aspect_ratio_bits: 0,
                    activity_supports_size_changes: false,
                    activity_min_aspect_ratio_bits: 0, activity_parent_activity_name: None,
                    foreground_service_type: 0,
                    service_presentation: None,
                    permission: Some("android.permission.BIND_ROLE_HOLDER".into()),
                    meta_data: Default::default(),
                    label_resource_id: 0,
                    non_localized_label: None,
                    exported: true,
                    visible_to_instant_apps: false,
                    authorities: Box::default(),
                    provider: None,
                    split_name: None,
                    attribution_tags: Box::default(),
                    intent_filters: vec![filter].into(),
                    intent_filter_presentation: vec![Default::default()].into(),
                });
            } else if package_name == "com.example.updated" {
                manifest.requested_permissions.push("android.permission.CAMERA".to_owned(), 0);
                manifest.requested_permissions.push("android.permission.RECORD_AUDIO".to_owned(), 0);
            }
            manifests.insert(manifest).unwrap();
        }
        let apps_filter = AppsFilterState::build(
            &packages,
            &settings,
            &manifests,
            AppsFilterConfig::default(),
        )
        .unwrap();
        let mut disabled_system_manifests = PackageManifestRegistry::default();
        let mut factory_manifest = PackageManifest {
            package_name: "com.example.updated".to_owned(),
            target_sdk_version: 34,
            ..PackageManifest::default()
        };
        factory_manifest.requested_permissions.push("android.permission.CAMERA".to_owned(), 0);
        disabled_system_manifests.insert(factory_manifest).unwrap();
        PackageManagerNativeService::new(
            PackageSnapshot::with_settings(packages, settings, FeatureRegistry::default())
                .with_visibility_policy(manifests, apps_filter, PackageVisibilityState::default())
                .with_disabled_system_manifests(disabled_system_manifests),
        )
        .snapshot_authority()
    }

    #[test]
    fn one_time_package_uid_source_requires_a_known_installed_user_package() {
        let authority = package_authority();
        assert_eq!(
            authority.package_uid(0, "com.example.plain").unwrap(),
            Some(10_043)
        );
        assert_eq!(authority.package_uid(0, "missing").unwrap(), None);
        assert_eq!(
            authority.package_uid(10, "com.example.plain").unwrap(),
            None
        );
    }

    #[test]
    fn permission_controller_package_snapshot_uses_one_package_lock_and_manifest_order() {
        let authority = package_authority();
        let snapshot = authority
            .one_time_permission_package_snapshot(0, "com.example.plain")
            .unwrap()
            .unwrap();
        assert_eq!(snapshot.package_name(), "com.example.plain");
        assert_eq!(snapshot.uid(), 10_043);
        assert_eq!(snapshot.target_sdk_version(), 34);
        assert_eq!(
            snapshot.requested_permissions(),
            [
                "android.permission.CAMERA",
                "android.permission.RECORD_AUDIO"
            ]
        );
        assert!(authority
            .one_time_permission_package_snapshot(0, "missing")
            .unwrap()
            .is_none());
        assert!(authority
            .one_time_permission_package_snapshot(10, "com.example.plain")
            .unwrap()
            .is_none());
    }

    #[test]
    fn role_package_snapshot_preserves_active_and_factory_package_facts() {
        let authority = package_authority();
        let snapshot = authority
            .role_package_snapshot(1000, 0, "com.example.updated")
            .unwrap()
            .unwrap();
        assert_eq!(snapshot.package_name, "com.example.updated");
        assert_eq!(snapshot.uid, 10_060);
        assert_eq!(snapshot.target_sdk_version, 34);
        assert_eq!(
            snapshot.requested_permissions,
            [
                "android.permission.CAMERA",
                "android.permission.RECORD_AUDIO"
            ]
        );
        assert_eq!(
            snapshot.factory_requested_permissions,
            Some(vec!["android.permission.CAMERA".to_owned()])
        );
        assert!(snapshot.system);
        assert!(snapshot.updated_system_app);
        assert!(snapshot.enabled);
        assert!(!snapshot.instant_app);
        assert!(!snapshot.declares_non_dynamic_shared_library);
        assert!(authority
            .role_package_snapshot(1000, 10, "com.example.updated")
            .unwrap()
            .is_none());
    }

    #[test]
    fn role_component_query_uses_package_resolver_state() {
        let authority = package_authority();
        let results = authority
            .role_component_query(&ComponentQuery {
                intent: IntentQuery {
                    action: Some("com.example.ROLE".to_owned()),
                    categories: ["android.intent.category.DEFAULT".to_owned()]
                        .into_iter()
                        .collect(),
                    package_name: Some("com.example.plain".to_owned()),
                    ..IntentQuery::default()
                },
                kind: ComponentKind::Activity,
                flags: crate::native_package_state::component_resolver::MATCH_DEFAULT_ONLY
                    | crate::native_package_state::component_resolver::MATCH_DIRECT_BOOT_AWARE
                    | crate::native_package_state::component_resolver::MATCH_DIRECT_BOOT_UNAWARE,
                user_id: 0,
                calling_uid: 1000,
            })
            .unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].package_name, "com.example.plain");
        assert_eq!(results[0].class_name, "com.example.plain.RoleActivity");
        assert_eq!(results[0].uid, 10_043);
        assert_eq!(results[0].component_flags, 0x20);
        assert_eq!(
            results[0].permission.as_deref(),
            Some("android.permission.BIND_ROLE_HOLDER")
        );
    }

    #[test]
    fn permission_controller_package_binder_enforces_app_id_and_typed_snapshot() {
        let calling_app_id =
            ThreadState::get_calling_uid() % crate::native_package_state::package_list::PER_USER_RANGE;
        let service = PackagePermissionControllerService::new_without_runtime_permissions_for_test(
            package_authority(),
            calling_app_id,
        )
        .unwrap();
        let snapshot = service
            .r#getOneTimePackageSnapshot(0, "com.example.plain")
            .unwrap()
            .unwrap();
        assert_eq!(snapshot.r#packageName, "com.example.plain");
        assert_eq!(snapshot.r#uid, 10_043);
        assert_eq!(snapshot.r#targetSdkVersion, 34);
        assert_eq!(
            snapshot.r#requestedPermissions,
            [
                "android.permission.CAMERA",
                "android.permission.RECORD_AUDIO"
            ]
        );
        let role = service
            .r#getRolePackageSnapshot(0, "com.example.updated")
            .unwrap()
            .unwrap();
        assert!(role.r#hasFactoryPackage);
        assert_eq!(
            role.r#factoryRequestedPermissions,
            ["android.permission.CAMERA"]
        );
        let flags = crate::native_package_state::component_resolver::MATCH_DEFAULT_ONLY
            | crate::native_package_state::component_resolver::MATCH_DIRECT_BOOT_AWARE
            | crate::native_package_state::component_resolver::MATCH_DIRECT_BOOT_UNAWARE;
        let components = service
            .r#queryRoleComponents(&AidlRoleComponentQuery {
                r#kind: AidlRoleComponentKind::ACTIVITY,
                r#action: "com.example.ROLE".to_owned(),
                r#categories: vec!["android.intent.category.DEFAULT".to_owned()],
                r#dataScheme: None,
                r#dataType: None,
                r#packageName: Some("com.example.plain".to_owned()),
                r#flags: i32::from_ne_bytes(flags.to_ne_bytes()),
                r#userId: 0,
            })
            .unwrap();
        assert_eq!(components.len(), 1);
        assert_eq!(components[0].r#className, "com.example.plain.RoleActivity");
        assert_eq!(
            service
                .r#getOneTimePackageSnapshot(-1, "com.example.plain")
                .unwrap_err()
                .exception_code(),
            ExceptionCode::ILLEGAL_ARGUMENT
        );

        let rejected_app_id =
            (calling_app_id + 1) % crate::native_package_state::package_list::PER_USER_RANGE;
        let rejected =
            PackagePermissionControllerService::new_without_runtime_permissions_for_test(
                package_authority(),
                rejected_app_id,
            )
            .unwrap();
        assert_eq!(
            rejected
                .r#getOneTimePackageSnapshot(0, "com.example.plain")
                .unwrap_err()
                .exception_code(),
            ExceptionCode::SECURITY
        );
    }
}
