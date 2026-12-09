// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PackageManager facts consumed by API-34 OverlayManagerService reconciliation.
//!
//! This is the Package half of `PackageManagerHelper.initializeForUser` plus OverlayConfig.
//! OverlayManager still owns per-user enablement, priority mutations, fabricated overlays,
//! overlays.xml, idmap lifecycle, and Resources invalidation.

use super::{PackageApexFacts, PackageSnapshot, PackageSnapshotAuthority};
pub(crate) use native_framework::native_overlay_config::SystemOverlayConfiguration as PackageOverlayConfiguration;
use native_framework::native_overlay_config::{read_system_configurations, SystemOverlayPackage};
use crate::native_package_state::manifest::PackageManifestRegistry;
use crate::native_package_state::package_list::PER_USER_RANGE;
use crate::native_package_state::scanner::ActiveApex;
use crate::native_package_state::settings::PackageSettingsRegistry;
use crate::native_package_state::user_state::OverlayPaths;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{c_char, c_void, CStr, CString};
use std::fmt;
use std::path::{Component, Path};
use std::sync::{Arc, RwLock, Weak};

const PLATFORM_PACKAGE_NAME: &str = "android";

type NativeOverlayableActorCallback = unsafe extern "C" fn(*mut c_void, *const c_char) -> bool;

extern "C" {
    fn native_package_read_overlayable_actor(
        target_apk: *const c_char,
        overlayable_name: *const c_char,
        callback: NativeOverlayableActorCallback,
        context: *mut c_void,
        error_buffer: *mut c_char,
        error_buffer_size: usize,
    ) -> i32;
}

/// Immutable SystemConfig inputs required for idmap policy calculation.
///
/// The implementation delegates to the process-shared API-34 SystemConfig snapshot. Package
/// neither parses its XML nor retains a second named-actor/config-signature registry.
pub trait PackageOverlaySystemConfigSource: Send + Sync {
    /// Package named by `<overlay-config-signature>`, or `None` for authoritative absence.
    fn overlay_config_signature_package(&self) -> Result<Option<String>, String>;

    /// Resolves an exact raw namespace/name pair through SystemConfig's named actors.
    fn named_actor_package(
        &self,
        namespace: &str,
        actor_name: &str,
    ) -> Result<Option<String>, String>;
}

/// One active target package in PackageManager's API-34 ArrayMap order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageOverlayTargetFacts {
    package_name: String,
    resource_package_name: String,
    package_version_code: i64,
    uid: u32,
    base_apk_path: String,
}

impl PackageOverlayTargetFacts {
    /// Active Package setting name used as OverlayManager's target key.
    pub fn package_name(&self) -> &str {
        &self.package_name
    }
    /// Manifest resource package identity.
    pub fn resource_package_name(&self) -> &str {
        &self.resource_package_name
    }
    /// Exact installed long version code.
    pub fn package_version_code(&self) -> i64 {
        self.package_version_code
    }
    /// Full per-user Package UID.
    pub fn uid(&self) -> u32 {
        self.uid
    }
    /// Canonical active base APK path supplied to idmap2 by OverlayManager.
    pub fn base_apk_path(&self) -> &str {
        &self.base_apk_path
    }
}

/// Package facts, not IdmapManager policy decisions. Overlay owns the bitmask and enforcement.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageOverlayPolicyInputs {
    /// Manifest target SDK.
    pub target_sdk_version: i32,
    /// Package scan partition flags, retained independently as in PackageState.
    pub is_system: bool,
    /// Vendor partition scan flag.
    pub is_vendor: bool,
    /// Product partition scan flag.
    pub is_product: bool,
    /// ODM partition scan flag.
    pub is_odm: bool,
    /// OEM partition scan flag.
    pub is_oem: bool,
    /// System-ext partition scan flag.
    pub is_system_ext: bool,
    /// Scan-time exact platform signature fact, not legacy checkSignatures.
    pub platform_signed: bool,
    /// Package checkSignatures result for the target and overlay.
    pub target_signatures_match: bool,
    /// Package checkSignatures result for the vetted system config-signature package.
    pub config_signatures_match: bool,
    /// Raw target overlayable actor; Overlay handles the original IOException fallback.
    pub target_overlayable_actor: Result<Option<String>, String>,
}

