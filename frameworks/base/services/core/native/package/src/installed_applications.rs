// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ComputerEngine.getInstalledApplications for Storage user-start and AppStandby idle-UID reads.
//! Snapshot selection remains in PMI; each branch filters against that one selected Computer.
#[cfg(target_os = "android")]
use native_framework::native_package_manager_internal_client;

use super::Computer;
use super::super::package_binder::{MetadataSources, PackageMetadataQuerySources};
use binder::{ExceptionCode, Status};
use native_framework::native_binder_process::{BinderCallingIdentity, BinderTransactionContext};
use native_package_manager_internal_client::InstalledApplication;

const MATCH_UNINSTALLED: i64 = 0x0000_2000;
const MATCH_ANY_USER: i64 = 0x0040_0000;
const MATCH_KNOWN: i64 = MATCH_UNINSTALLED | MATCH_ANY_USER;
const STORAGE_FLAGS: i64 = 0x004c_2000;

fn illegal_state(message: impl AsRef<str>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(message.as_ref()))
}

pub(crate) fn enforce_cross_user(sources: &PackageMetadataQuerySources, uid: i32, user: i32,
    require_same_user: bool, message: &str) -> binder::Result<()> {
    if (!require_same_user && uid / 100_000 == user) || matches!(uid, 0 | 1000) {
        return Ok(());
    }
    // The explicit UID determines exemptions; Context still checks the actual Binder caller.
    if (sources.check_calling_or_self_permission)("android.permission.INTERACT_ACROSS_USERS_FULL")? == 0
        || (sources.check_calling_or_self_permission)("android.permission.INTERACT_ACROSS_USERS")? == 0 {
        return Ok(());
    }
    let message = format!("{message}: UID {uid} requires android.permission.INTERACT_ACROSS_USERS_FULL or android.permission.INTERACT_ACROSS_USERS to access user {user}.");
    native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "PackageManager", &message);
    Err(Status::new_exception_str(ExceptionCode::SECURITY, Some(&message)))
}

impl Computer {
    pub(crate) fn installed_applications(&self, metadata: &MetadataSources, flags: i64,
        user_id: i32, calling_uid: i32) -> binder::Result<Vec<InstalledApplication>> {
        self.installed_applications_project(metadata, flags, user_id, calling_uid,
            |_, application| Ok(application))
    }

    /// PackageInfoUtils generation occurs at the selected entry, before advancing the same
    /// Computer's ArrayMap traversal. Other PMI consumers retain their existing projection.
    pub(crate) fn installed_applications_project<T>(&self, metadata: &MetadataSources, flags: i64,
        user_id: i32, calling_uid: i32,
        mut project: impl FnMut(&str, InstalledApplication) -> binder::Result<T>) -> binder::Result<Vec<T>> {
        let snapshot = &self.state;
        // getInstantAppPackageName consults SettingBase, including an isolated caller's owner,
        // before UserManager.exists. It does not load AppsFilter or SDK-sandbox metadata.
        let owner_uid = snapshot.uid_owners.normalize_calling_uid(calling_uid)
            .map_err(|error| illegal_state(error.to_string()))?;
        if let Ok(app_id) = u32::try_from(owner_uid % 100_000) {
            if snapshot.settings.shared_user_name(app_id).is_none() {
                if let Some(name) = snapshot.settings.active_package_names_for_app_id_in_membership_order(app_id).next() {
                    let instant = snapshot.user_states.state((owner_uid / 100_000) as u32, &name)
                        .unwrap_or_default().instant_app;
                    if instant {
                        if snapshot.packages.package(&name).is_none() {
                            return Err(Status::new_exception_str(ExceptionCode::NULL_POINTER,
                                Some("Instant PackageState.getPkg returned null")));
                        }
                        return Ok(Vec::new());
                    }
                }
            }
        }
        let sources = metadata.lock().map_err(|_| illegal_state("Package metadata source lock poisoned"))?
            .clone().ok_or_else(|| illegal_state("Package metadata sources missing before publication"))?;
        let Ok(user) = u32::try_from(user_id) else { return Ok(Vec::new()); };
        if !sources.users.exists(user).map_err(illegal_state)? { return Ok(Vec::new()); }
        if flags == 0 {
            return self.installed_applications_for_app_standby(&sources, user, user_id, calling_uid, project);
        }
        // Only the reached Storage and AppStandby flag sets are admitted here. Broader flags
        // may require additional generation consumers; do not silently project those away.
        if flags != STORAGE_FLAGS {
            return Err(illegal_state("Package installed-applications flags outside Storage consumer"));
        }
        let transaction = BinderTransactionContext::capture();
        let binder_uid = transaction.calling_uid() as i32;
        // updateFlagsForApplication -> updateFlagsForPackage: MATCH_ANY_USER always evaluates
        // Recents before permission, even for root/system. Both direct-boot bits are explicit,
        // so updateFlags performs no User unlocking query for this consumer.
        let recents = if (sources.is_caller_recents)(binder_uid).map_err(illegal_state)? {
            let _identity = BinderCallingIdentity::clear();
            let caller_user = transaction.calling_uid() / 100_000;
            (sources.current_user_id)()? == caller_user as i32
                && sources.users.is_same_profile_group(caller_user, user).map_err(illegal_state)?
        } else { false };
        enforce_cross_user(&sources, binder_uid, user_id, !recents,
            "MATCH_ANY_USER flag requires INTERACT_ACROSS_USERS permission")?;
        // Unlike getApplicationInfo, this entry has no second Recents exemption.
        enforce_cross_user(&sources, calling_uid, user_id, false, "get installed application info")?;

        let visibility = snapshot.visibility()?;
        let manifests = snapshot.manifests.as_ref().ok_or_else(|| illegal_state("Package manifests missing"))?;
        let apex = snapshot.active_apex_manifests.as_ref().ok_or_else(|| illegal_state("Package APEX snapshot missing"))?;
        let mut result = Vec::new();
        for (name, setting) in snapshot.settings.packages_in_array_map_order() {
            let effective_flags = if setting.is_system() { flags | MATCH_ANY_USER } else { flags };
            let active = snapshot.packages.package(name).is_some();
            let external_name = if active {
                let package = manifests.package(name)
                    .ok_or_else(|| illegal_state(format!("Active Package {name:?} lost its manifest")))?;
                if apex.package(name).is_some() { continue; }
                if snapshot.filter_shared_library_metadata(name, calling_uid, user).map_err(illegal_state)?
                    || visibility.filter_app_access(name, calling_uid, user, false)
                        .map_err(|error| illegal_state(error.to_string()))? { continue; }
                let state = snapshot.user_states.state(user, name).unwrap_or_default();
                if !state.installed && snapshot.visibility_state.is_hidden_until_installed(name) {
                    continue;
                }
                let available = effective_flags & MATCH_ANY_USER != 0 || (state.installed
                    && (effective_flags & MATCH_UNINSTALLED != 0
                        || !snapshot.user_states.registry(user).map_or(false, |state| state.is_hidden(name))));
                if !(available || setting.is_system() && effective_flags & MATCH_KNOWN != 0) {
                    continue;
                }
                if package.static_shared_library_name.is_some() {
                    package.manifest_package_name.clone()
                } else { package.package_name.clone() }
            } else {
                // generateApplicationInfoFromSettings checks User again, then applies the
                // explicit filter UID. Its generatePackageInfo fallback repeats User.exists
                // and shouldFilterApplication with the live Binder UID, on this SAME Computer.
                if !sources.users.exists(user).map_err(illegal_state)? { continue; }
                if snapshot.filter_shared_library_metadata(name, calling_uid, user).map_err(illegal_state)?
                    || visibility.filter_app_access(name, calling_uid, user, false)
                        .map_err(|error| illegal_state(error.to_string()))? { continue; }
                if !sources.users.exists(user).map_err(illegal_state)? { continue; }
                let fallback_uid = BinderTransactionContext::capture().calling_uid() as i32;
                if visibility.filter_app_access(name, fallback_uid, user, false)
                    .map_err(|error| illegal_state(error.to_string()))? { continue; }
                let state = snapshot.user_states.state(user, name).unwrap_or_default();
                let available = effective_flags & MATCH_ANY_USER != 0 || (state.installed
                    && (effective_flags & MATCH_UNINSTALLED != 0
                        || !snapshot.user_states.registry(user).map_or(false, |state| state.is_hidden(name))));
                if effective_flags & MATCH_UNINSTALLED == 0 || !available { continue; }
                // The fallback's new ApplicationInfo has hiddenUntilInstalled=false and uses
                // the setting name, not the absent parsed package's external-name conversion.
                name.to_owned()
            };
            result.push(project(name, InstalledApplication {
                uid: user_id.wrapping_mul(100_000).wrapping_add((setting.app_id() % 100_000) as i32),
                package_name: external_name,
            })?);
        }
        Ok(result)
    }

