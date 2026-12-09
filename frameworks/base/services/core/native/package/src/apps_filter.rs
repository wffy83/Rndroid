// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AOSP Android 14 package-visibility policy owned by PackageManager.
//!
//! The graph is derived from installed manifest and Package settings facts. Dynamic facts owned by
//! PlatformCompat, DeviceConfig, ActivityManager, and OverlayManager enter through narrow inputs;
//! this module does not recreate those owners.

use super::manifest::{
    DataAuthority, IntentFilter, PackageManifest, PackageManifestRegistry, PatternKind,
};
use super::package_list::{PackageRegistry, PER_USER_RANGE};
use super::settings::PackageSettingsRegistry;
use super::uid_state::app_id;
use native_framework::native_intent::{advanced_glob_matches, simple_glob_matches};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt;
use std::sync::Arc;

const FIRST_APPLICATION_UID: i32 = 10_000;
const FIRST_SDK_SANDBOX_UID: i32 = 20_000;
const LAST_SDK_SANDBOX_UID: i32 = 29_999;
const QUERY_ALL_PACKAGES: &str = "android.permission.QUERY_ALL_PACKAGES";

/// Runtime/configuration facts published to Package's AppsFilter owner.
#[derive(Clone, Debug)]
pub struct AppsFilterConfig {
    /// DeviceConfig `package_query_filtering_enabled`.
    pub globally_enabled: bool,
    /// Framework resource `config_forceSystemPackagesQueryable`.
    pub force_system_packages_queryable: bool,
    /// Framework resource `config_forceQueryablePackages`.
    pub force_queryable_packages: BTreeSet<String>,
    /// Exact PlatformCompat overrides for change 135549675. Absent packages use target SDK >= 30.
    pub compat_filter_overrides: BTreeMap<String, bool>,
    /// Overlay actor package -> target/overlay package visibility produced by Overlay owner.
    pub overlay_actor_visibility: BTreeSet<(String, String)>,
}

impl Default for AppsFilterConfig {
    fn default() -> Self {
        Self {
            globally_enabled: true,
            force_system_packages_queryable: false,
            force_queryable_packages: BTreeSet::new(),
            compat_filter_overrides: BTreeMap::new(),
            overlay_actor_visibility: BTreeSet::new(),
        }
    }
}

/// A malformed or inconsistent Package visibility snapshot.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppsFilterError(String);

impl fmt::Display for AppsFilterError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "invalid AppsFilter state: {}", self.0)
    }
}

impl std::error::Error for AppsFilterError {}

#[derive(Clone, Copy, Debug)]
struct PackageVisibility {
    app_id: u32,
    filtering_enabled: bool,
    query_all_packages: bool,
    static_shared_library: bool,
}

impl PackageVisibility {
    fn allows_all_queries(&self) -> bool {
        !self.filtering_enabled || self.query_all_packages
    }
}

#[derive(Clone, Debug, Default)]
struct ManifestVisibility {
    force_queryable_app_ids: HashSet<u32>,
    queryable_app_id_pairs: HashSet<(u32, u32)>,
}

/// Immutable manifest-derived graph plus the two AOSP dynamic implicit-access sets.
#[derive(Clone, Debug, Default)]
pub struct AppsFilterState {
    config: AppsFilterConfig,
    globally_enabled: bool,
    package_visibility: HashMap<String, PackageVisibility>,
    // Every active app ID has an entry, even when none of its packages bypasses filtering.
    unfiltered_package_counts: HashMap<u32, usize>,
    manifest_visibility: Arc<ManifestVisibility>,
    implicitly_queryable: BTreeSet<(i32, i32)>,
    retained_implicitly_queryable: BTreeSet<(i32, i32)>,
}

