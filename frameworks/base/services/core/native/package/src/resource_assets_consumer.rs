// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Package-owned inputs for API-34 per-application Resources construction.
//!
//! Package projects only immutable package/user identity, APK, split, and resolved shared-library
//! facts. OverlayManager owns selection/idmaps and updates PackageUserState overlay paths through
//! PackageManagerInternal. Resources consumes the resulting Package/ApplicationInfo projection.

use super::{PackageSnapshot, PackageSnapshotAuthority};
use crate::native_package_state::manifest::ManifestSplitDependencyDeclaration;
use crate::native_package_state::package_list::PER_USER_RANGE;
use crate::native_package_state::visibility::PackageVisibility;
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Component, Path};
use std::sync::{Arc, RwLock, Weak};

/// One visibility-checked API-34 application-resource request.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageResourceAssetQuery {
    package_name: String,
    user_id: u32,
    calling_uid: i32,
    expected_package_generation: Option<u64>,
}

impl PackageResourceAssetQuery {
    /// Constructs a request after the caller's cross-user permission has been enforced.
    pub fn new(
        package_name: impl Into<String>,
        user_id: u32,
        calling_uid: i32,
        expected_package_generation: Option<u64>,
    ) -> Result<Self, String> {
        let query = Self {
            package_name: package_name.into(),
            user_id,
            calling_uid,
            expected_package_generation,
        };
        if query.package_name.is_empty()
            || query.package_name.as_bytes().contains(&0)
            || query.calling_uid < 0
            || query.expected_package_generation == Some(0)
        {
            return Err("Package Resources asset query has invalid identity".to_owned());
        }
        Ok(query)
    }

    /// Requested active Package setting name (`android` or an ordinary installed target).
    pub fn package_name(&self) -> &str {
        &self.package_name
    }

    /// Target Android user.
    pub fn user_id(&self) -> u32 {
        self.user_id
    }

    /// Binder caller used for AppsFilter visibility.
    pub fn calling_uid(&self) -> i32 {
        self.calling_uid
    }

    /// Optional Package generation the caller already joined; mismatch fails closed.
    pub fn expected_package_generation(&self) -> Option<u64> {
        self.expected_package_generation
    }
}

#[derive(Clone)]
struct PackageResourceAuthorityIdentity(Weak<RwLock<PackageSnapshot>>);

impl fmt::Debug for PackageResourceAuthorityIdentity {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("PackageResourceAuthorityIdentity")
    }
}

impl PartialEq for PackageResourceAuthorityIdentity {
    fn eq(&self, other: &Self) -> bool {
        Weak::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for PackageResourceAuthorityIdentity {}

/// One split APK in API-34 PackageLite split-name order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageResourceSplitAsset {
    name: String,
    resource_path: String,
    revision_code: i32,
    feature_split: bool,
}

impl PackageResourceSplitAsset {
    /// Exact split name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Installed split APK used as a resource asset.
    pub fn resource_path(&self) -> &str {
        &self.resource_path
    }

    /// Installed split revision code from the same manifest generation.
    pub fn revision_code(&self) -> i32 {
        self.revision_code
    }

    /// Whether this is a feature split rather than a configuration split.
    pub fn is_feature_split(&self) -> bool {
        self.feature_split
    }
}

/// One base/feature node in API-34's shifted split dependency graph.
///
/// Asset index zero is the base APK; split `N` in [`PackageResourceAssetProjection::splits`] has
/// asset index `N + 1`. Configuration splits are leaves and therefore occur only in
/// `configuration_asset_indices`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageResourceSplitDependency {
    asset_index: usize,
    parent_asset_index: Option<usize>,
    configuration_asset_indices: Vec<usize>,
}

impl PackageResourceSplitDependency {
    /// Base/feature asset index represented by this node.
    pub fn asset_index(&self) -> usize {
        self.asset_index
    }