/// Complete Package/OverlayConfig facts for one installed APK overlay.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageOverlayPackageFacts {
    package_name: String,
    target_package_name: String,
    target_overlayable_name: Option<String>,
    base_code_path: String,
    category: Option<String>,
    mutable: bool,
    configured_enabled: bool,
    priority: i32,
    policy_inputs: PackageOverlayPolicyInputs,
    overlay_replacing: bool,
    system_update_uninstall: bool,
}

impl PackageOverlayPackageFacts {
    /// APK overlay identity; ordinary APK overlays have no fabricated overlay name.
    pub fn package_name(&self) -> &str {
        &self.package_name
    }
    /// Manifest target package.
    pub fn target_package_name(&self) -> &str {
        &self.target_package_name
    }
    /// Optional manifest target overlayable name.
    pub fn target_overlayable_name(&self) -> Option<&str> {
        self.target_overlayable_name.as_deref()
    }
    /// Canonical active overlay base APK path.
    pub fn base_code_path(&self) -> &str {
        &self.base_code_path
    }
    /// Raw manifest overlay category.
    pub fn category(&self) -> Option<&str> {
        self.category.as_deref()
    }
    /// OverlayConfig mutability, defaulting to `true` when unconfigured.
    pub fn mutable(&self) -> bool {
        self.mutable
    }
    /// OverlayConfig default-enabled state, defaulting to `false` when unconfigured.
    pub fn configured_enabled(&self) -> bool {
        self.configured_enabled
    }
    /// OverlayConfig global index, or `Integer.MAX_VALUE` when unconfigured.
    pub fn priority(&self) -> i32 {
        self.priority
    }
    /// Original Package inputs for Overlay-owned IdmapManager policy calculation.
    pub fn policy_inputs(&self) -> &PackageOverlayPolicyInputs {
        &self.policy_inputs
    }
    /// Package replacement fact; full inventory snapshots are not replacement events.
    pub fn overlay_replacing(&self) -> bool {
        self.overlay_replacing
    }
    /// System-update-uninstall fact; false outside that exact lifecycle event.
    pub fn system_update_uninstall(&self) -> bool {
        self.system_update_uninstall
    }
    /// Package inventory contains only APK overlays; fabricated overlays remain Overlay-owned.
    pub fn fabricated(&self) -> bool {
        false
    }
}

#[derive(Clone)]
struct PackageOverlayAuthorityIdentity(Weak<RwLock<PackageSnapshot>>);

impl fmt::Debug for PackageOverlayAuthorityIdentity {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("PackageOverlayAuthorityIdentity")
    }
}

