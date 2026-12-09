// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ComputerEngine.getInstalledPackages: selected ordinary and known-package metadata paths.
//! One original Computer is retained across live User/Context/Permission calls; no Package
//! lock spans those calls. The caller, not this owner, decides INSTALL_PACKAGES grants.
use super::{installed_applications::enforce_cross_user, Computer};
use super::super::package_binder::MetadataSources;
use crate::native_package_state::manifest::PackageManifest;
use std::collections::BTreeSet;
use binder::{ExceptionCode, Status};
use native_framework::native_binder_process::{BinderCallingIdentity, BinderTransactionContext};
use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
    NativeInstalledPackageInfo::NativeInstalledPackageInfo;

const PERMISSIONS_KNOWN_DIRECT_BOOT: i64 = 0x004c_3000;
const GET_PERMISSIONS: i64 = 0x1000;
const MATCH_ALL: i64 = 0x0002_0000;
const MATCH_SYSTEM_ONLY: i64 = 0x0010_0000;
const MATCH_UNINSTALLED: i64 = 0x0000_2000;
const MATCH_ANY_USER: i64 = 0x0040_0000;
const SHORTCUT_DIRECT_BOOT: i64 = 0x000c_2200;

fn illegal_state(message: impl AsRef<str>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(message.as_ref()))
}

// Both PackageInfo queries use the same permission order and derived flag bits.
fn project_requested_permissions(
    manifest: &PackageManifest,
    grants: &BTreeSet<String>,
) -> (Option<Vec<Option<String>>>, Option<Vec<i32>>) {
    let requests = &manifest.requested_permissions;
    if requests.is_empty() {
        return (None, None);
    }
    let mut names = Vec::with_capacity(requests.names().len());
    let mut flags = Vec::with_capacity(requests.names().len());
    for (name, parsed_flags) in requests.names().iter().zip(requests.flags()) {
        names.push(Some(name.clone()));
        flags.push(
            1 | if grants.contains(name) { 2 } else { 0 }
              | (parsed_flags & 0x10000)
              | if manifest.implicit_permissions.contains(name) { 4 } else { 0 },
        );
    }
    (Some(names), Some(flags))
}