impl AppsFilterState {
    /// Builds the same final visibility relationships produced by `AppsFilterImpl.addPackage`.
    pub fn build(
        packages: &PackageRegistry,
        settings: &PackageSettingsRegistry,
        manifests: &PackageManifestRegistry,
        config: AppsFilterConfig,
    ) -> Result<Self, AppsFilterError> {
        let mut state = Self {
            config: config.clone(),
            globally_enabled: config.globally_enabled,
            ..Self::default()
        };

        for (name, setting) in settings.packages() {
            // A Settings row can outlive a failed system scan until RemovePackageHelper's
            // Handler task runs. AppsFilter.addPackage is reached only for parsed live packages.
            let Some(manifest) = manifests.package(name) else { continue; };
            if manifest.package_name != name {
                return Err(error(format!(
                    "manifest key {name:?} contains {:?}",
                    manifest.package_name
                )));
            }
            let package = packages.package(name).ok_or_else(|| {
                error(format!(
                    "settings package {name:?} has no packages.list record"
                ))
            })?;
            if package.app_id() != setting.app_id() % PER_USER_RANGE {
                return Err(error(format!(
                    "package {name:?} appId differs between packages.list ({}) and settings ({})",
                    package.app_id(),
                    setting.app_id()
                )));
            }
            let app_id = setting.app_id() % PER_USER_RANGE;
            let default_filter_enabled = package.target_sdk_version().unwrap_or(0) >= 30;
            let visibility = PackageVisibility {
                app_id,
                filtering_enabled: config.compat_filter_overrides.get(name)
                    .copied().unwrap_or(default_filter_enabled),
                query_all_packages: manifest.requested_permissions.contains(QUERY_ALL_PACKAGES),
                static_shared_library: manifest.static_shared_library,
            };
            *state.unfiltered_package_counts.entry(app_id).or_default() +=
                usize::from(visibility.allows_all_queries());
            state.package_visibility.insert(name.to_owned(), visibility);
        }

        state.compute_force_queryable(settings, manifests, &config);
        state.compute_queryable_pairs(settings, manifests, &config)?;
        Ok(state)
    }

    /// Applies the live DeviceConfig package-query-filtering switch without rebuilding the
    /// manifest graph. Returns whether the observable decision changed.
    pub fn set_globally_enabled(&mut self, enabled: bool) -> bool {
        if self.globally_enabled == enabled {
            return false;
        }
        self.globally_enabled = enabled;
        self.config.globally_enabled = enabled;
        true
    }

    /// Applies PlatformCompat's evaluated change 135549675 decision for one active package.
    /// Unknown packages match `FeatureConfigImpl.onCompatChange`'s no-op result.
    pub fn set_package_filtering_enabled(&mut self, package_name: &str, enabled: bool) -> bool {
        let Some(visibility) = self.package_visibility.get_mut(package_name) else {
            return false;
        };
        self.config
            .compat_filter_overrides
            .insert(package_name.to_owned(), enabled);
        if visibility.filtering_enabled == enabled {
            return false;
        }
        visibility.filtering_enabled = enabled;
        if !visibility.query_all_packages {
            let count = self.unfiltered_package_counts.get_mut(&visibility.app_id)
                .expect("active package has an AppsFilter app ID");
            if enabled {
                *count -= 1;
            } else {
                *count += 1;
            }
        }
        true
    }

    /// Captures the per-user broadcast allow lists for one active target package.
    ///
    /// This mirrors `AppsFilterBase.getVisibilityAllowList`: `None` is the force-queryable
    /// sentinel, while a present map contains sorted appIds for every supplied user. The caller
    /// must obtain this projection before it removes the target from the Package snapshot.
    pub fn visibility_allow_list(
        &self,
        settings: &PackageSettingsRegistry,
        package_name: &str,
        user_ids: &[u32],
    ) -> Option<BTreeMap<u32, Vec<u32>>> {
        let target = settings.package(package_name)?;
        if self.is_force_queryable(target.app_id()) {
            return None;
        }

        // `Settings.getPackagesLocked()` is an ArrayMap.  Its reverse traversal and first-appId
        // selection are observable for shared UIDs, so collect the existing owner order once and
        // deliberately do not substitute a package-name map iteration here.
        let package_order = settings.packages_in_array_map_order().collect::<Vec<_>>();
        let mut result = BTreeMap::new();
        for user_id in user_ids {
            let mut app_ids = Vec::new();
            let mut seen_app_ids = BTreeSet::new();
            for (_, existing) in package_order.iter().rev() {
                let app_id = existing.app_id() % PER_USER_RANGE;
                // Settings owns an unsigned appId, while AppsFilter's Android UID policy is
                // signed so it can fail closed for malformed negative caller identities. An
                // out-of-range persisted appId is not a valid Android application identity.
                let below_first_application_uid =
                    i32::try_from(app_id).map_or(true, |app_id| app_id < FIRST_APPLICATION_UID);
                if !seen_app_ids.insert(app_id) || below_first_application_uid {
                    continue;
                }
                let Some(calling_uid) = uid_for_user(*user_id, app_id) else {
                    continue;
                };
                if !self.should_filter_application(calling_uid, package_name, *user_id) {
                    let insert = app_ids.binary_search(&app_id).unwrap_or_else(|index| index);
                    app_ids.insert(insert, app_id);
                }
            }
            result.insert(*user_id, app_ids);
        }
        Some(result)
    }