impl PartialEq for PackageOverlayAuthorityIdentity {
    fn eq(&self, other: &Self) -> bool {
        Weak::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for PackageOverlayAuthorityIdentity {}

/// Complete immutable Package generation for one live Android user.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageOverlayUserSnapshot {
    authority_identity: PackageOverlayAuthorityIdentity,
    package_generation: u64,
    user_id: u32,
    targets: Vec<PackageOverlayTargetFacts>,
    overlays: Vec<PackageOverlayPackageFacts>,
}

impl PackageOverlayUserSnapshot {
    /// Nonzero Package generation binding every row and later Resources joins.
    pub fn package_generation(&self) -> u64 {
        self.package_generation
    }
    /// Android user whose installed Package state was projected.
    pub fn user_id(&self) -> u32 {
        self.user_id
    }
    /// Complete installed target-package facts in Package ArrayMap order.
    pub fn targets(&self) -> &[PackageOverlayTargetFacts] {
        &self.targets
    }
    /// Complete installed APK-overlay facts in Package ArrayMap order.
    pub fn overlays(&self) -> &[PackageOverlayPackageFacts] {
        &self.overlays
    }
}

/// Narrow live source over Package's snapshot plus process-shared SystemConfig facts.
#[derive(Clone)]
pub struct PackageOverlayFactsSource {
    package: PackageSnapshotAuthority,
    system_config: Arc<dyn PackageOverlaySystemConfigSource>,
}

/// PackageManagerInternal.setEnabledOverlayPackages result; OMS dispatches notifications later.
#[derive(Clone, Debug)]
pub struct PackageOverlayPathsUpdate {
    /// Committed Package generation, unchanged when paths already matched.
    pub package_generation: u64,
    /// Direct targets and shared-library consumers whose ApplicationInfo paths changed.
    pub updated_packages: BTreeSet<String>,
    /// Original missing-target result, not a substitute for an empty successful update.
    pub invalid_packages: BTreeSet<String>,
}

impl PackageOverlayFactsSource {
    /// The installed and parsed package state observed by the original OverlayActorEnforcer.
    pub fn actor_package_state(&self, name: &str, user_id: u32)
        -> Result<Option<(bool, bool, std::path::PathBuf)>, String> {
        let live = self.package.snapshot.read().map_err(|_| "Package overlay actor lock poisoned".to_owned())?;
        let Some(setting) = live.settings.package(name) else { return Ok(None); };
        let Some(manifest) = live.manifests.as_ref().and_then(|manifests| manifests.package(name))
            else { return Ok(None); };
        if !live.user_states.state(user_id, name).unwrap_or_default().installed { return Ok(None); }
        Ok(Some((manifest.debuggable, setting.is_system(), manifest.base_apk_path.clone())))
    }

    /// Original PackageManagerHelper.getPackagesForUid for actor identity comparison.
    pub fn actor_calling_packages(&self, calling_uid: i32) -> Result<Vec<String>, String> {
        let uid = u32::try_from(calling_uid).map_err(|_| "negative Overlay actor UID".to_owned())?;
        let user_id = uid / PER_USER_RANGE;
        let live = self.package.snapshot.read().map_err(|_| "Package overlay actor lock poisoned".to_owned())?;
        Ok(live.settings.active_package_names_for_app_id_in_membership_order(uid % PER_USER_RANGE)
            .filter(|name| live.user_states.state(user_id, name).unwrap_or_default().installed)
            .collect())
    }

    /// Original filterAppAccess(target, receiving UID, userId, filterUninstalled=false).
    pub fn filter_overlay_broadcast_access(&self, target: &str, uid: i32, user_id: u32) -> Result<bool, String> {
        let live = self.package.snapshot.read().map_err(|_| "Package overlay visibility lock poisoned".to_owned())?;
        live.visibility().map_err(|error| error.to_string())?
            .filter_app_access(target, uid, user_id, false).map_err(|error| error.to_string())
    }

    /// Original PackageManagerHelper.doesTargetDefineOverlayable from the target APK.
    pub fn target_defines_overlayable(&self, target_apk: &Path) -> Result<bool, String> {
        read_overlayable(target_apk, None).map(|(found, _)| found)
    }

    /// Original PackageManagerHelper.getOverlayableForTarget's nullable compiled actor.
    pub fn target_overlayable_actor(&self, target_apk: &Path, name: &str) -> Result<Option<String>, String> {
        overlayable_actor(target_apk, name)
    }

    /// Original PackageManagerInternal.getTargetPackageNames: all parsed non-overlay packages,
    /// independent of this user's installed state (the original userId parameter is unused).
    pub fn target_package_names(
        &self,
        projection: &PackageOverlayUserSnapshot,
    ) -> Result<Vec<String>, String> {
        let snapshot = self
            .package
            .snapshot
            .read()
            .map_err(|_| "Package target names read lock poisoned".to_owned())?;
        if snapshot.generation != projection.package_generation
            || !Weak::ptr_eq(
                &projection.authority_identity.0,
                &Arc::downgrade(&self.package.snapshot),
            )
        {
            return Err("Package Overlay target names projection is stale".to_owned());
        }
        let manifests = snapshot
            .manifests
            .as_ref()
            .ok_or_else(|| "Package manifests unavailable for overlay targets".to_owned())?;
        Ok(snapshot
            .settings
            .packages_in_array_map_order()
            .filter_map(|(name, _)| {
                manifests
                    .package(name)
                    .filter(|manifest| manifest.overlay_target.is_none())
                    .map(|_| name.to_owned())
            })
            .collect())
    }