impl Computer {
    /// Same ComputerEngine.getPackageInfo for Launcher/IconCache's original nullable UTF16
    /// key. Unlike ApplicationInfo's path this entry has no Recents cross-user exemption.
    pub(crate) fn package_info_original(&self, metadata: &MetadataSources,
        package_name: Option<&[u16]>, flags: i64, user_id: i32)
        -> binder::Result<Option<native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
            NativePackageInfo::NativePackageInfo>> {
        let sources = metadata.lock().map_err(|_| illegal_state("Package metadata lock poisoned"))?
            .clone().ok_or_else(|| illegal_state("Package metadata sources missing"))?;
        let Ok(user) = u32::try_from(user_id) else { return Ok(None); };
        if !sources.users.exists(user).map_err(illegal_state)? { return Ok(None); }
        if !matches!(flags, 0 | MATCH_UNINSTALLED | SHORTCUT_DIRECT_BOOT) {
            return Err(Status::new_exception_str(ExceptionCode::UNSUPPORTED_OPERATION,
                Some("Original IconCache PackageInfo flags are not paired")));
        }
        let caller = BinderTransactionContext::capture().calling_uid() as i32;
        let mut flags = flags;
        if flags & MATCH_UNINSTALLED != 0 && caller / 100_000 == 0
            && sources.users.system_user_has_profile().map_err(illegal_state)? {
            flags |= MATCH_ANY_USER;
        }
        // Original updateFlags still consults the live user when neither Direct Boot flag
        // is present. Its result does not become a second stored Package/User fact.
        if flags & 0x000c_0000 == 0 {
            (sources.user_is_unlocking_or_unlocked)(user).map_err(illegal_state)?;
        }
        enforce_cross_user(&sources, caller, user_id, false, "get package info")?;
        let Some(package_name) = package_name else { return Ok(None); };
        let Ok(package_name) = String::from_utf16(package_name) else {
            // Manifest/Settings keys are scalar XML strings, so this exact non-scalar key
            // cannot match; all original live User/permission preamble above still ran.
            return Ok(None);
        };
        let snapshot = &self.state;
        let name = snapshot.resolve_internal_package_name(&package_name, None, caller)
            .map_err(illegal_state)?;
        let manifests = snapshot.manifests.as_ref().ok_or_else(|| illegal_state("Package manifests missing"))?;
        let manifest = manifests.package(&name);
        if snapshot.active_apex_manifests.as_ref().ok_or_else(|| illegal_state("Package APEX snapshot missing"))?
            .package(&name).is_some() { return Ok(None); }
        let Some(setting) = snapshot.settings.package(&name) else { return Ok(None); };
        if manifest.is_none() && flags & (MATCH_UNINSTALLED | MATCH_ANY_USER) == 0 { return Ok(None); }
        if manifest.is_none() && snapshot.packages.package(&name).is_some() {
            return Err(illegal_state("Active PackageInfo package lost its manifest"));
        }
        if snapshot.filter_shared_library_metadata(&name, caller, user).map_err(illegal_state)? {
            return Ok(None);
        }
        let visibility = snapshot.visibility()?;
        if visibility.filter_app_access(&name, caller, user, false)
            .map_err(|error| illegal_state(error.to_string()))? { return Ok(None); }
        if !sources.users.exists(user).map_err(illegal_state)? { return Ok(None); }
        if visibility.filter_app_access(&name,
            BinderTransactionContext::capture().calling_uid() as i32, user, false)
            .map_err(|error| illegal_state(error.to_string()))? { return Ok(None); }
        let state = snapshot.user_states.state(user, &name).unwrap_or_default();
        if flags & MATCH_UNINSTALLED != 0 && setting.is_system() { flags |= MATCH_ANY_USER; }
        if manifest.is_some() && !state.installed && snapshot.visibility_state.is_hidden_until_installed(&name) {
            return Ok(None);
        }
        let available = flags & MATCH_ANY_USER != 0 || state.installed
            && (flags & MATCH_UNINSTALLED != 0 || !snapshot.user_states.registry(user)
                .map_or(false, |states| states.is_hidden(&name)));
        if !available { return Ok(None); }
        super::super::launcher_apps_consumer::package_info_from_snapshot(snapshot, &name, flags as u32, user)
            .map(Some).map_err(native_binder_failure_sdk::callback_failure_to_status)
    }

    /// PackageManager.getInstalledPackages for IconCache and GameManager. Projection happens
    /// at the existing generation point, while this SAME immutable Computer remains alive.
    pub(crate) fn installed_package_infos(&self, metadata: &MetadataSources,
        flags: i64, user_id: i32)
        -> binder::Result<Vec<native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
            NativePackageInfo::NativePackageInfo>> {
        if !matches!(flags, 0 | MATCH_UNINSTALLED | SHORTCUT_DIRECT_BOOT) {
            return Err(Status::new_exception_str(ExceptionCode::UNSUPPORTED_OPERATION,
                Some("Installed PackageInfo flags are not paired")));
        }
        self.installed_packages_project(metadata, flags, user_id, |name, _| {
            super::super::launcher_apps_consumer::package_info_from_snapshot(&self.state, name,
                flags as u32, user_id as u32)
                .map_err(native_binder_failure_sdk::callback_failure_to_status)
        })
    }