    /// Rebuilds manifest-derived visibility after Package removes or replaces a package while
    /// retaining live implicit-access grants unrelated to a final appId deletion.
    ///
    /// A normal removal supplies the removed package's appId (including a shared appId), as
    /// AppsFilterImpl removes its implicit grants even while shared-user members survive. A
    /// replacement which retains implicit grants passes `None`.
    pub fn rebuild_after_package_mutation(
        &self,
        packages: &PackageRegistry,
        settings: &PackageSettingsRegistry,
        manifests: &PackageManifestRegistry,
        removed_app_id: Option<u32>,
    ) -> Result<Self, AppsFilterError> {
        let mut rebuilt = Self::build(packages, settings, manifests, self.config.clone())?;
        let retains_uid = |uid: i32| {
            removed_app_id.map_or(true, |removed| {
                u32::try_from(app_id(uid)).ok() != Some(removed % PER_USER_RANGE)
            })
        };
        rebuilt.implicitly_queryable = self
            .implicitly_queryable
            .iter()
            .copied()
            .filter(|(recipient, visible)| retains_uid(*recipient) && retains_uid(*visible))
            .collect();
        rebuilt.retained_implicitly_queryable = self
            .retained_implicitly_queryable
            .iter()
            .copied()
            .filter(|(recipient, visible)| retains_uid(*recipient) && retains_uid(*visible))
            .collect();
        Ok(rebuilt)
    }

    fn compute_force_queryable(
        &mut self,
        settings: &PackageSettingsRegistry,
        manifests: &PackageManifestRegistry,
        config: &AppsFilterConfig,
    ) {
        let force_queryable_app_ids =
            &mut Arc::make_mut(&mut self.manifest_visibility).force_queryable_app_ids;
        let framework = settings.package("android");
        for (name, setting) in settings.packages() {
            let Some(manifest) = manifests.package(name) else { continue; };
            let app_id = setting.app_id() % PER_USER_RANGE;
            let configured = setting.is_system()
                && (config.force_system_packages_queryable
                    || manifest.force_queryable
                    || config.force_queryable_packages.contains(name));
            let system_signed = framework
                .map(|framework| framework.signatures_match_exactly(setting))
                .unwrap_or(false);
            if setting.force_queryable_override() || configured || system_signed {
                force_queryable_app_ids.insert(app_id);
            }
        }
    }

    fn compute_queryable_pairs(
        &mut self,
        settings: &PackageSettingsRegistry,
        manifests: &PackageManifestRegistry,
        config: &AppsFilterConfig,
    ) -> Result<(), AppsFilterError> {
        let queryable_app_id_pairs =
            &mut Arc::make_mut(&mut self.manifest_visibility).queryable_app_id_pairs;
        let protected_broadcasts = manifests
            .packages()
            .flat_map(|(_, manifest)| manifest.protected_broadcasts.iter().cloned())
            .collect::<BTreeSet<_>>();

        for (querying_name, querying_setting) in settings.packages() {
            let Some(querying) = manifests.package(querying_name) else { continue; };
            let querying_app_id = querying_setting.app_id() % PER_USER_RANGE;
            for (target_name, target_setting) in settings.packages() {
                let target_app_id = target_setting.app_id() % PER_USER_RANGE;
                if querying_app_id == target_app_id {
                    continue;
                }
                let Some(target) = manifests.package(target_name) else { continue; };
                if can_query_via_package(querying, target_name)
                    || can_query_as_installer(querying_setting, target_name)
                    || can_query_as_update_owner(querying_setting, target_name)
                    || can_query_via_components(querying, target, &protected_broadcasts)
                    || can_query_via_uses_library(querying, target)
                    || can_query_via_uses_permission(querying, target)
                    || instruments(querying, target_name)
                    || instruments(target, querying_name)
                {
                    queryable_app_id_pairs.insert((querying_app_id, target_app_id));
                }
            }
        }

        for (actor, target) in &config.overlay_actor_visibility {
            let actor_app_id = self
                .package_visibility
                .get(actor)
                .ok_or_else(|| error(format!("overlay actor package {actor:?} is not active")))?
                .app_id;
            let target_app_id = self
                .package_visibility
                .get(target)
                .ok_or_else(|| error(format!("overlay target package {target:?} is not active")))?
                .app_id;
            if actor_app_id != target_app_id {
                queryable_app_id_pairs.insert((actor_app_id, target_app_id));
            }
        }
        Ok(())
    }

