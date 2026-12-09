// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Package's original service queries and their same-snapshot ServiceInfo projection.
//! Direct getServiceInfo preserves component matching flags and the original field projection.
//! The IMMS implicit query remains separate; its instant/enforced-filter branches are unpaired.
use super::{illegal_state, security, NativePackageManagerService, PackageSnapshot};

#[derive(Debug)]
struct ServiceQueryBoundary { operation: &'static str, path: &'static str }
impl std::fmt::Display for ServiceQueryBoundary {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(output, "Native {} {} is not paired", self.operation, self.path)
    }
}
impl std::error::Error for ServiceQueryBoundary {}
pub(super) fn service_query_unpaired(path: &'static str) -> binder::Status {
    native_framework::native_binder_death::failure::callback_failure_to_status(
        native_framework::native_handler_runtime::CallbackFailure::new(ServiceQueryBoundary {
            operation: "queryIntentServices", path,
        }))
}
fn service_info_unpaired(path: &'static str) -> binder::Status {
    native_framework::native_binder_death::failure::callback_failure_to_status(
        native_framework::native_handler_runtime::CallbackFailure::new(ServiceQueryBoundary {
            operation: "getServiceInfo", path,
        }))
}
use crate::native_package_state::component_resolver::{ComponentQuery, ComponentResolver, ResolvedComponent,
    package_is_available, component_matches_user_state,
    MATCH_DIRECT_BOOT_AWARE, MATCH_DIRECT_BOOT_UNAWARE, MATCH_DISABLED_UNTIL_USED_COMPONENTS,
    MATCH_INSTANT, MATCH_SYSTEM_ONLY};
use crate::native_package_state::{
    abi::{application_native_library_paths, PackageAbiEnvironment},
    manifest::{ComponentKind, ManifestComponent, ManifestMetaDataValue, PackageManifest},
    shared_libraries::{LibraryKey, SharedLibraryKind, SharedLibraryRegistry},
    user_state::COMPONENT_ENABLED_STATE_DISABLED_UNTIL_USED,
};
use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::{
    NativeApplicationProcessClass::NativeApplicationProcessClass,
    NativeApplicationResources::NativeApplicationResources,
    NativeApplicationSplitDependency::NativeApplicationSplitDependency,
    NativeServiceApplicationDeclaration::NativeServiceApplicationDeclaration,
    NativeServiceApplicationState::NativeServiceApplicationState,
    NativeServiceIntentMatch::NativeServiceIntentMatch,
    NativeServiceSharedLibraries::NativeServiceSharedLibraries,
    NativeServiceSharedLibrary::NativeServiceSharedLibrary,
};
pub(super) use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::{
    NativeServiceComponent::NativeServiceComponent, NativeServiceMetaData::NativeServiceMetaData,
    NativeServiceApplicationInfo::NativeServiceApplicationInfo,
    NativeServiceResolveInfo::NativeServiceResolveInfo,
};

const GET_META_DATA: u32 = 0x80;

fn application_info_private_flags_ext(manifest: &PackageManifest, cpu_abi_overridden: bool)
    -> binder::Result<i32> {
    let system_config = crate::native_system_config::android_system_config()
        .map_err(|error| illegal_state(error.to_string()))?;
    let application = &manifest.application_info;
    let flags = i32::from(manifest.profileable)
        | (i32::from(application.request_foreground_service_exemption) << 1)
        | (i32::from(application.attributions_user_visible) << 2)
        | (i32::from(manifest.application_enable_on_back_invoked_callback) << 3)
        | (i32::from(system_config.allows_hidden_apis(&manifest.package_name)) << 4)
        | (i32::from(cpu_abi_overridden) << 5);
    Ok(flags)
}

fn shared_library_projection(
    registry: &SharedLibraryRegistry,
    keys: &[LibraryKey],
    string_path: &impl Fn(&std::path::Path) -> binder::Result<String>,
) -> binder::Result<NativeServiceSharedLibraries> {
    use std::collections::{BTreeMap, BTreeSet};

    fn append<'a>(
        registry: &'a SharedLibraryRegistry,
        key: &LibraryKey,
        string_path: &impl Fn(&std::path::Path) -> binder::Result<String>,
        entries: &mut Vec<NativeServiceSharedLibrary>,
        indices: &mut BTreeMap<&'a LibraryKey, i32>,
        active: &mut BTreeSet<&'a LibraryKey>,
    ) -> binder::Result<i32> {
        if let Some(&index) = indices.get(key) {
            return Ok(index);
        }
        let library = registry.get(key)
            .ok_or_else(|| illegal_state("ApplicationInfo shared library missing from Package snapshot"))?;
        if !active.insert(library.key()) {
            return Err(illegal_state("ApplicationInfo shared-library dependency cycle cannot be parcelled"));
        }
        let dependencies = library.dependency_keys().map(|keys| {
            keys.iter().map(|key| append(registry, key, string_path, entries, indices, active))
                .collect::<binder::Result<Vec<_>>>()
        }).transpose()?;
        active.remove(library.key());

        let index = i32::try_from(entries.len())
            .map_err(|_| illegal_state("ApplicationInfo shared-library index overflow"))?;
        let library_type = match library.kind() {
            SharedLibraryKind::BuiltIn => 0,
            SharedLibraryKind::Dynamic => 1,
            SharedLibraryKind::Static => 2,
            SharedLibraryKind::Sdk => 3,
        };
        entries.push(NativeServiceSharedLibrary {
            path: library.path().map(string_path).transpose()?,
            packageName: library.package_name().map(str::to_owned),
            codePaths: library.code_paths().map(|paths| {
                paths.iter().map(|path| string_path(path).map(Some)).collect::<binder::Result<Vec<_>>>()
            }).transpose()?,
            name: library.name().to_owned(),
            version: library.version().unwrap_or(-1),
            libraryType: library_type,
            declaringPackageName: library.declaring_package_name().to_owned(),
            declaringPackageVersion: library.declaring_package_version(),
            dependencies,
            nativeLibrary: library.is_native(),
        });
        indices.insert(library.key(), index);
        Ok(index)
    }

    let mut entries = Vec::new();
    let mut indices = BTreeMap::new();
    let mut active = BTreeSet::new();
    let roots = keys.iter().map(|key| {
        append(registry, key, string_path, &mut entries, &mut indices, &mut active)
    }).collect::<binder::Result<_>>()?;
    Ok(NativeServiceSharedLibraries { roots, entries })
}

