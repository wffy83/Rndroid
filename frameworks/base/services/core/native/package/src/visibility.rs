// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Package visibility wrapper matching `ComputerEngine.shouldFilterApplication`.
//!
//! Manifest relationships remain in `AppsFilterState`; this module owns Package's instant-access
//! grants and consumes narrow Permission, Role, UserManager, and ActivityManager facts.

use super::apps_filter::AppsFilterState;
use super::manifest::{ComponentKind, PackageManifest, PackageManifestRegistry};
use super::package_list::{PackageRegistry, PER_USER_RANGE};
use super::settings::PackageSettingsRegistry;
use super::uid_state::{app_id, is_sdk_sandbox_uid, UidOwnerError, UidOwnerRegistry};
use super::user_state::PackageUserStates;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

const FIRST_APPLICATION_UID: i32 = 10_000;
const SDK_SANDBOX_UID_OFFSET: i32 = 10_000;

/// Mutable runtime facts snapshotted with Package state.
#[derive(Clone, Debug, Default)]
pub struct PackageVisibilityState {
    hidden_until_installed: BTreeSet<String>,
    instant_access_grants: BTreeSet<(u32, u32, u32)>,
    // Both permissions are granted to a small subset of system app UIDs.
    access_instant_apps_uids: Vec<i32>,
    view_instant_apps_uids: Vec<i32>,
    default_home_packages: BTreeMap<u32, String>,
    app_prediction_service_package: Option<String>,
}

impl PackageVisibilityState {
    /// Applies Package's transient `hiddenUntilInstalled` state.
    pub fn set_hidden_until_installed(&mut self, package_name: impl Into<String>, hidden: bool) {
        let package_name = package_name.into();
        if hidden {
            self.hidden_until_installed.insert(package_name);
        } else {
            self.hidden_until_installed.remove(&package_name);
        }
    }

    /// Publishes the Permission owner result for `ACCESS_INSTANT_APPS`.
    pub fn set_access_instant_apps(&mut self, uid: i32, granted: bool) {
        update_uid_set(&mut self.access_instant_apps_uids, uid, granted);
    }

    /// Publishes the Permission owner result for `VIEW_INSTANT_APPS`.
    pub fn set_view_instant_apps(&mut self, uid: i32, granted: bool) {
        update_uid_set(&mut self.view_instant_apps_uids, uid, granted);
    }

    /// Publishes the Role/Package selected default home package for one user.
    pub fn set_default_home_package(&mut self, user_id: u32, package_name: Option<String>) {
        if let Some(package_name) = package_name.filter(|name| !name.is_empty()) {
            self.default_home_packages.insert(user_id, package_name);
        } else {
            self.default_home_packages.remove(&user_id);
        }
    }

    /// Publishes the configured app prediction service package.
    pub fn set_app_prediction_service_package(&mut self, package_name: Option<String>) {
        self.app_prediction_service_package = package_name.filter(|name| !name.is_empty());
    }

    /// Applies `InstantAppRegistry.grantInstantAccess` for a direct interaction.
    ///
    /// `view_browsable` is true only for an `ACTION_VIEW` intent containing
    /// `CATEGORY_BROWSABLE`, the one direct interaction that AOSP deliberately does not retain.
    pub fn grant_instant_access(
        &mut self,
        user_id: u32,
        recipient_app_id: u32,
        instant_app_id: u32,
        view_browsable: bool,
        packages: &PackageRegistry,
        user_states: &PackageUserStates,
    ) -> bool {
        let recipient_app_id = recipient_app_id % PER_USER_RANGE;
        let instant_app_id = instant_app_id % PER_USER_RANGE;
        if view_browsable
            || !is_installed_instant_app(instant_app_id, user_id, packages, user_states)
            || is_installed_instant_app(recipient_app_id, user_id, packages, user_states)
        {
            return false;
        }
        self.instant_access_grants
            .insert((user_id, recipient_app_id, instant_app_id))
    }

    /// Removes all Package-owned instant grants for a deleted user.
    pub fn remove_user(&mut self, user_id: u32) {
        self.instant_access_grants
            .retain(|(grant_user, _, _)| *grant_user != user_id);
        self.default_home_packages.remove(&user_id);
    }

    /// Removes grants involving an appId after its final package is removed.
    pub fn remove_app(&mut self, user_id: u32, app_id: u32) {
        let app_id = app_id % PER_USER_RANGE;
        self.instant_access_grants
            .retain(|(grant_user, recipient, instant)| {
                *grant_user != user_id || (*recipient != app_id && *instant != app_id)
            });
    }