    /// Matches `AppsFilterBase.shouldFilterApplication` after ComputerEngine's instant/uninstall
    /// wrapper. `calling_uid` must already be normalized away from an isolated UID.
    pub fn should_filter_application(
        &self,
        calling_uid: i32,
        target_package: &str,
        target_user_id: u32,
    ) -> bool {
        let Some(target) = self.package_visibility.get(target_package) else {
            return true;
        };
        self.should_filter_application_for_setting(calling_uid, target_package, target.app_id, target_user_id)
    }

    /// Original AppsFilterBase takes a PackageState, including retained settings without a
    /// parsed package. Its core-UID fast path precedes cache/manifest membership queries.
    pub fn should_filter_application_for_setting(&self, calling_uid: i32, target_package: &str,
        target_app_id: u32, target_user_id: u32) -> bool {
        let calling_app_id = app_id(calling_uid);
        let Ok(target_app_id_i32) = i32::try_from(target_app_id) else {
            return true;
        };
        if calling_app_id < FIRST_APPLICATION_UID
            || target_app_id_i32 < FIRST_APPLICATION_UID
            || calling_app_id == target_app_id_i32
        {
            return false;
        }

        let Some(target_uid) = uid_for_user(target_user_id, target_app_id) else {
            return true;
        };
        if (FIRST_SDK_SANDBOX_UID..=LAST_SDK_SANDBOX_UID).contains(&calling_app_id) {
            return !self.manifest_visibility.force_queryable_app_ids.contains(&target_app_id)
                && !self
                    .implicitly_queryable
                    .contains(&(calling_uid, target_uid));
        }
        if !self.globally_enabled {
            return false;
        }

        let Ok(calling_app_id) = u32::try_from(calling_app_id) else {
            return true;
        };
        let Some(&unfiltered_packages) = self.unfiltered_package_counts.get(&calling_app_id) else {
            return true;
        };
        if unfiltered_packages != 0
            || self.package_visibility.get(target_package)
                .is_some_and(|target| target.static_shared_library)
            || self.manifest_visibility.force_queryable_app_ids.contains(&target_app_id)
            || self.manifest_visibility
                .queryable_app_id_pairs
                .contains(&(calling_app_id, target_app_id))
            || self
                .implicitly_queryable
                .contains(&(calling_uid, target_uid))
            || self
                .retained_implicitly_queryable
                .contains(&(calling_uid, target_uid))
        {
            return false;
        }
        true
    }

    /// Grants ActivityManager interaction visibility, with AOSP's optional update retention.
    pub fn grant_implicit_access(
        &mut self,
        recipient_uid: i32,
        visible_uid: i32,
        retain_on_update: bool,
    ) -> bool {
        if recipient_uid == visible_uid {
            return false;
        }
        if retain_on_update {
            self.retained_implicitly_queryable
                .insert((recipient_uid, visible_uid))
        } else {
            self.implicitly_queryable
                .insert((recipient_uid, visible_uid))
        }
    }

    /// Clears non-retained interaction grants when their owning runtime state is rebuilt.
    pub fn replace_implicit_access(&mut self, grants: BTreeSet<(i32, i32)>) {
        self.implicitly_queryable = grants;
    }

    /// Returns whether a target appId is force-queryable, used by the SDK sandbox branch.
    pub fn is_force_queryable(&self, target_app_id: u32) -> bool {
        self.manifest_visibility.force_queryable_app_ids
            .contains(&(target_app_id % PER_USER_RANGE))
    }

    /// Mirrors `AppsFilterBase.canQueryPackage` for a potential package which may not yet be
    /// installed.
    ///
    /// This is distinct from `should_filter_application`: PackageInstaller uses it while checking
    /// visibility of a new install target, for which no target `PackageSetting` exists yet. The
    /// querying manifest and this immutable AppsFilter generation remain Package-owned.
    pub fn can_query_package(&self, querying: &PackageManifest, potential_target: &str) -> bool {
        let Some(visibility) = self.package_visibility.get(&querying.package_name) else {
            return false;
        };
        visibility.app_id < FIRST_APPLICATION_UID as u32
            || visibility.allows_all_queries()
            || querying.queries_packages.contains(potential_target)
    }
}

fn uid_for_user(user_id: u32, app_id: u32) -> Option<i32> {
    let uid = user_id
        .checked_mul(PER_USER_RANGE)?
        .checked_add(app_id % PER_USER_RANGE)?;
    i32::try_from(uid).ok()
}

fn can_query_via_package(querying: &PackageManifest, target_name: &str) -> bool {
    querying.queries_packages.contains(target_name)
}

fn can_query_as_installer(
    querying: &super::settings::PackageSettingRecord,
    target_name: &str,
) -> bool {
    querying.installer_package() == Some(target_name)
        || querying.initiating_package() == Some(target_name)
}