pub(super) fn service_metadata<'a>(entries: impl Iterator<Item = (&'a String, &'a ManifestMetaDataValue)> + 'a)
    -> impl Iterator<Item = NativeServiceMetaData> + 'a {
    entries.map(|(name, value)| {
        let (kind, text, bits) = match value {
            ManifestMetaDataValue::String(value) => (0, value.clone(), 0),
            ManifestMetaDataValue::Boolean(value) => (1, String::new(), i64::from(*value)),
            ManifestMetaDataValue::Integer(value) => (2, String::new(), i64::from(*value)),
            ManifestMetaDataValue::FloatBits(value) => (3, String::new(), i64::from(*value)),
            ManifestMetaDataValue::Resource(value) => (4, String::new(), i64::from(*value)),
        };
        NativeServiceMetaData { name: name.clone(), kind, text, bits }
    })
}

fn service_info_from_snapshot(snapshot: &PackageSnapshot, manifest: &PackageManifest,
    component: &ManifestComponent, user: u32, flags: u32, resolved: Option<ResolvedComponent>,
    abi_environment: &PackageAbiEnvironment) -> binder::Result<NativeServiceResolveInfo> {
    let package = &manifest.package_name;
    let setting = snapshot.settings.package(package)
        .ok_or_else(|| illegal_state("Resolved service lost PackageSetting"))?;
    let user_state = snapshot.user_states.registry(user)
        .ok_or_else(|| illegal_state("Package user restrictions missing"))?;
    let uid = resolved.as_ref().map_or_else(|| {
        (user as i32).wrapping_mul(100_000).wrapping_add((setting.app_id() % 100_000) as i32)
    }, |row| row.uid as i32);
    let application_flags = super::super::activity_manager_consumer::application_info_flags(
        snapshot, setting, user_state, package);
    let create_timestamp = native_framework::native_handler_runtime::uptime_millis() as i64;
    let paths = super::super::activity_manager_consumer::loaded_package_facts(package, manifest,
        setting.has_shared_user(), setting.volume_uuid(), user).map_err(illegal_state)?;
    // Use the selected Package generation. Opening Resources and resolving a
    // LoadedApk base split are later calls by the consumer.
    let implicit = resolved.is_some();
    let string_path = |path: &std::path::Path| path.to_str().map(str::to_owned)
        .ok_or_else(|| if implicit {
            service_query_unpaired("non-UTF-8 ApplicationInfo path transport")
        } else {
            service_info_unpaired("non-UTF-8 ServiceInfo ApplicationInfo path")
        });
    let splits = manifest.split_code_paths_in_java_order();
    let split_dependencies = if manifest.isolated_split_loading && !splits.is_empty() {
        use super::super::resource_assets_consumer::{ordered_split_assets, split_dependencies};
        let index = |value| i32::try_from(value).map_err(|_| illegal_state("ApplicationInfo split index overflow"));
        let assets = ordered_split_assets(manifest).map_err(illegal_state)?;
        split_dependencies(manifest, &assets).map_err(illegal_state)?.into_iter().map(|entry| {
            Ok(NativeApplicationSplitDependency {
                splitIndex: index(entry.asset_index())?,
                parentIndex: entry.parent_asset_index().map(index).transpose()?.unwrap_or(-1),
                configurationIndices: entry.configuration_asset_indices().iter().copied().map(index)
                    .collect::<binder::Result<_>>()?,
            })
        }).collect::<binder::Result<_>>()?
    } else { Vec::new() };
    let overlays = user_state.all_overlay_paths(package);
    let application = &manifest.application_info;
    let use_round_icon = snapshot.framework_package_config.as_ref()
        .ok_or_else(|| illegal_state("Package icon configuration missing"))?
        .use_round_icon();
    let icon = |normal, round| if use_round_icon && round != 0 { round } else { normal } as i32;
    let application_declaration = NativeServiceApplicationDeclaration {
        labelResourceId: manifest.application_label_resource_id as i32,
        nonLocalizedLabel: manifest.application_non_localized_label.clone(),
        icon: icon(manifest.application_icon_resource_id, application.presentation.round_icon),
        iconResourceId: manifest.application_icon_resource_id as i32,
        roundIconResourceId: application.presentation.round_icon as i32,
        logoResourceId: application.presentation.logo as i32,
        bannerResourceId: application.presentation.banner as i32,
        descriptionResourceId: application.presentation.description as i32,
        className: manifest.application_class_name.clone(),
        processName: manifest.process_name.clone(),
        taskAffinity: manifest.application_task_affinity.clone(),
        permission: manifest.application_permission.clone(),
        theme: manifest.application_theme_resource_id as i32,
        minSdkVersion: manifest.min_sdk_version,
        longVersionCode: manifest.version_code,
        installLocation: manifest.install_location,
        manageSpaceActivityName: application.manage_space_activity_name.clone(),
        backupAgentName: manifest.backup_agent_name.clone(),
        uiOptions: manifest.application_ui_options,
        fullBackupContent: manifest.full_backup_content,
        dataExtractionRulesResourceId: manifest.data_extraction_rules_resource_id as i32,
        crossProfile: manifest.cross_profile,
        networkSecurityConfigResourceId: manifest.network_security_config_resource_id as i32,
        targetSandboxVersion: application.target_sandbox_version.unwrap_or(1),
        classLoaderName: application.class_loader_name.clone(),
        splitNames: splits.iter().map(|(name, _)| (*name).clone()).collect(),
        splitClassLoaderNames: (!splits.is_empty()).then(|| splits.iter().map(|(name, _)|
            application.split_class_loader_names.get(*name).cloned()).collect()),
        compileSdkVersion: manifest.compile_sdk_version,
        compileSdkVersionCodename: manifest.compile_sdk_version_codename.clone(),
        appComponentFactory: manifest.app_component_factory.clone(),
        zygotePreloadName: application.zygote_preload_name.clone(),
        gwpAsanMode: manifest.gwp_asan_mode,
        memtagMode: manifest.memtag_mode,
        nativeHeapZeroInitialized: manifest.native_heap_zero_initialized,
        requestRawExternalStorageAccess: application.request_raw_external_storage_access.map_or(-1, i32::from),
        localeConfigResourceId: application.locale_config_resource_id as i32,
        metadata: (flags & GET_META_DATA != 0 && !manifest.application_meta_data.is_empty())
            .then(|| service_metadata(manifest.application_meta_data.iter()).map(Some).collect()),
        applicationClassesByProcess: manifest.processes.values().filter_map(|process| {
            let class = process.application_class_name.as_ref().filter(|name| !name.is_empty())?;
            Some(NativeApplicationProcessClass { processName: process.name.clone(), className: class.clone() })
        }).collect(),
        splitDependencies: split_dependencies,
        knownActivityEmbeddingCerts: application.known_activity_embedding_certs.iter()
            .map(|cert| cert.to_uppercase()).collect::<std::collections::BTreeSet<_>>().into_iter().collect(),
    };
    let application_resources = NativeApplicationResources {
        packageName: package.clone(), uid, targetSdkVersion: manifest.target_sdk_version,
        requiresSmallestWidthDp: manifest.requires_smallest_width_dp,
        compatibleWidthLimitDp: manifest.compatible_width_limit_dp,
        largestWidthLimitDp: manifest.largest_width_limit_dp,
        packageGeneration: snapshot.generation as i64, debuggable: manifest.debuggable,
        dataDir: Some(paths.data_dir), credentialProtectedDataDir: paths.credential_protected_data_dir,
        deviceProtectedDataDir: paths.device_protected_data_dir,
        defaultToDeviceProtectedStorage: paths.default_to_device_protected_storage,
        baseResourcePath: string_path(&manifest.base_apk_path)?,
        splitResourcePaths: splits.into_iter().map(|(_, path)| string_path(path))
            .collect::<binder::Result<Vec<_>>>()?,
        // Keep all original library entries. ResourcesManager filters them later.
        sharedLibraryFiles: setting.uses_library_files().iter().map(|path| string_path(path))
            .collect::<binder::Result<Vec<_>>>()?,
        overlayPaths: overlays.as_ref().map(|paths|
            paths.overlay_paths().iter().cloned().map(Some).collect()),
        baseConfigurationSplits: None,
    };
    // PackageInfoUtils coerces the empty metadata Bundle to null.
    let metadata_present = flags & GET_META_DATA != 0 && !component.meta_data.is_empty();
    let metadata = if metadata_present { service_metadata(component.meta_data.iter()).collect() } else { Vec::new() };
    let intent_match = resolved.map(|row| NativeServiceIntentMatch {
        priority: row.priority, matchValue: row.match_value, isDefault: row.is_default,
        labelResourceId: row.resolve_label_resource_id as i32,
        nonLocalizedLabel: row.resolve_non_localized_label,
        iconResourceId: icon(row.resolve_icon_resource_id, row.resolve_round_icon_resource_id),
    });
    let application_enabled_setting = user_state.enabled_state(package);
    // PackageInfoUtils.updateApplicationInfo enables DISABLED_UNTIL_USED in
    // the returned ApplicationInfo only when the same query asks to match it.
    let application_enabled = if application_enabled_setting == COMPONENT_ENABLED_STATE_DISABLED_UNTIL_USED {
        flags & MATCH_DISABLED_UNTIL_USED_COMPONENTS != 0
    } else {
        user_state.is_application_enabled(package, manifest.application_enabled.unwrap_or(true))
    };
    let libraries = application_native_library_paths(setting, manifest, abi_environment)
        .map_err(|error| illegal_state(error.to_string()))?;
    let shared_libraries = if setting.uses_library_keys().is_empty() {
        None
    } else {
        let registry = snapshot.shared_libraries.as_ref()
            .ok_or_else(|| illegal_state("Package shared-library registry missing"))?;
        Some(shared_library_projection(registry, setting.uses_library_keys(), &string_path)?)
    };
    let application_state = NativeServiceApplicationState {
        enabled: application_enabled, enabledSetting: application_enabled_setting,
        category: snapshot.application_category(manifest, setting),
        privateFlags: application_flags.private as i32,
        privateFlagsExt: application_info_private_flags_ext(manifest, setting.cpu_abi_override().is_some())?,
        sharedLibraries: shared_libraries,
        volumeUuid: setting.volume_uuid().map(str::to_owned),
        scanSourceDir: setting.code_path().to_owned(), scanPublicSourceDir: setting.code_path().to_owned(),
        nativeLibraryDir: string_path(libraries.primary_dir())?,
        secondaryNativeLibraryDir: libraries.secondary_dir().map(string_path).transpose()?,
        nativeLibraryRootDir: string_path(libraries.root_dir())?,
        nativeLibraryRootRequiresIsa: libraries.root_requires_isa(),
        primaryCpuAbi: setting.primary_cpu_abi().map(str::to_owned),
        secondaryCpuAbi: setting.secondary_cpu_abi().map(str::to_owned),
        resourceDirs: overlays.as_ref().map(|paths| paths.resource_dirs().iter().cloned().map(Some).collect()),
        seInfo: snapshot.packages.package(package).map(|record| record.seinfo.clone()),
        seInfoUser: if user_state.state(package).instant_app { ":ephemeralapp:complete" } else { ":complete" }.to_owned(),
        hiddenUntilInstalled: snapshot.visibility_state.is_hidden_until_installed(package),
        createTimestamp: create_timestamp,
    };
    let presentation = component.service_presentation.as_deref().copied().unwrap_or_default();
    let (component_label, component_icon) = snapshot.user_states.component_presentation(user, package,
        &component.class_name, component.non_localized_label.as_deref(),
        icon(component.activity_icon_resource_id, presentation.round_icon));
    Ok(NativeServiceResolveInfo {
        service: NativeServiceComponent {
            packageName: package.clone(), className: component.class_name.clone(),
            processName: component.process_name.to_string(), uid, targetSdkVersion: manifest.target_sdk_version,
            flags: component.flags as i32, permission: component.permission.as_deref().map(str::to_owned), metadata,
        },
        directBootAware: component.direct_boot_aware,
        metadataPresent: metadata_present, applicationFlags: application_flags.public as i32,
        applicationResources: application_resources, intentMatch: intent_match,
        serviceLabelResourceId: component.label_resource_id as i32,
        serviceNonLocalizedLabel: component_label,
        applicationDeclaration: application_declaration,
        applicationState: application_state,
        componentEnabled: component.enabled, componentExported: component.exported,
        componentSplitName: component.split_name.as_deref().map(str::to_owned),
        componentAttributionTags: component.attribution_tags.to_vec(),
        foregroundServiceType: component.foreground_service_type as i32,
        componentIconResourceId: component_icon,
        componentLogoResourceId: presentation.logo as i32,
        componentBannerResourceId: presentation.banner as i32,
        componentDescriptionResourceId: presentation.description as i32,
    })
}