    /// Parent feature index, or `None` for the base node.
    pub fn parent_asset_index(&self) -> Option<usize> {
        self.parent_asset_index
    }

    /// Configuration split indices in sorted PackageLite order.
    pub fn configuration_asset_indices(&self) -> &[usize] {
        &self.configuration_asset_indices
    }
}

/// Package-owned half of one per-user Resources asset generation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageResourceAssetProjection {
    authority_identity: PackageResourceAuthorityIdentity,
    package_generation: u64,
    package_name: String,
    resource_package_name: String,
    package_version_code: i64,
    user_id: u32,
    uid: u32,
    installed: bool,
    hidden: bool,
    instant_app: bool,
    manifest_enabled: bool,
    effective_enabled: bool,
    base_resource_path: String,
    splits: Vec<PackageResourceSplitAsset>,
    isolated_split_loading: bool,
    split_dependencies: Vec<PackageResourceSplitDependency>,
    shared_library_resource_paths: Vec<String>,
    overlay_paths: Option<crate::native_package_state::user_state::OverlayPaths>,
}

impl PackageResourceAssetProjection {
    /// ApplicationInfo paths from the same Package user-state generation, including libraries.
    pub fn overlay_paths(&self) -> Option<&crate::native_package_state::user_state::OverlayPaths> {
        self.overlay_paths.as_ref()
    }
    /// Nonzero immutable Package generation covering every field.
    pub fn package_generation(&self) -> u64 {
        self.package_generation
    }

    /// Active Package setting name.
    pub fn package_name(&self) -> &str {
        &self.package_name
    }

    /// Manifest resource identity before any static-library package-name synthesis.
    pub fn resource_package_name(&self) -> &str {
        &self.resource_package_name
    }

    /// Exact scanned long version code.
    pub fn package_version_code(&self) -> i64 {
        self.package_version_code
    }

    /// Target Android user.
    pub fn user_id(&self) -> u32 {
        self.user_id
    }

    /// Full per-user package UID.
    pub fn uid(&self) -> u32 {
        self.uid
    }

    /// Exact per-user installed fact. Provider metadata may carry MATCH_UNINSTALLED.
    pub fn installed(&self) -> bool {
        self.installed
    }

    /// Exact per-user hidden fact from this same selected ApplicationInfo.
    pub fn hidden(&self) -> bool {
        self.hidden
    }

    /// Whether this user's installation is instant.
    pub fn instant_app(&self) -> bool {
        self.instant_app
    }

    /// Manifest application enabled value.
    pub fn manifest_enabled(&self) -> bool {
        self.manifest_enabled
    }

    /// Per-user effective application enabled value.
    ///
    /// API-34 `getApplicationInfo` still exposes disabled applications, so this is a fact rather
    /// than a Package-side resource-loading filter.
    pub fn effective_enabled(&self) -> bool {
        self.effective_enabled
    }

    /// Exact base APK resource path.
    pub fn base_resource_path(&self) -> &str {
        &self.base_resource_path
    }

    /// Installed splits in PackageLite's deterministic Java-string order.
    pub fn splits(&self) -> &[PackageResourceSplitAsset] {
        &self.splits
    }

    /// Whether component resources use the isolated split dependency graph.
    pub fn isolated_split_loading(&self) -> bool {
        self.isolated_split_loading
    }

    /// Base/feature dependency nodes; empty when isolated split loading is disabled.
    pub fn split_dependencies(&self) -> &[PackageResourceSplitDependency] {
        &self.split_dependencies
    }

    /// Resolved shared-library APK assets in Package's class-loader/resource search order.
    pub fn shared_library_resource_paths(&self) -> &[String] {
        &self.shared_library_resource_paths
    }
}

/// Narrow live source over Package's one immutable snapshot authority.
#[derive(Clone)]
pub struct PackageResourceAssetFactsSource {
    package: PackageSnapshotAuthority,
}