    /// Removes runtime references that are keyed by an exact package name after its final
    /// Package setting disappears.
    ///
    /// AppId-scoped instant grants remain the responsibility of [`Self::remove_app`], because a
    /// shared UID can still retain the appId after one package is removed.
    pub fn remove_package(&mut self, package_name: &str) {
        self.hidden_until_installed.remove(package_name);
        self.default_home_packages
            .retain(|_, home_package| home_package != package_name);
        if self.app_prediction_service_package.as_deref() == Some(package_name) {
            self.app_prediction_service_package = None;
        }
    }

    /// PackageSetting's transient hidden-until-installed state, shared by visibility and
    /// PackageInfo/ApplicationInfo generation.
    pub fn is_hidden_until_installed(&self, package_name: &str) -> bool {
        self.hidden_until_installed.contains(package_name)
    }

    fn has_instant_access(&self, user_id: u32, recipient_app_id: u32, instant_app_id: u32) -> bool {
        self.instant_access_grants.contains(&(
            user_id,
            recipient_app_id % PER_USER_RANGE,
            instant_app_id % PER_USER_RANGE,
        ))
    }
}

fn update_uid_set(set: &mut Vec<i32>, uid: i32, enabled: bool) {
    match (set.binary_search(&uid), enabled) {
        (Err(index), true) => set.insert(index, uid),
        (Ok(index), false) => { set.remove(index); }
        _ => {}
    }
}

fn is_installed_instant_app(
    app_id: u32,
    user_id: u32,
    packages: &PackageRegistry,
    user_states: &PackageUserStates,
) -> bool {
    packages
        .packages_for_app_id(app_id)
        .iter()
        .filter_map(|name| user_states.state(user_id, name))
        .any(|state| state.installed && state.instant_app)
}

/// Binder caller identity after Android isolated-UID normalization.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageQueryCaller {
    raw_uid: i32,
    policy_uid: i32,
    user_id: u32,
    instant_package: Option<String>,
    sdk_sandbox_package: Option<String>,
}

impl PackageQueryCaller {
    /// User selected by the original Binder UID.
    pub fn user_id(&self) -> u32 {
        self.user_id
    }

    /// Whether `getInstantAppPackageName` resolves the caller.
    pub fn is_instant_app(&self) -> bool {
        self.instant_package.is_some()
    }

    /// Whether uninstalled filtering is bypassed for root/system/shell.
    pub fn bypasses_uninstalled_filter(&self) -> bool {
        matches!(self.policy_uid, 0 | 1000 | 2000)
    }
}

/// Read-only view that composes the AOSP Package visibility owners.
pub struct PackageVisibility<'a> {
    packages: &'a PackageRegistry,
    settings: &'a PackageSettingsRegistry,
    manifests: &'a PackageManifestRegistry,
    apex_manifests: Option<&'a PackageManifestRegistry>,
    user_states: &'a PackageUserStates,
    uid_owners: &'a UidOwnerRegistry,
    apps_filter: &'a AppsFilterState,
    runtime: &'a PackageVisibilityState,
}

impl<'a> PackageVisibility<'a> {
    /// Creates a view over one atomically published Package snapshot.
    pub fn new(
        packages: &'a PackageRegistry,
        settings: &'a PackageSettingsRegistry,
        manifests: &'a PackageManifestRegistry,
        user_states: &'a PackageUserStates,
        uid_owners: &'a UidOwnerRegistry,
        apps_filter: &'a AppsFilterState,
        runtime: &'a PackageVisibilityState,
    ) -> Self {
        Self {
            packages,
            settings,
            manifests,
            apex_manifests: None,
            user_states,
            uid_owners,
            apps_filter,
            runtime,
        }
    }

    /// Borrows container manifests from the same immutable Computer snapshot. This neither
    /// queries apexd nor merges/copies the original Package scan authorities.
    pub fn with_apex_manifests(mut self, manifests: Option<&'a PackageManifestRegistry>) -> Self {
        self.apex_manifests = manifests;
        self
    }

    fn manifest(&self, name: &str) -> Option<&PackageManifest> {
        self.manifests.package(name)
            .or_else(|| self.apex_manifests.and_then(|manifests| manifests.package(name)))
    }