fn can_query_as_update_owner(
    querying: &super::settings::PackageSettingRecord,
    target_name: &str,
) -> bool {
    querying.update_owner_package() == Some(target_name)
}

fn instruments(package: &PackageManifest, target_name: &str) -> bool {
    package.instrumentation_targets.contains(target_name)
}

fn can_query_via_uses_library(querying: &PackageManifest, target: &PackageManifest) -> bool {
    target.library_names.iter().any(|library| {
        querying.uses_libraries.contains(library)
            || querying.uses_optional_libraries.contains(library)
    })
}

fn can_query_via_uses_permission(querying: &PackageManifest, target: &PackageManifest) -> bool {
    querying
        .requested_permissions
        .names()
        .iter()
        .any(|permission| target.defined_permissions.contains(permission))
}

fn can_query_via_components(
    querying: &PackageManifest,
    target: &PackageManifest,
    protected_broadcasts: &BTreeSet<String>,
) -> bool {
    let no_protected_broadcasts = BTreeSet::new();
    if !querying.queries_providers.is_empty()
        && target.components.iter().any(|component| {
            component.exported
                && component
                    .authorities
                    .iter()
                    .any(|authority| querying.queries_providers.contains(authority))
        })
    {
        return true;
    }
    querying.queries_intents.iter().any(|query| {
        target.components.iter().any(|component| {
            let ignored_actions = if component.kind == super::manifest::ComponentKind::Receiver {
                protected_broadcasts
            } else {
                &no_protected_broadcasts
            };
            component.exported
                && component
                    .intent_filters
                    .iter()
                    .any(|filter| intent_filter_matches_query(filter, query, ignored_actions))
        })
    })
}

fn intent_filter_matches_query(
    filter: &IntentFilter,
    query: &IntentFilter,
    protected_broadcasts: &BTreeSet<String>,
) -> bool {
    let action = query.actions.iter().next().map(String::as_str);
    if let Some(action) = action {
        let action_matches = if action == "*" {
            filter
                .actions
                .iter()
                .any(|action| !protected_broadcasts.contains(action))
        } else {
            !protected_broadcasts.contains(action) && filter.actions.contains(action)
        };
        if !action_matches {
            return false;
        }
    }

    let query_type = query.mime_types.first().map(String::as_str);
    let declared_scheme = query.schemes.first().map(String::as_str);
    let (query_scheme, query_host, query_path, query_ssp, has_data) =
        if let Some(scheme) = declared_scheme {
            let host = query
                .authorities
                .first()
                .map(|authority| authority.host.as_str());
            let ssp = format!("//{}/*", host.unwrap_or(""));
            (Some(scheme), host, Some("/*"), Some(ssp), true)
        } else if query_type.is_some() {
            (
                Some("content"),
                Some("/*"),
                Some("*"),
                Some("//*/*".to_owned()),
                true,
            )
        } else {
            (None, None, None, None, false)
        };

    if !match_data(
        filter,
        query_type,
        query_scheme,
        query_host,
        query_path,
        query_ssp.as_deref(),
        has_data,
    ) {
        return false;
    }
    query
        .categories
        .iter()
        .all(|category| filter.categories.contains(category))
}

#[allow(clippy::too_many_arguments)]
fn match_data(
    filter: &IntentFilter,
    query_type: Option<&str>,
    query_scheme: Option<&str>,
    query_host: Option<&str>,
    query_path: Option<&str>,
    query_ssp: Option<&str>,
    has_data: bool,
) -> bool {
    if filter.mime_types.is_empty() && filter.schemes.is_empty() {
        return query_type.is_none() && !has_data;
    }

    if !filter.schemes.is_empty() {
        let scheme = query_scheme.unwrap_or("");
        if scheme != "*" && !filter.schemes.iter().any(|value| value == scheme) {
            return false;
        }
        if !filter.scheme_specific_parts.is_empty() {
            let Some(ssp) = query_ssp else {
                return false;
            };
            if !filter
                .scheme_specific_parts
                .iter()
                .any(|pattern| pattern_matches(pattern.kind, &pattern.value, ssp, Some("*")))
                && filter.authorities.is_empty()
            {
                return false;
            }
        }
        if !filter.authorities.is_empty() {
            let Some(host) = query_host else {
                return false;
            };
            if !filter
                .authorities
                .iter()
                .any(|authority| authority_matches(authority, host))
            {
                return false;
            }
            if !filter.paths.is_empty() {
                let Some(path) = query_path else {
                    return false;
                };
                if !filter
                    .paths
                    .iter()
                    .any(|pattern| pattern_matches(pattern.kind, &pattern.value, path, Some("/*")))
                {
                    return false;
                }
            }
        }
    } else if let Some(scheme) = query_scheme {
        if !matches!(scheme, "" | "content" | "file" | "*") {
            return false;
        }
    }

    if filter.mime_types.is_empty() {
        query_type.is_none()
    } else {
        query_type
            .map(|query_type| mime_type_matches(&filter.mime_types, query_type))
            .unwrap_or(false)
    }
}