impl NativePackageManagerService {
    // ComputerEngine.enforceCrossUserOrProfilePermission, shared by these two
    // original service operations. Identity is cleared only for the profile lookup.
    fn enforce_service_query_user_permission(computer: &super::super::computer::Computer,
        sources: &super::PackageMetadataQuerySources, caller: i32, user: u32,
        operation: &str) -> binder::Result<()> {
        let user_id = user as i32;
        if caller / 100_000 != user_id && !matches!(caller, 0 | 1000)
            && (sources.check_calling_or_self_permission)(
                "android.permission.INTERACT_ACROSS_USERS_FULL")? != 0
            && (sources.check_calling_or_self_permission)(
                "android.permission.INTERACT_ACROSS_USERS")? != 0 {
            let same_profile = {
                let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
                sources.users.is_same_profile_group((caller / 100_000) as u32, user)
                    .map_err(illegal_state)?
            };
            let profile_granted = if same_profile {
                let calling_package = computer.package_for_uid_internal(caller)?
                    .ok_or_else(|| binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                        Some("Computer.getPackage(callingUid) returned null")))?;
                (sources.check_interact_across_profiles_preflight)(caller, Some(&calling_package))? == 0
            } else { false };
            if !profile_granted {
                let profile = if same_profile { " or android.permission.INTERACT_ACROSS_PROFILES" } else { "" };
                let message = format!("{operation}: UID {caller} requires android.permission.INTERACT_ACROSS_USERS_FULL or android.permission.INTERACT_ACROSS_USERS{profile} to access user {user_id}.");
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "PackageManager", &message);
                return Err(security(message));
            }
        }
        Ok(())
    }

    /// ComputerEngine's implicit queryIntentServices path reached by IMMS. Each call owns
    /// its Computer; the later known-IME query must not reuse this result or generation.
    pub(super) fn query_intent_services_on_computer(&self, computer: &super::super::computer::Computer,
        intent: native_framework::native_intent::Intent, flags: i64, user_id: i32,
        caller: i32) -> binder::Result<Vec<
            native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
                NativeServiceResolveInfo::NativeServiceResolveInfo>> {
        use crate::native_package_state::component_resolver::MATCH_DISABLED_COMPONENTS;
        const GET_SERVICES: u32 = 0x04;
        const MATCH_DIRECT_BOOT_AUTO: u32 = 0x1000_0000;
        let Ok(user) = u32::try_from(user_id) else { return Ok(Vec::new()); };
        let sources = self.metadata.lock()
            .map_err(|_| illegal_state("Package metadata source lock poisoned"))?
            .clone().ok_or_else(|| illegal_state("Package metadata sources missing"))?;
        if !sources.users.exists(user).map_err(illegal_state)? { return Ok(Vec::new()); }
        Self::enforce_service_query_user_permission(computer, &sources, caller, user,
            "query intent receivers")?;
        let snapshot = &computer.state;
        // Original getInstantAppPackageName precedes updateFlagsForResolve. The selected
        // system caller is not instant; other instant visibility/installer branches are
        // genuinely unpaired, never a manufactured empty list.
        if Self::caller(snapshot, caller)?.is_instant_app() {
            return Err(service_query_unpaired("instant-app caller visibility/installer"));
        }
        let mut flags = u32::try_from(flags)
            .map_err(|_| service_query_unpaired("high ResolveInfo flag bits"))?;
        if self.authority.safe_mode.load(std::sync::atomic::Ordering::Relaxed) {
            flags |= MATCH_SYSTEM_ONLY;
        }
        flags &= !(0x0100_0000 | 0x0200_0000); // Normal caller's instant visibility flags.
        if flags & MATCH_INSTANT != 0 {
            return Err(service_query_unpaired("canViewInstantApps and instant service generation"));
        }
        if flags & (MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE) == 0 {
            let unlocked = (sources.user_is_unlocking_or_unlocked)(user).map_err(illegal_state)?;
            flags |= MATCH_DIRECT_BOOT_AWARE
                | if unlocked { MATCH_DIRECT_BOOT_UNAWARE } else { 0 };
        }
        // GET_SERVICES controls PackageInfo's component arrays. This query already
        // selects ServiceInfo rows and may receive it from the original caller.
        let implemented_flags = GET_SERVICES | GET_META_DATA | MATCH_DISABLED_COMPONENTS
            | MATCH_DISABLED_UNTIL_USED_COMPONENTS | MATCH_DIRECT_BOOT_AWARE
            | MATCH_DIRECT_BOOT_UNAWARE | MATCH_DIRECT_BOOT_AUTO | MATCH_SYSTEM_ONLY;
        if flags & !implemented_flags != 0 {
            return Err(service_query_unpaired("other ServiceInfo generation flags"));
        }
        if intent.component.is_some() {
            return Err(service_query_unpaired("explicit service and enforced intent-filter matching"));
        }
        let manifests = snapshot.manifests.as_ref()
            .ok_or_else(|| illegal_state("Package manifests missing"))?;
        let apps_filter = snapshot.apps_filter.as_ref()
            .ok_or_else(|| illegal_state("Package AppsFilter missing"))?;
        let query = ComponentQuery { intent: intent.query(), kind: ComponentKind::Service,
            flags, user_id: user, calling_uid: caller };
        // Existing Package resolver: per-user availability/enabled-state, direct boot,
        // and the normal caller's AppsFilter decision. Preserve its ordering/deduplication.
        let rows = ComponentResolver::new(&snapshot.settings, manifests,
            &snapshot.user_states, apps_filter).query(&query);
        let Some(user_state) = snapshot.user_states.registry(user) else { return Ok(Vec::new()); };
        rows.into_iter().filter(|row| {
            !snapshot.visibility_state.is_hidden_until_installed(&row.package_name)
                || user_state.state(&row.package_name).installed
        }).map(|row| {
            let manifest = manifests.package(&row.package_name)
                .ok_or_else(|| illegal_state("Resolved service lost Package manifest"))?;
            let declaration = manifest.components.iter().find(|component|
                component.kind == ComponentKind::Service && component.class_name == row.class_name)
                .ok_or_else(|| illegal_state("Resolved service lost ParsedService"))?;
            service_info_from_snapshot(snapshot, manifest, declaration, user, flags, Some(row),
                &self.abi_environment)
        }).collect()
    }

    /// ComputerEngine.getServiceInfo, including WPMS GET_META_DATA|GET_PERMISSIONS.
    /// Matching flags select the declaration; only GET_META_DATA changes its metadata.
    /// Permission always comes from ParsedService, not a GET_PERMISSIONS field gate.
    pub(super) fn component_service_info(&self, package: &str, class_name: &str,
        flags: i64, user_id: i32) -> binder::Result<Option<NativeServiceResolveInfo>> {
        const MATCH_HIDDEN_UNTIL_INSTALLED_COMPONENTS: u32 = 0x2000_0000;
        let computer = self.authority.computer_snapshots.unfiltered(&self.authority)
            .map_err(illegal_state)?;
        let snapshot = &computer.state;
        let sources = self.metadata.lock()
            .map_err(|_| illegal_state("Package metadata source lock poisoned"))?
            .clone().ok_or_else(|| illegal_state("Package metadata sources missing"))?;
        let Ok(user) = u32::try_from(user_id) else { return Ok(None); };
        if !sources.users.exists(user).map_err(illegal_state)? { return Ok(None); }
        let caller = Self::transaction_caller_uid()?;
        // This original path tests only the low matching/metadata bits, not a whitelist
        // of complete flag combinations. PackageInfo-only bits such as GET_PERMISSIONS
        // (and high long bits) have no ServiceInfo-generation effect.
        let mut effective_flags = flags as u32;
        if effective_flags & (MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE) == 0 {
            let unlocked = (sources.user_is_unlocking_or_unlocked)(user).map_err(illegal_state)?;
            effective_flags |= MATCH_DIRECT_BOOT_AWARE
                | if unlocked { MATCH_DIRECT_BOOT_UNAWARE } else { 0 };
        }
        Self::enforce_service_query_user_permission(&computer, &sources, caller, user,
            "get service info")?;
        let manifests = snapshot.manifests.as_ref()
            .ok_or_else(|| illegal_state("Package manifests missing"))?;
        let Some(manifest) = manifests.package(package) else { return Ok(None); };
        let Some(component) = manifest.components.iter().find(|component|
            component.kind == ComponentKind::Service && component.class_name == class_name)
            else { return Ok(None); };
        let Some(setting) = snapshot.settings.package(package) else { return Ok(None); };
        let user_state = snapshot.user_states.registry(user)
            .ok_or_else(|| illegal_state("Package user restrictions missing"))?;
        let state = user_state.state(package);
        // Settings.isEnabledAndMatch -> PackageUserStateUtils.isMatch. Reuse the
        // original Package predicates without queryIntentServices' instant-app filtering.
        if !package_is_available(user_state, package, state, setting.is_system(), effective_flags)
            || !component_matches_user_state(user_state, package, component,
                manifest.application_enabled.unwrap_or(true), effective_flags)
            || effective_flags & MATCH_SYSTEM_ONLY != 0 && !setting.is_system() {
            return Ok(None);
        }
        if snapshot.visibility()?.filter_component_access(package, class_name,
            ComponentKind::Service, caller, user).map_err(|error| illegal_state(error.to_string()))? {
            return Ok(None);
        }
        // After the caller's visibility decision, generateServiceInfo/ApplicationInfo
        // applies checkUseInstalledOrHidden. The availability check above already
        // supplies its installed/hidden and system-known-package result.
        if effective_flags & MATCH_HIDDEN_UNTIL_INSTALLED_COMPONENTS == 0
            && !state.installed && snapshot.visibility_state.is_hidden_until_installed(package) {
            return Ok(None);
        }
        service_info_from_snapshot(snapshot, manifest, component, user, effective_flags, None,
            &self.abi_environment)
            .map(Some)
    }

    /// RegisteredServicesCache supplies both direct-boot bits explicitly, even for a locked
    /// user. XML and persistent type/UID selection are later Framework cache operations.
    pub(super) fn sync_adapter_services(&self, user_id: i32, allow_instant: bool)
        -> binder::Result<Vec<native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
            NativeSyncAdapterService::NativeSyncAdapterService>> {
        use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::{
            NativeSyncAdapterService::NativeSyncAdapterService,
            NativeApplicationResources::NativeApplicationResources,
        };
        let caller = Self::transaction_caller_uid()?;
        if !matches!(caller, 0 | 1000) {
            return Err(security("SyncAdapter service-management query requires system or root"));
        }
        // PMS selects its Computer before UserManager/resolve flag calls. Keep that shared
        // immutable generation through projection without retaining the live Package lock.
        let computer = self.authority.computer_snapshots.unfiltered(&self.authority)
            .map_err(illegal_state)?;
        let snapshot = &computer.state;
        let Ok(user) = u32::try_from(user_id) else { return Ok(Vec::new()); };
        let sources = self.metadata.lock()
            .map_err(|_| illegal_state("Package metadata source lock poisoned"))?
            .clone().ok_or_else(|| illegal_state("Package metadata sources missing before publication"))?;
        if !sources.users.exists(user).map_err(illegal_state)? { return Ok(Vec::new()); }
        let mut flags = MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE;
        if allow_instant { flags |= MATCH_INSTANT; }
        if self.authority.safe_mode.load(std::sync::atomic::Ordering::Relaxed) {
            flags |= MATCH_SYSTEM_ONLY;
        }
        let manifests = snapshot.manifests.as_ref()
            .ok_or_else(|| illegal_state("Package manifests missing"))?;
        let apps_filter = snapshot.apps_filter.as_ref()
            .ok_or_else(|| illegal_state("Package AppsFilter missing"))?;
        let query = ComponentQuery {
            intent: crate::native_package_state::component_resolver::IntentQuery {
                action: Some("android.content.SyncAdapter".to_owned()), ..Default::default()
            }, kind: ComponentKind::Service, flags, user_id: user, calling_uid: caller,
        };
        let results = ComponentResolver::new(&snapshot.settings, manifests,
            &snapshot.user_states, apps_filter).query(&query);
        let user_state = snapshot.user_states.registry(user);
        results.into_iter().filter(|result| {
            !snapshot.visibility_state.is_hidden_until_installed(&result.package_name)
                || user_state.map_or(false, |state| state.state(&result.package_name).installed)
        }).map(|result| {
            let manifest = manifests.package(&result.package_name)
                .ok_or_else(|| illegal_state("Resolved SyncAdapter lost Package manifest"))?;
            let declaration = manifest.components.iter().find(|component|
                component.kind == ComponentKind::Service && component.class_name == result.class_name)
                .ok_or_else(|| illegal_state("Resolved SyncAdapter lost service declaration"))?;
            let setting = snapshot.settings.package(&result.package_name)
                .ok_or_else(|| illegal_state("Resolved SyncAdapter lost PackageSetting"))?;
            let paths = super::super::activity_manager_consumer::loaded_package_facts(
                &result.package_name, manifest, setting.has_shared_user(), setting.volume_uuid(), user)
                .map_err(illegal_state)?;
            let query = super::super::resource_assets_consumer::PackageResourceAssetQuery::new(
                &result.package_name, user, caller, Some(snapshot.generation)).map_err(illegal_state)?;
            let assets = super::super::resource_assets_consumer::resource_assets_for_resolved_application(
                snapshot, &self.authority, &query).map_err(illegal_state)?;
            let base_configuration_splits = if assets.isolated_split_loading() && !assets.splits().is_empty() {
                Some(assets.split_dependencies().iter().find(|node| node.asset_index() == 0)
                    .ok_or_else(|| illegal_state("SyncAdapter lacks base split dependency"))?
                    .configuration_asset_indices().iter().map(|index|
                        i32::try_from(*index).map_err(|_| illegal_state("SyncAdapter split index overflow")))
                    .collect::<binder::Result<Vec<_>>>()?)
            } else { None };
            let application_resources = NativeApplicationResources {
                packageName: result.package_name.clone(), uid: assets.uid() as i32,
                targetSdkVersion: manifest.target_sdk_version,
                requiresSmallestWidthDp: manifest.requires_smallest_width_dp,
                compatibleWidthLimitDp: manifest.compatible_width_limit_dp,
                largestWidthLimitDp: manifest.largest_width_limit_dp,
                packageGeneration: snapshot.generation as i64, debuggable: manifest.debuggable,
                dataDir: Some(paths.data_dir), credentialProtectedDataDir: paths.credential_protected_data_dir,
                deviceProtectedDataDir: paths.device_protected_data_dir,
                defaultToDeviceProtectedStorage: paths.default_to_device_protected_storage,
                baseResourcePath: assets.base_resource_path().to_owned(),
                splitResourcePaths: assets.splits().iter().map(|split| split.resource_path().to_owned()).collect(),
                sharedLibraryFiles: assets.shared_library_resource_paths().to_vec(),
                overlayPaths: assets.overlay_paths().map(|paths|
                    paths.overlay_paths().iter().cloned().map(Some).collect()),
                baseConfigurationSplits: base_configuration_splits,
            };
            let metadata = declaration.meta_data.iter().map(|(name, value)| {
                let (kind, text, bits) = match value {
                    ManifestMetaDataValue::String(value) => (0, value.clone(), 0),
                    ManifestMetaDataValue::Boolean(value) => (1, String::new(), i64::from(*value)),
                    ManifestMetaDataValue::Integer(value) => (2, String::new(), i64::from(*value)),
                    ManifestMetaDataValue::FloatBits(value) => (3, String::new(), i64::from(*value)),
                    ManifestMetaDataValue::Resource(value) => (4, String::new(), i64::from(*value)),
                };
                NativeServiceMetaData { name: name.clone(), kind, text, bits }
            }).collect();
            Ok(NativeSyncAdapterService {
                service: NativeServiceComponent {
                    packageName: result.package_name, className: result.class_name,
                    processName: result.process_name, uid: result.uid as i32,
                    targetSdkVersion: result.target_sdk_version, flags: result.component_flags as i32,
                    permission: result.permission, metadata,
                }, directBootAware: result.direct_boot_aware,
                applicationVersionCode: manifest.version_code as i32, applicationResources: application_resources,
            })
        }).collect()
    }

    pub(super) fn network_stack_services(&self, user_id: i32) -> binder::Result<Vec<
        native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
            NativeNetworkStackServiceCandidate::NativeNetworkStackServiceCandidate>> {
        use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
            NativeNetworkStackServiceCandidate::NativeNetworkStackServiceCandidate;
        let caller = Self::transaction_caller_uid()?;
        let Ok(user) = u32::try_from(user_id) else { return Ok(Vec::new()); };
        let sources = self.metadata.lock().map_err(|_| illegal_state("Package metadata source lock poisoned"))?
            .clone().ok_or_else(|| illegal_state("Package metadata sources missing before publication"))?;
        if !sources.users.exists(user).map_err(illegal_state)? { return Ok(Vec::new()); }
        if caller / 100_000 != user_id && !matches!(caller, 0 | 1000)
            && (sources.check_calling_or_self_permission)("android.permission.INTERACT_ACROSS_USERS_FULL")? != 0
            && (sources.check_calling_or_self_permission)("android.permission.INTERACT_ACROSS_USERS")? != 0 {
            // This current APP path has its own base Context user. Do not substitute a denied
            // query for the unpaired cross-profile PermissionChecker preflight branch.
            return Err(illegal_state("query intent receivers: cross-profile PermissionChecker preflight is unfinished"));
        }
        let mut flags = MATCH_DIRECT_BOOT_AWARE;
        if (sources.user_is_unlocking_or_unlocked)(user).map_err(illegal_state)? {
            flags |= MATCH_DIRECT_BOOT_UNAWARE;
        }
        if self.authority.safe_mode.load(std::sync::atomic::Ordering::Relaxed) { flags |= MATCH_SYSTEM_ONLY; }
        let snapshot = self.snapshot()?;
        let manifests = snapshot.manifests.as_ref().ok_or_else(|| illegal_state("Package manifests missing"))?;
        let apps_filter = snapshot.apps_filter.as_ref().ok_or_else(|| illegal_state("Package AppsFilter missing"))?;
        let visibility = snapshot.visibility()?;
        let identity = visibility.caller(caller).map_err(|error| illegal_state(error.to_string()))?;
        if identity.is_instant_app() {
            return Err(illegal_state("NetworkStack service query instant-app resolution is unfinished"));
        }
        let query = ComponentQuery {
            intent: crate::native_package_state::component_resolver::IntentQuery {
                action: Some("android.net.INetworkStackConnector".to_owned()), ..Default::default()
            }, kind: ComponentKind::Service, flags, user_id: user, calling_uid: caller,
        };
        ComponentResolver::new(&snapshot.settings, manifests, &snapshot.user_states, apps_filter)
            .query(&query).into_iter().map(|row| Ok(NativeNetworkStackServiceCandidate {
                packageName: row.package_name, className: row.class_name, system: row.system,
            })).collect()
    }
    pub(super) fn system_service_application_info(
        &self,
        package: &[u16],
        user_id: i32,
    ) -> binder::Result<Option<NativeServiceApplicationInfo>> {
        let caller = Self::transaction_caller_uid()?;
        if !matches!(caller, 0 | 1000) {
            return Err(security(
                "System service-management input requires system or root",
            ));
        }
        let Ok(user) = u32::try_from(user_id) else { return Ok(None); };
        let sources = self
            .metadata
            .lock()
            .map_err(|_| illegal_state("Package metadata source lock poisoned"))?
            .clone()
            .ok_or_else(|| illegal_state("Package metadata sources missing before publication"))?;
        if !sources.users.exists(user).map_err(illegal_state)? {
            return Ok(None);
        }
        // flags=0 calls updateFlagsForApplication before name lookup. The resulting direct-boot
        // flags do not impose a component-enabled filter on ApplicationInfo generation.
        (sources.user_is_unlocking_or_unlocked)(user).map_err(illegal_state)?;
        let snapshot = self.snapshot()?;
        let Ok(package) = String::from_utf16(package) else { return Ok(None); };
        let name = snapshot
            .resolve_internal_package_name(&package, None, caller)
            .map_err(illegal_state)?;
        let manifests = snapshot
            .manifests
            .as_ref()
            .ok_or_else(|| illegal_state("Package manifest authority unavailable"))?;
        let Some(manifest) = manifests.package(&name) else {
            if name == "android" || name == "system" {
                let android = manifests.package("android").ok_or_else(|| illegal_state("Framework ApplicationInfo unavailable"))?;
                return Ok(Some(NativeServiceApplicationInfo { uid: 1000, targetSdkVersion: android.target_sdk_version }));
            }
            return Ok(None);
        };
        let Some(setting) = snapshot.settings.package(&name) else { return Ok(None); };
        if snapshot
            .filter_shared_library_metadata(&name, caller, user)
            .map_err(illegal_state)?
            || snapshot
                .visibility()?
                .filter_app_access(&name, caller, user, false)
                .map_err(|error| illegal_state(error.to_string()))?
        {
            return Ok(None);
        }
        if !snapshot
            .user_states
            .is_available_for_installed_query(user, &name)
        {
            return Ok(None);
        }
        Ok(Some(NativeServiceApplicationInfo {
            uid: user_id
                .wrapping_mul(100000)
                .wrapping_add(setting.app_id() as i32),
            targetSdkVersion: manifest.target_sdk_version,
        }))
    }
    pub(super) fn system_service_components(
        &self,
        action: Option<&str>,
        package: Option<&[u16]>,
        component: Option<(&[u16], &[u16])>,
        user_id: i32,
        include_metadata: bool,
        extra_flags: i32,
    ) -> binder::Result<Vec<NativeServiceComponent>> {
        let caller = Self::transaction_caller_uid()?;
        if !matches!(caller, 0 | 1000) {
            return Err(security(
                "System service-management input requires system or root",
            ));
        }
        let Ok(user) = u32::try_from(user_id) else { return Ok(Vec::new()); };
        let sources = self
            .metadata
            .lock()
            .map_err(|_| illegal_state("Package metadata source lock poisoned"))?
            .clone()
            .ok_or_else(|| illegal_state("Package metadata sources missing before publication"))?;
        if !sources.users.exists(user).map_err(illegal_state)? {
            return Ok(Vec::new());
        }
        let explicit = component.is_some();
        // Computer.updateFlagsForComponent asks UserManagerInternal only when the caller did
        // not express either direct-boot bit. ManagedServices' explicit pair must therefore
        // also match unaware services while the user remains locked, without an earlier UMI read.
        let mut flags = extra_flags as u32;
        if !explicit
            && self
                .authority
                .safe_mode
                .load(std::sync::atomic::Ordering::Relaxed)
        {
            flags |= MATCH_SYSTEM_ONLY;
        }
        if explicit {
            flags |= MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE;
        } else if flags & (MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE) == 0 {
            flags |= MATCH_DIRECT_BOOT_AWARE;
            if (sources.user_is_unlocking_or_unlocked)(user).map_err(illegal_state)? {
                flags |= MATCH_DIRECT_BOOT_UNAWARE;
            }
        }
        if explicit {
            // getServiceInfo does not impose queryIntentServices' instant-resolution filter.
            // System/root visibility is still evaluated by the original Package AppsFilter.
            flags |= MATCH_INSTANT;
        }
        let snapshot = self.snapshot()?;
        let manifests = snapshot
            .manifests
            .as_ref()
            .ok_or_else(|| illegal_state("Package manifest authority is unavailable"))?;
        let apps_filter = snapshot
            .apps_filter
            .as_ref()
            .ok_or_else(|| illegal_state("Package AppsFilter authority is unavailable"))?;
        // Incoming XML identities retain UTF-16 through Binder. A non-scalar value cannot
        // equal a current parsed manifest key; never replace it with U+FFFD or raise a new
        // client-side validation error in place of the original no-match result.
        let package = match package.map(String::from_utf16).transpose() {
            Ok(package) => package,
            Err(_) => return Ok(Vec::new()),
        };
        let component = match component {
            Some((package, class)) => {
                match (String::from_utf16(package), String::from_utf16(class)) {
                    (Ok(package), Ok(class)) => {
                        Some(native_framework::native_intent::ComponentName::new(package, class))
                    }
                    _ => return Ok(Vec::new()),
                }
            }
            None => None,
        };
        let query = ComponentQuery {
            intent: crate::native_package_state::component_resolver::IntentQuery {
                action: action.map(str::to_owned),
                package_name: package,
                component,
                ..Default::default()
            },
            kind: ComponentKind::Service,
            flags,
            user_id: user,
            calling_uid: caller,
        };
        let results = ComponentResolver::new(
            &snapshot.settings,
            manifests,
            &snapshot.user_states,
            apps_filter,
        )
        .query(&query);
        let user_state = snapshot.user_states.registry(user);
        results
            .into_iter()
            .filter(|result| {
                !snapshot
                    .visibility_state
                    .is_hidden_until_installed(&result.package_name)
                    || user_state.map_or(false, |state| state.state(&result.package_name).installed)
            })
            .map(|result| {
                let manifest = manifests
                    .package(&result.package_name)
                    .ok_or_else(|| illegal_state("Resolved service lost its Package manifest"))?;
                let declaration = manifest
                    .components
                    .iter()
                    .find(|component| {
                        component.kind == ComponentKind::Service
                            && component.class_name == result.class_name
                    })
                    .ok_or_else(|| illegal_state("Resolved service lost its declaration"))?;
                let metadata = declaration
                    .meta_data
                    .iter()
                    .filter(|_| include_metadata)
                    .map(|(name, value)| {
                        let (kind, text, bits) = match value {
                            ManifestMetaDataValue::String(value) => (0, value.clone(), 0),
                            ManifestMetaDataValue::Boolean(value) => {
                                (1, String::new(), i64::from(*value))
                            }
                            ManifestMetaDataValue::Integer(value) => {
                                (2, String::new(), i64::from(*value))
                            }
                            ManifestMetaDataValue::FloatBits(value) => {
                                (3, String::new(), i64::from(*value))
                            }
                            ManifestMetaDataValue::Resource(value) => {
                                (4, String::new(), i64::from(*value))
                            }
                        };
                        NativeServiceMetaData {
                            name: name.clone(),
                            kind,
                            text,
                            bits,
                        }
                    })
                    .collect();
                Ok(NativeServiceComponent {
                    packageName: result.package_name,
                    className: result.class_name,
                    processName: result.process_name,
                    uid: result.uid as i32,
                    targetSdkVersion: result.target_sdk_version,
                    flags: result.component_flags as i32,
                    permission: result.permission,
                    metadata,
                })
            })
            .collect()
    }
}