impl PackageResourceAssetFactsSource {
    pub(crate) fn new(package: PackageSnapshotAuthority) -> Self {
        Self { package }
    }

    /// Projects one installed, visible target package for Resources.
    pub fn resource_assets(
        &self,
        query: &PackageResourceAssetQuery,
    ) -> Result<PackageResourceAssetProjection, String> {
        let snapshot =
            self.package.snapshot.read().map_err(|_| {
                "Package snapshot read lock poisoned for Resources assets".to_owned()
            })?;
        package_resource_asset_projection(
            &snapshot,
            query,
            PackageResourceAuthorityIdentity(Arc::downgrade(&self.package.snapshot)),
        )
    }

    /// Revalidates installed Package identity and the independently mutable per-user overlay paths.
    pub fn resource_assets_are_current(
        &self,
        projection: &PackageResourceAssetProjection,
    ) -> Result<bool, String> {
        if projection.package_generation == 0 {
            return Ok(false);
        }
        let authority_identity = Arc::downgrade(&self.package.snapshot);
        if !Weak::ptr_eq(&projection.authority_identity.0, &authority_identity) {
            return Ok(false);
        }
        let live = self.package.snapshot.read().map_err(|_| {
            "Package snapshot read lock poisoned for Resources asset revalidation".to_owned()
        })?;
        Ok(live.generation == projection.package_generation
            && live
                .user_states
                .registry(projection.user_id)
                .map(|user| user.all_overlay_paths(&projection.package_name))
                == Some(projection.overlay_paths.clone()))
    }
}

fn package_resource_asset_projection(
    snapshot: &PackageSnapshot,
    query: &PackageResourceAssetQuery,
    authority_identity: PackageResourceAuthorityIdentity,
) -> Result<PackageResourceAssetProjection, String> {
    if snapshot.generation == 0
        || query
            .expected_package_generation
            .map_or(false, |generation| generation != snapshot.generation)
    {
        return Err("Package Resources asset generation is absent or stale".to_owned());
    }
    snapshot
        .user_states
        .registry(query.user_id)
        .ok_or_else(|| format!("Android user {} has no Package state", query.user_id))?;
    let manifests = snapshot.manifests.as_ref().ok_or_else(|| {
        "Package manifest authority is unavailable for Resources assets".to_owned()
    })?;
    let apps_filter = snapshot
        .apps_filter
        .as_ref()
        .ok_or_else(|| "Package AppsFilter is unavailable for Resources assets".to_owned())?;
    let visibility = PackageVisibility::new(
        &snapshot.packages,
        &snapshot.settings,
        manifests,
        &snapshot.user_states,
        &snapshot.uid_owners,
        apps_filter,
        &snapshot.visibility_state,
    );
    if visibility
        .filter_app_access(&query.package_name, query.calling_uid, query.user_id, false)
        .map_err(|error| format!("Package Resources visibility failed: {error}"))?
    {
        return Err(format!(
            "Resources package {:?} is not visible to caller {}",
            query.package_name, query.calling_uid
        ));
    }
    resolved_package_resource_asset_projection(snapshot, query, authority_identity, true)
}

/// ApplicationInfo/ServiceInfo already passed original visibility under this same snapshot.
/// Projecting its resource paths must not add another AppsFilter decision.
pub(crate) fn resource_assets_for_resolved_application(
    snapshot: &PackageSnapshot,
    authority: &PackageSnapshotAuthority,
    query: &PackageResourceAssetQuery,
) -> Result<PackageResourceAssetProjection, String> {
    resolved_package_resource_asset_projection(
        snapshot,
        query,
        PackageResourceAuthorityIdentity(Arc::downgrade(&authority.snapshot)),
        true,
    )
}