    /// Commits OMS-selected paths to PackageUserState under Package's existing mutation lock.
    /// Selection, idmap operations, persistence and notifications remain outside this lock.
    pub fn set_enabled_overlay_packages(
        &self,
        projection: &PackageOverlayUserSnapshot,
        pending: &[(String, OverlayPaths)],
    ) -> Result<PackageOverlayPathsUpdate, String> {
        self.package.mutation_lock.with_lock(|| {
            let mut live = self
                .package
                .snapshot
                .write()
                .map_err(|_| "Package Overlay snapshot write lock poisoned".to_owned())?;
            if live.generation != projection.package_generation
                || !Weak::ptr_eq(
                    &projection.authority_identity.0,
                    &Arc::downgrade(&self.package.snapshot),
                )
            {
                return Err("Package Overlay path update projection is stale".to_owned());
            }
            let manifests = live.manifests.as_ref().ok_or_else(|| {
                "Package manifest authority unavailable for overlay update".to_owned()
            })?;
            let libraries = live.shared_libraries.as_ref().ok_or_else(|| {
                "Package shared-library authority unavailable for overlay update".to_owned()
            })?;
            let user = live
                .user_states
                .registry(projection.user_id)
                .ok_or_else(|| "Package Overlay user no longer exists".to_owned())?;
            let mut updated = BTreeSet::new();
            let mut invalid = BTreeSet::new();
            let mut dependencies: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
            for (target, paths) in pending {
                let Some(target_manifest) = manifests.package(target) else {
                    invalid.insert(target.clone());
                    continue;
                };
                if live.settings.package(target).is_none() {
                    invalid.insert(target.clone());
                    continue;
                }
                if user.overlay_paths(target) == Some(paths) {
                    continue;
                }
                for library in &target_manifest.library_names {
                    // Original PMS requests VERSION_UNDEFINED here: no static/SDK expansion.
                    if libraries.unversioned(library).is_none() {
                        continue;
                    }
                    for (dependent, _) in live.settings.packages_in_array_map_order() {
                        if !live
                            .user_states
                            .is_available_for_installed_query(projection.user_id, dependent)
                        {
                            continue;
                        }
                        let Some(manifest) = manifests.package(dependent) else { continue };
                        // ComputerEngine.getPackagesUsingSharedLibrary's unversioned branch.
                        // SYSTEM_UID is the original in-process caller (no app visibility filter).
                        if !(manifest.uses_libraries.contains(library)
                            || manifest.uses_optional_libraries.contains(library))
                        {
                            continue;
                        }
                        let current = user.shared_library_overlay_paths(dependent, library);
                        if current == Some(paths) || (current.is_none() && paths.is_empty()) {
                            continue;
                        }
                        dependencies
                            .entry(target.clone())
                            .or_default()
                            .push((dependent.to_owned(), library.clone()));
                        updated.insert(dependent.to_owned());
                    }
                }
                if !(user.overlay_paths(target).is_none() && paths.is_empty()) {
                    updated.insert(target.clone());
                }
            }
            if !updated.is_empty() {
                let mut working = live.clone();
                let user = working
                    .user_states
                    .registry_mut(projection.user_id)
                    .expect("user checked in same Package transaction");
                // Preserve PMS's two-pass transaction: all decisions use the old Computer.
                for (target, paths) in pending {
                    if !updated.contains(target) {
                        continue;
                    }
                    user.set_overlay_paths(target, Some(paths.clone()));
                    if let Some(dependents) = dependencies.get(target) {
                        for (dependent, library) in dependents {
                            user.set_shared_library_overlay_paths(
                                dependent,
                                library,
                                Some(paths.clone()),
                            );
                        }
                    }
                }
                // Overlay paths change ApplicationInfo resources, not the installed Package/
                // process-image identity. Do not invalidate every unrelated generation-bound
                // consumer; resource revalidation compares the actual per-user paths below.
                live.replace_live_state(working);
            }
            Ok(PackageOverlayPathsUpdate {
                package_generation: live.generation,
                updated_packages: updated,
                invalid_packages: invalid,
            })
        })
    }