    /// ComputerEngine.getPackageInfoInternalBody for one named GET_PERMISSIONS request. This
    /// does not enumerate installed packages, and preserves the same snapshot/Permission owner.
    pub(crate) fn package_permissions_as_user(&self, metadata: &MetadataSources,
        package_name: &str, user_id: i32) -> binder::Result<Option<NativeInstalledPackageInfo>> {
        let snapshot = &self.state;
        let sources = metadata.lock().map_err(|_| illegal_state("Package metadata lock poisoned"))?
            .clone().ok_or_else(|| illegal_state("Package metadata sources missing"))?;
        let Ok(user) = u32::try_from(user_id) else { return Ok(None); };
        if !sources.users.exists(user).map_err(illegal_state)? { return Ok(None); }
        (sources.user_is_unlocking_or_unlocked)(user).map_err(illegal_state)?;
        let caller = BinderTransactionContext::capture().calling_uid() as i32;
        enforce_cross_user(&sources, caller, user_id, false, "get package info")?;
        let name = snapshot.resolve_internal_package_name(package_name, None, caller)
            .map_err(illegal_state)?;
        if snapshot.packages.package(&name).is_none() { return Ok(None); }
        let setting = match snapshot.settings.package(&name) {
            Some(setting) => setting, None => return Ok(None),
        };
        if snapshot.active_apex_manifests.as_ref()
            .ok_or_else(|| illegal_state("Package APEX snapshot missing"))?
            .package(&name).is_some() { return Ok(None); }
        if snapshot.filter_shared_library_metadata(&name, caller, user)
            .map_err(illegal_state)? { return Ok(None); }
        let visibility = snapshot.visibility()?;
        if visibility.filter_app_access(&name, caller, user, false)
            .map_err(|error| illegal_state(error.to_string()))? { return Ok(None); }
        if !sources.users.exists(user).map_err(illegal_state)?
            || visibility.filter_app_access(&name,
                BinderTransactionContext::capture().calling_uid() as i32, user, false)
                .map_err(|error| illegal_state(error.to_string()))?
            || !snapshot.user_states.is_available_for_installed_query(user, &name) {
            return Ok(None);
        }
        let manifests = snapshot.manifests.as_ref()
            .ok_or_else(|| illegal_state("Package manifests missing"))?;
        let manifest = manifests.package(&name)
            .ok_or_else(|| illegal_state(format!("Active Package {name:?} lost its manifest")))?;
        if !manifest.permission_definitions.is_empty() {
            sources.permissions.installed_permissions(&name).map_err(illegal_state)?;
        }
        let grants = if !manifest.requested_permissions.is_empty() {
            sources.permissions.granted_permissions(&name, user).map_err(illegal_state)?
        } else { Default::default() };
        let (requested_permissions, requested_permissions_flags) =
            project_requested_permissions(manifest, &grants);
        let external_name = if manifest.static_shared_library_name.is_some() {
            manifest.manifest_package_name.clone()
        } else { manifest.package_name.clone() };
        let uid = user.wrapping_mul(100_000).wrapping_add(setting.app_id() % 100_000) as i32;
        Ok(Some(NativeInstalledPackageInfo { packageName: external_name,
            requestedPermissions: requested_permissions,
            requestedPermissionsFlags: requested_permissions_flags, hasApplicationInfo: true,
            applicationUid: uid, applicationTargetSdkVersion: manifest.target_sdk_version,
            applicationInstalled: snapshot.user_states.state(user, &name).unwrap_or_default().installed,
            applicationIsVendor: setting.is_vendor(), applicationIsOem: setting.is_oem(),
            applicationIsProduct: setting.is_product() }))
    }

    pub(crate) fn installed_package_permissions(&self, metadata: &MetadataSources,
        flags: i64, user_id: i32) -> binder::Result<Vec<NativeInstalledPackageInfo>> {
        self.installed_packages_project(metadata, flags, user_id, |_, info| Ok(info))
    }