/// ComponentResolver/PackageInfoUtils has already selected this ProviderInfo with
/// its real query flags. Project the same ApplicationInfo paths, without imposing
/// getResources' separate installed/hidden admission on a metadata query.
pub(crate) fn resource_assets_for_resolved_provider(
    snapshot: &PackageSnapshot,
    authority: &PackageSnapshotAuthority,
    query: &PackageResourceAssetQuery,
) -> Result<PackageResourceAssetProjection, String> {
    resolved_package_resource_asset_projection(snapshot, query,
        PackageResourceAuthorityIdentity(Arc::downgrade(&authority.snapshot)), false)
}

fn resolved_package_resource_asset_projection(
    snapshot: &PackageSnapshot,
    query: &PackageResourceAssetQuery,
    authority_identity: PackageResourceAuthorityIdentity,
    require_available: bool,
) -> Result<PackageResourceAssetProjection, String> {
    let user = snapshot
        .user_states
        .registry(query.user_id)
        .ok_or_else(|| format!("Android user {} has no Package state", query.user_id))?;
    let manifests = snapshot.manifests.as_ref().ok_or_else(|| {
        "Package manifest authority is unavailable for Resources assets".to_owned()
    })?;
    let setting = snapshot
        .settings
        .package(&query.package_name)
        .ok_or_else(|| format!("Resources package {:?} is absent", query.package_name))?;
    let package = snapshot
        .packages
        .package(&query.package_name)
        .ok_or_else(|| {
            format!(
                "Resources package {:?} has no runtime record",
                query.package_name
            )
        })?;
    let manifest = manifests.package(&query.package_name).ok_or_else(|| {
        format!(
            "Resources package {:?} has no active manifest",
            query.package_name
        )
    })?;
    let state = user.state(&query.package_name);
    if require_available && (!state.installed || user.is_hidden(&query.package_name)) {
        return Err(format!(
            "Resources package {:?} is unavailable for user {}",
            query.package_name, query.user_id
        ));
    }
    if setting.app_id() >= PER_USER_RANGE
        || package.app_id() != setting.app_id()
        || package.version_code != setting.version_code()
        || setting.version_code() != manifest.version_code
    {
        return Err(format!(
            "Resources package {:?} has inconsistent identity or version facts",
            query.package_name
        ));
    }
    let uid = query
        .user_id
        .checked_mul(PER_USER_RANGE)
        .and_then(|base| base.checked_add(setting.app_id()))
        .ok_or_else(|| "Resources package UID overflow".to_owned())?;
    let base_resource_path = canonical_path(&manifest.base_apk_path, "base resource APK")?;
    let splits = ordered_split_assets(manifest)?;
    let split_dependencies = split_dependencies(manifest, &splits)?;
    // PackageInfoUtils projects the PackageSetting's current usesLibraryFiles. Querying
    // resources must not rerun reconciliation or recursively validate provider manifests.
    let shared_library_resource_paths = setting
        .uses_library_files()
        .iter()
        .map(|path| canonical_path(path, "shared-library path"))
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .filter(|path| path.ends_with(".apk"))
        .collect::<Vec<_>>();
    let manifest_enabled = manifest.application_enabled.unwrap_or(true);

    Ok(PackageResourceAssetProjection {
        authority_identity,
        package_generation: snapshot.generation,
        package_name: query.package_name.clone(),
        resource_package_name: manifest.manifest_package_name.clone(),
        package_version_code: manifest.version_code,
        user_id: query.user_id,
        uid,
        installed: state.installed,
        hidden: user.is_hidden(&query.package_name),
        instant_app: state.instant_app,
        manifest_enabled,
        effective_enabled: user.is_application_enabled(&query.package_name, manifest_enabled),
        base_resource_path,
        splits,
        isolated_split_loading: manifest.isolated_split_loading,
        split_dependencies,
        shared_library_resource_paths,
        overlay_paths: user.all_overlay_paths(&query.package_name),
    })
}