fn mime_type_matches(filter_types: &[String], query_type: &str) -> bool {
    if query_type == "*/*" {
        return !filter_types.is_empty();
    }
    filter_types.iter().any(|filter_type| {
        if filter_type == query_type || filter_type == "*/*" {
            return true;
        }
        let filter_base = filter_type.strip_suffix("/*");
        let query_base = query_type.strip_suffix("/*");
        match (filter_base, query_base) {
            (Some(filter_base), _) => query_type
                .strip_prefix(filter_base)
                .map(|rest| rest.starts_with('/'))
                .unwrap_or(false),
            (None, Some(query_base)) => filter_type
                .strip_prefix(query_base)
                .map(|rest| rest.starts_with('/'))
                .unwrap_or(false),
            (None, None) => false,
        }
    })
}

fn authority_matches(authority: &DataAuthority, query_host: &str) -> bool {
    if query_host == "*" {
        return true;
    }
    let host = authority.host.strip_prefix('*').unwrap_or(&authority.host);
    if authority.host.starts_with('*') {
        query_host
            .to_ascii_lowercase()
            .ends_with(&host.to_ascii_lowercase())
    } else {
        query_host.eq_ignore_ascii_case(host)
    }
    // Ports are deliberately ignored: AppsFilter calls IntentFilter.match with wildcard support.
}

fn pattern_matches(
    kind: PatternKind,
    pattern: &str,
    query_value: &str,
    wildcard_value: Option<&str>,
) -> bool {
    if wildcard_value == Some(query_value) {
        return true;
    }
    match kind {
        PatternKind::Literal => pattern == query_value,
        PatternKind::Prefix => query_value.starts_with(pattern),
        PatternKind::Suffix => query_value.ends_with(pattern),
        PatternKind::SimpleGlob => simple_glob_matches(pattern, query_value),
        PatternKind::AdvancedGlob => advanced_glob_matches(pattern, query_value),
    }
}