    /// Resolves isolated ownership and the caller's instant-app identity.
    pub fn caller(&self, raw_uid: i32) -> Result<PackageQueryCaller, VisibilityError> {
        if raw_uid < 0 {
            return Err(VisibilityError::InvalidCallingUid(raw_uid));
        }
        let policy_uid = self
            .uid_owners
            .normalize_calling_uid(raw_uid)
            .map_err(VisibilityError::UidOwner)?;
        let user_id = u32::try_from(raw_uid / i32::try_from(PER_USER_RANGE).unwrap_or(100_000))
            .map_err(|_| VisibilityError::InvalidCallingUid(raw_uid))?;
        let policy_app_id = u32::try_from(app_id(policy_uid)).ok();
        let instant_package = policy_app_id.and_then(|policy_app_id| {
            if self.settings.shared_user_name(policy_app_id).is_some() {
                return None;
            }
            let names = self.packages.packages_for_app_id(policy_app_id);
            let [name] = names else {
                return None;
            };
            let setting = self.settings.package(name)?;
            (!setting.has_shared_user()
                && self
                    .user_states
                    .state(user_id, name)
                    .map(|state| state.instant_app)
                    .unwrap_or(false))
            .then(|| name.clone())
        });
        let sdk_sandbox_package = if is_sdk_sandbox_uid(raw_uid) {
            Some(
                self.uid_owners
                    .sdk_sandbox_package_name()
                    .ok_or(VisibilityError::MissingSdkSandboxPackageName)?
                    .to_owned(),
            )
        } else {
            None
        };
        Ok(PackageQueryCaller {
            raw_uid,
            policy_uid,
            user_id,
            instant_package,
            sdk_sandbox_package,
        })
    }

    /// Visibility used by `getApplicationInfo`/`getPackageInfo` with ordinary flags.
    pub fn application_visible(&self, package_name: &str, caller: &PackageQueryCaller) -> bool {
        self.is_active(package_name)
            && self
                .user_states
                .is_available_for_installed_query(caller.user_id, package_name)
            && !self.should_filter_application(package_name, caller, caller.user_id, false)
    }

    /// Visibility used by Package settings queries that include uninstalled packages.
    pub fn including_uninstalled_visible(
        &self,
        package_name: &str,
        caller: &PackageQueryCaller,
    ) -> bool {
        self.is_active(package_name)
            && self.user_states.contains_user(caller.user_id)
            && !self.should_filter_application(package_name, caller, caller.user_id, true)
    }

    /// Exact shared-UID wrapper used by `ComputerEngine.getNamesForUids`.
    pub fn shared_uid_name_visible(&self, app_id: u32, caller: &PackageQueryCaller) -> bool {
        if caller.is_instant_app() {
            return false;
        }
        let names = self.packages.packages_for_app_id(app_id);
        if names.is_empty()
            || names
                .iter()
                .all(|name| self.should_filter_application(name, caller, caller.user_id, false))
        {
            return false;
        }
        caller.bypasses_uninstalled_filter()
            || names.iter().any(|name| {
                self.user_states
                    .state(caller.user_id, name)
                    .map(|state| state.installed)
                    .unwrap_or(false)
                    || self.runtime.is_hidden_until_installed(name)
            })
    }

    /// `PackageManagerInternal.filterAppAccess` with a target user independent of the Binder
    /// caller's user. This is required by privileged AppOps callers checking another user's UID.
    pub fn filter_app_access(
        &self,
        package_name: &str,
        raw_calling_uid: i32,
        target_user_id: u32,
        filter_uninstalled: bool,
    ) -> Result<bool, VisibilityError> {
        let caller = self.caller(raw_calling_uid)?;
        Ok(self.should_filter_application(
            package_name,
            &caller,
            target_user_id,
            filter_uninstalled,
        ))
    }

    fn is_active(&self, package_name: &str) -> bool {
        self.packages.package(package_name).is_some()
            && self.settings.package(package_name).is_some()
            && self.manifest(package_name).is_some()
    }

    fn should_filter_application(
        &self,
        package_name: &str,
        caller: &PackageQueryCaller,
        target_user_id: u32,
        filter_uninstall: bool,
    ) -> bool {
        self.should_filter_application_component(
            package_name, caller, target_user_id, filter_uninstall, None,
        )
    }