    /// Same generated PackageInfo traversal, allowing its original same-Computer consumer to
    /// retain other fields at generation time. Existing permission consumers use the identity
    /// projection above; no query/filter/order or mutable Package state is copied here.
    pub(crate) fn installed_packages_project<T>(&self, metadata: &MetadataSources,
        flags: i64, user_id: i32,
        mut project: impl FnMut(&str, NativeInstalledPackageInfo) -> binder::Result<T>)
        -> binder::Result<Vec<T>> {
        let snapshot = &self.state;
        let transaction = BinderTransactionContext::capture();
        let caller = transaction.calling_uid() as i32;
        // getInstantAppPackageName precedes User.exists and does not initialize AppsFilter.
        let owner_uid = snapshot.uid_owners.normalize_calling_uid(caller)
            .map_err(|error| illegal_state(error.to_string()))?;
        if let Ok(app_id) = u32::try_from(owner_uid % 100_000) {
            if snapshot.settings.shared_user_name(app_id).is_none() {
                if let Some(name) = snapshot.settings
                    .active_package_names_for_app_id_in_membership_order(app_id).next() {
                    if snapshot.user_states.state((owner_uid / 100_000) as u32, &name)
                        .unwrap_or_default().instant_app {
                        if snapshot.packages.package(&name).is_none() {
                            return Err(Status::new_exception_str(ExceptionCode::NULL_POINTER,
                                Some("Instant PackageState.getPkg returned null")));
                        }
                        return Ok(Vec::new());
                    }
                }
            }
        }
        let sources = metadata.lock().map_err(|_| illegal_state("Package metadata lock poisoned"))?
            .clone().ok_or_else(|| illegal_state("Package metadata sources missing"))?;
        let Ok(user) = u32::try_from(user_id) else { return Ok(Vec::new()); };
        if !sources.users.exists(user).map_err(illegal_state)? { return Ok(Vec::new()); }
        if !matches!(flags, 0 | PERMISSIONS_KNOWN_DIRECT_BOOT | GET_PERMISSIONS | MATCH_ALL | MATCH_SYSTEM_ONLY | MATCH_UNINSTALLED | SHORTCUT_DIRECT_BOOT) {
            return Err(Status::new_exception_str(ExceptionCode::UNSUPPORTED_OPERATION,
                Some("Installed PackageInfo generation flags are not implemented")));
        }
        let known = flags == PERMISSIONS_KNOWN_DIRECT_BOOT;
        let match_uninstalled = flags == MATCH_UNINSTALLED || flags == SHORTCUT_DIRECT_BOOT;
        let list_uninstalled = known || match_uninstalled;
        let mut match_any_user = flags & MATCH_ANY_USER != 0;
        if known {
            // updateFlagsForPackage: explicit MATCH_ANY_USER evaluates Recents even for system;
            // both direct-boot bits are present, so no User unlocking query is performed.
            let recents = if (sources.is_caller_recents)(caller).map_err(illegal_state)? {
                let _identity = BinderCallingIdentity::clear();
                let calling_user = transaction.calling_uid() / 100_000;
                (sources.current_user_id)()? == calling_user as i32
                    && sources.users.is_same_profile_group(calling_user, user)
                        .map_err(illegal_state)?
            } else { false };
            enforce_cross_user(&sources, caller, user_id, !recents,
                "MATCH_ANY_USER flag requires INTERACT_ACROSS_USERS permission")?;
        } else {
            // updateFlagsForPackage's system-caller/profile special case runs
            // before the original updateFlags live unlocking query.
            if match_uninstalled && caller / 100_000 == 0
                && sources.users.system_user_has_profile().map_err(illegal_state)? {
                match_any_user = true;
            }
            // updateFlagsForPackage adds one direct-boot match bit from the live User owner.
            if flags & 0x000c_0000 != 0x000c_0000 {
                (sources.user_is_unlocking_or_unlocked)(user).map_err(illegal_state)?;
            }
        }
        enforce_cross_user(&sources, caller, user_id, false, "get installed packages")?;

        let manifests = snapshot.manifests.as_ref()
            .ok_or_else(|| illegal_state("Package manifests missing"))?;
        let apex = snapshot.active_apex_manifests.as_ref()
            .ok_or_else(|| illegal_state("Package APEX snapshot missing"))?;
        let visibility = snapshot.visibility()?;
        let mut rows = Vec::new();
        // MATCH_KNOWN_PACKAGES walks Settings ArrayMap. Otherwise mPackages is an ArrayMap
        // of parsed packages: replay the SAME snapshot's accepted insertion sequence through
        // Package's original signed-String-hash/collision-order primitive, not scan or lexical
        // iteration. This is a query projection, not another package authority or cache.
        let names = if list_uninstalled {
            snapshot.settings.packages_in_array_map_order()
                .map(|(name, _)| name.to_owned()).collect::<Vec<_>>()
        } else {
            let active = snapshot.permission_boot_scan_order.as_ref()
                .ok_or_else(|| illegal_state("Package active scan order missing"))?;
            let mut names = Vec::with_capacity(active.len());
            for name in active {
                crate::native_package_state::android_collections::insert_array_order(&mut names, name.clone());
            }
            names
        };
        for name in &names {
            let name = name.as_str();
            let setting = snapshot.settings.package(name)
                .ok_or_else(|| illegal_state(format!("Package order entry {name:?} missing Setting")))?;
            let manifest = manifests.package(name);
            // The active sequence names parsed packages, not packages.list runtime rows or
            // available Native APP artifacts. A missing parsed fact must abort this whole
            // enumeration, never silently shrink AppSearch's destructive prune keep-set.
            if !list_uninstalled && manifest.is_none() {
                return Err(illegal_state(format!("Active Package {name:?} lost its manifest")));
            }
            if flags & MATCH_SYSTEM_ONLY != 0 && !setting.is_system() { continue; }
            if apex.package(name).is_some() { continue; }
            if snapshot.filter_shared_library_metadata(name, caller, user).map_err(illegal_state)?
                || visibility.filter_app_access(name, caller, user, false)
                    .map_err(|error| illegal_state(error.to_string()))? {
                continue;
            }
            // generatePackageInfo repeats the live user and snapshot visibility checks.
            if !sources.users.exists(user).map_err(illegal_state)? { continue; }
            let generation_caller = BinderTransactionContext::capture().calling_uid() as i32;
            if visibility.filter_app_access(name, generation_caller, user, false)
                .map_err(|error| illegal_state(error.to_string()))? {
                continue;
            }
            let state = snapshot.user_states.state(user, name).unwrap_or_default();
            let generation_any_user = match_any_user || match_uninstalled && setting.is_system();
            if match_uninstalled {
                // generatePackageInfo applies MATCH_ANY_USER to system settings;
                // other packages must still be installed. MATCH_UNINSTALLED
                // admits hidden installed packages, unlike the flags=0 path.
                if !generation_any_user && !state.installed { continue; }
            } else if !known && (!state.installed || snapshot.user_states.registry(user)
                .map_or(false, |states| states.is_hidden(name))) { continue; }
            if manifest.is_none() && snapshot.packages.package(name).is_some() {
                return Err(illegal_state(format!("Active Package {name:?} lost its manifest")));
            }
            let (package_name, requested_permissions, requested_permissions_flags,
                target_sdk_version) = if let Some(manifest) = manifest {
                // Original GET_PERMISSIONS calls happen before ApplicationInfo availability.
                if flags & GET_PERMISSIONS != 0 && !manifest.permission_definitions.is_empty() {
                    sources.permissions.installed_permissions(name).map_err(illegal_state)?;
                }
                let grants = if flags & GET_PERMISSIONS != 0 && !manifest.requested_permissions.is_empty() {
                    sources.permissions.granted_permissions(name, user).map_err(illegal_state)?
                } else { Default::default() };
                if !state.installed && snapshot.visibility_state.is_hidden_until_installed(name) {
                    continue;
                }
                let external_name = if manifest.static_shared_library_name.is_some() {
                    manifest.manifest_package_name.clone()
                } else { manifest.package_name.clone() };
                let (names, permission_flags) = if flags & GET_PERMISSIONS != 0 {
                    project_requested_permissions(manifest, &grants)
                } else {
                    (None, None)
                };
                (external_name, names, permission_flags, manifest.target_sdk_version)
            } else {
                // The original settings-only PackageInfo has null requestedPermissions and
                // a generated default ApplicationInfo. MATCH_ANY_USER makes it available.
                (name.to_owned(), None, None, 0)
            };
            // Both generation branches above produce a nonnull ApplicationInfo for these
            // flags; retain an explicit nullable projection for the real consumer's check.
            let uid = user.wrapping_mul(100_000).wrapping_add(setting.app_id() % 100_000) as i32;
            rows.push(project(name, NativeInstalledPackageInfo { packageName: package_name,
                requestedPermissions: requested_permissions,
                requestedPermissionsFlags: requested_permissions_flags,
                hasApplicationInfo: true, applicationUid: uid,
                applicationInstalled: state.installed,
                applicationTargetSdkVersion: target_sdk_version,
                applicationIsVendor: setting.is_vendor(), applicationIsOem: setting.is_oem(),
                applicationIsProduct: setting.is_product() })?);
        }
        Ok(rows)
    }