    pub(crate) fn new(
        package: PackageSnapshotAuthority,
        system_config: Arc<dyn PackageOverlaySystemConfigSource>,
    ) -> Self {
        Self {
            package,
            system_config,
        }
    }

    /// Projects API-34 `PackageManagerHelper.initializeForUser` and OverlayConfig facts.
    pub fn user_snapshot(
        &self,
        user_id: u32,
        expected_package_generation: Option<u64>,
    ) -> Result<PackageOverlayUserSnapshot, String> {
        // SystemConfig is a separate shared owner: do not call it with the Package lock held.
        let config_signature_package = self.system_config.overlay_config_signature_package()?;
        let snapshot = self
            .package
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned for Overlay facts".to_owned())?;
        if snapshot.generation == 0
            || expected_package_generation
                .map_or(false, |generation| generation != snapshot.generation)
        {
            return Err("Package Overlay generation is absent or stale".to_owned());
        }
        package_overlay_user_snapshot(
            &snapshot,
            user_id,
            config_signature_package.as_deref(),
            PackageOverlayAuthorityIdentity(Arc::downgrade(&self.package.snapshot)),
        )
    }

    /// Resolves named actors through the original process-shared SystemConfig.
    pub fn named_actor_package(
        &self,
        namespace: &str,
        actor_name: &str,
    ) -> Result<Option<String>, String> {
        self.system_config
            .named_actor_package(namespace, actor_name)
    }

    /// System-server PackageManagerHelper checkSignatures, including rotation compatibility.
    /// Caller identity/visibility remain at the external Package API; this source is not an RPC.
    pub fn signatures_matching(
        &self,
        first: &str,
        second: &str,
        projection: &PackageOverlayUserSnapshot,
    ) -> Result<bool, String> {
        let snapshot =
            self.package.snapshot.read().map_err(|_| {
                "Package snapshot read lock poisoned for Overlay signatures".to_owned()
            })?;
        if snapshot.generation != projection.package_generation
            || !Weak::ptr_eq(
                &projection.authority_identity.0,
                &Arc::downgrade(&self.package.snapshot),
            )
        {
            return Err("Package Overlay signature projection is stale".to_owned());
        }
        Ok(snapshot
            .settings
            .package(first)
            .zip(snapshot.settings.package(second))
            .map_or(false, |(first, second)| {
                first.signatures_match_for_legacy_api(second)
            }))
    }