pub(crate) fn ordered_split_assets(
    manifest: &crate::native_package_state::manifest::PackageManifest,
) -> Result<Vec<PackageResourceSplitAsset>, String> {
    if manifest.split_code_paths.len() != manifest.split_revision_codes.len()
        || manifest.split_code_paths.len() != manifest.split_dependency_declarations.len()
    {
        return Err("Package split resource facts are incomplete".to_owned());
    }
    manifest.split_code_paths_in_java_order()
        .into_iter()
        .map(|(name, path)| {
            let dependency = manifest
                .split_dependency(name)
                .ok_or_else(|| format!("split {name:?} has no dependency declaration"))?;
            Ok(PackageResourceSplitAsset {
                name: name.clone(),
                resource_path: canonical_path(path, "split resource APK")?,
                revision_code: *manifest
                    .split_revision_codes
                    .get(name)
                    .ok_or_else(|| format!("split {name:?} has no revision code"))?,
                feature_split: dependency.is_feature_split,
            })
        })
        .collect()
}

pub(crate) fn split_dependencies(
    manifest: &crate::native_package_state::manifest::PackageManifest,
    splits: &[PackageResourceSplitAsset],
) -> Result<Vec<PackageResourceSplitDependency>, String> {
    if !manifest.isolated_split_loading {
        return Ok(Vec::new());
    }
    let indices = splits
        .iter()
        .enumerate()
        .map(|(index, split)| (split.name.as_str(), index + 1))
        .collect::<BTreeMap<_, _>>();
    let mut graph = BTreeMap::from([(
        0_usize,
        PackageResourceSplitDependency {
            asset_index: 0,
            parent_asset_index: None,
            configuration_asset_indices: Vec::new(),
        },
    )]);
    for split in splits.iter().filter(|split| split.feature_split) {
        let declaration = declaration(manifest, &split.name)?;
        let parent_asset_index = declaration
            .uses_split_name
            .as_deref()
            .map(|parent| {
                indices.get(parent).copied().ok_or_else(|| {
                    format!(
                        "feature split {:?} has missing parent {parent:?}",
                        split.name
                    )
                })
            })
            .transpose()?
            .or(Some(0));
        let asset_index = indices[split.name.as_str()];
        graph.insert(
            asset_index,
            PackageResourceSplitDependency {
                asset_index,
                parent_asset_index,
                configuration_asset_indices: Vec::new(),
            },
        );
    }
    for split in splits.iter().filter(|split| !split.feature_split) {
        let declaration = declaration(manifest, &split.name)?;
        let target = declaration
            .config_for_split
            .as_deref()
            .map(|target| {
                indices.get(target).copied().ok_or_else(|| {
                    format!(
                        "configuration split {:?} has missing target {target:?}",
                        split.name
                    )
                })
            })
            .transpose()?
            .unwrap_or(0);
        graph
            .get_mut(&target)
            .ok_or_else(|| {
                format!(
                    "configuration split {:?} targets a non-feature asset",
                    split.name
                )
            })?
            .configuration_asset_indices
            .push(indices[split.name.as_str()]);
    }
    Ok(graph.into_values().collect())
}

fn declaration<'a>(
    manifest: &'a crate::native_package_state::manifest::PackageManifest,
    name: &str,
) -> Result<&'a ManifestSplitDependencyDeclaration, String> {
    manifest
        .split_dependency(name)
        .ok_or_else(|| format!("split {name:?} has no dependency declaration"))
}

fn canonical_path(path: &Path, label: &str) -> Result<String, String> {
    let value = path
        .to_str()
        .filter(|value| canonical_absolute_path(value))
        .ok_or_else(|| format!("Package {label} is not a canonical absolute UTF-8 path"))?;
    Ok(value.to_owned())
}

fn canonical_absolute_path(value: &str) -> bool {
    if value.is_empty() || value.as_bytes().contains(&0) {
        return false;
    }
    let mut components = Path::new(value).components();
    matches!(components.next(), Some(Component::RootDir))
        && components.all(|component| matches!(component, Component::Normal(_)))
}