    /// Computer's component-specific visibility, without a package-level instant-access grant.
    pub fn filter_component_access(
        &self,
        package_name: &str,
        class_name: &str,
        kind: ComponentKind,
        raw_calling_uid: i32,
        target_user_id: u32,
    ) -> Result<bool, VisibilityError> {
        let caller = self.caller(raw_calling_uid)?;
        Ok(self.should_filter_application_component(
            package_name, &caller, target_user_id, false, Some((class_name, Some(kind))),
        ))
    }

    /// Computer.canAccessComponent passes TYPE_UNKNOWN and filterUninstall=true.
    /// Keep a nonnull component distinct from application-level instant grants.
    pub fn can_access_component(&self, package: &str, class: &str, calling_uid: i32,
        user: u32) -> Result<bool, VisibilityError> {
        if self.settings.package(package).is_none() { return Ok(false); }
        let caller = self.caller(calling_uid)?;
        Ok(!self.should_filter_application_component(package,&caller,user,true,Some((class,None))))
    }

    fn should_filter_application_component(
        &self,
        package_name: &str,
        caller: &PackageQueryCaller,
        target_user_id: u32,
        filter_uninstall: bool,
        component: Option<(&str, Option<ComponentKind>)>,
    ) -> bool {
        let Some(setting) = self.settings.package(package_name) else {
            return caller.is_instant_app() || filter_uninstall || caller.sdk_sandbox_package.is_some();
        };
        let target_app_id = setting.app_id() % PER_USER_RANGE;
        let target_state = self
            .user_states
            .state(target_user_id, package_name)
            .unwrap_or_default();

        if caller.sdk_sandbox_package.is_some() {
            let client_uid = caller.raw_uid - SDK_SANDBOX_UID_OFFSET;
            if uid_for_user(target_user_id, target_app_id) == Some(client_uid) {
                return false;
            }
        }
        if filter_uninstall
            && !caller.bypasses_uninstalled_filter()
            && !self.runtime.is_hidden_until_installed(package_name)
            && !target_state.installed
        {
            return true;
        }
        if self.is_same_app(package_name, target_app_id, caller) {
            return false;
        }
        if caller.is_instant_app() {
            if target_state.instant_app {
                return true;
            }
            let Some(manifest) = self.manifest(package_name) else {
                return true;
            };
            if let Some((class_name, kind)) = component {
                if manifest.instrumentation_components.get(class_name)
                    .and_then(|target| target.as_deref())
                    .map_or(false, |target| self.package_is_same_app(target, caller))
                {
                    return false;
                }
                // ComputerEngine.isComponentVisibleToInstantApp: receivers deliberately use
                // implicit exposure, whereas activities require explicit exposure.
                return !manifest.components.iter().any(|entry| {
                    if entry.class_name != class_name || kind.map_or(false,|kind|entry.kind!=kind) {
                        return false;
                    }
                    let visible = entry.flags & 0x0010_0000 != 0;
                    let implicit = entry.flags & 0x0020_0000 != 0;
                    visible && match entry.kind {
                        ComponentKind::Activity => !implicit,
                        ComponentKind::Receiver => kind.is_some() && implicit,
                        ComponentKind::Service | ComponentKind::Provider => true,
                    }
                });
            }
            return !manifest.visible_to_instant_apps;
        }
        if target_state.instant_app {
            if self.can_view_instant_apps(caller, target_user_id) {
                return false;
            }
            if component.is_some() {
                return true;
            }
            let Ok(calling_app_id) = u32::try_from(app_id(caller.policy_uid)) else {
                return true;
            };
            return !self
                .runtime
                .has_instant_access(target_user_id, calling_app_id, target_app_id);
        }
        self.apps_filter
            .should_filter_application_for_setting(caller.policy_uid, package_name, target_app_id, target_user_id)
    }

    fn can_view_instant_apps(&self, caller: &PackageQueryCaller, target_user_id: u32) -> bool {
        if caller.policy_uid < FIRST_APPLICATION_UID
            || self
                .runtime
                .access_instant_apps_uids
                .binary_search(&caller.raw_uid).is_ok()
        {
            return true;
        }
        if self
            .runtime
            .view_instant_apps_uids
            .binary_search(&caller.raw_uid).is_err()
        {
            return false;
        }
        self.runtime
            .default_home_packages
            .get(&target_user_id)
            .map(|package| self.package_is_same_app(package, caller))
            .unwrap_or(false)
            || self
                .runtime
                .app_prediction_service_package
                .as_deref()
                .map(|package| self.package_is_same_app(package, caller))
                .unwrap_or(false)
    }