    /// Revalidates a projection against the same boot instance and live generation.
    pub fn user_snapshot_is_current(
        &self,
        projection: &PackageOverlayUserSnapshot,
    ) -> Result<bool, String> {
        if projection.package_generation == 0
            || !Weak::ptr_eq(
                &projection.authority_identity.0,
                &Arc::downgrade(&self.package.snapshot),
            )
        {
            return Ok(false);
        }
        Ok(self
            .package
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned for Overlay revalidation".to_owned())?
            .generation
            == projection.package_generation)
    }
}

pub(crate) fn complete_overlay_configurations(
    settings: &PackageSettingsRegistry,
    manifests: &PackageManifestRegistry,
    apk_apex_modules: &BTreeMap<String, PackageApexFacts>,
    active_apexes: &[ActiveApex],
) -> Result<BTreeMap<String, PackageOverlayConfiguration>, String> {
    // InitAppsHelper supplies parsed system packages and the original installed APEX location.
    // Core OverlayConfig, not Package or the Zygote scanner, interprets config.xml and assigns
    // static fallback/default state and global ordering.
    let mut packages = Vec::new();
    for (package_name, setting) in settings.packages_in_array_map_order() {
        let Some(manifest) = manifests.package(package_name) else { continue };
        let Some(target) = &manifest.overlay_target else { continue };
        if !setting.is_system() {
            continue;
        }
        let preinstalled_apex_path = apk_apex_modules.get(package_name).and_then(|module| {
            active_apexes
                .iter()
                .find(|apex| apex.module_name() == module.module_name())
                .map(|apex| apex.preinstalled_path().to_owned())
        });
        packages.push(SystemOverlayPackage {
            package_name: package_name.to_owned(),
            target_package_name: target.to_owned(),
            target_sdk_version: manifest.target_sdk_version,
            is_static: manifest.overlay_is_static,
            priority: manifest.overlay_priority,
            path: manifest.base_apk_path.clone(),
            preinstalled_apex_path,
        });
    }
    read_system_configurations(packages).map_err(|error| error.to_string())
}

fn package_overlay_user_snapshot(
    snapshot: &PackageSnapshot,
    user_id: u32,
    config_signature_package: Option<&str>,
    authority_identity: PackageOverlayAuthorityIdentity,
) -> Result<PackageOverlayUserSnapshot, String> {
    let user = snapshot
        .user_states
        .registry(user_id)
        .ok_or_else(|| format!("Android user {user_id} has no Package state"))?;
    let manifests = snapshot
        .manifests
        .as_ref()
        .ok_or_else(|| "Package manifest authority is unavailable for Overlay facts".to_owned())?;
    let configurations = snapshot
        .overlay_configurations
        .as_ref()
        .ok_or_else(|| "Package system OverlayConfig authority is unavailable".to_owned())?;
    // KnownPackages.PACKAGE_OVERLAY_CONFIG_SIGNATURE filters to installed system packages;
    // an absent/non-system declaration yields no known package, not a startup failure.
    let config_signature_setting = config_signature_package
        .and_then(|name| snapshot.settings.package(name))
        .filter(|setting| setting.is_system());
    let platform = snapshot
        .settings
        .package(PLATFORM_PACKAGE_NAME)
        .ok_or_else(|| {
            "Package platform signing authority is unavailable for Overlay facts".to_owned()
        })?;

    let mut targets = Vec::new();
    let mut overlays = Vec::new();
    let mut seen = BTreeSet::new();
    for (package_name, setting) in snapshot.settings.packages_in_array_map_order() {
        // A failed boot scan keeps its nullable PackageSetting until the original cleanup task;
        // it is not an installed overlay/target and has no PackageInfo to project.
        let Some(manifest) = manifests.package(package_name) else { continue; };
        let package = snapshot.packages.package(package_name).ok_or_else(|| {
            format!("Overlay Package setting {package_name:?} has no runtime record")
        })?;
        let state = user.state(package_name);
        if !state.installed {
            continue;
        }
        if !seen.insert(package_name) {
            return Err(format!(
                "duplicate Overlay Package setting {package_name:?}"
            ));
        }
        if setting.app_id() >= PER_USER_RANGE
            || package.app_id() != setting.app_id()
            || package.version_code != setting.version_code()
            || setting.version_code() != manifest.version_code
        {
            return Err(format!(
                "Overlay package {package_name:?} has inconsistent identity or version facts"
            ));
        }
        let uid = user_id
            .checked_mul(PER_USER_RANGE)
            .and_then(|base| base.checked_add(setting.app_id()))
            .ok_or_else(|| format!("Overlay package {package_name:?} UID overflow"))?;
        let base_apk_path = canonical_path(&manifest.base_apk_path)?;
        targets.push(PackageOverlayTargetFacts {
            package_name: package_name.to_owned(),
            resource_package_name: manifest.manifest_package_name.clone(),
            package_version_code: manifest.version_code,
            uid,
            base_apk_path: base_apk_path.clone(),
        });
        let Some(target_package_name) = manifest.overlay_target.as_ref() else {
            continue;
        };
        let configuration = configurations.get(package_name);
        let target_setting = snapshot.settings.package(target_package_name);
        let target_overlayable_actor = match manifest.overlay_target_name.as_deref() {
            Some(name) => match manifests.package(target_package_name) {
                Some(target) => overlayable_actor(&target.base_apk_path, name),
                None => Ok(None),
            },
            None => Ok(None),
        };
        let policy_inputs = PackageOverlayPolicyInputs {
            target_sdk_version: manifest.target_sdk_version,
            is_system: setting.is_system(),
            is_vendor: setting.is_vendor(),
            is_product: setting.is_product(),
            is_odm: setting.is_odm(),
            is_oem: setting.is_oem(),
            is_system_ext: setting.is_system_ext(),
            platform_signed: package_name == PLATFORM_PACKAGE_NAME
                || platform.signatures_match_exactly(setting),
            target_signatures_match: target_setting.map_or(false, |target| {
                target.signatures_match_for_legacy_api(setting)
            }),
            config_signatures_match: config_signature_setting.map_or(false, |config| {
                config.signatures_match_for_legacy_api(setting)
            }),
            target_overlayable_actor,
        };
        overlays.push(PackageOverlayPackageFacts {
            package_name: package_name.to_owned(),
            target_package_name: target_package_name.clone(),
            target_overlayable_name: manifest.overlay_target_name.clone(),
            base_code_path: base_apk_path,
            category: manifest.overlay_category.clone(),
            mutable: configuration.map_or(true, |value| value.mutable),
            configured_enabled: configuration.map_or(false, |value| value.enabled),
            priority: configuration.map_or(i32::MAX, |value| value.priority),
            policy_inputs,
            overlay_replacing: false,
            system_update_uninstall: false,
        });
    }
    Ok(PackageOverlayUserSnapshot {
        authority_identity,
        package_generation: snapshot.generation,
        user_id,
        targets,
        overlays,
    })
}

fn overlayable_actor(target_apk: &Path, overlayable_name: &str) -> Result<Option<String>, String> {
    let (found, actor) = read_overlayable(target_apk, Some(overlayable_name))?;
    if found {
        actor.map(Some).ok_or_else(|| "overlayable actor bridge omitted a found value".to_owned())
    } else { Ok(None) }
}

fn read_overlayable(target_apk: &Path, overlayable_name: Option<&str>) -> Result<(bool, Option<String>), String> {
    let target_apk = target_apk
        .to_str()
        .filter(|path| canonical_absolute_path(path))
        .ok_or_else(|| "Overlay target APK path is not canonical UTF-8".to_owned())?;
    let target_apk =
        CString::new(target_apk).map_err(|_| "Overlay target APK path contains NUL".to_owned())?;
    let overlayable_name = overlayable_name.map(CString::new).transpose()
        .map_err(|_| "Overlayable name contains NUL".to_owned())?;
    let mut actor = None::<String>;
    let mut error = [0 as c_char; 512];
    unsafe extern "C" fn collect(context: *mut c_void, actor: *const c_char) -> bool {
        if context.is_null() || actor.is_null() {
            return false;
        }
        let output = &mut *(context.cast::<Option<String>>());
        match CStr::from_ptr(actor).to_str() {
            Ok(actor) => {
                *output = Some(actor.to_owned());
                true
            }
            Err(_) => false,
        }
    }
    let status = unsafe {
        native_package_read_overlayable_actor(
            target_apk.as_ptr(),
            overlayable_name.as_ref().map_or(std::ptr::null(), |name| name.as_ptr()),
            collect,
            (&mut actor as *mut Option<String>).cast(),
            error.as_mut_ptr(),
            error.len(),
        )
    };
    match status {
        1 => Ok((true, actor)),
        0 => Ok((false, None)),
        _ => Err(unsafe { CStr::from_ptr(error.as_ptr()) }
            .to_string_lossy()
            .into_owned()),
    }
}

fn canonical_path(path: &Path) -> Result<String, String> {
    path.to_str()
        .filter(|value| canonical_absolute_path(value))
        .map(str::to_owned)
        .ok_or_else(|| "Overlay APK path is not canonical absolute UTF-8".to_owned())
}

fn canonical_absolute_path(value: &str) -> bool {
    if value.is_empty() || value.as_bytes().contains(&0) {
        return false;
    }
    let mut components = Path::new(value).components();
    matches!(components.next(), Some(Component::RootDir))
        && components.all(|component| matches!(component, Component::Normal(_)))
}