fn error(message: impl Into<String>) -> AppsFilterError {
    AppsFilterError(message.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::manifest::{ComponentKind, ManifestComponent};

    fn package_registry() -> PackageRegistry {
        PackageRegistry::parse(
            concat!(
                "android 1000 0 /data/system default:targetSdkVersion=34 none 0 1 0 @system\n",
                "source 10001 0 /data/source default:targetSdkVersion=34 none 0 1 0 @system\n",
                "target 10002 0 /data/target default:targetSdkVersion=34 none 0 1 0 @system\n",
                "legacy 10003 0 /data/legacy default:targetSdkVersion=29 none 0 1 0 @system\n",
                "actor 10004 0 /data/actor default:targetSdkVersion=34 none 0 1 0 @system\n",
            )
            .as_bytes(),
        )
        .unwrap()
    }

    fn settings() -> PackageSettingsRegistry {
        PackageSettingsRegistry::parse(
            br#"<packages>
                <package name="android" codePath="/system/framework/framework-res.apk"
                    publicFlags="1" privateFlags="0" userId="1000">
                    <sigs count="1"><cert index="0" key="aa"/></sigs>
                </package>
                <package name="source" codePath="/data/source" publicFlags="0"
                    privateFlags="0" userId="10001" installer="target"
                    installInitiator="actor" updateOwner="target">
                    <sigs count="1"><cert index="1" key="bb"/></sigs>
                </package>
                <package name="target" codePath="/data/target" publicFlags="1"
                    privateFlags="0" userId="10002">
                    <sigs count="1"><cert index="0"/></sigs>
                </package>
                <package name="legacy" codePath="/data/legacy" publicFlags="0"
                    privateFlags="0" userId="10003"/>
                <package name="actor" codePath="/data/actor" publicFlags="0"
                    privateFlags="0" userId="10004"/>
            </packages>"#
                .as_slice(),
        )
        .unwrap()
    }

    fn manifests() -> PackageManifestRegistry {
        let mut registry = PackageManifestRegistry::default();
        for name in ["android", "source", "target", "legacy", "actor"] {
            registry
                .insert(PackageManifest {
                    package_name: name.to_owned(),
                    ..PackageManifest::default()
                })
                .unwrap();
        }
        registry
    }

    fn action_filter(action: &str) -> IntentFilter {
        let mut filter = IntentFilter::default();
        filter.actions.insert(action.to_owned());
        filter
    }

    #[test]
    fn exact_package_installer_update_owner_and_overlay_rules_are_directional() {
        let packages = package_registry();
        let settings = settings();
        let manifests = manifests();
        let mut rebuilt = PackageManifestRegistry::default();
        for (name, manifest) in manifests.packages() {
            let mut manifest = manifest.clone();
            if name == "source" {
                manifest.queries_packages.insert("target".to_owned());
            }
            rebuilt.insert(manifest).unwrap();
        }
        let mut config = AppsFilterConfig::default();
        config
            .overlay_actor_visibility
            .insert(("actor".to_owned(), "target".to_owned()));
        let state = AppsFilterState::build(&packages, &settings, &rebuilt, config).unwrap();
        assert!(!state.should_filter_application(10_001, "target", 0));
        assert!(!state.should_filter_application(10_004, "target", 0));
        assert!(state.should_filter_application(10_002, "source", 0));
    }

    #[test]
    fn component_provider_library_and_permission_rules_match_aosp_direction() {
        let packages = package_registry();
        let settings = settings();
        let mut registry = manifests();
        let mut rebuilt = PackageManifestRegistry::default();
        for (name, manifest) in registry.packages() {
            let mut manifest = manifest.clone();
            if name == "source" {
                manifest
                    .queries_intents
                    .push(action_filter("example.ACTION"));
                manifest
                    .queries_providers
                    .insert("example.provider".to_owned());
                manifest.uses_libraries.insert("example.library".to_owned());
                manifest
                    .requested_permissions
                    .push("example.permission".to_owned(), 0);
            } else if name == "target" {
                manifest.library_names.insert("example.library".to_owned());
                manifest
                    .defined_permissions
                    .insert("example.permission".to_owned());
                manifest.components.push(ManifestComponent {
                    kind: ComponentKind::Provider,
                    class_name: "target.Provider".to_owned(),
                    process_name: "target".into(),
                    enabled: true,
                    direct_boot_aware: false,
                    flags: 0,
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
                    activity_supports_size_changes: false,
                    activity_min_aspect_ratio_bits: 0, activity_parent_activity_name: None,
                    foreground_service_type: 0,
                    service_presentation: None,
                    permission: None,
                    meta_data: Default::default(),
                    label_resource_id: 0,
                    non_localized_label: None,
                    exported: true,
                    visible_to_instant_apps: false,
                    authorities: vec!["example.provider".to_owned()].into_boxed_slice(),
                    provider: None,
                    split_name: None,
                    attribution_tags: Box::default(),
                    intent_filters: vec![action_filter("example.ACTION")].into(),
                    intent_filter_presentation: vec![Default::default()].into(),
                });
            }
            rebuilt.insert(manifest).unwrap();
        }
        registry = rebuilt;
        let state =
            AppsFilterState::build(&packages, &settings, &registry, AppsFilterConfig::default())
                .unwrap();
        assert!(!state.should_filter_application(10_001, "target", 0));
    }

    #[test]
    fn query_all_legacy_compat_force_and_implicit_branches_match_aosp() {
        let packages = package_registry();
        let settings = settings();
        let mut rebuilt = PackageManifestRegistry::default();
        for (name, manifest) in manifests().packages() {
            let mut manifest = manifest.clone();
            if name == "actor" {
                manifest
                    .requested_permissions
                    .push(QUERY_ALL_PACKAGES.to_owned(), 0);
            }
            rebuilt.insert(manifest).unwrap();
        }
        let mut state =
            AppsFilterState::build(&packages, &settings, &rebuilt, AppsFilterConfig::default())
                .unwrap();
        let previous = state.clone();
        assert!(!state.should_filter_application(10_003, "source", 0));
        assert!(!state.should_filter_application(10_004, "source", 0));
        assert!(state.should_filter_application(10_001, "legacy", 0));
        assert!(state.grant_implicit_access(10_001, 10_003, false));
        assert!(!state.should_filter_application(10_001, "legacy", 0));
        assert!(previous.should_filter_application(10_001, "legacy", 0));
        assert!(Arc::ptr_eq(&state.manifest_visibility, &previous.manifest_visibility));
        assert!(!state.grant_implicit_access(10_001, 10_001, false));
    }

    #[test]
    fn shared_uid_keeps_bypass_until_its_last_exempt_package_changes() {
        let mut state = AppsFilterState {
            globally_enabled: true,
            ..AppsFilterState::default()
        };
        let app_id = 10_001;
        let exempt = PackageVisibility {
            app_id,
            filtering_enabled: false,
            query_all_packages: false,
            static_shared_library: false,
        };
        state.package_visibility.insert("first".into(), exempt);
        state.package_visibility.insert("second".into(), exempt);
        state.unfiltered_package_counts.insert(app_id, 2);

        assert!(state.set_package_filtering_enabled("first", true));
        assert!(!state.set_package_filtering_enabled("first", true));
        assert!(!state.should_filter_application_for_setting(app_id as i32, "target", 10_002, 0));
        assert!(state.set_package_filtering_enabled("second", true));
        assert!(state.should_filter_application_for_setting(app_id as i32, "target", 10_002, 0));
        assert!(state.set_package_filtering_enabled("first", false));
        assert!(!state.should_filter_application_for_setting(app_id as i32, "target", 10_002, 0));
    }

    #[test]
    fn protected_broadcast_does_not_create_component_visibility() {
        let mut query = action_filter("protected.ACTION");
        let target = action_filter("protected.ACTION");
        assert!(!intent_filter_matches_query(
            &target,
            &query,
            &BTreeSet::from(["protected.ACTION".to_owned()])
        ));
        query.actions.clear();
        query.actions.insert("*".to_owned());
        assert!(!intent_filter_matches_query(
            &target,
            &query,
            &BTreeSet::from(["protected.ACTION".to_owned()])
        ));

        let querying = PackageManifest {
            package_name: "querying".to_owned(),
            queries_intents: vec![action_filter("protected.ACTION")],
            ..PackageManifest::default()
        };
        let mut potential_target = PackageManifest {
            package_name: "target".to_owned(),
            components: vec![ManifestComponent {
                kind: ComponentKind::Receiver,
                class_name: "target.Receiver".to_owned(),
                process_name: "target".into(),
                enabled: true,
                direct_boot_aware: false,
                flags: 0,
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
                activity_supports_size_changes: false,
                activity_min_aspect_ratio_bits: 0, activity_parent_activity_name: None,
                foreground_service_type: 0,
                service_presentation: None,
                permission: None,
                meta_data: Default::default(),
                label_resource_id: 0,
                non_localized_label: None,
                exported: true,
                visible_to_instant_apps: false,
                authorities: Box::default(),
                provider: None,
                split_name: None,
                attribution_tags: Box::default(),
                intent_filters: vec![action_filter("protected.ACTION")].into(),
                intent_filter_presentation: vec![Default::default()].into(),
            }],
            ..PackageManifest::default()
        };
        let protected = BTreeSet::from(["protected.ACTION".to_owned()]);
        assert!(!can_query_via_components(
            &querying,
            &potential_target,
            &protected
        ));
        potential_target.components[0].kind = ComponentKind::Service;
        assert!(can_query_via_components(
            &querying,
            &potential_target,
            &protected
        ));
    }

    #[test]
    fn wildcard_mime_scheme_host_and_path_follow_intent_filter_query_matching() {
        let mut target = action_filter("android.intent.action.VIEW");
        target.mime_types.push("image/*".to_owned());
        target.schemes.push("https".to_owned());
        target.authorities.push(DataAuthority {
            host: "*.example.test".to_owned(),
            port: Some(443),
        });
        target.paths.push(super::super::manifest::DataPattern {
            kind: PatternKind::Prefix,
            value: "/private".to_owned(),
        });
        let mut query = action_filter("android.intent.action.VIEW");
        query.mime_types.push("image/png".to_owned());
        query.schemes.push("https".to_owned());
        query.authorities.push(DataAuthority {
            host: "sub.example.test".to_owned(),
            port: None,
        });
        assert!(intent_filter_matches_query(
            &target,
            &query,
            &BTreeSet::new()
        ));
    }

    #[cfg(target_os = "android")]
    #[test]
    fn builds_visibility_graph_from_every_live_active_package() {
        let packages = PackageRegistry::load("/data/system/packages.list").unwrap();
        let settings = PackageSettingsRegistry::load("/data/system/packages.xml").unwrap();
        let manifests = PackageManifestRegistry::scan_settings(
            &settings,
            "/system/framework/framework-res.apk",
        )
        .unwrap();
        let state = AppsFilterState::build(
            &packages,
            &settings,
            &manifests,
            AppsFilterConfig::default(),
        )
        .unwrap();
        assert_eq!(state.package_visibility.len(), settings.len());
        assert!(state.package_visibility.len() > 100);
    }
}