    /// ComputerEngine.getPackagesHoldingPermissions for the notification pull's flags=0.
    /// This entry has no getInstalledPackages instant-caller preflight. It walks original
    /// Package Settings order and checks permissions before generating each matching row.
    pub(crate) fn packages_holding_permissions(&self, metadata: &MetadataSources,
        permissions: &[String], flags: i64, user_id: i32)
        -> binder::Result<Vec<NativeInstalledPackageInfo>> {
        let sources = metadata.lock().map_err(|_| illegal_state("Package metadata lock poisoned"))?
            .clone().ok_or_else(|| illegal_state("Package metadata sources missing"))?;
        let Ok(user) = u32::try_from(user_id) else { return Ok(Vec::new()); };
        if !sources.users.exists(user).map_err(illegal_state)? { return Ok(Vec::new()); }
        if flags != 0 {
            return Err(Status::new_exception_str(ExceptionCode::UNSUPPORTED_OPERATION,
                Some("Packages holding permissions flags outside notification consumer")));
        }
        (sources.user_is_unlocking_or_unlocked)(user).map_err(illegal_state)?;
        let caller = BinderTransactionContext::capture().calling_uid() as i32;
        // This original entry requires FULL for a different user; unlike the installed list,
        // INTERACT_ACROSS_USERS alone does not authorize it.
        if caller / 100_000 != user_id && !matches!(caller, 0 | 1000)
            && (sources.check_calling_or_self_permission)("android.permission.INTERACT_ACROSS_USERS_FULL")? != 0 {
            let message = format!("get packages holding permissions: UID {caller} requires android.permission.INTERACT_ACROSS_USERS_FULL to access user {user_id}.");
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                "PackageManager", &message);
            return Err(Status::new_exception_str(ExceptionCode::SECURITY, Some(&message)));
        }
        let snapshot = &self.state;
        let manifests = snapshot.manifests.as_ref().ok_or_else(|| illegal_state("Package manifests missing"))?;
        let apex = snapshot.active_apex_manifests.as_ref().ok_or_else(|| illegal_state("Package APEX snapshot missing"))?;
        let visibility = snapshot.visibility()?;
        let mut result = Vec::new();
        for (name, setting) in snapshot.settings.packages_in_array_map_order() {
            if snapshot.packages.package(name).is_none() { continue; }
            let mut matched = Vec::new();
            for permission in permissions {
                if sources.permissions.check_package_permission(Some(name), Some(permission), user_id)? == 0 {
                    matched.push(Some(permission.clone()));
                }
            }
            if matched.is_empty() { continue; }
            // generatePackageInfo's checks are after the permission loop, not a preliminary
            // filtering of packages whose permission query would otherwise be observable.
            if !sources.users.exists(user).map_err(illegal_state)? { continue; }
            let generation_caller = BinderTransactionContext::capture().calling_uid() as i32;
            if visibility.filter_app_access(name, generation_caller, user, false)
                .map_err(|error| illegal_state(error.to_string()))?
                || !snapshot.user_states.is_available_for_installed_query(user, name)
                || apex.package(name).is_some() { continue; }
            let manifest = manifests.package(name)
                .ok_or_else(|| illegal_state(format!("Active Package {name:?} lost its manifest")))?;
            let package_name = if manifest.static_shared_library_name.is_some() {
                manifest.manifest_package_name.clone()
            } else { manifest.package_name.clone() };
            let uid = user.wrapping_mul(100_000).wrapping_add(setting.app_id() % 100_000) as i32;
            result.push(NativeInstalledPackageInfo { packageName: package_name,
                requestedPermissions: Some(matched), requestedPermissionsFlags: None,
                hasApplicationInfo: true, applicationUid: uid,
                applicationInstalled: snapshot.user_states.state(user, name).unwrap_or_default().installed,
                applicationTargetSdkVersion: manifest.target_sdk_version,
                applicationIsVendor: setting.is_vendor(), applicationIsOem: setting.is_oem(),
                applicationIsProduct: setting.is_product() });
        }
        Ok(result)
    }
}