    /// AppStandby's reached PMI getInstalledApplications(0, user, Process.myUid) branch.
    /// ComputerEngine updates zero flags through the live User unlocking query before its
    /// explicit-caller cross-user check, then walks the same Settings ArrayMap snapshot.
    fn installed_applications_for_app_standby<T>(
        &self,
        sources: &PackageMetadataQuerySources,
        user: u32,
        user_id: i32,
        calling_uid: i32,
        mut project: impl FnMut(&str, InstalledApplication) -> binder::Result<T>,
    ) -> binder::Result<Vec<T>> {
        (sources.user_is_unlocking_or_unlocked)(user).map_err(illegal_state)?;
        enforce_cross_user(sources, calling_uid, user_id, false,
            "get installed application info")?;

        let snapshot = &self.state;
        let mut result = Vec::new();
        // flags=0 selects ComputerEngine's installed-only branch. The parsed AndroidPackage,
        // not a settings-only record or packages.list row, is its first per-entry gate.
        for (name, setting) in snapshot.settings.packages_in_array_map_order() {
            let Some(package) = snapshot.manifests.as_ref().and_then(|items| items.package(name))
                else { continue; };
            if snapshot.active_apex_manifests.as_ref()
                .map_or(false, |items| items.package(name).is_some()) {
                continue;
            }
            // Java's filterSharedLibPackage reads Binder.getCallingUid, while the following
            // shouldFilterApplication uses the explicit PMI callingUid argument.
            let binder_uid = BinderTransactionContext::capture().calling_uid() as i32;
            if snapshot.filter_shared_library_metadata(name, binder_uid, user)
                .map_err(illegal_state)?
                || snapshot.visibility()?.filter_app_access(name, calling_uid, user, false)
                    .map_err(|error| illegal_state(error.to_string()))? {
                continue;
            }
            let state = snapshot.user_states.state(user, name).unwrap_or_default();
            let hidden = snapshot.user_states.registry(user)
                .map_or(false, |states| states.is_hidden(name));
            if !state.installed || hidden { continue; }
            let package_name = if package.static_shared_library_name.is_some() {
                package.manifest_package_name.clone()
            } else {
                package.package_name.clone()
            };
            result.push(project(name, InstalledApplication {
                uid: user_id.wrapping_mul(100_000)
                    .wrapping_add((setting.app_id() % 100_000) as i32),
                package_name,
            })?);
        }
        Ok(result)
    }
}