    /// ComputerEngine.isInstantAppInternalBody. This shares the same Package
    /// caller normalization, instant-access grants and canViewInstantApps facts;
    /// an unavailable package is legitimately false, not an empty owner registry.
    pub fn instant_package_visible_to_caller(&self, package_name: &str,
        raw_uid: i32, user: u32) -> Result<bool, VisibilityError> {
        let caller = self.caller(raw_uid)?;
        let Some(setting) = self.settings.package(package_name) else { return Ok(false); };
        let allowed = self.package_is_same_app(package_name, &caller)
            || self.can_view_instant_apps(&caller, user)
            || self.runtime.has_instant_access(user, caller.policy_uid as u32 % PER_USER_RANGE,
                setting.app_id() % PER_USER_RANGE);
        Ok(allowed && self.user_states.state(user, package_name).map_or(false, |state| state.instant_app))
    }

    /// ComputerEngine.currentToCanonicalPackageNames on this SAME Computer.
    /// Its visibility predicate is not shouldFilterApplication and does not
    /// query a user's enabled state or mutate the original rename authority.
    pub fn canonical_package_names(&self, names: &[String], raw_uid: i32)
        -> Result<Vec<String>, VisibilityError> {
        let caller = self.caller(raw_uid)?;
        if caller.is_instant_app() { return Ok(names.to_vec()); }
        let user = caller.user_id();
        let can_view = self.can_view_instant_apps(&caller, user);
        let mut result = vec![String::new(); names.len()];
        // Array elements are evaluated in the original reverse order.
        for index in (0..names.len()).rev() {
            let name = &names[index];
            let real_name = self.settings.package(name)
                .and_then(|_| self.settings.boot_package_real_name(name));
            let translate = match (self.settings.package(name), real_name.as_ref()) {
                (Some(setting), Some(_)) => {
                    !self.user_states.state(user, name).map_or(false, |state| state.instant_app)
                        || can_view || self.runtime.has_instant_access(user,
                            raw_uid as u32 % PER_USER_RANGE, setting.app_id())
                },
                _ => false,
            };
            result[index] = if translate { real_name.expect("same real-name guard") } else { name.clone() };
        }
        Ok(result)
    }

    fn is_same_app(
        &self,
        package_name: &str,
        target_app_id: u32,
        caller: &PackageQueryCaller,
    ) -> bool {
        if let Some(sdk_package) = caller.sdk_sandbox_package.as_deref() {
            package_name == sdk_package
        } else {
            u32::try_from(app_id(caller.policy_uid)).ok() == Some(target_app_id)
        }
    }

    fn package_is_same_app(&self, package_name: &str, caller: &PackageQueryCaller) -> bool {
        let Some(setting) = self.settings.package(package_name) else {
            return false;
        };
        self.is_same_app(package_name, setting.app_id() % PER_USER_RANGE, caller)
    }
}

fn uid_for_user(user_id: u32, app_id: u32) -> Option<i32> {
    let uid = user_id
        .checked_mul(PER_USER_RANGE)?
        .checked_add(app_id % PER_USER_RANGE)?;
    i32::try_from(uid).ok()
}

/// Invalid or incomplete caller/owner facts for an application query.
#[derive(Debug)]
pub enum VisibilityError {
    /// Android Binder UIDs are nonnegative.
    InvalidCallingUid(i32),
    /// ActivityManager has not published an isolated caller owner.
    UidOwner(UidOwnerError),
    /// PackageManager has not published the exact SDK sandbox service package.
    MissingSdkSandboxPackageName,
}

impl fmt::Display for VisibilityError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidCallingUid(uid) => write!(formatter, "invalid Binder calling UID {uid}"),
            Self::UidOwner(error) => error.fmt(formatter),
            Self::MissingSdkSandboxPackageName => {
                write!(
                    formatter,
                    "SDK sandbox service package has not been discovered"
                )
            }
        }
    }
}

