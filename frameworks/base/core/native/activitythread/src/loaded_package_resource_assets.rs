// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! LoadedApk's single stateless resource-path and base-split selection implementation.
//! The retained ApplicationInfo, package registry and Resources caches stay in their
//! original owners; this internal platform crate contains no state or PM lookup.
use native_framework_resources::PackageResourcesAssetFacts;
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
use native_handler_runtime::CallbackFailure;
use std::path::{Path, PathBuf};

/// Borrowed original ApplicationInfo paths, not a second owned DTO or Package snapshot.
pub struct ApplicationResourcePaths<'a> {
    /// Original package identity associated with these paths.
    pub package_name: &'a str,
    /// Generation already carried by this retained ApplicationInfo.
    pub package_generation: i64,
    /// Original LoadedApk resDir.
    pub base_resource_path: &'a str,
    /// Original split resource paths in their Package order.
    pub split_resource_paths: &'a [String],
    /// Original shared-library resource path order.
    pub shared_library_files: &'a [String],
    /// Original nullable overlay array and each nullable entry.
    pub overlay_paths: Option<&'a [Option<String>]>,
    /// Original base-configuration split indices; null means every split.
    pub base_configuration_splits: Option<&'a [i32]>,
}

/// LoadedApk.getSplitPaths(null) over these already-retained asset facts.
pub fn default_resource_assets(facts: &PackageResourcesAssetFacts,
    base_configuration_splits: Option<&[usize]>) -> Result<PackageResourcesAssetFacts, String> {
    let splits = if let Some(indices) = base_configuration_splits {
        indices.iter().map(|index| index.checked_sub(1)
            .and_then(|index| facts.split_apks().get(index)).cloned()
            .ok_or_else(|| "LoadedApk base configuration split index is invalid".to_owned()))
            .collect::<Result<Vec<_>, _>>()?
    } else { facts.split_apks().to_vec() };
    PackageResourcesAssetFacts::new(
        facts.package_name().to_owned(), facts.user_id(), facts.package_generation(),
        facts.base_apk().map(Path::to_path_buf), splits, facts.shared_library_apks().to_vec(),
        facts.overlay_paths().to_vec()).map_err(|error| error.to_string())
}

/// Original getResDir/getSplitPaths(null), shared by process and resource-only LoadedApks.
/// `boundary` retains the allocating owner's existing native diagnostic type, without
/// guessing an Android Throwable from an invalid Native path/index/generation.
pub fn application_resource_assets(info: ApplicationResourcePaths<'_>, user_id: u32,
    boundary: impl Fn(String) -> CallbackFailure) -> Result<PackageResourcesAssetFacts, CallbackFailure> {
    let original_indices = info.base_configuration_splits;
    let assets = all_application_resource_assets(info, user_id, &boundary)?;
    let indices = original_indices.map(|indices| indices.iter()
        .map(|index| usize::try_from(*index)
            .map_err(|_| "ApplicationInfo split index is negative".to_owned()))
        .collect::<Result<Vec<_>, _>>()).transpose().map_err(&boundary)?;
    default_resource_assets(&assets, indices.as_deref()).map_err(boundary)
}

/// LoadedApk.getSplitResDirs before the isolated-split branch of createActivityContext.
/// In particular, an ordinary Activity does not use getSplitPaths(null)'s base-only
/// configuration selection. Library files stay complete in the ResourcesKey.
pub fn all_application_resource_assets(info: ApplicationResourcePaths<'_>, user_id: u32,
    boundary: impl Fn(String) -> CallbackFailure) -> Result<PackageResourcesAssetFacts, CallbackFailure> {
    let generation = u64::try_from(info.package_generation)
        .map_err(|_| boundary("embedded ApplicationInfo generation is negative".to_owned()))?;
    let assets = PackageResourcesAssetFacts::new(
        info.package_name.to_owned(), user_id, generation,
        Some(PathBuf::from(info.base_resource_path)),
        info.split_resource_paths.iter().map(PathBuf::from).collect(),
        info.shared_library_files.iter().map(PathBuf::from).collect(),
        info.overlay_paths.unwrap_or_default().iter()
            .map(|path| path.as_ref().map(PathBuf::from)
                .ok_or_else(|| "ApplicationInfo contains a null overlay path".to_owned()))
            .collect::<Result<Vec<_>, _>>().map_err(&boundary)?,
    ).map_err(CallbackFailure::new)?;
    Ok(assets)
}

/// LoadedApk(ActivityThread)'s original system-package resource inputs.
/// Its resDir, splitResDirs and overlay paths stay null even after
/// installSystemApplicationInfo replaces ApplicationInfo. Only that ApplicationInfo's
/// sharedLibraryFiles change; ResourcesManager itself filters code-only library files.
pub fn system_resource_assets(user_id: u32, package_generation: u64,
    shared_library_files: &[String]) -> Result<PackageResourcesAssetFacts, CallbackFailure> {
    PackageResourcesAssetFacts::new("android".to_owned(), user_id, package_generation,
        None, Vec::new(), shared_library_files.iter().map(PathBuf::from).collect(), Vec::new())
        .map_err(CallbackFailure::new)
}