impl std::error::Error for VisibilityError {}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::apps_filter::AppsFilterConfig;
    use super::super::manifest::PackageManifest;
    use super::super::user_state::PackageUserStateRegistry;

    fn fixture() -> (
        PackageRegistry,
        PackageSettingsRegistry,
        PackageManifestRegistry,
        PackageUserStates,
        UidOwnerRegistry,
        AppsFilterState,
        PackageVisibilityState,
    ) {
        let packages = PackageRegistry::parse(
            concat!(
                "android 1000 0 /data/android default:targetSdkVersion=34 none 0 1 0 @system\n",
                "instant 10001 0 /data/instant default:targetSdkVersion=34 none 0 1 0 @system\n",
                "exposed 10002 0 /data/exposed default:targetSdkVersion=34 none 0 1 0 @system\n",
                "blocked 10003 0 /data/blocked default:targetSdkVersion=29 none 0 1 0 @system\n",
                "hidden 10004 0 /data/hidden default:targetSdkVersion=34 none 0 1 0 @system\n",
                "com.android.sdksandbox 10107 0 /data/sandbox default:targetSdkVersion=34 none 0 1 0 @system\n",
                "client 10042 0 /data/client default:targetSdkVersion=34 none 0 1 0 @system\n",
            )
            .as_bytes(),
        )
        .unwrap();
        let settings = PackageSettingsRegistry::parse(
            br#"<packages>
                <package name="android" codePath="/android.apk" publicFlags="1" privateFlags="0" userId="1000"/>
                <package name="instant" codePath="/instant.apk" publicFlags="0" privateFlags="0" userId="10001"/>
                <package name="exposed" codePath="/exposed.apk" publicFlags="0" privateFlags="0" userId="10002"/>
                <package name="blocked" codePath="/blocked.apk" publicFlags="0" privateFlags="0" userId="10003"/>
                <package name="hidden" codePath="/hidden.apk" publicFlags="0" privateFlags="0" userId="10004"/>
                <package name="com.android.sdksandbox" codePath="/sandbox.apk" publicFlags="1" privateFlags="0" userId="10107"/>
                <package name="client" codePath="/client.apk" publicFlags="0" privateFlags="0" userId="10042"/>
            </packages>"#
                .as_slice(),
        )
        .unwrap();
        let mut manifests = PackageManifestRegistry::default();
        for name in [
            "android",
            "instant",
            "exposed",
            "blocked",
            "hidden",
            "com.android.sdksandbox",
            "client",
        ] {
            manifests
                .insert(PackageManifest {
                    package_name: name.to_owned(),
                    visible_to_instant_apps: name == "exposed",
                    ..PackageManifest::default()
                })
                .unwrap();
        }
        let apps_filter = AppsFilterState::build(
            &packages,
            &settings,
            &manifests,
            AppsFilterConfig::default(),
        )
        .unwrap();
        let mut user_states = PackageUserStates::default();
        user_states.insert(
            0,
            PackageUserStateRegistry::parse(
                br#"<package-restrictions>
                    <pkg name="instant" instant-app="true"/>
                    <pkg name="hidden" inst="false"/>
                </package-restrictions>"#
                    .as_slice(),
            )
            .unwrap(),
        );
        let mut uid_owners = UidOwnerRegistry::default();
        uid_owners
            .set_sdk_sandbox_package("com.android.sdksandbox", 10_107)
            .unwrap();
        (
            packages,
            settings,
            manifests,
            user_states,
            uid_owners,
            apps_filter,
            PackageVisibilityState::default(),
        )
    }

    #[test]
    fn instant_caller_sees_only_same_app_and_explicitly_exposed_normal_apps() {
        let (packages, settings, mut manifests, users, owners, filter, runtime) = fixture();
        let mut exposed = manifests.package("exposed").unwrap().clone();
        exposed.components.push(super::super::manifest::ManifestComponent {
            kind: ComponentKind::Provider,
            class_name: "exposed.Provider".to_owned(),
            process_name: "exposed".into(),
            enabled: true,
            direct_boot_aware: false,
            flags: 0x0010_0000,
            activity_theme_resource_id: 0,
            activity_launch_mode: 0,
            activity_soft_input_mode: 0,
            activity_config_changes: 0,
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
            activity_min_aspect_ratio_bits: 0, activity_parent_activity_name: None,
            foreground_service_type: 0,
            service_presentation: None,
            permission: None,
            meta_data: Default::default(),
            label_resource_id: 0,
            non_localized_label: None,
            exported: true,
            visible_to_instant_apps: true,
            authorities: Box::default(),
            provider: None,
            split_name: None,
            attribution_tags: Box::default(),
            intent_filters: Default::default(),
            intent_filter_presentation: Default::default(),
        });
        exposed.instrumentation_components.insert(
            "exposed.Instrumentation".to_owned(), Some("instant".to_owned()),
        );
        manifests.upsert_reconciled(exposed).unwrap();
        let visibility = PackageVisibility::new(
            &packages, &settings, &manifests, &users, &owners, &filter, &runtime,
        );
        let caller = visibility.caller(10_001).unwrap();
        assert!(caller.is_instant_app());
        assert!(visibility.application_visible("instant", &caller));
        assert!(visibility.application_visible("exposed", &caller));
        assert!(!visibility.application_visible("blocked", &caller));
        assert!(!visibility.filter_component_access(
            "exposed", "exposed.Provider", ComponentKind::Provider, 10_001, 0,
        ).unwrap());
        assert!(visibility.filter_component_access(
            "exposed", "exposed.Unexposed", ComponentKind::Provider, 10_001, 0,
        ).unwrap());
        assert!(!visibility.filter_component_access(
            "exposed", "exposed.Instrumentation", ComponentKind::Provider, 10_001, 0,
        ).unwrap());
    }

    #[test]
    fn full_app_needs_instant_grant_or_privileged_viewer_role() {
        let (packages, settings, manifests, users, owners, filter, mut runtime) = fixture();
        {
            let visibility = PackageVisibility::new(
                &packages, &settings, &manifests, &users, &owners, &filter, &runtime,
            );
            let caller = visibility.caller(10_003).unwrap();
            assert!(!visibility.application_visible("instant", &caller));
        }
        assert!(!runtime.grant_instant_access(0, 10_003, 10_001, true, &packages, &users));
        assert!(runtime.grant_instant_access(0, 10_003, 10_001, false, &packages, &users));
        let visibility = PackageVisibility::new(
            &packages, &settings, &manifests, &users, &owners, &filter, &runtime,
        );
        assert!(visibility.application_visible("instant", &visibility.caller(10_003).unwrap()));

        // Instant-access grants expose the package, not its components.
        assert!(visibility.filter_component_access(
            "instant", "instant.Provider", ComponentKind::Provider, 10_003, 0,
        ).unwrap());
        assert!(!visibility.filter_component_access(
            "instant", "instant.Provider", ComponentKind::Provider, 1000, 0,
        ).unwrap());

        runtime.remove_app(0, 10_001);
        runtime.set_view_instant_apps(10_003, true);
        runtime.set_default_home_package(0, Some("blocked".to_owned()));
        let visibility = PackageVisibility::new(
            &packages, &settings, &manifests, &users, &owners, &filter, &runtime,
        );
        assert!(visibility.application_visible("instant", &visibility.caller(10_003).unwrap()));
    }

    #[test]
    fn sdk_sandbox_and_uninstalled_wrappers_follow_computer_engine_order() {
        let (packages, settings, manifests, mut users, owners, filter, mut runtime) = fixture();
        let visibility = PackageVisibility::new(
            &packages, &settings, &manifests, &users, &owners, &filter, &runtime,
        );
        let sandbox = visibility.caller(20_042).unwrap();
        assert!(visibility.application_visible("client", &sandbox));
        assert!(visibility.application_visible("com.android.sdksandbox", &sandbox));
        assert!(!visibility.application_visible("blocked", &sandbox));

        let app = visibility.caller(10_003).unwrap();
        assert!(!visibility.application_visible("hidden", &app));
        assert!(!visibility.including_uninstalled_visible("hidden", &app));
        runtime.set_hidden_until_installed("hidden", true);
        let visibility = PackageVisibility::new(
            &packages, &settings, &manifests, &users, &owners, &filter, &runtime,
        );
        assert!(
            visibility.including_uninstalled_visible("hidden", &visibility.caller(10_003).unwrap())
        );
        assert!(visibility.including_uninstalled_visible("hidden", &visibility.caller(0).unwrap()));

        users.insert(0, PackageUserStateRegistry::parse(
            br#"<package-restrictions><pkg name="blocked" inst="true" hidden="true"/>
            </package-restrictions>"#.as_slice()).unwrap());
        let visibility = PackageVisibility::new(
            &packages, &settings, &manifests, &users, &owners, &filter, &runtime,
        );
        // Own-app and root visibility do not bypass PackageInfo's flags=0 availability check.
        for uid in [10_003, 0, 1000] {
            let caller = visibility.caller(uid).unwrap();
            assert!(!visibility.application_visible("blocked", &caller));
            assert!(visibility.including_uninstalled_visible("blocked", &caller));
        }
        assert!(!users.is_available_for_installed_query(10, "blocked"));
    }
}
