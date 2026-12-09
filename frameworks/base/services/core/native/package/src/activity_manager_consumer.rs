// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Package-owned component facts consumed by ActivityManager.
//!
//! Resolution stays inside Package's snapshot/visibility boundary. ActivityManager supplies its
//! running-user state, while Permission supplies per-UID GIDs; this adapter returns only the
//! owned facts needed by BroadcastQueue and ActiveServices to construct a process start.

use crate::native_package_state::settings::CertificateBytes;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::PackageSnapshotAuthority;
use crate::native_activity_manager_runtime::association::ActivityManagerAssociationPackageSource;
use crate::native_activity_manager_runtime::broadcast::{
    BroadcastPackageSource, BroadcastReceiverLaunchSource, ResolvedBroadcastReceiver, SYSTEM_UID,
};
use crate::native_activity_manager_runtime::intent_firewall::IntentFirewallPackageSource;
use crate::native_activity_manager_runtime::pending_intent::PendingIntentPackageSource;
use crate::native_activity_manager_runtime::process::{
    ProcessApplicationInfoFlags, ProcessIsolatedUidSource, ProcessKey,
    ProcessPackageVisibilitySource, ProcessRecordCreationInfo, ProcessStartSpec,
};
use crate::native_activity_manager_runtime::services::{
    ResolvedApplicationClasses, ResolvedNetworkSecurityConfig, ResolvedService,
    ResolvedServiceNativeImage, ResolvedServicePackage, ServicePackageSource,
    ServicePackageStoppedStateError, SERVICE_FLAG_ISOLATED_PROCESS,
};
use crate::native_activity_manager_runtime::user_controller::UserControllerAuthority;
use native_framework::native_binder_process::BinderTransactionContext;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_application_thread_client::native_library_paths::NativeLibraryNamespaceInfo;
use native_framework::native_intent::DataPattern;
use native_framework::native_intent::{ComponentName, Intent};
use crate::native_package_state::abi::{PackageAbiEnvironment, PackageProcessInstructionSet};
use crate::native_package_state::component_resolver::{
    ComponentQuery, ComponentResolver, ResolvedComponent, MATCH_ANY_USER, MATCH_DIRECT_BOOT_AWARE,
    MATCH_DIRECT_BOOT_UNAWARE, MATCH_INSTANT, MATCH_KNOWN_PACKAGES, MATCH_SYSTEM_ONLY,
    MATCH_UNINSTALLED_PACKAGES,
};
use crate::native_package_state::install::allows_native_heap_pointer_tagging;
use crate::native_package_state::manifest::{
    ComponentKind, ManifestComponent, ManifestMetaData, ManifestMetaDataValue,
    ManifestProvider, ManifestProviderPathPermission, PackageManifest,
};
use crate::native_package_state::package_list::PER_USER_RANGE;
use crate::native_package_state::uid_state::is_sdk_sandbox_uid;
use crate::native_package_state::user_state::{
    COMPONENT_ENABLED_STATE_DEFAULT, COMPONENT_ENABLED_STATE_DISABLED,
    COMPONENT_ENABLED_STATE_ENABLED,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock, Weak};

const APPLICATION_FLAG_DEBUGGABLE: u32 = 1 << 1;
const APPLICATION_FLAG_SYSTEM: u32 = 1 << 0;
const APPLICATION_FLAG_PERSISTENT: u32 = 1 << 3;
const FIRST_APPLICATION_UID: u32 = 10_000;
const LAST_APPLICATION_UID: u32 = 19_999;
const FIRST_CACHE_GID: u32 = 20_000;
const FIRST_SHARED_APPLICATION_GID: u32 = 50_000;
const SHARED_USER_GID: u32 = 9_997;
const APPLICATION_FLAG_STOPPED: u32 = 1 << 21;
const APPLICATION_FLAG_INSTALLED: u32 = 1 << 23;
const APPLICATION_FLAG_SUSPENDED: u32 = 1 << 30;
const PRIVATE_FLAG_HIDDEN: u32 = 1 << 0;
const PRIVATE_FLAG_INSTANT: u32 = 1 << 7;
const PRIVATE_FLAG_VIRTUAL_PRELOAD: u32 = 1 << 16;
const PLATFORM_PACKAGE_NAME: &str = "android";
const SYSTEM_USER_ID: u32 = 0;
const SYSTEM_PROCESS_RUNTIME_PATH: &str = "/system/lib64/libnative_system_server_image.so";
const EXTERNAL_STORAGE_SERVICE_ACTION: &str = "android.service.storage.ExternalStorageService";
fn external_storage_native_failure(message: String) -> CallbackFailure {
    // These existing Package snapshot/projection errors have no Android Exception fact.
    // Nullable successful resolution is kept separate; never classify diagnostic text.
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message))
}

/// The owned completion of PMS's public stopped-state operation. Catch classes
/// come only from the original Throwable's producer facts, never a String tag.
#[derive(Clone, Debug)]
pub struct PackageStoppedStateError {
    failure: CallbackFailure,
}

impl PackageStoppedStateError {
    fn native(message: String) -> Self {
        Self { failure: CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other, message)) }
    }

    fn original(failure: CallbackFailure) -> Self { Self { failure } }

    /// Transfers the same owned Throwable or Native failure, preserving its root/readout.
    pub fn into_callback_failure(self) -> CallbackFailure { self.failure }
}

impl fmt::Display for PackageStoppedStateError {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.failure, output)
    }
}
impl std::error::Error for PackageStoppedStateError {}

/// PMS's one stopped-state operation shared by its AMS adapter and IPackageManager Binder.
/// The passed references are the existing Computer authority, metadata and PackageHandler;
/// no AM facade, snapshot cache, identity clearing or new handler is introduced.
pub(crate) fn set_package_stopped_state(
    package: &PackageSnapshotAuthority,
    metadata: &super::package_binder::MetadataSources,
    package_handler: &super::PackageInstallHandlerExecutor,
    package_name: &str,
    stopped: bool,
    user_id: i32,
) -> Result<(), PackageStoppedStateError> {
    use PackageStoppedStateError as Failure;
    let computer = package
        .computer_snapshots
        .unfiltered(package)
        .map_err(Failure::native)?;
    let snapshot = &computer.state;
    let sources = metadata
        .lock()
        .map_err(|_| Failure::native("Package metadata source lock poisoned".to_owned()))?
        .clone()
        .ok_or_else(|| Failure::native("Package metadata sources missing".to_owned()))?;
    let Ok(user) = u32::try_from(user_id) else { return Ok(()); };
    if !sources.users.exists(user).map_err(Failure::native)? {
        return Ok(());
    }
    let transaction = BinderTransactionContext::capture();
    let caller = i32::try_from(transaction.calling_uid())
        .map_err(|_| Failure::native("Binder caller UID overflow".to_owned()))?;
    let visibility = snapshot
        .visibility()
        .map_err(|error| Failure::original(CallbackFailure::new(error)))?;
    let instant_caller = visibility
        .caller(caller)
        .map_err(|error| Failure::original(CallbackFailure::new(error)))?
        .is_instant_app();
    if !instant_caller {
        let permission = (sources.check_calling_or_self_permission)(
            "android.permission.CHANGE_COMPONENT_ENABLED_STATE",
        )
        .map_err(|error| Failure::original(
            native_framework::native_binder_death::failure::status_to_callback_failure(error)))?;
        if permission != 0
            && !package_belongs_to_uid(package, package_name, caller as u32)
                .map_err(Failure::native)?
        {
            return Err(Failure::original(native_framework::native_throwable_sdk::security_message(Some(&format!(
                    "Permission Denial: attempt to change stopped state from pid={}, uid={caller}, package={package_name}",
                    transaction.calling_pid()).to_utf16_vec()))));
        }
        if transaction.calling_uid() / PER_USER_RANGE != user && !matches!(caller, 0 | 1000) {
            if caller == 2000 {
                return Err(Failure::native(
                    "Package stop cross-user shell restriction path is unfinished".to_owned(),
                ));
            }
            if (sources.check_calling_or_self_permission)(
                "android.permission.INTERACT_ACROSS_USERS_FULL",
            )
            .map_err(|error| Failure::original(
                native_framework::native_binder_death::failure::status_to_callback_failure(error)))?
                != 0
            {
                return Err(Failure::original(native_framework::native_throwable_sdk::security_message(Some(&format!(
                        "UID {caller} requires INTERACT_ACROSS_USERS_FULL to stop package for user {user_id}")
                        .to_utf16_vec()))));
            }
        }
        let internal_name = snapshot
            .resolve_internal_package_name(package_name, None, caller)
            .map_err(Failure::native)?;
        if let Some(setting) = snapshot.settings.package(&internal_name) {
            let user_state = snapshot
                .user_states
                .registry(user)
                .ok_or_else(|| Failure::native("Existing User has no Package state".to_owned()))?;
            let installed = user_state.state(&internal_name).installed;
            let filtered = visibility
                .filter_app_access(&internal_name, caller, user, false)
                .map_err(|error| Failure::original(CallbackFailure::new(error)))?;
            if installed && !filtered && user_state.is_stopped(&internal_name) != stopped {
                let was_not_launched = user_state.is_not_launched(&internal_name);
                // Original stopped/notLaunched commit precedes notification. A failure
                // below must retain this partial state and skip persistence/posting.
                commit_package_stopped_state(package, &internal_name, stopped, user)
                    .map_err(Failure::native)?;
                if was_not_launched && setting.installer_package().is_some() {
                    // notifyFirstLaunch must inspect mRunningInstalls on this same
                    // PackageHandler before sending to the installer. Do not pretend
                    // that the nonnull notification receiver has completed.
                    return Err(Failure::native(
                        "Package notifyFirstLaunch Handler/Broadcast path is unfinished".to_owned(),
                    ));
                }
                let persistence = package.restrictions_persistence.lock()
                    .map_err(|_| Failure::native("Package restrictions persistence lock poisoned".to_owned()))?
                    .clone().ok_or_else(|| Failure::native(
                        "Package restrictions persistence is not attached to PackageManagerBg".to_owned()))?;
                persistence.schedule(user).map_err(Failure::native)?;
            }
        }
    }
    if !stopped {
        let package_name = package_name.to_owned();
        // Java Handler.post returns false after queue exit; PMS ignores that result.
        let _ = package_handler.post_fallible(move || {
            let Some(hibernation) =
                    crate::native_app_hibernation_internal_client::AppHibernationManagerInternal::get()
                    else { return Ok(()); };
            if hibernation
                .is_hibernating_for_user(&package_name, user_id)
                .map_err(native_framework::native_handler_runtime::CallbackFailure::new)?
            {
                hibernation
                    .set_hibernating_for_user(&package_name, user_id, false)
                    .map_err(native_framework::native_handler_runtime::CallbackFailure::new)?;
                hibernation
                    .set_hibernating_globally(&package_name, false)
                    .map_err(native_framework::native_handler_runtime::CallbackFailure::new)?;
            }
            Ok(())
        });
    }
    Ok(())
}

fn set_package_stopped_state_internal(
    package: &PackageSnapshotAuthority,
    package_name: &str,
    stopped: bool,
    user_id: u32,
) -> Result<(), String> {
    let persistence = package
        .restrictions_persistence
        .lock()
        .map_err(|_| "Package restrictions persistence lock poisoned".to_owned())?
        .clone()
        .ok_or_else(|| {
            "Package restrictions persistence is not attached to PackageManagerBg".to_owned()
        })?;
    let changed = commit_package_stopped_state(package, package_name, stopped, user_id)?;
    if changed {
        persistence.schedule(user_id)?;
    }
    Ok(())
}

// One existing Package mutation body, also used by the public operation before
// notifyFirstLaunch. The internal Broadcast setter keeps its former outer sequence.
fn commit_package_stopped_state(
    package: &PackageSnapshotAuthority,
    package_name: &str,
    stopped: bool,
    user_id: u32,
) -> Result<bool, String> {
    package.with_install_lock(|| {
        package.mutation_lock.with_lock(|| {
            let mut snapshot = package
                .snapshot
                .write()
                .map_err(|_| "Package snapshot write lock poisoned".to_owned())?;
            if snapshot.settings.package(package_name).is_none() {
                return Ok::<bool, String>(false);
            }
            let current_generation = snapshot.generation;
            let Some(user_state) = snapshot.user_states.registry_mut(user_id) else {
                    return Ok(false);
                };
            if !user_state.state(package_name).installed {
                return Ok(false);
            }
            if user_state.is_stopped(package_name) == stopped {
                return Ok(false);
            }
            let next_generation = current_generation
                .checked_add(1)
                .ok_or_else(|| "Package snapshot generation overflow".to_owned())?;
            let changed = user_state
                .set_stopped_state(package_name, stopped)
                .map_err(|error| error.to_string())?;
            if changed {
                snapshot.generation = next_generation;
                snapshot.on_computer_state_changed();
            }
            Ok(changed)
        })
    })
}

fn package_belongs_to_uid(
    package: &PackageSnapshotAuthority,
    package_name: &str,
    uid: u32,
) -> Result<bool, String> {
    let uid =
        i32::try_from(uid).map_err(|_| format!("Android UID {uid} exceeds the signed range"))?;
    let snapshot = package
        .snapshot
        .read()
        .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
    if is_sdk_sandbox_uid(uid) {
        return Ok(snapshot.uid_owners.sdk_sandbox_package_name() == Some(package_name));
    }
    let uid = snapshot
        .uid_owners
        .normalize_calling_uid(uid)
        .map_err(|error| error.to_string())?;
    let Some(setting) = snapshot.settings.package(package_name) else {
            return Ok(false);
        };
    Ok(snapshot.packages.package(package_name).is_some()
        && setting.app_id() == uid as u32 % PER_USER_RANGE)
}

fn effective_memtag_mode(process_mode: Option<i32>, application_mode: i32) -> i32 {
    process_mode
        .filter(|process_mode| *process_mode != -1)
        .unwrap_or(application_mode)
}

/// Package-owned portion of an ordinary application-process launch.
///
/// This is deliberately the common immutable fact carrier for both content-provider and
/// BackupAgent starts. Compat, Permission GIDs, singleton choice, Storage mount mode/app-data
/// generation, and User running/unlock state remain required external inputs. In particular, this
/// does not identify a process by package name: consumers must use the final
/// [`ProcessStartSpec::key`] `(processName, uid)` pair for shared-UID/shared-process reuse.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageProcessStartFacts {
    /// Exact PackageInfoUtils flag projection from this Package/User snapshot.
    pub application_info_flags: ProcessApplicationInfoFlags,
    /// Manifest package owning the application process.
    pub package_name: String,
    /// Original ApplicationInfo.scanSourceDir returned by getCodePath, from this same query.
    pub application_code_path: Option<String>,
    /// Original label/resources fields of this SAME ApplicationInfo.
    pub application_label_fields: native_framework::native_application_info_client::ApplicationLabelFields,
    /// Effective process name after application inheritance and private-name expansion.
    pub process_name: String,
    /// Full per-user Android UID of the owning package.
    pub uid: u32,
    /// Android user for which this launch seed was projected.
    pub user_id: u32,
    /// Package-owned native application runtime path.
    pub runtime_path: String,
    /// Manifest target SDK version used by process compatibility and security policy.
    pub target_sdk_version: i32,
    /// Same Package Computer's ApplicationInfo.longVersionCode.
    pub long_version_code: i64,
    /// Effective persistent-application classification from Package settings.
    pub persistent: bool,
    /// Manifest debuggable state.
    pub debuggable: bool,
    /// Whether shell profiling is allowed by the manifest.
    pub profileable_from_shell: bool,
    /// Whether Package settings classify the application as a system application.
    pub system_app: bool,
    /// Effective process/application GWP-ASan mode; `-1` retains the platform default.
    pub gwp_asan_mode: i32,
    /// Effective process/application memory-tagging mode; `-1` retains the platform default.
    pub memtag_mode: i32,
    /// Manifest `ApplicationInfo.allowsNativeHeapPointerTagging()` from this Package snapshot.
    pub allows_native_heap_pointer_tagging: bool,
    /// Target ISA derived from this snapshot's selected primary ABI and Package's ABI authority.
    pub target_instruction_set: PackageProcessInstructionSet,
    /// Effective native-heap zero-initialization mode; `-1` retains the platform default.
    pub native_heap_zero_initialized: i32,
    /// Process-specific denied permissions in manifest order.
    pub denied_permissions: Vec<String>,
    /// Package SELinux information with instant-app and complete-domain suffixes applied.
    pub se_info: String,
}

fn application_label_fields(snapshot: &super::PackageSnapshot, package: &str, user: u32)
    -> Result<native_framework::native_application_info_client::ApplicationLabelFields, String> {
    let manifest = snapshot.manifests.as_ref().and_then(|all| all.package(package))
        .ok_or_else(|| "ApplicationInfo label lost its original Package manifest".to_owned())?;
    let external = if manifest.static_shared_library_name.is_some() {
        &manifest.manifest_package_name
    } else { &manifest.package_name };
    Ok(native_framework::native_application_info_client::ApplicationLabelFields {
        name: manifest.application_class_name.as_ref().map(|name| name.to_utf16_vec()),
        package_name: Some(external.to_utf16_vec()),
        process_name: Some(manifest.process_name.to_utf16_vec()),
        label_resource_id: manifest.application_label_resource_id as i32,
        non_localized_label: manifest.application_non_localized_label.as_ref()
            .map(|label| label.to_utf16_vec()),
        resources: Some(super::package_binder::NativePackageManagerService::
            application_resource_fields_for_process(snapshot, package, user)?),
    })
}

/// One `ApplicationInfo` returned by Package's `getPersistentApplications` to AMS.
///
/// The original Package query materializes the ordered list before AMS calls `addAppLocked`.
/// Keep that query's immutable Computer state with each row, but do not select a Native image,
/// resolve Permission GIDs, or start a process until AMS reaches the individual launch edge.
#[derive(Clone, Debug)]
pub struct PersistentApplicationInfo {
    /// Package name from the returned ApplicationInfo.
    pub package_name: String,
    /// Original ApplicationInfo.scanSourceDir returned by getCodePath, from this same query.
    pub application_code_path: Option<String>,
    /// Original label/resources fields of this SAME ApplicationInfo.
    pub application_label_fields: native_framework::native_application_info_client::ApplicationLabelFields,
    /// Effective application process name from the returned ApplicationInfo.
    pub process_name: String,
    /// Per-user UID from the returned ApplicationInfo.
    pub uid: u32,
    /// Public/private ApplicationInfo flags after Package user-state projection.
    pub application_info_flags: ProcessApplicationInfoFlags,
    /// `ApplicationInfo.targetSdkVersion` already materialized by the one Package query.
    pub target_sdk_version: i32,
    /// `ApplicationInfo.longVersionCode` already materialized by the one Package query.
    pub long_version_code: i64,
    /// Generation of the one Package Computer snapshot used for the list.
    pub package_generation: u64,
    snapshot: Arc<super::PackageSnapshot>,
}

/// `PackageManagerInternal.getProcessesForUid` result selected by ProcessRecord creation.
/// This is a separate, later Package query than `getPersistentApplications`; an empty denied
/// set still represents the non-null `ArraySet` made by PackageInfoUtils for a declared process.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PersistentProcessInfo {
    /// Fully expanded process name used by the ProcessRecord lookup.
    pub name: String,
    /// Process-local denied permissions from the UID's Package/SharedUserSetting state.
    pub denied_permissions: Vec<String>,
    /// Raw process override; `-1` retains the ApplicationInfo/default policy.
    pub gwp_asan_mode: i32,
    /// Raw process override; `-1` retains the ApplicationInfo/default policy.
    pub memtag_mode: i32,
    /// Raw process override; `-1` retains the ApplicationInfo/default policy.
    pub native_heap_zero_initialized: i32,
}

/// Package-owned framework/system-process start projection from one immutable snapshot.
///
/// The nested AMS start spec remains the existing lifecycle carrier. The two memory-safety facts
/// stay alongside it until the AMS-owned spec grows its mandatory API-34 fields.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SystemProcessStartProjection {
    /// Package snapshot generation used for the framework manifest, Settings, and ABI selection.
    pub package_generation: u64,
    /// Existing AMS system-process identity and launch inputs.
    pub process: ProcessStartSpec,
    /// Manifest `ApplicationInfo.allowsNativeHeapPointerTagging()` from the same snapshot.
    pub allows_native_heap_pointer_tagging: bool,
    /// Target ISA from the same Settings-selected ABI and Package ABI authority.
    pub target_instruction_set: PackageProcessInstructionSet,
}

/// Immutable Package-owned code/shared-UID facts from one provider snapshot.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageLoadedPackageFacts {
    /// Whether Settings binds this package to a shared UID.
    pub shared_uid: bool,
    /// Immutable `ApplicationInfo.sourceDir` projection from this Package snapshot.
    pub base_code_path: String,
    /// Immutable split-name to split-code-path projection from the same Package snapshot.
    pub split_code_paths: BTreeMap<String, String>,
    /// ApplicationInfo.initForUser dataDir, not an installd preparation receipt.
    pub data_dir: String,
    /// The framework ApplicationInfo special case leaves both CE/DE fields null.
    pub credential_protected_data_dir: Option<String>,
    /// Device-protected ApplicationInfo path; null for the framework package.
    pub device_protected_data_dir: Option<String>,
    /// Manifest policy with API-34 APPLY_DEFAULT_TO_DEVICE_PROTECTED_STORAGE enabled.
    pub default_to_device_protected_storage: bool,
}

/// AMS-owned process identity used to project the primary bindApplication package from one
/// immutable Package snapshot. Package never stores this request or derives process identity.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApplicationBindPackageQuery {
    /// Exact AMS `ProcessRecord.processName` receiving the bind transaction.
    pub process_name: String,
    /// Primary package whose `ApplicationInfo`/LoadedPackage facts are requested.
    pub package_name: String,
    /// Full per-user UID assigned to the receiving process; isolated and SDK-sandbox UIDs may
    /// differ from `package_uid`.
    pub process_uid: u32,
    /// Full per-user UID assigned by Package Settings to `package_name`.
    pub package_uid: u32,
    /// Android user shared by the process UID and package UID.
    pub user_id: u32,
    /// Whether AMS classified this launch as an isolated process.
    pub isolated: bool,
    /// Whether AMS classified this launch as an SDK-sandbox process.
    pub sdk_sandbox: bool,
    /// Previously accepted Package generation for a revalidation, or `None` for a fresh join.
    pub expected_package_generation: Option<u64>,
}

/// Package-owned immutable half of the primary bindApplication LoadedPackage projection.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApplicationBindPackageProjection {
    /// Same-snapshot ApplicationInfo inputs for its original native namespace.
    pub native_libraries: NativeLibraryNamespaceInfo,
    /// Original generated ApplicationInfo public flags at this same Package/User snapshot.
    pub application_info_flags: ProcessApplicationInfoFlags,
    /// Original ApplicationInfo.isOnBackInvokedCallbackEnabled from this same
    /// parsed application snapshot; this is not a complete privateFlagsExt mask.
    pub application_on_back_invoked_callback_enabled: bool,
    /// Same parsed ApplicationInfo.PRIVATE_FLAG_EXT_PROFILEABLE projection.
    pub application_profileable: bool,
    /// Original ApplicationInfo.requiresSmallestWidthDp from the parsed base manifest.
    pub requires_smallest_width_dp: i32,
    /// Original ApplicationInfo.compatibleWidthLimitDp from the parsed base manifest.
    pub compatible_width_limit_dp: i32,
    /// Original ApplicationInfo.largestWidthLimitDp from the parsed base manifest.
    pub largest_width_limit_dp: i32,
    /// Frozen source information from this same ApplicationInfo snapshot.
    pub network_security: ResolvedNetworkSecurityConfig,
    /// Original ApplicationInfo class/factory declarations, not a Package-selected constructor.
    pub application_classes: ResolvedApplicationClasses,
    /// Nonzero immutable Package snapshot generation covering every Package-owned field below.
    pub package_generation: u64,
    /// ApplicationInfo.createTimestamp for this generated bind-time object, not Package state.
    pub application_info_create_timestamp: i64,
    /// Exact process name echoed from the validated AMS query.
    pub process_name: String,
    /// Primary package name resolved in this Package snapshot.
    pub package_name: String,
    /// Exact nullable `PackageSetting.volumeUuid` from the same Package snapshot. `None` is
    /// AOSP's internal private-volume selector and is not an empty-string normalization.
    pub package_volume_uuid: Option<String>,
    /// Raw `ApplicationInfo.isSystemApp()` fact from this snapshot's Package setting. This is
    /// deliberately not inferred from bundled, updated-system, or persistent classifications.
    pub package_system_app: bool,
    /// Raw `ApplicationInfo.FLAG_DEBUGGABLE` fact from this snapshot's Package setting public
    /// flags. It is not inferred from the build variant, UID, package name, path, or process
    /// flags.
    pub package_debuggable: bool,
    /// Exact ProcessList/ActivityThread ISA selected from this setting's primary ABI by the
    /// Package ABI authority. An explicit unsupported/stale ABI rejects the whole projection.
    pub package_selected_instruction_set: PackageProcessInstructionSet,
    /// Full receiving-process UID echoed from the validated AMS query.
    pub process_uid: u32,
    /// Full per-user package UID recomputed from this snapshot's Settings appId.
    pub package_uid: u32,
    /// Android user against whose installed/hidden package state this projection was resolved.
    pub user_id: u32,
    /// Validated isolated-process classification echoed for exact revalidation.
    pub isolated: bool,
    /// Validated SDK-sandbox classification echoed for exact revalidation.
    pub sdk_sandbox: bool,
    /// Immutable shared-UID and base/split code facts from the same Package snapshot.
    pub loaded_package: PackageLoadedPackageFacts,
    /// ApplicationInfo Resources paths from this same Package snapshot, before makeApplication.
    pub base_resource_path: String,
    /// PackageLite split resource paths in their original order.
    pub split_resource_paths: Vec<String>,
    /// Resolved shared-library APK resource paths.
    pub shared_library_resource_paths: Vec<String>,
    /// Package user-state overlay paths, including legacy resourceDirs.
    pub overlay_paths: Vec<String>,
    /// Preserve nullable ApplicationInfo.overlayPaths separately from its path contents.
    pub overlay_paths_present: bool,
    /// Base split configuration asset indices when isolated split loading is enabled.
    pub base_configuration_split_indices: Option<Vec<usize>>,
    /// Existing Package-owned Native application runtime path used by process launch.
    pub native_runtime_path: String,
    /// Canonical installed path of the independently loadable Native application image.
    pub native_image_path: String,
    /// Nonzero build-produced immutable identity of that exact image artifact.
    pub native_image_id: [u8; 32],
    /// Manifest `defaultToDeviceProtectedStorage` value from this snapshot.
    pub default_to_device_protected_storage: bool,
    /// Whether ordinary Package app data may be joined for this process class and manifest;
    /// isolated, SDK-sandbox, and `noAppDataStorage` packages yield `false`.
    pub app_data_allowed: bool,
}

/// Narrow view of Package's existing immutable snapshot authority used by the existing
/// Package+Storage bind join. It creates no service, Binder, cache, or alternate package state.
pub trait ApplicationBindPackageFactsSource: Send + Sync {
    /// Resolves the primary bind package from one immutable Package snapshot, rejecting stale or
    /// inconsistent process/package/user identity rather than returning detached defaults.
    fn resolve_application_bind_package(
        &self,
        query: &ApplicationBindPackageQuery,
    ) -> Result<ApplicationBindPackageProjection, String>;

    /// Re-derives the complete projection from the live Package snapshot and returns `true` only
    /// when both its nonzero generation and every immutable/echoed field remain identical.
    fn application_bind_package_is_current(
        &self,
        projection: &ApplicationBindPackageProjection,
    ) -> Result<bool, String>;
}

/// Package-owned input for API-34's package-restricted ExternalStorageService lookup.
///
/// `service_package_name` must be the package selected by the existing system-only MediaStore
/// provider resolution. Package does not infer or cache that independent provider result. The
/// connection user is StorageSessionController's exact per-volume choice; Package applies that
/// user's installed/enabled/direct-Boot state while resolving the service.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageExternalStorageServiceQuery {
    service_package_name: String,
    connection_user_id: u32,
    expected_package_generation: u64,
}

impl PackageExternalStorageServiceQuery {
    /// Creates one package-restricted service query after the MediaStore provider join.
    pub fn new(
        service_package_name: impl Into<String>,
        connection_user_id: u32,
        expected_package_generation: u64,
    ) -> Result<Self, String> {
        let query = Self {
            service_package_name: service_package_name.into(),
            connection_user_id,
            expected_package_generation,
        };
        if query.service_package_name.is_empty()
            || query.service_package_name.as_bytes().contains(&0)
            || i32::try_from(query.connection_user_id).is_err()
            || query.expected_package_generation == 0
        {
            return Err("ExternalStorageService Package query has invalid identity".to_owned());
        }
        Ok(query)
    }

    /// Exact package selected by Package's preceding system MediaStore-provider resolution.
    pub fn service_package_name(&self) -> &str {
        &self.service_package_name
    }

    /// StorageSessionController connection user and eventual Context binding user.
    pub fn connection_user_id(&self) -> u32 {
        self.connection_user_id
    }

    /// Nonzero generation from the preceding Package MediaStore-provider result.
    pub fn expected_package_generation(&self) -> u64 {
        self.expected_package_generation
    }
}

/// Immutable Package half of one ExternalStorageService binding request.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageExternalStorageServiceFacts {
    package_generation: u64,
    connection_user_id: u32,
    component: ComponentName,
    resolution_action: String,
    service_permission: String,
    service_process_name: String,
    package_name: String,
    package_app_id: u32,
    service_uid: u32,
    shared_uid_name: Option<String>,
    installed: bool,
    hidden: bool,
    instant_app: bool,
    application_effective_enabled: bool,
    service_effective_enabled: bool,
    direct_boot_aware: bool,
    system_app: bool,
    visible_to_system_caller: bool,
}

/// Package-owned receipt for one successful API-34 `checkPackageStartable` Package-state check.
///
/// The receipt contains no AMS process state and does not keep a Package snapshot alive. AMS may
/// retain it only across its asynchronous spawn. Before publishing the returned PID it must call
/// [`ActivityManagerPackageConsumer::revalidate_process_package_startable`] with a fresh
/// Storage-owned user-key-unlocked fact. The current Package startability decision is repeated;
/// an unrelated Package snapshot publication does not invalidate a pending process start.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageProcessStartabilityReceipt {
    package_generation: u64,
    package_name: String,
    user_id: u32,
    encryption_aware: bool,
}

impl PackageProcessStartabilityReceipt {
    /// Nonzero immutable Package snapshot generation accepted before the asynchronous spawn.
    pub fn package_generation(&self) -> u64 {
        self.package_generation
    }

    /// Exact package whose process start was checked.
    pub fn package_name(&self) -> &str {
        &self.package_name
    }

    /// Android user whose installed state was checked.
    pub fn user_id(&self) -> u32 {
        self.user_id
    }

    /// API-34 `AndroidPackageUtils.isEncryptionAware` result from the accepted generation.
    pub fn encryption_aware(&self) -> bool {
        self.encryption_aware
    }
}

/// Narrow Package authority for the API-34 `checkPackageStartable` edge used by ProcessList.
///
/// Package owns the original StorageManager::isUserKeyUnlocked call as well as its snapshot
/// decision. It neither caches nor derives Storage state, and AMS supplies no replacement fact. The returned receipt is valid only until the
/// caller's asynchronous spawn reaches the PID-publication revalidation below. It contains no
/// ProcessRecord, PID, start sequence, or Storage state.
pub trait PackageProcessStartabilitySource: Send + Sync + 'static {
    /// Checks the current active Package for one AMS process launch and returns its immutable
    /// Package-generation receipt.
    ///
    /// This is the system-server caller form of `checkPackageStartable`: caller instant-app and
    /// cross-user enforcement remain at the public Package Binder boundary, while this local
    /// source uses the actual system caller's AppsFilter visibility decision. Active-package
    /// (never a disabled-system manifest fallback), installed-user, safe-mode, PackageFreezer,
    /// and direct-Boot rejection all remain inside Package.
    fn check_process_package_startable(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<PackageProcessStartabilityReceipt, CallbackFailure>;

    /// Repeats the complete current Package decision for the receipt's package and user immediately
    /// before AMS publishes a spawned PID.
    ///
    /// Package repeats its live Framework Storage query and all current Package facts, just as
    /// the original fresh checkPackageStartable call does.
    fn revalidate_process_package_startable(
        &self,
        receipt: &PackageProcessStartabilityReceipt,
    ) -> Result<(), CallbackFailure>;
}

impl PackageExternalStorageServiceFacts {
    /// Nonzero Package snapshot generation shared by every fact in this projection.
    pub fn package_generation(&self) -> u64 {
        self.package_generation
    }

    /// Android user whose package state was queried and under which AMS must bind.
    pub fn connection_user_id(&self) -> u32 {
        self.connection_user_id
    }

    /// Exact manifest service component selected by the package-restricted resolution.
    pub fn component(&self) -> &ComponentName {
        &self.component
    }

    /// Manifest intent action that selected the service.
    pub fn resolution_action(&self) -> &str {
        &self.resolution_action
    }

    /// Permission declared by the selected service as required of its bind caller.
    pub fn service_permission(&self) -> &str {
        &self.service_permission
    }

    /// Effective manifest process name of the selected service.
    pub fn service_process_name(&self) -> &str {
        &self.service_process_name
    }

    /// Package containing the selected service and the preceding MediaStore provider.
    pub fn package_name(&self) -> &str {
        &self.package_name
    }

    /// Package/shared-user appId from Package settings.
    pub fn package_app_id(&self) -> u32 {
        self.package_app_id
    }

    /// Full per-user Android UID under which the selected service runs.
    pub fn service_uid(&self) -> u32 {
        self.service_uid
    }

    /// Named shared-user identity, or `None` when the package has its own appId.
    pub fn shared_uid_name(&self) -> Option<&str> {
        self.shared_uid_name.as_deref()
    }

    /// Whether the package was installed for the connection user in this snapshot.
    pub fn installed(&self) -> bool {
        self.installed
    }

    /// Whether the package was hidden for the connection user in this snapshot.
    pub fn hidden(&self) -> bool {
        self.hidden
    }

    /// Whether the package was an instant app for the connection user in this snapshot.
    pub fn instant_app(&self) -> bool {
        self.instant_app
    }

    /// Effective application enabled state after manifest and per-user overrides.
    pub fn application_effective_enabled(&self) -> bool {
        self.application_effective_enabled
    }

    /// Effective service enabled state after application, component, and per-user overrides.
    pub fn service_effective_enabled(&self) -> bool {
        self.service_effective_enabled
    }

    /// Whether the selected manifest service is direct-Boot aware.
    pub fn direct_boot_aware(&self) -> bool {
        self.direct_boot_aware
    }

    /// Whether Package settings classify the containing package as a system package.
    pub fn system_app(&self) -> bool {
        self.system_app
    }

    /// Whether Package visibility permits this result for the fixed system caller.
    pub fn visible_to_system_caller(&self) -> bool {
        self.visible_to_system_caller
    }
}

/// Opaque boot-instance and Package-generation receipt for one service projection.
#[derive(Clone)]
pub struct PackageExternalStorageServiceReceipt {
    authority_identity: Weak<RwLock<super::PackageSnapshot>>,
    package_generation: u64,
    connection_user_id: u32,
    package_name: String,
    component: ComponentName,
    service_uid: u32,
}

impl PackageExternalStorageServiceReceipt {
    /// Package generation sealed into this receipt for the binding-time currentness check.
    pub fn package_generation(&self) -> u64 {
        self.package_generation
    }
}

impl fmt::Debug for PackageExternalStorageServiceReceipt {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PackageExternalStorageServiceReceipt")
            .field("package_generation", &self.package_generation)
            .field("connection_user_id", &self.connection_user_id)
            .field("package_name", &self.package_name)
            .field("component", &self.component)
            .field("service_uid", &self.service_uid)
            .finish()
    }
}

impl PartialEq for PackageExternalStorageServiceReceipt {
    fn eq(&self, other: &Self) -> bool {
        Weak::ptr_eq(&self.authority_identity, &other.authority_identity)
            && self.package_generation == other.package_generation
            && self.connection_user_id == other.connection_user_id
            && self.package_name == other.package_name
            && self.component == other.component
            && self.service_uid == other.service_uid
    }
}

impl Eq for PackageExternalStorageServiceReceipt {}

/// Narrow ExternalStorageService service-resolution view of Package's one AMS consumer.
pub trait PackageExternalStorageServiceFactsSource: Send + Sync {
    /// StorageSessionController.supportsExternalStorage, including its pre-initialization
    /// unrestricted package query. Absence is false, not a failed binding identity projection.
    fn supports_external_storage(
        &self,
        service_package_name: Option<&str>,
        user_id: u32,
    ) -> Result<bool, String>;

    /// Original user-zero unlock discovery: resolve the system MediaStore provider, then resolve
    /// its ExternalStorageService. Package retains all component selection and UID authority.
    fn discover_external_storage_provider(&self) -> Result<Option<SystemContentProviderMetadata>, CallbackFailure>;

    /// Resolves the first current service in Package's query order, as resolveServiceInternal.
    fn resolve_external_storage_service(
        &self,
        query: &PackageExternalStorageServiceQuery,
    ) -> Result<
        Option<(
            PackageExternalStorageServiceFacts,
            PackageExternalStorageServiceReceipt,
        )>,
        CallbackFailure,
    >;

    /// Re-derives every fact from the same boot instance immediately before AMS binding.
    fn external_storage_service_facts_are_current(
        &self,
        facts: &PackageExternalStorageServiceFacts,
        receipt: &PackageExternalStorageServiceReceipt,
    ) -> Result<bool, String>;
}

/// Lossless API-34 Package-side ProviderInfo and registration facts from one snapshot.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageContentProviderInfo {
    /// Same-snapshot ApplicationInfo inputs for its original native namespace.
    pub native_libraries: NativeLibraryNamespaceInfo,
    /// Identity of the one immutable Package snapshot used for every field in this carrier.
    pub package_generation: u64,
    /// Manifest package name.
    pub package_name: String,
    /// Fully qualified provider class name.
    pub class_name: String,
    /// Effective provider process name.
    pub process_name: String,
    /// Split containing the provider, or `None` for the base APK.
    pub split_name: Option<String>,
    /// API-34 `attributionTags` split result in declaration order.
    pub attribution_tags: Vec<String>,
    /// Exact non-empty manifest `authorities` attribute before registry mutation.
    pub declared_raw_authority: String,
    /// Exact Java `String.split(";")` declaration result, retaining duplicates and inner empties.
    pub declared_authority_segments: Vec<String>,
    /// ComponentResolver's effective authority for this exact original/clone variant.
    pub registered_authority: Option<String>,
    /// Java-split view of the effective registered authority for this original/clone variant.
    pub registered_authority_segments: Vec<String>,
    /// Android user for which `ApplicationInfo`-equivalent state was generated.
    pub user_id: u32,
    /// Full per-user UID.
    pub uid: u32,
    /// Per-user installed state.
    pub installed: bool,
    /// Per-user hidden state from Package restrictions.
    pub hidden: bool,
    /// Per-user stopped state reflected in application flags.
    pub stopped: bool,
    /// Per-user instant-application state.
    pub instant_app: bool,
    /// Per-user suspended state.
    pub suspended: bool,
    /// Per-user virtual-preload state.
    pub virtual_preload: bool,
    /// `ProviderInfo.enabled`: the manifest component value, before user overrides.
    pub enabled: bool,
    /// PackageUserStateUtils' effective component availability for this query.
    pub effective_enabled: bool,
    /// Manifest application enabled value before user overrides.
    pub application_enabled: bool,
    /// Effective application enabled value after per-user overrides.
    pub application_effective_enabled: bool,
    /// Effective manifest direct-Boot awareness.
    pub direct_boot_aware: bool,
    /// Post-parse provider exported value, including the target-SDK default.
    pub exported: bool,
    /// Whether the provider is explicitly visible to instant applications.
    pub visible_to_instant_apps: bool,
    /// Provider-wide read permission after provider/application inheritance and empty normalization.
    pub read_permission: Option<String>,
    /// Provider-wide write permission after provider/application inheritance and empty normalization.
    pub write_permission: Option<String>,
    /// Effective URI-grant declaration, including valid child-pattern forcing.
    pub grant_uri_permissions: bool,
    /// API-34 forced URI-permission declaration.
    pub force_uri_permissions: bool,
    /// URI grant matchers with exact API-34 `PatternMatcher` kinds and ordering.
    pub uri_permission_patterns: Vec<DataPattern>,
    /// Path-specific read/write permissions with exact matcher kinds and ordering.
    pub path_permissions: Vec<ManifestProviderPathPermission>,
    /// Deprecated API-34 provider multiprocess declaration.
    pub multiprocess: bool,
    /// Provider initialization order used by the stable descending bind-list sort.
    pub init_order: i32,
    /// Complete `ProviderInfo.flags` projection from the parsed component.
    pub provider_flags: u32,
    /// Whether `ProviderInfo.FLAG_SINGLE_USER` is set.
    pub single_user: bool,
    /// Syncable value of this exact registry variant, including second-authority clone semantics.
    pub syncable: bool,
    /// Package system-application classification.
    pub system_app: bool,
    /// Whether safe-mode provider enumeration may retain this package.
    pub safe_mode_eligible: bool,
    /// Manifest target SDK version.
    pub target_sdk_version: i32,
    /// Exact long version code from the same scanned Package setting and manifest generation.
    pub package_version_code: i64,
    /// Effective `ApplicationInfo.flags`, including per-user stopped/installed/suspended bits.
    pub application_flags: u32,
    /// Effective `ApplicationInfo.privateFlags`, including hidden/instant/virtual-preload bits.
    pub application_private_flags: u32,
    /// Provider `<meta-data>` scalar/resource values, with duplicate keys resolved last-wins.
    pub provider_meta_data: ManifestMetaData,
    /// Application `<meta-data>` scalar/resource values from the same Package generation.
    pub application_meta_data: BTreeMap<String, ManifestMetaDataValue>,
    /// Immutable code/shared-UID facts used only if AMS selects the API-34 cross-package local
    /// multiprocess path. Storage paths remain with the separate Storage snapshot authority.
    pub loaded_package: PackageLoadedPackageFacts,
    /// Same-snapshot independently installed code image; absent only for resident framework code.
    pub native_image_path: Option<String>,
    /// Original build-produced descriptor identity, never derived from a path.
    pub native_image_id: Option<[u8; 32]>,
    /// Same ApplicationInfo resource inputs for a foreign LoadedApk Context.
    pub base_resource_path: String,
    /// Original PackageLite split order, not a split-name map sort.
    pub split_resource_paths: Vec<String>,
    /// Original shared-library resource paths.
    pub shared_library_resource_paths: Vec<String>,
    /// Original user overlay paths.
    pub overlay_paths: Vec<String>,
    /// Original isolated-split base node selection.
    pub base_configuration_split_indices: Option<Vec<usize>>,
    /// Package-owned process-launch facts; other owners must complete their required fields.
    pub process: PackageProcessStartFacts,
}

/// Inputs which Computer/AMS owns when querying Package's immutable provider snapshot.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContentProviderQuery {
    /// Publication validation supplies its already-recorded generation; fresh discovery uses
    /// `None`. A mismatch fails the whole batch while Package still holds one snapshot lock.
    pub expected_package_generation: Option<u64>,
    /// Optional process-name constraint from `queryContentProviders`.
    pub process_name: Option<String>,
    /// Optional UID whose appId is compared when `process_name` is present.
    pub uid: Option<u32>,
    /// Optional `queryContentProviders` metadata-key predicate.
    pub required_meta_data_key: Option<String>,
    /// Target Android user, after AMS cross-user enforcement.
    pub user_id: u32,
    /// Binder UID after ActivityManager's isolated-UID normalization.
    pub calling_uid: i32,
    /// API-34 component match flags after User/direct-Boot flag expansion.
    pub flags: u32,
    /// `queryContentProviders` returns no launch candidate for these process classes.
    pub isolated_process: bool,
    /// Whether the requesting launch process is an SDK sandbox and must receive no providers.
    pub sdk_sandbox_process: bool,
}

/// One API-34 `queryContentProviders` result bound to the immutable Package snapshot which
/// produced it. The generation remains available when the ordered provider list is empty.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContentProviderPackageBatch {
    package_generation: u64,
    providers: Vec<PackageContentProviderInfo>,
}

/// Move-only Package half of API-34 `installSystemProviders`.
///
/// Construction is available only through
/// [`ContentProviderPackageFactsSource::take_system_content_provider_batch`]. Package fixes the
/// query to the already-installed system process, user zero, and the system Binder caller. The
/// rows remain the complete pre-AMS-filter list: AMS still owns `ContentProviderRecord`, singleton
/// handling, the final system-application filter, package-use notification, and launch generation.
///
/// This type intentionally does not implement `Clone`. After AMS has revalidated
/// [`Self::package_generation`], [`Self::into_parts`] transfers the one ordered row vector into
/// AMS's existing record-construction path.
#[derive(Debug, Eq, PartialEq)]
pub struct SystemContentProviderPackageBatch {
    package_generation: u64,
    providers: Vec<PackageContentProviderInfo>,
}

impl SystemContentProviderPackageBatch {
    fn from_query(batch: ContentProviderPackageBatch) -> Self {
        let (package_generation, mut providers) = batch.into_parts();
        // AMS passes STOCK_PM_FLAGS | GET_URI_PERMISSION_PATTERNS |
        // MATCH_DIRECT_BOOT_AUTO, but not GET_META_DATA. PackageInfoUtils therefore retains URI
        // permission patterns while returning null provider/ApplicationInfo metadata. The shared
        // owner model uses empty maps for that nullable wire state.
        for provider in &mut providers {
            provider.provider_meta_data = ManifestMetaData::default();
            provider.application_meta_data.clear();
        }
        Self {
            package_generation,
            providers,
        }
    }

    /// Returns the nonzero Package generation shared with `setSystemProcess`.
    pub fn package_generation(&self) -> u64 {
        self.package_generation
    }

    /// Returns the complete stable-descending-`initOrder` Package rows before AMS filtering.
    pub fn providers(&self) -> &[PackageContentProviderInfo] {
        &self.providers
    }

    /// Transfers the generation-bound ordered rows to AMS exactly once.
    pub fn into_parts(self) -> (u64, Vec<PackageContentProviderInfo>) {
        (self.package_generation, self.providers)
    }
}

impl ContentProviderPackageBatch {
    fn new(
        package_generation: u64,
        providers: Vec<PackageContentProviderInfo>,
    ) -> Result<Self, String> {
        if package_generation == 0
            || providers
                .iter()
                .any(|provider| provider.package_generation != package_generation)
        {
            return Err(
                "content-provider batch is not bound to one nonzero Package generation".to_owned(),
            );
        }
        Ok(Self {
            package_generation,
            providers,
        })
    }

    /// Returns the nonzero Package snapshot generation that bound this entire batch.
    pub fn package_generation(&self) -> u64 {
        self.package_generation
    }

    /// Returns the ordered provider facts produced from this batch's Package generation.
    pub fn providers(&self) -> &[PackageContentProviderInfo] {
        &self.providers
    }

    /// Consumes the batch, transferring its Package generation and ordered provider facts.
    pub fn into_parts(self) -> (u64, Vec<PackageContentProviderInfo>) {
        (self.package_generation, self.providers)
    }
}

/// Final Package/Permission supplementary GIDs for one provider process and Package generation.
/// Construction stays private so consumers cannot detach the GIDs from their validated provider
/// identity or manufacture an empty successful projection.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContentProviderProcessGids {
    package_generation: u64,
    package_name: String,
    process_name: String,
    uid: u32,
    gids: Vec<u32>,
}

impl ContentProviderProcessGids {
    fn new(provider: &PackageContentProviderInfo, gids: Vec<u32>) -> Result<Self, String> {
        if provider.package_generation == 0 || gids.is_empty() {
            return Err(
                "content-provider process GIDs lack a Package generation or final projection"
                    .to_owned(),
            );
        }
        Ok(Self {
            package_generation: provider.package_generation,
            package_name: provider.package_name.clone(),
            process_name: provider.process_name.clone(),
            uid: provider.uid,
            gids,
        })
    }

    /// Returns the nonzero Package generation revalidated around this GID projection.
    pub fn package_generation(&self) -> u64 {
        self.package_generation
    }

    /// Returns the package owning the provider process for this GID projection.
    pub fn package_name(&self) -> &str {
        &self.package_name
    }

    /// Returns the effective provider process name paired with this projection's UID.
    pub fn process_name(&self) -> &str {
        &self.process_name
    }

    /// Returns the full per-user UID passed to the Package/Permission GID projection.
    pub fn uid(&self) -> u32 {
        self.uid
    }

    /// Returns the final nonempty supplementary GIDs for the exact provider process.
    pub fn gids(&self) -> &[u32] {
        &self.gids
    }

    /// Consumes the projection, transferring its generation, process identity, UID, and GIDs.
    pub fn into_parts(self) -> (u64, String, String, u32, Vec<u32>) {
        (
            self.package_generation,
            self.package_name,
            self.process_name,
            self.uid,
            self.gids,
        )
    }
}

/// Original system-user ProviderInfo/ApplicationInfo metadata used by Storage's provider
/// lookups and user-unlock discovery, without process-start facts or a Native APP artifact.
pub struct SystemContentProviderMetadata {
    /// The same PMS Computer which generated this metadata, not an APP launch receipt.
    pub package_generation: u64,
    /// Original ProviderInfo.applicationInfo.packageName.
    pub package_name: String,
    /// Full ApplicationInfo UID for USER_SYSTEM.
    pub uid: u32,
    /// ApplicationInfo.processName, not ProviderInfo.processName.
    pub application_process_name: String,
}

/// ProviderInfo fields read by AMS's observer access check, not a provider launch candidate.
pub struct ContentProviderAccessInfo {
    /// Name used by ContentProviderHelper's permission diagnostic.
    pub class_name: String,
    /// Registered ProviderInfo.authority, including its original semicolon-separated value.
    pub authority: Option<String>,
    /// ApplicationInfo.uid for the requested user.
    pub uid: u32,
    /// ProviderInfo.exported.
    pub exported: bool,
    /// ProviderInfo.readPermission.
    pub read_permission: Option<String>,
    /// ProviderInfo.writePermission.
    pub write_permission: Option<String>,
    /// ProviderInfo.pathPermissions in declaration order.
    pub path_permissions: Vec<ManifestProviderPathPermission>,
}

/// Original PackageManagerInternal system-user lookup used during Storage systemReady.
/// The fixed caller and user are the AOSP consumer's arguments, not a general query API.
pub trait SystemContentProviderMetadataSource: Send + Sync {
    /// Resolves one authority with both explicit direct-boot flags and SYSTEM_UID.
    fn resolve_system_provider(
        &self,
        authority: &str,
    ) -> Result<Option<SystemContentProviderMetadata>, String>;
}

/// Narrow, batch-oriented Package authority for D05 publication validation and AMS bind lists.
pub trait ContentProviderPackageFactsSource: Send + Sync {
    /// Original generateApplicationProviders notifyPackageUse, same Package usage owner.
    fn notify_provider_package_use(&self, package: &str) -> Result<(), String>;
    /// Original observer `resolveContentProvider`: no artifact, ABI, GIDs or process-start read.
    fn resolve_content_provider_for_access(
        &self,
        _authority: &str,
        _user_id: i32,
        _calling_uid: i32,
    ) -> Result<Option<ContentProviderAccessInfo>, String> {
        Err("Package observer ProviderInfo metadata source is unavailable".to_owned())
    }
    /// The one `IPackageManager.getPackageInfo(GET_PROVIDERS | MATCH_DIRECT_BOOT_UNAWARE)`
    /// read made for each package in a running ProcessRecord when its user unlocks. `None`
    /// preserves a null PackageInfo; rows retain parsed-provider declaration order.
    fn get_package_info_providers(
        &self,
        package_name: &str,
        flags: u32,
        user_id: u32,
        calling_uid: i32,
    ) -> Result<Option<Vec<PackageContentProviderInfo>>, String>;

    /// Takes Package's one boot-time system-process provider batch.
    ///
    /// `system_process` must be the exact projection previously used by AMS
    /// `setSystemProcess`. Package mechanically applies API-34's system/user-zero
    /// `queryContentProviders` process/UID/direct-Boot filtering and consumes this edge on the
    /// first structurally valid attempt, including a failed Package query. The returned rows are
    /// not AMS records and carry no AMS launch generation.
    fn take_system_content_provider_batch(
        &self,
        system_process: &SystemProcessStartProjection,
    ) -> Result<SystemContentProviderPackageBatch, String>;

    /// Revalidates the one-shot system batch against Package's current immutable generation.
    ///
    /// Package mutations always publish a new nonzero generation, so equality here revalidates
    /// every row without rebuilding or consuming a second system-provider batch.
    fn system_content_provider_batch_is_current(
        &self,
        batch: &SystemContentProviderPackageBatch,
    ) -> Result<bool, String>;

    /// Resolves one globally registered authority under one immutable Package snapshot.
    fn resolve_content_provider(
        &self,
        authority: &str,
        query: &ContentProviderQuery,
    ) -> Result<Option<PackageContentProviderInfo>, String>;

    /// Returns the single ordered list used for one application bind. Ordering is API-34
    /// ComponentResolver order with a stable descending `initOrder` sort.
    fn query_content_providers(
        &self,
        query: &ContentProviderQuery,
    ) -> Result<ContentProviderPackageBatch, String>;

    /// Returns Package/Permission's final supplementary GIDs for this exact provider row. The
    /// implementation rejects a stale or forged row before calling Permission and rechecks the
    /// Package generation afterwards, so a replacement cannot be mixed into the result.
    fn content_provider_process_gids(
        &self,
        provider: &PackageContentProviderInfo,
    ) -> Result<ContentProviderProcessGids, String>;

    /// Checks whether a nonzero publication generation is still the live Package generation.
    fn content_provider_generation_is_current(&self, generation: u64) -> Result<bool, String>;
}

/// Package-resolved singleton identity needed before AMS asks for the `ApplicationInfo` portion
/// of `ActivityManagerService.bindBackupAgent`.
///
/// API 34 instantiates the platform package and the RRO-configured SystemUI service package in
/// the system user; every other package is instantiated in the target user. This request carries
/// no caller-computed singleton boolean or instantiated user ID.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BackupAgentSingletonPackageQuery {
    /// Manifest package requested by AMS.
    pub package_name: String,
    /// Backup's original target user.
    pub target_user_id: u32,
    /// A previously accepted Package generation, if this is a restart/rebind validation.
    pub expected_package_generation: Option<u64>,
}

/// Package-owned API-34 singleton decision copied from one immutable snapshot.
///
/// This retains the RRO-resolved component used for the decision, rather than replacing it with
/// a cached package name. `instantiated_user_id` is the only user that may be passed to the
/// subsequent Package process-start projection for this generation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BackupAgentSingletonPackageProjection {
    /// Nonzero Package snapshot generation shared by every field below.
    pub package_generation: u64,
    /// Manifest package for which Package made this singleton decision.
    pub package_name: String,
    /// Backup's original target user, retained for revalidation.
    pub target_user_id: u32,
    /// User in which API 34 instantiates this package's backup-agent process.
    pub instantiated_user_id: u32,
    /// Exact RRO-resolved and ComponentName-unflattened SystemUI service component.
    ///
    /// This is `None` only for the platform-package branch, where API 34's left side of `||`
    /// short-circuits before calling `getSystemUiServiceComponent`. It is never a replacement
    /// component or a fallback value.
    pub configured_system_ui_service_component: Option<ComponentName>,
}

/// Narrow Package authority for the API-34 BackupAgent singleton decision.
///
/// The source has no BackupRecord, process, mode, stopped-state, or resource cache. Each call
/// derives the decision from the same immutable Package snapshot that supplies the component.
pub trait BackupAgentSingletonPackageSource: Send + Sync {
    /// Resolves the platform/SystemUI singleton choice for one target user.
    ///
    /// For a non-platform package, a missing framework-resource snapshot or an invalid flattened
    /// component fails rather than replacing the configured component with a default. A stale
    /// expected generation is rejected while the same snapshot is held.
    fn resolve_backup_agent_singleton_package(
        &self,
        query: &BackupAgentSingletonPackageQuery,
    ) -> Result<BackupAgentSingletonPackageProjection, String>;

    /// Re-derives the exact singleton projection from the live Package snapshot so AMS cannot
    /// reuse a component/user decision after its Package generation has changed.
    fn backup_agent_singleton_package_is_current(
        &self,
        projection: &BackupAgentSingletonPackageProjection,
    ) -> Result<bool, String>;
}

/// Inputs owned by AMS when it asks Package for the `ApplicationInfo` portion of
/// `ActivityManagerService.bindBackupAgent`.
///
/// `target_user_id` remains the BackupRecord/user-service key. `instantiated_user_id` must come
/// from [`BackupAgentSingletonPackageSource`] for the same nonzero Package generation. Only the
/// instantiated user's `ApplicationInfo` equivalent is resolved, matching API 34's
/// `getApplicationInfo(..., instantiatedUserId)`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BackupAgentProcessStartQuery {
    /// Manifest package requested by AMS.
    pub package_name: String,
    /// Backup's original target user, retained for the later BackupRecord/bind association.
    pub target_user_id: u32,
    /// User whose package UID and application process are actually instantiated.
    pub instantiated_user_id: u32,
    /// A previously accepted Package generation, if this is a restart/rebind validation rather
    /// than fresh discovery. A mismatch is rejected while the same snapshot is held.
    pub expected_package_generation: Option<u64>,
}

/// Package-owned `bindBackupAgent`/process-start facts copied from one immutable snapshot.
///
/// This is not a BackupRecord and intentionally carries no backup mode, restricted-backup mode,
/// in-full-backup bit, process start sequence, or ActivityThread request. Those facts remain AMS
/// lifecycle authority. The `process` fields instead supply the ordinary app launch identity to
/// the existing `ProcessStartSpec` path, keyed by `(processName, uid)` for shared processes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageBackupAgentProcessStartProjection {
    /// Nonzero Package snapshot generation shared by every field below.
    pub package_generation: u64,
    /// Backup's original target user. Package preserves this association but does not derive
    /// target-user lifecycle state or a second UID from it.
    pub target_user_id: u32,
    /// User from which Package resolved the actual `ApplicationInfo`/UID/process facts.
    pub instantiated_user_id: u32,
    /// Package/shared-user appId paired with `process.uid`. AMS combines this with its
    /// BackupRecord mode and `process.package_name == process.process_name` to make API-34's
    /// restricted-backup bind decision; Package must not precompute or retain that decision.
    pub app_id: u32,
    /// Named shared-user identity when Settings assigns one to `app_id`; `None` means this
    /// package is not a shared-UID member. AMS uses `process.key`, not this name, to find a live
    /// shared process.
    pub shared_user_name: Option<String>,
    /// Raw manifest `allowBackup` fact. Eligibility remains Backup-owned.
    pub allow_backup: bool,
    /// Fully qualified declared backup-agent class, if the manifest declares one.
    pub backup_agent_name: Option<String>,
    /// Raw `PackageManager.getComponentEnabledSetting` equivalent for the declared BackupAgent.
    /// It is `None` only when no agent is declared; application enabled state is deliberately not
    /// folded into this value. AMS must reject raw disabled states 2/3/4 exactly as API 34 does.
    pub backup_agent_component_enabled_state: Option<i32>,
    /// Raw per-user application enabled setting, distinct from the declared-agent state.
    pub application_enabled_state: i32,
    /// Manifest application enabled value before per-user override.
    pub application_manifest_enabled: bool,
    /// Effective application enabled fact after the per-user override. API 34's
    /// `bindBackupAgent` does not use this to replace the raw component-setting check.
    pub application_effective_enabled: bool,
    /// Per-instantiated-user Package restriction facts from the same snapshot.
    pub installed: bool,
    /// Per-instantiated-user hidden restriction fact; successful projections are never hidden.
    pub hidden: bool,
    /// Per-instantiated-user stopped state from `PackageUserState`.
    pub stopped: bool,
    /// Per-instantiated-user instant-application state, also reflected in the process seinfo.
    pub instant_app: bool,
    /// Per-instantiated-user suspended state from the Package snapshot.
    pub suspended: bool,
    /// Per-instantiated-user virtual-preload state from the Package snapshot.
    pub virtual_preload: bool,
    /// Application-level direct-Boot awareness copied from the manifest.
    pub direct_boot_aware: bool,
    /// Complete Package-owned ordinary-process facts. The final GID-bearing `ProcessStartSpec`
    /// is created only after this projection has been revalidated around Permission.
    pub process: PackageProcessStartFacts,
}

impl PackageBackupAgentProcessStartProjection {
    /// Whether this Package snapshot declares a named shared UID for this package.
    pub fn has_shared_uid(&self) -> bool {
        self.shared_user_name.is_some()
    }
}

/// Narrow Package authority used by AMS's BackupAgent process-start path.
///
/// The source owns no BackupRecord, process cache, start sequence, mode, or thread. AMS must
/// bind a returned nonzero generation to its existing ProcessRecord/start sequence and recheck it
/// before accepting an attach or scheduling the canonical ActivityThread callback. In particular,
/// AMS alone derives `restrictedBackupMode` from its full/full-restore BackupRecord mode, the
/// projected application appId, and package-name/process-name condition, and derives
/// `inFullBackup` only for full backup before the canonical `bindApplication`.
pub trait BackupAgentProcessStartPackageFactsSource: Send + Sync {
    /// Resolves one API-34 `getApplicationInfo`-equivalent projection from one Package snapshot.
    /// A missing/unavailable package returns `None`; stale expected generation and incomplete
    /// Package authority fail instead of returning a replacement or default projection.
    fn resolve_backup_agent_process_start(
        &self,
        query: &BackupAgentProcessStartQuery,
    ) -> Result<Option<PackageBackupAgentProcessStartProjection>, String>;

    /// Revalidates this exact projection, obtains Permission GIDs outside Package's snapshot lock,
    /// revalidates the generation again, and then returns the existing ordinary
    /// `ProcessStartSpec`. It rejects a stale or forged projection rather than manufacturing a
    /// launch spec from detached fields.
    fn backup_agent_process_start_spec(
        &self,
        projection: &PackageBackupAgentProcessStartProjection,
    ) -> Result<ProcessStartSpec, String>;

    /// Re-derives the exact projection from the live snapshot. This is stronger than a bare
    /// generation comparison, so an AMS start/attach binding cannot substitute a different
    /// package/process fact set carrying the same generation number.
    fn backup_agent_process_start_is_current(
        &self,
        projection: &PackageBackupAgentProcessStartProjection,
    ) -> Result<bool, String>;
}

#[derive(Clone, Debug)]
struct RegisteredProvider {
    package_name: String,
    component: Arc<RegisteredProviderComponent>,
    registered_authority: Option<String>,
    syncable: bool,
}

// Resolver entries can outlive a manifest replacement when a syncable alias
// remains registered. Keep only the provider metadata consumed by the resolver;
// all variants of this declaration share the same immutable data.
#[derive(Debug)]
struct RegisteredProviderComponent {
    class_name: String,
    process_name: Arc<str>,
    split_name: Option<Arc<str>>,
    attribution_tags: Box<[String]>,
    meta_data: ManifestMetaData,
    flags: u32,
    enabled: bool,
    direct_boot_aware: bool,
    exported: bool,
    visible_to_instant_apps: bool,
    provider: Arc<ManifestProvider>,
}

impl RegisteredProviderComponent {
    fn new(component: &ManifestComponent, provider: &Arc<ManifestProvider>) -> Arc<Self> {
        Arc::new(Self {
            class_name: component.class_name.clone(),
            process_name: component.process_name.clone(),
            split_name: component.split_name.clone(),
            attribution_tags: component.attribution_tags.clone(),
            meta_data: component.meta_data.clone(),
            flags: component.flags,
            enabled: component.enabled,
            direct_boot_aware: component.direct_boot_aware,
            exported: component.exported,
            visible_to_instant_apps: component.visible_to_instant_apps,
            provider: provider.clone(),
        })
    }
}

const MATCH_HIDDEN_UNTIL_INSTALLED_COMPONENTS: u32 = 0x2000_0000;

/// PackageInfoUtils' metadata-only stage, borrowed from one immutable Computer snapshot.
/// No packages.list runtime row, Native artifact, ABI selection or process readiness belongs
/// to this stage. Component matching and caller visibility are separate, later operations.
struct ProviderMetadata<'a> {
    registered: &'a RegisteredProvider,
    manifest: &'a PackageManifest,
    setting: &'a crate::native_package_state::settings::PackageSettingRecord,
    user: &'a crate::native_package_state::user_state::PackageUserStateRegistry,
    state: crate::native_package_state::user_state::PackageUserState,
    provider: &'a ManifestProvider,
    uid: u32,
    application_flags: u32,
    application_private_flags: u32,
}

/// Current APP ProviderInfo consumers retain the original Package metadata owner. This is a
/// result of a live snapshot lookup, not a launch candidate or an AMS provider reference.
pub(crate) struct AppProviderInfo {
    pub package_name: String,
    pub class_name: String,
    pub authority: Option<String>,
    pub enabled: bool,
    pub force_uri_permissions: bool,
    pub metadata: ManifestMetaData,
}

/// Raw ComponentResolver.queryProvider result from the PMS-selected Computer. Resolve's
/// cross-user grants/permission preamble observes this nullable result before filtering.
pub(crate) struct AppProviderInfoLookup<'a> {
    snapshot: &'a super::PackageSnapshot,
    metadata: ProviderMetadata<'a>,
    flags: u32,
    user: u32,
}

impl AppProviderInfoLookup<'_> {
    pub(crate) fn finish(
        self,
        caller: i32,
    ) -> Result<Option<AppProviderInfo>, String> {
        if !self.metadata.matches(self.snapshot, self.flags, caller, self.user)? {
            return Ok(None);
        }
        Ok(Some(AppProviderInfo {
            package_name: self.metadata.registered.package_name.clone(),
            class_name: self.metadata.registered.component.class_name.clone(),
            authority: self.metadata.registered.registered_authority.clone(),
            enabled: self.metadata.registered.component.enabled,
            force_uri_permissions: self.metadata.provider.force_uri_permissions,
            metadata: if self.flags & 0x0000_0080 != 0 {
                self.metadata.registered.component.meta_data.clone()
            } else {
                ManifestMetaData::default()
            },
        }))
    }
}

// The existing PackageInfoUtils flag stage, shared by ProviderInfo and process ApplicationInfo.
// All inputs belong to the same immutable Package snapshot; no AMS or live process lookup.
/// PackageInfoUtils' shared ApplicationInfo public/private flag projection.
pub(crate) fn application_info_flags(
    snapshot: &super::PackageSnapshot,
    setting: &crate::native_package_state::settings::PackageSettingRecord,
    user: &crate::native_package_state::user_state::PackageUserStateRegistry,
    name: &str,
) -> ProcessApplicationInfoFlags {
    let state = user.state(name);
    let mut public = setting.public_flags()
        & !(APPLICATION_FLAG_STOPPED | APPLICATION_FLAG_INSTALLED | APPLICATION_FLAG_SUSPENDED);
    if !snapshot.compatibility_mode_enabled {
        public |= (1 << 9) | (1 << 10) | (1 << 11) | (1 << 12) | (1 << 13) | (1 << 19);
    }
    public |= u32::from(user.is_stopped(name)) * APPLICATION_FLAG_STOPPED;
    public |= u32::from(state.installed) * APPLICATION_FLAG_INSTALLED;
    public |= u32::from(state.suspended) * APPLICATION_FLAG_SUSPENDED;
    let mut private = setting.private_flags()
        & !(PRIVATE_FLAG_HIDDEN | PRIVATE_FLAG_INSTANT | PRIVATE_FLAG_VIRTUAL_PRELOAD);
    private |= u32::from(user.is_hidden(name)) * PRIVATE_FLAG_HIDDEN;
    private |= u32::from(state.instant_app) * PRIVATE_FLAG_INSTANT;
    private |= u32::from(state.virtual_preload) * PRIVATE_FLAG_VIRTUAL_PRELOAD;
    ProcessApplicationInfoFlags { public, private }
}

fn provider_metadata<'a>(
    snapshot: &'a super::PackageSnapshot,
    registered: &'a RegisteredProvider,
    user_id: u32,
    flags: u32,
) -> Result<Option<ProviderMetadata<'a>>, String> {
    let manifests = snapshot
        .manifests
        .as_ref()
        .ok_or_else(|| "Package provider manifests are unavailable".to_owned())?;
    let name = &registered.package_name;
    let Some(manifest) = manifests.package(name) else { return Ok(None); };
    let Some(setting) = snapshot.settings.package(name) else { return Ok(None); };
    let user = snapshot
        .user_states
        .registry(user_id)
        .ok_or_else(|| format!("Android user {user_id} has no Package state"))?;
    let state = user.state(name);
    // PackageInfoUtils.checkUseInstalledOrHidden, before any native process lookup.
    if flags & MATCH_HIDDEN_UNTIL_INSTALLED_COMPONENTS == 0
        && !state.installed
        && snapshot.visibility_state.is_hidden_until_installed(name)
    {
        return Ok(None);
    }
    let available = flags & MATCH_ANY_USER != 0
        || state.installed && (!user.is_hidden(name) || flags & MATCH_UNINSTALLED_PACKAGES != 0);
    if !(available
        || setting.is_system()
            && flags & (MATCH_KNOWN_PACKAGES | MATCH_HIDDEN_UNTIL_INSTALLED_COMPONENTS) != 0)
    {
        return Ok(None);
    }
    let provider = registered.component.provider.as_ref();
    let uid = user_id
        .checked_mul(PER_USER_RANGE)
        .and_then(|base| base.checked_add(setting.app_id() % PER_USER_RANGE))
        .ok_or_else(|| format!("Android UID overflow for u{user_id} {name}"))?;
    let ProcessApplicationInfoFlags {
        public: application_flags,
        private: application_private_flags,
    } = application_info_flags(snapshot, setting, user, name);
    Ok(Some(ProviderMetadata {
        registered,
        manifest,
        setting,
        user,
        state,
        provider,
        uid,
        application_flags,
        application_private_flags,
    }))
}

impl ProviderMetadata<'_> {
    fn effective_enabled(&self, flags: u32) -> bool {
        self.user.is_component_enabled_with_flags(
            &self.registered.package_name,
            &self.registered.component.class_name,
            self.manifest.application_enabled.unwrap_or(true),
            self.registered.component.enabled,
            flags,
        )
    }

    fn matches_component(&self, flags: u32) -> bool {
        let name = &self.registered.package_name;
        let available = flags & MATCH_ANY_USER != 0
            || self.state.installed
                && (!self.user.is_hidden(name) || flags & MATCH_UNINSTALLED_PACKAGES != 0)
            || self.setting.is_system() && flags & MATCH_KNOWN_PACKAGES != 0;
        let enabled = self.effective_enabled(flags);
        let direct_boot = flags & MATCH_DIRECT_BOOT_AWARE != 0
            && self.registered.component.direct_boot_aware
            || flags & MATCH_DIRECT_BOOT_UNAWARE != 0
                && !self.registered.component.direct_boot_aware;
        available && enabled && direct_boot
            && (flags & MATCH_SYSTEM_ONLY == 0 || self.setting.is_system())
    }

    fn matches(
        &self,
        snapshot: &super::PackageSnapshot,
        flags: u32,
        calling_uid: i32,
        user_id: u32,
    ) -> Result<bool, String> {
        let name = &self.registered.package_name;
        if !self.matches_component(flags) {
            return Ok(false);
        }
        Ok(!snapshot
            .visibility()
            .map_err(|error| error.to_string())?
            .filter_component_access(
                name,
                &self.registered.component.class_name,
                ComponentKind::Provider,
                calling_uid,
                user_id,
            )
            .map_err(|error| error.to_string())?)
    }
}

impl PackageSnapshotAuthority {
    /// Original PMS four-prefix shortcut followed by its one protected set.
    /// Native manifest storage already belongs to this same authority; this
    /// query neither copies that set nor substitutes an empty unavailable owner.
    pub(crate) fn is_protected_broadcast_utf16(&self, action: Option<&[u16]>)
        -> Result<bool, String> {
        if let Some(action) = action {
            // These original four constants are ASCII. Compare raw code units:
            // even an isolated surrogate after a matching prefix stays true.
            if PROTECTED_BROADCAST_PREFIXES.iter().any(|prefix| {
                action.get(..prefix.len()).map_or(false, |head|
                    head.iter().copied().eq(prefix.encode_utf16()))
            }) { return Ok(true); }
        }
        let snapshot = self.snapshot.read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        // The initialized original set has no null declaration, including
        // before any manifests have been added; keep this lookup under its lock.
        let Some(action) = action else { return Ok(false); };
        let manifests = snapshot.manifests.as_ref().ok_or_else(||
            "Package manifest authority is not complete for protected broadcasts".to_owned())?;
        let protected = manifests.packages().any(|(_, manifest)|
            manifest.protected_broadcasts.iter().any(|declared|
                declared.encode_utf16().eq(action.iter().copied())));
        Ok(protected)
    }

    pub(crate) fn query_app_provider_info<'a>(
        snapshot: &'a super::PackageSnapshot,
        authority: Option<&str>,
        component: Option<(&str, &str)>,
        flags: u32,
        user: u32,
    ) -> Result<Option<AppProviderInfoLookup<'a>>, String> {
        if !snapshot.user_states.contains_user(user) {
            return Ok(None);
        }
        let registry = ActivityManagerPackageConsumer::provider_registry(snapshot)?;
        let index = match (authority, component) {
            (Some(authority), None) => registry.authorities.get(authority).copied(),
            // ComponentResolver's authority ArrayMap has no null key: null lookup is absent,
            // but Computer still performs its original cross-user check after this query.
            (None, None) => None,
            (None, Some((package, class))) => registry
                .query_components
                .iter()
                .map(|(_, _, index)| *index)
                .find(|index| {
                    let provider = &registry.variants[*index];
                    provider.package_name == package && provider.component.class_name == class
                }),
            _ => return Err("Provider query needs exactly one selector".to_owned()),
        };
        let Some(index) = index else { return Ok(None); };
        let Some(metadata) = provider_metadata(snapshot, &registry.variants[index], user, flags)?
            else { return Ok(None); };
        Ok(Some(AppProviderInfoLookup { snapshot, metadata, flags, user }))
    }

    /// Original ComponentResolver/Computer metadata-only ordered provider query.
    /// The Binder facade has already selected this same Computer and user/flags.
    /// No provider process launch or Native APP path materialization occurs here.
    pub(crate) fn query_app_content_providers(snapshot: &super::PackageSnapshot,
        process_name: Option<&str>, uid: i32, flags: u32, user: u32, caller: i32,
        metadata_key: Option<&str>)
        -> Result<Vec<AppProviderInfo>, String> {
        if !snapshot.user_states.contains_user(user) { return Ok(Vec::new()); }
        let registry = ActivityManagerPackageConsumer::provider_registry(snapshot)?;
        let mut result = Vec::new();
        for (_, _, index) in &registry.query_components {
            let registered = &registry.variants[*index];
            if registered.registered_authority.is_none()
                || process_name.map_or(false, |name| name != registered.component.process_name.as_ref())
                || metadata_key.map_or(false, |key| !registered.component.meta_data.contains_key(key)) {
                continue;
            }
            if process_name.is_some() {
                let setting = snapshot.settings.package(&registered.package_name)
                    .ok_or_else(|| format!("provider package {:?} has no Package setting", registered.package_name))?;
                if uid % PER_USER_RANGE as i32 != (setting.app_id() % PER_USER_RANGE) as i32 { continue; }
            }
            let Some(metadata) = provider_metadata(snapshot, registered, user, flags)? else { continue; };
            let init_order = metadata.provider.init_order;
            let lookup = AppProviderInfoLookup { snapshot, metadata, flags, user };
            if let Some(info) = lookup.finish(caller)? { result.push((init_order, info)); }
        }
        // Java Collections.sort is stable: retain ComponentResolver's original
        // reverse ArrayMap order when providers have the same initOrder.
        result.sort_by_cached_key(|(init_order, _)| std::cmp::Reverse(*init_order));
        Ok(result.into_iter().map(|(_, info)| info).collect())
    }

    pub(crate) fn default_permission_provider_package(
        &self,
        authority: &str,
        user: u32,
        caller: i32,
    ) -> binder::Result<Option<String>> {
        let error = |message: &str| {
            binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE, Some(message))
        };
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| error("Package snapshot read lock poisoned"))?;
        let registry = ActivityManagerPackageConsumer::provider_registry(&snapshot)
            .map_err(|message| error(&message))?;
        let Some(index) = registry.authorities.get(authority).copied() else { return Ok(None); };
        // resolveContentProvider uses updateFlagsForComponent, not updateFlagsForResolve:
        // safe mode does not add MATCH_SYSTEM_ONLY to this lookup.
        let flags =
            MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE | MATCH_UNINSTALLED_PACKAGES;
        let Some(metadata) = provider_metadata(&snapshot, &registry.variants[index], user, flags)
            .map_err(|message| error(&message))? else { return Ok(None); };
        if user != caller as u32 / PER_USER_RANGE {
            // ComputerEngine checks URI authority grants on the raw ProviderInfo BEFORE
            // enabled/visibility filtering and even for SYSTEM_UID. The real URI-grants
            // owner is not integrated yet; this branch remains unfinished, never a null
            // provider or fabricated empty grant table. Its future call must release the
            // live Package lock and retain an immutable view before entering another owner.
            return Err(error(
                "Cross-user provider metadata requires the real UriGrantsManager authority",
            ));
        }
        if !metadata
            .matches(&snapshot, flags, caller, user)
            .map_err(|message| error(&message))?
        {
            return Ok(None);
        }
        Ok(Some(metadata.registered.package_name.clone()))
    }

    pub(crate) fn system_provider_metadata(
        &self,
        authority: &str,
        flags: u32,
    ) -> Result<Option<SystemContentProviderMetadata>, String> {
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        if !snapshot.user_states.contains_user(SYSTEM_USER_ID) { return Ok(None); }
        let registry = ActivityManagerPackageConsumer::provider_registry(&snapshot)?;
        let Some(index) = registry.authorities.get(authority).copied() else { return Ok(None); };
        let Some(metadata) = provider_metadata(&snapshot, &registry.variants[index], 0, flags)?
            else { return Ok(None); };
        // The original Storage call explicitly supplies SYSTEM_UID and USER_SYSTEM. There
        // is no cross-user grants check, instant caller or direct-boot flags inference here.
        if !metadata.matches(&snapshot, flags, SYSTEM_UID as i32, 0)? {
            return Ok(None);
        }
        Ok(Some(SystemContentProviderMetadata {
            package_generation: snapshot.generation,
            package_name: metadata.registered.package_name.clone(),
            uid: metadata.uid,
            application_process_name: metadata.manifest.process_name.clone(),
        }))
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ProviderRegistry {
    variants: Vec<RegisteredProvider>,
    authorities: BTreeMap<String, usize>,
    query_components: Vec<(i32, usize, usize)>,
    query_keys: BTreeSet<(String, String)>,
    next_insertion_order: usize,
}

impl ProviderRegistry {
    pub(crate) fn from_snapshot(snapshot: &super::PackageSnapshot) -> Result<Self, String> {
        let manifests = snapshot.manifests.as_ref().ok_or_else(|| {
            "Package manifest authority is not complete for provider registration".to_owned()
        })?;
        let order = snapshot
            .permission_boot_scan_order
            .as_ref()
            .ok_or_else(|| {
                "Package scan order is not complete for provider registration".to_owned()
            })?;
        let mut registry = Self {
            variants: Vec::new(),
            authorities: BTreeMap::new(),
            query_components: Vec::new(),
            query_keys: BTreeSet::new(),
            next_insertion_order: 0,
        };
        for name in order {
            snapshot
                .settings
                .package(name)
                .ok_or_else(|| format!("Package scan order references missing setting {name:?}"))?;
            let manifest = manifests.package(name).ok_or_else(|| {
                format!("Package scan order references missing manifest {name:?}")
            })?;
            registry.register_package(manifest)?;
        }
        Ok(registry)
    }

    pub(crate) fn register_package(&mut self, manifest: &PackageManifest) -> Result<(), String> {
        for component in manifest
            .components
            .iter()
            .filter(|c| c.kind == ComponentKind::Provider)
        {
            self.register_component(&manifest.package_name, component)?;
        }
        self.finish_query_order();
        Ok(())
    }

    /// removeAllComponentsLocked removes authority entries only when they refer to the
    /// original ParsedProvider object. In particular it does not promote an earlier loser
    /// of first-wins registration, or erase aliases owned by a syncable provider's clone.
    pub(crate) fn remove_package(&mut self, package_name: &str) {
        let mut removed = vec![false; self.variants.len()];
        for &(_, _, index) in &self.query_components {
            removed[index] = self.variants[index].package_name == package_name;
        }
        self.authorities.retain(|_, index| !removed[*index]);
        self.query_components
            .retain(|(_, _, index)| !removed[*index]);
        self.query_keys
            .retain(|(package, _)| package != package_name);
        // Vec indices are an internal representation, not retained provider identities.
        // Reclaim rows no longer reachable from either original ComponentResolver map.
        let mut indices = vec![None; self.variants.len()];
        for index in self.authorities
            .values()
            .copied()
            .chain(self.query_components.iter().map(|(_, _, index)| *index))
        {
            // Mark live entries first, then assign their dense index in declaration order.
            indices[index] = Some(0);
        }
        let mut variants = Vec::with_capacity(indices.iter().filter(|index| index.is_some()).count());
        for (provider, index) in self.variants.drain(..).zip(&mut indices) {
            if let Some(index) = index {
                *index = variants.len();
                variants.push(provider);
            }
        }
        self.variants = variants;
        for index in self.authorities.values_mut() {
            *index = indices[*index].expect("live authority must have a provider index");
        }
        for (_, _, index) in &mut self.query_components {
            *index = indices[*index].expect("live component must have a provider index");
        }
    }

    fn register_component(
        &mut self,
        package_name: &str,
        component: &ManifestComponent,
    ) -> Result<(), String> {
        let provider = component.provider.as_ref().ok_or_else(|| {
            format!(
                "provider {:?}/{} has no parsed provider declaration",
                package_name, component.class_name
            )
        })?;
        let original = self.variants.len();
        self.variants.push(RegisteredProvider {
            package_name: package_name.to_owned(),
            component: RegisteredProviderComponent::new(component, provider),
            registered_authority: None,
            syncable: provider.syncable,
        });
        let key = (package_name.to_owned(), component.class_name.clone());
        if self.query_keys.insert(key) {
            self.query_components.push((
                component_name_java_hash(package_name, &component.class_name),
                self.next_insertion_order,
                original,
            ));
            self.next_insertion_order += 1;
        }

        let mut current = original;
        for (index, authority) in provider.authority_segments.iter().enumerate() {
            if index == 1 && provider.syncable {
                let mut clone = self.variants[current].clone();
                clone.syncable = false;
                current = self.variants.len();
                self.variants.push(clone);
            }
            if self.authorities.contains_key(authority) {
                continue;
            }
            self.authorities.insert(authority.clone(), current);
            let effective = &mut self.variants[current].registered_authority;
            if let Some(existing) = effective {
                existing.push(';');
                existing.push_str(authority);
            } else {
                *effective = Some(authority.clone());
            }
        }
        Ok(())
    }

    fn finish_query_order(&mut self) {
        // The insertion ordinal makes the combined ordering key unique.
        self.query_components
            .sort_unstable_by_key(|(hash, insertion, _)| (*hash, *insertion));
        self.query_components.reverse();
    }
}

const PROTECTED_BROADCAST_PREFIXES: [&str; 4] = [
    "android.net.netmon.lingerExpired",
    "com.android.server.sip.SipWakeupTimer",
    "com.android.internal.telephony.data-reconnect",
    "android.net.netmon.launchCaptivePortalApp",
];

/// PermissionManager's narrow `getGidsForUid` projection used by ProcessList construction.
pub trait ActivityManagerPermissionGidSource: Send + Sync + 'static {
    /// Returns global and granted-permission supplementary GIDs for this full Android UID.
    fn permission_gids_for_uid(&self, uid: u32) -> Result<Vec<u32>, String>;

    /// Returns GIDs contributed by one permission for the requested Android user.
    fn permission_gids(&self, permission: &str, user_id: u32) -> Result<Vec<u32>, String>;
}

/// Package-side failures at the retained persistent ApplicationInfo start edge.
/// Only a Permission producer failure matches ProcessList's original caught
/// `getPackageGids` RuntimeException; Native image and snapshot invariants do not.
#[derive(Debug)]
pub enum PersistentProcessStartError {
    /// Native image absence, selected ABI failure, or invalid retained Package facts.
    NativeArtifactOrInvariant(String),
    /// An actual Permission GID source call failed inside ProcessList's try boundary.
    PermissionGidsProducer(String),
}

impl fmt::Display for PersistentProcessStartError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NativeArtifactOrInvariant(message)
            | Self::PermissionGidsProducer(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for PersistentProcessStartError {}

#[derive(Clone)]
struct ComponentLaunchArtifact {
    runtime_path: String,
    target_instruction_set: PackageProcessInstructionSet,
}

#[derive(Clone)]
struct ComponentServiceCode {
    runtime_path: String,
    target_instruction_set: PackageProcessInstructionSet,
    native_image: Option<ResolvedServiceNativeImage>,
}

struct OwnedResolvedComponent {
    computer: Arc<super::computer::Computer>,
    service_package: Option<ResolvedServicePackage>,
    application_info_flags: ProcessApplicationInfoFlags,
    application_code_path: Option<String>,
    application_label_fields: native_framework::native_application_info_client::ApplicationLabelFields,
    component: ResolvedComponent,
    package_generation: u64,
    long_version_code: i64,
    intent_filters: std::sync::Arc<[native_framework::native_intent::IntentFilter]>,
    persistent: bool,
    instant_app: bool,
    debuggable: bool,
    profileable_from_shell: bool,
    system_app: bool,
    gwp_asan_mode: i32,
    memtag_mode: i32,
    allows_native_heap_pointer_tagging: bool,
    // A queryIntentReceivers candidate is only ResolveInfo/ApplicationInfo metadata. This is
    // populated for the existing Service launch projection, never for a receiver query.
    service_code: Option<ComponentServiceCode>,
    native_heap_zero_initialized: i32,
    denied_permissions: Vec<String>,
    se_info: String,
    attribution_tags: Vec<String>,
}

fn native_application_artifact_from_snapshot<'a>(
    snapshot: &'a super::PackageSnapshot,
    package_name: &str,
    abi_environment: &PackageAbiEnvironment,
) -> Result<
    (
        &'a super::NativeApplicationArtifact,
        PackageProcessInstructionSet,
    ),
    String,
> {
    let artifacts = snapshot
        .native_application_artifacts
        .as_ref()
        .ok_or_else(|| {
            "Package Native application artifact inventory is not attached".to_owned()
        })?;
    let artifact = artifacts.get(package_name).ok_or_else(|| {
        format!(
            "Package {package_name:?} has no build/install-produced Native application artifact"
        )
    })?;
    super::validate_native_application_artifact(snapshot, abi_environment, artifact)?;
    let setting = snapshot.settings.package(package_name).ok_or_else(|| {
        format!("Native application artifact package {package_name:?} has no setting")
    })?;
    let selected = abi_environment
        .process_instruction_set(setting.primary_cpu_abi())
        .map_err(|error| {
            format!(
            "Native application artifact package {package_name:?} has invalid selected ABI: {error}"
        )
        })?;
    Ok((artifact, selected))
}

fn process_gids_excluding_from_source(
    source: &dyn ActivityManagerPermissionGidSource,
    uid: u32,
    denied_permissions: &[String],
) -> Result<Vec<u32>, String> {
    process_gids_excluding_from_source_classified(source, uid, denied_permissions)
        .map_err(|error| error.to_string())
}

fn process_gids_excluding_from_source_classified(
    source: &dyn ActivityManagerPermissionGidSource,
    uid: u32,
    denied_permissions: &[String],
) -> Result<Vec<u32>, PersistentProcessStartError> {
    use PersistentProcessStartError::{NativeArtifactOrInvariant, PermissionGidsProducer};
    let mut gids = source.permission_gids_for_uid(uid).map_err(PermissionGidsProducer)?;
    let user_id = uid / PER_USER_RANGE;
    for permission in denied_permissions {
        for denied_gid in source.permission_gids(permission, user_id)
            .map_err(PermissionGidsProducer)? {
            if let Some(index) = gids.iter().position(|gid| *gid == denied_gid) {
                gids.remove(index);
            }
        }
    }
    let app_id = uid % PER_USER_RANGE;
    if (FIRST_APPLICATION_UID..=LAST_APPLICATION_UID).contains(&app_id) {
        gids.push(app_id - FIRST_APPLICATION_UID + FIRST_SHARED_APPLICATION_GID);
        gids.push(
            user_id
                .checked_mul(PER_USER_RANGE)
                .and_then(|base| base.checked_add(app_id - FIRST_APPLICATION_UID + FIRST_CACHE_GID))
                .ok_or_else(|| NativeArtifactOrInvariant(
                    format!("cache GID overflow for Android UID {uid}")))?,
        );
    } else if app_id <= FIRST_APPLICATION_UID {
        gids.push(app_id);
    }
    gids.push(
        user_id
            .checked_mul(PER_USER_RANGE)
            .and_then(|base| base.checked_add(SHARED_USER_GID))
            .ok_or_else(|| NativeArtifactOrInvariant(
                format!("user GID overflow for Android UID {uid}")))?,
    );
    Ok(gids)
}

fn process_start_spec_for_component(
    component: &OwnedResolvedComponent,
    user_id: u32,
    artifact: &ComponentLaunchArtifact,
    permission_gids: &dyn ActivityManagerPermissionGidSource,
) -> Result<ProcessStartSpec, String> {
    let gids = process_gids_excluding_from_source(
        permission_gids,
        component.component.uid,
        &component.denied_permissions,
    )?;
    Ok(ProcessStartSpec {
        key: ProcessKey::new(
            component.component.process_name.clone(),
            component.component.uid,
        ),
        application_info_flags: component.application_info_flags,
        application_code_path: component.application_code_path.clone(),
            application_label_fields: component.application_label_fields.clone(),
        start_uid: component.component.uid,
        package_uid: component.component.uid,
        package_name: component.component.package_name.clone(),
        memory_safety_package_name: component.component.package_name.clone(),
        memory_safety_uid: component.component.uid,
        runtime_path: artifact.runtime_path.clone(),
        user_id,
        target_sdk_version: component.component.target_sdk_version,
        long_version_code: Some(component.long_version_code),
        disabled_compat_changes: Vec::new(),
        gids,
        se_info: component.se_info.clone(),
        // Storage and PlatformCompat fill their fields at ProcessList's real start boundary.
        mount_external: 0,
        debuggable: component.debuggable,
        profileable_from_shell: component.profileable_from_shell,
        system_app: component.system_app,
        gwp_asan_mode: component.gwp_asan_mode,
        memtag_mode: component.memtag_mode,
        allows_native_heap_pointer_tagging: component.allows_native_heap_pointer_tagging,
        target_instruction_set: artifact.target_instruction_set.clone(),
        native_heap_zero_initialized: component.native_heap_zero_initialized,
        native_memory_safety_flags: 0,
        denied_permissions: component.denied_permissions.clone(),
        persistent: component.persistent,
        isolated: false,
        sdk_sandbox: false,
    })
}

struct PackageReceiverLaunchSource {
    component: OwnedResolvedComponent,
    user_id: u32,
    permission_gids: Arc<dyn ActivityManagerPermissionGidSource>,
    abi_environment: Arc<PackageAbiEnvironment>,
}

impl fmt::Debug for PackageReceiverLaunchSource {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PackageReceiverLaunchSource")
            .field("package", &self.component.component.package_name)
            .field("component", &self.component.component.class_name)
            .field("user_id", &self.user_id)
            .field("generation", &self.component.computer.state.generation)
            .finish()
    }
}

impl BroadcastReceiverLaunchSource for PackageReceiverLaunchSource {
    fn process_start_spec(&self) -> Result<ProcessStartSpec, String> {
        let (artifact, target_instruction_set) = native_application_artifact_from_snapshot(
            &self.component.computer.state,
            &self.component.component.package_name,
            self.abi_environment.as_ref(),
        )?;
        let selected = ComponentLaunchArtifact {
            runtime_path: artifact.runtime_executable_path().to_owned(),
            target_instruction_set,
        };
        process_start_spec_for_component(
            &self.component,
            self.user_id,
            &selected,
            self.permission_gids.as_ref(),
        )
    }
}

fn application_classes(manifest: &PackageManifest) -> ResolvedApplicationClasses {
    ResolvedApplicationClasses {
        class_name: manifest.application_class_name.clone(),
        by_process: manifest
            .processes
            .iter()
            .filter_map(|(name, process)| {
                process
                    .application_class_name
                    .as_ref()
                    .map(|class| (name.clone(), class.clone()))
            })
            .collect(),
        component_factory: manifest.app_component_factory.clone(),
    }
}

pub(super) fn loaded_package_facts(
    package_name: &str,
    manifest: &PackageManifest,
    shared_uid: bool,
    volume_uuid: Option<&str>,
    user_id: u32,
) -> Result<PackageLoadedPackageFacts, String> {
    let base_code_path = manifest
        .base_apk_path
        .to_str()
        .filter(|path| !path.is_empty())
        .ok_or_else(|| format!("package {package_name:?} has a non-UTF8 or empty base code path"))?
        .to_owned();
    let split_code_paths = manifest
        .split_code_paths
        .iter()
        .map(|(name, path)| {
            path.to_str()
                .filter(|path| !path.is_empty())
                .map(|path| (name.clone(), path.to_owned()))
                .ok_or_else(|| {
                    format!(
                        "package {package_name:?} split {name:?} has a non-UTF8 or empty code path"
                    )
                })
        })
        .collect::<Result<BTreeMap<_, _>, _>>()?;
    let environment =
        native_framework::AndroidUserStorageEnvironment::from_process_environment()?;
    let path_string = |path: std::path::PathBuf| -> Result<String, String> {
        path.into_os_string()
            .into_string()
            .map_err(|_| "ApplicationInfo data path is not UTF-8".into())
    };
    // ApplicationInfo.initForUser does not inspect user-key state, directory existence, or
    // Package's asynchronous installd work. The system LoadedApk separately retains null paths.
    let (data_dir, credential_protected_data_dir, device_protected_data_dir) =
        if package_name == "android" {
            (
                path_string(environment.data_system_directory())?,
                None,
                None,
            )
        } else {
            let ce = path_string(environment.data_user_ce_package_directory(
                volume_uuid,
                user_id,
                package_name,
            )?)?;
            let de = path_string(environment.data_user_de_package_directory(
                volume_uuid,
                user_id,
                package_name,
            )?)?;
            let data = if manifest.default_to_device_protected_storage {
                de.clone()
            } else {
                ce.clone()
            };
            (data, Some(ce), Some(de))
        };
    Ok(PackageLoadedPackageFacts {
        shared_uid,
        base_code_path,
        split_code_paths,
        data_dir,
        credential_protected_data_dir,
        device_protected_data_dir,
        default_to_device_protected_storage: manifest.default_to_device_protected_storage,
    })
}

/// Package's concrete local-service projection for D03 component consumers.
#[derive(Clone)]
pub struct ActivityManagerPackageConsumer {
    package: PackageSnapshotAuthority,
    metadata_sources: super::package_binder::MetadataSources,
    package_handler: super::PackageInstallHandlerExecutor,
    permission_queries: Arc<dyn crate::native_permission_client::PackageInfoPermissionSource>,
    users: Arc<UserControllerAuthority>,
    permission_gids: Arc<dyn ActivityManagerPermissionGidSource>,
    abi_environment: Arc<PackageAbiEnvironment>,
    device_provisioning_package: Arc<str>,
    system_content_provider_batch_taken: Arc<AtomicBool>,
}

impl ActivityManagerPackageConsumer {
    fn native_library_namespace_info(&self,snapshot:&super::PackageSnapshot,
        manifest:&PackageManifest,setting:&crate::native_package_state::settings::PackageSettingRecord,user_id:u32)
        ->Result<NativeLibraryNamespaceInfo,String>{
        let paths=crate::native_package_state::abi::application_native_library_paths(setting,manifest,&self.abi_environment)
            .map_err(|error|error.to_string())?;
        let registry=snapshot.shared_libraries.as_ref()
            .ok_or("Package shared-library authority is unavailable")?;
        let native_shared_libraries=registry.native_library_names_for_manifest(manifest)
            .map_err(|error|error.to_string())?;
        let text=|path:&std::path::Path|path.to_str().map(str::to_owned)
            .ok_or_else(||"ApplicationInfo native-library path is not UTF-8".to_owned());
        let mut library_search_paths=vec![text(paths.primary_dir())?];
        // These are actual packaged native-library locations, not DEX/class resolution.
        if let Some(abi)=setting.primary_cpu_abi(){
            library_search_paths.push(format!("{}!/lib/{abi}",text(&manifest.base_apk_path)?));
            for (_, path) in manifest.split_code_paths_in_java_order() {
                library_search_paths.push(format!("{}!/lib/{abi}", text(path)?));
            }
        }
        Ok(NativeLibraryNamespaceInfo {
            target_sdk:manifest.target_sdk_version,
            system_app:setting.is_system(),updated_system_app:setting.is_updated_system_app(),
            vendor:setting.is_vendor(),product:setting.is_product(),library_search_paths,
            data_dir:loaded_package_facts(&manifest.package_name,manifest,setting.has_shared_user(),setting.volume_uuid(),user_id)?.data_dir,
            native_shared_libraries,
        })
    }

    // ComputerEngine.updateFlagsForComponent: an explicit aware/unaware choice is never
    // widened. AUTO/no opinion is resolved here through the SAME User owner already attached
    // to PMS metadata queries, not through AMS's earlier UserController state transition.
    fn component_query_flags(&self, flags: u32, user_id: u32) -> Result<u32, String> {
        component_query_flags(&self.metadata_sources, flags, user_id)
    }

    /// Connects the Package snapshot to AMS running-user and Permission GID authorities.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        package: PackageSnapshotAuthority,
        metadata_sources: super::package_binder::MetadataSources,
        package_handler: super::PackageInstallHandlerExecutor,
        permission_queries: Arc<dyn crate::native_permission_client::PackageInfoPermissionSource>,
        users: Arc<UserControllerAuthority>,
        permission_gids: Arc<dyn ActivityManagerPermissionGidSource>,
        abi_environment: Arc<PackageAbiEnvironment>,
        device_provisioning_package: Arc<str>,
    ) -> Self {
        Self {
            package,
            metadata_sources,
            package_handler,
            permission_queries,
            users,
            permission_gids,
            abi_environment,
            device_provisioning_package,
            system_content_provider_batch_taken: Arc::new(AtomicBool::new(false)),
        }
    }

    /// PMS.setPackageStoppedState(snapshotComputer(), package, false, user) reached by
    /// AMS.addAppLocked before it updates the persistent-app flags. The caller's Binder
    /// identity is read here, not precomputed by AMS; the nullable AppHibernation LocalService
    /// is looked up only when PackageHandler executes its posted Runnable.
    pub fn set_package_stopped_state_for_ams(
        &self,
        package_name: &str,
        stopped: bool,
        user_id: i32,
    ) -> Result<(), PackageStoppedStateError> {
        set_package_stopped_state(&self.package, &self.metadata_sources,
            &self.package_handler, package_name, stopped, user_id)
    }

    /// `IPackageManager.getPersistentApplications` for AMS's original systemReady call.
    /// The one Computer snapshot fixes both the returned ApplicationInfo values and the
    /// `mPackages.valueAt()` order; this query deliberately does not resolve launch resources.
    pub fn get_persistent_applications(
        &self,
        flags: u32,
        calling_uid: i32,
    ) -> Result<Vec<PersistentApplicationInfo>, String> {
        let snapshot = Arc::new(
            self.package
                .snapshot
                .read()
                .map_err(|_| {
                    "Package snapshot read lock poisoned for persistent applications".to_owned()
                })?
                .clone(),
        );
        if snapshot.generation == 0 {
            return Err("persistent applications require a published Package snapshot".to_owned());
        }
        let caller = snapshot
            .visibility()
            .map_err(|error| error.to_string())?
            .caller(calling_uid)
            .map_err(|error| error.to_string())?;
        // IPackageManagerBase returns an empty ParceledListSlice for an instant-app caller.
        if caller.is_instant_app() {
            return Ok(Vec::new());
        }
        let user_id = caller.user_id();
        let default_user = crate::native_package_state::user_state::PackageUserStateRegistry::default();
        let user = snapshot
            .user_states
            .registry(user_id)
            .unwrap_or(&default_user);
        let manifests = snapshot.manifests.as_ref().ok_or_else(|| {
            "Package manifests are unavailable for persistent applications".to_owned()
        })?;
        let scan_order = snapshot
            .permission_boot_scan_order
            .as_ref()
            .ok_or_else(|| {
                "Package boot scan order is unavailable for persistent applications".to_owned()
            })?;
        // `mPackages` is a separate ArrayMap from Settings: reconstruct its hash order using
        // its own scan insertion order, retaining collision order instead of name-sorting.
        let mut seen = std::collections::HashSet::with_capacity(scan_order.len());
        let mut names = Vec::with_capacity(scan_order.len());
        for name in scan_order {
            if snapshot.packages.package(name).is_some() && seen.insert(name.as_str()) {
                names.push((java_string_hash(name), name.as_str()));
            }
        }
        if snapshot
            .packages
            .packages()
            .any(|(name, _)| !seen.contains(name))
        {
            return Err("Package mPackages contains a row absent from its scan order".to_owned());
        }
        native_framework::native_arrays::stable_sort_by(&mut names,
            |left, right| left.0.cmp(&right.0));
        let safe_mode = {
            #[cfg(target_os = "android")]
            {
                self.package.safe_mode.load(Ordering::Acquire)
            }
            #[cfg(not(target_os = "android"))]
            {
                false
            }
        };
        let mut result = Vec::new();
        for (_, name) in names {
            let manifest = manifests
                .package(name)
                .ok_or_else(|| format!("active Package {name:?} has no reconciled manifest"))?;
            let setting = snapshot
                .settings
                .package(name)
                .ok_or_else(|| format!("active Package {name:?} has no setting"))?;
            let matches_unaware =
                flags & MATCH_DIRECT_BOOT_UNAWARE != 0 && !manifest.direct_boot_aware;
            let matches_aware = flags & MATCH_DIRECT_BOOT_AWARE != 0 && manifest.direct_boot_aware;
            if !manifest.persistent
                || safe_mode && !setting.is_system()
                || !(matches_unaware || matches_aware)
            {
                continue;
            }
            let state = user.state(name);
            if flags & MATCH_HIDDEN_UNTIL_INSTALLED_COMPONENTS == 0
                && !state.installed
                && snapshot.visibility_state.is_hidden_until_installed(name)
            {
                continue;
            }
            let available = flags & MATCH_ANY_USER != 0
                || state.installed
                    && (!user.is_hidden(name) || flags & MATCH_UNINSTALLED_PACKAGES != 0);
            if !available
                && (!setting.is_system()
                    || flags & (MATCH_KNOWN_PACKAGES | MATCH_HIDDEN_UNTIL_INSTALLED_COMPONENTS)
                        == 0)
            {
                continue;
            }
            if flags & MATCH_SYSTEM_ONLY != 0 && !setting.is_system() {
                continue;
            }
            let uid = user_id
                .checked_mul(PER_USER_RANGE)
                .and_then(|base| base.checked_add(setting.app_id() % PER_USER_RANGE))
                .ok_or_else(|| format!("Android UID overflow for persistent Package {name:?}"))?;
            result.push(PersistentApplicationInfo {
                application_code_path: Some(setting.code_path().to_owned()),
                application_label_fields: application_label_fields(&snapshot, name, user_id)?,
                package_name: name.to_owned(),
                process_name: manifest.process_name.clone(),
                uid,
                application_info_flags: application_info_flags(
                    &snapshot,
                    setting,
                    user,
                    &manifest.package_name,
                ),
                target_sdk_version: manifest.target_sdk_version,
                long_version_code: manifest.version_code,
                package_generation: snapshot.generation,
                snapshot: Arc::clone(&snapshot),
            });
        }
        Ok(result)
    }

    /// `PackageManagerInternal.getProcessesForUid` at ProcessRecord construction time.
    /// Unlike the already-materialized ApplicationInfo list, this reads Package's then-current
    /// Computer state. Shared UIDs use the one SharedUserSetting process namespace, not the
    /// currently iterated persistent package's private manifest row.
    pub fn get_persistent_process_info(
        &self,
        uid: u32,
        process_name: &str,
    ) -> Result<Option<PersistentProcessInfo>, String> {
        let snapshot = self
            .package
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned for process info".to_owned())?;
        let app_id = uid % PER_USER_RANGE;
        let shared_user = snapshot.settings.shared_user_name(app_id);
        if let Some(name) = shared_user {
            let record = snapshot
                .settings
                .shared_user(name)
                .ok_or_else(|| format!("shared UID {app_id} lost Package setting {name:?}"))?;
            if record.app_id() != app_id {
                return Err(format!(
                    "shared UID {app_id} has mismatched Package setting {name:?}"
                ));
            }
        }
        let manifests = snapshot
            .manifests
            .as_ref()
            .ok_or_else(|| "Package manifests are unavailable for process info".to_owned())?;
        let mut denied = BTreeSet::new();
        let mut modes: Option<[i32; 3]> = None;
        let mut ordinary_members = 0;
        for name in snapshot.settings.package_names_in_persisted_order()? {
            let setting = snapshot
                .settings
                .package(&name)
                .ok_or_else(|| format!("Package settings lost persisted member {name:?}"))?;
            if setting.app_id() != app_id || snapshot.packages.package(&name).is_none() {
                continue;
            }
            if setting.has_shared_user() != shared_user.is_some() {
                return Err(format!(
                    "Package {name:?} has inconsistent shared UID {app_id}"
                ));
            }
            if shared_user.is_none() {
                ordinary_members += 1;
                if ordinary_members > 1 {
                    return Err(format!(
                        "multiple ordinary Package settings use appId {app_id}"
                    ));
                }
            }
            let manifest = manifests.package(&name).ok_or_else(|| {
                format!("active Package {name:?} has no manifest for process info")
            })?;
            let Some(process) = manifest.processes.get(process_name) else { continue; };
            let current = [
                process.gwp_asan_mode,
                process.memtag_mode,
                process.native_heap_zero_initialized,
            ];
            if let Some(previous) = modes {
                // SharedUserSetting updates process fields by its WatchedArraySet membership
                // order (object-identity hash). If members disagree, Package must retain that
                // exact ordering before it can select a winner; never guess from a name sort.
                if previous != current {
                    return Err(format!("shared UID {app_id} process {process_name:?} has order-sensitive process policy"));
                }
            } else {
                modes = Some(current);
            }
            denied.extend(process.denied_permissions.iter().cloned());
        }
        let Some([gwp_asan_mode, memtag_mode, native_heap_zero_initialized]) = modes else {
            return Ok(None);
        };
        let mut denied_permissions = denied.into_iter().collect::<Vec<_>>();
        denied_permissions.sort_unstable_by_key(|name| java_string_hash(name));
        if denied_permissions
            .windows(2)
            .any(|pair| java_string_hash(&pair[0]) == java_string_hash(&pair[1]))
        {
            return Err(format!("process {process_name:?} has denied-permission hash collision requiring original ArraySet insertion order"));
        }
        Ok(Some(PersistentProcessInfo {
            name: process_name.to_owned(),
            denied_permissions,
            gwp_asan_mode,
            memtag_mode,
            native_heap_zero_initialized,
        }))
    }

    /// Builds only one selected persistent application's ProcessList launch carrier, after AMS
    /// reaches that row's `addAppLocked` start edge. Permission GIDs and the Native image are
    /// intentionally resolved here rather than by the preceding Package list query.
    pub fn persistent_process_start_spec(
        &self,
        info: &PersistentApplicationInfo,
        process_info: Option<&PersistentProcessInfo>,
    ) -> Result<ProcessStartSpec, PersistentProcessStartError> {
        use PersistentProcessStartError::NativeArtifactOrInvariant;
        if let Some(process) = process_info {
            if process.name.as_str() != info.process_name.as_str() {
                return Err(NativeArtifactOrInvariant(
                    "persistent ProcessInfo does not match retained ApplicationInfo process"
                        .to_owned(),
                ));
            }
        }
        let snapshot = info.snapshot.as_ref();
        let name = &info.package_name;
        let setting = snapshot
            .settings
            .package(name)
            .ok_or_else(|| NativeArtifactOrInvariant(
                format!("persistent Package {name:?} lost its query setting")))?;
        let package = snapshot
            .packages
            .package(name)
            .ok_or_else(|| NativeArtifactOrInvariant(
                format!("persistent Package {name:?} lost its query runtime row")))?;
        let manifest = snapshot
            .manifests
            .as_ref()
            .and_then(|manifests| manifests.package(name))
            .ok_or_else(|| NativeArtifactOrInvariant(
                format!("persistent Package {name:?} lost its query manifest")))?;
        let user_id = info.uid / PER_USER_RANGE;
        let default_user = crate::native_package_state::user_state::PackageUserStateRegistry::default();
        let user = snapshot
            .user_states
            .registry(user_id)
            .unwrap_or(&default_user);
        let state = user.state(name);
        let process_value = |value: fn(&PersistentProcessInfo) -> i32, fallback: i32| {
            process_info
                .map(value)
                .filter(|value| *value != -1)
                .unwrap_or(fallback)
        };
        let (artifact, target_instruction_set) =
            self.native_application_artifact(snapshot, name)
                .map_err(NativeArtifactOrInvariant)?;
        let facts = PackageProcessStartFacts {
            application_code_path: Some(setting.code_path().to_owned()),
            application_label_fields: info.application_label_fields.clone(),
            package_name: name.clone(),
            process_name: info.process_name.clone(),
            application_info_flags: info.application_info_flags,
            uid: info.uid,
            user_id,
            runtime_path: artifact.runtime_executable_path().to_owned(),
            target_sdk_version: info.target_sdk_version,
            long_version_code: info.long_version_code,
            persistent: info.application_info_flags.public
                & (APPLICATION_FLAG_SYSTEM | APPLICATION_FLAG_PERSISTENT)
                == (APPLICATION_FLAG_SYSTEM | APPLICATION_FLAG_PERSISTENT),
            debuggable: manifest.debuggable,
            profileable_from_shell: manifest.profileable_from_shell,
            system_app: setting.is_system(),
            gwp_asan_mode: process_value(|process| process.gwp_asan_mode, manifest.gwp_asan_mode),
            memtag_mode: effective_memtag_mode(
                process_info.map(|process| process.memtag_mode),
                manifest.memtag_mode,
            ),
            allows_native_heap_pointer_tagging: allows_native_heap_pointer_tagging(
                setting.private_flags(),
            ),
            target_instruction_set,
            native_heap_zero_initialized: process_value(
                |process| process.native_heap_zero_initialized,
                manifest.native_heap_zero_initialized,
            ),
            denied_permissions: process_info
                .map(|process| process.denied_permissions.clone())
                .unwrap_or_default(),
            se_info: format!(
                "{}{}:complete",
                package.seinfo,
                if state.instant_app {
                    ":ephemeralapp"
                } else {
                    ""
                }
            ),
        };
        let gids = process_gids_excluding_from_source_classified(
            self.permission_gids.as_ref(), facts.uid, &facts.denied_permissions)?;
        Ok(Self::process_start_spec_from_package_facts_with_gids(&facts, gids))
    }

    /// Package side of AMS LocalService.startProcess for the one ActivityInfo selected by
    /// ATMS. The immutable Home resolution generation and component/process identity are
    /// rechecked together; ABI, SELinux, Permission GIDs and Native image stay Package-owned.
    pub fn activity_process_start_spec(&self, package_name: &str,
        component_class_name: &str, process_name: &str, uid: u32,
        expected_generation: u64) -> Result<(ProcessStartSpec, u64), String> {
        let computer = self.package.computer_snapshots.unfiltered(&self.package)?;
        let snapshot = &computer.state;
        if snapshot.generation != expected_generation {
            return Err(format!("ActivityInfo Package generation {expected_generation} is stale; current generation is {}",
                snapshot.generation));
        }
        let setting = snapshot.settings.package(package_name)
            .ok_or_else(|| format!("Activity package {package_name:?} has no active setting"))?;
        let package = snapshot.packages.package(package_name)
            .ok_or_else(|| format!("Activity package {package_name:?} has no runtime row"))?;
        let manifest = snapshot.manifests.as_ref()
            .and_then(|manifests| manifests.package(package_name))
            .ok_or_else(|| format!("Activity package {package_name:?} has no manifest"))?;
        let component = manifest.components.iter().find(|candidate|
            candidate.kind == ComponentKind::Activity
                && candidate.class_name == component_class_name)
            .ok_or_else(|| format!("selected Activity {package_name}/{component_class_name} disappeared"))?;
        if component.process_name.as_ref() != process_name {
            return Err(format!("selected Activity {package_name}/{component_class_name} process changed from {process_name:?} to {:?}",
                component.process_name));
        }
        let user_id = uid / PER_USER_RANGE;
        let expected_uid = user_id.checked_mul(PER_USER_RANGE)
            .and_then(|base| base.checked_add(setting.app_id() % PER_USER_RANGE))
            .ok_or_else(|| format!("Activity UID overflow for {package_name:?}"))?;
        if uid != expected_uid {
            return Err(format!("selected Activity UID {uid} differs from Package UID {expected_uid}"));
        }
        let default_user = crate::native_package_state::user_state::PackageUserStateRegistry::default();
        let user = snapshot.user_states.registry(user_id).unwrap_or(&default_user);
        let state = user.state(package_name);
        let process_info = self.get_persistent_process_info(uid, process_name)?;
        let process_value = |value: fn(&PersistentProcessInfo) -> i32, fallback: i32| {
            process_info.as_ref().map(value).filter(|value| *value != -1).unwrap_or(fallback)
        };
        let (artifact, target_instruction_set) =
            self.native_application_artifact(snapshot, package_name)?;
        let facts = PackageProcessStartFacts {
            application_code_path: Some(setting.code_path().to_owned()),
            application_label_fields: application_label_fields(snapshot, package_name, user_id)?,
            package_name: package_name.to_owned(),
            process_name: process_name.to_owned(),
            application_info_flags: application_info_flags(snapshot, setting, user, package_name),
            uid, user_id,
            runtime_path: artifact.runtime_executable_path().to_owned(),
            target_sdk_version: manifest.target_sdk_version,
            long_version_code: manifest.version_code,
            persistent: setting.public_flags() & (APPLICATION_FLAG_SYSTEM | APPLICATION_FLAG_PERSISTENT)
                == (APPLICATION_FLAG_SYSTEM | APPLICATION_FLAG_PERSISTENT),
            debuggable: manifest.debuggable,
            profileable_from_shell: manifest.profileable_from_shell,
            system_app: setting.is_system(),
            gwp_asan_mode: process_value(|process| process.gwp_asan_mode, manifest.gwp_asan_mode),
            memtag_mode: effective_memtag_mode(process_info.as_ref().map(|process| process.memtag_mode),
                manifest.memtag_mode),
            allows_native_heap_pointer_tagging: allows_native_heap_pointer_tagging(setting.private_flags()),
            target_instruction_set,
            native_heap_zero_initialized: process_value(
                |process| process.native_heap_zero_initialized, manifest.native_heap_zero_initialized),
            denied_permissions: process_info.as_ref().map(|process|
                process.denied_permissions.clone()).unwrap_or_default(),
            se_info: format!("{}{}:complete", package.seinfo,
                if state.instant_app { ":ephemeralapp" } else { "" }),
        };
        Ok((self.process_start_spec_from_package_facts(&facts)?, snapshot.generation))
    }

    fn process_package_startability_receipt(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<PackageProcessStartabilityReceipt, CallbackFailure> {
        // Native publication failures have no Android exception classification. Only the
        // original PMS rejection sites below create their actual SecurityException.
        let invariant = |message: String| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other, message));
        let security = |message: String| native_framework::native_throwable_sdk::security_message(
            Some(&message.to_utf16_vec()));
        let snapshot = self
            .package
            .snapshot
            .read()
            .map_err(|_| {
                invariant("Package snapshot read lock poisoned for checkPackageStartable".to_owned())
            })?
            .clone();
        if snapshot.generation == 0 {
            return Err(invariant("checkPackageStartable has no published Package generation".to_owned()));
        }
        let user = snapshot
            .user_states
            .registry(user_id)
            .ok_or_else(|| security("User doesn't exist".to_owned()))?;
        // ComputerEngine.getPackageStartability reads the original Framework helper before
        // inspecting the PackageState. Release the snapshot lock before its Binder call.
        let user_key_unlocked = native_framework::native_storage_manager_client::is_user_key_unlocked(
            i32::try_from(user_id).map_err(|_| invariant("Android user ID exceeds int range".to_owned()))?,
        )?;
        let setting = snapshot.settings.package(package_name).ok_or_else(|| {
            security(format!("Package {package_name} was not found!"))
        })?;
        let apps_filter = snapshot.apps_filter.as_ref().ok_or_else(|| {
            invariant("Package AppsFilter authority is unavailable for checkPackageStartable".to_owned())
        })?;
        let system_calling_uid = i32::try_from(SYSTEM_UID)
            .map_err(|_| invariant("system UID exceeds Package's signed query range".to_owned()))?;
        // `ComputerEngine.getPackageStartability` resolves the active PackageState. A factory
        // manifest retained for an updated/disabled system package is deliberately separate from
        // both active runtime records and active manifests, so it cannot make this check pass.
        if snapshot.packages.package(package_name).is_none()
            || !user.state(package_name).installed
            || apps_filter.should_filter_application(system_calling_uid, package_name, user_id)
        {
            return Err(security(format!("Package {package_name} was not found!")));
        }
        let safe_mode = {
            #[cfg(target_os = "android")]
            {
                self.package.safe_mode.load(Ordering::Acquire)
            }
            #[cfg(not(target_os = "android"))]
            {
                false
            }
        };
        if safe_mode && !setting.is_system() {
            return Err(security(format!("Package {package_name} not a system app!")));
        }
        let frozen = self
            .package
            .frozen_packages
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(package_name)
            .copied()
            .unwrap_or_default()
            > 0;
        if frozen {
            return Err(security(format!("Package {package_name} is currently frozen!")));
        }
        let manifests = snapshot.manifests.as_ref().ok_or_else(|| {
            invariant("Package manifest authority is unavailable for checkPackageStartable".to_owned())
        })?;
        let manifest = manifests.package(package_name).ok_or_else(|| {
            invariant(format!("checkPackageStartable package {package_name:?} has no reconciled manifest"))
        })?;
        let encryption_aware = manifest.direct_boot_aware || manifest.partially_direct_boot_aware;
        if !user_key_unlocked && !encryption_aware {
            return Err(security(format!("Package {package_name} is not encryption aware!")));
        }
        Ok(PackageProcessStartabilityReceipt {
            package_generation: snapshot.generation,
            package_name: package_name.to_owned(),
            user_id,
            encryption_aware,
        })
    }

    /// Performs the Package-owned part of API-34 `checkPackageStartable` before async spawn.
    ///
    /// Package calls the shared Framework StorageManager helper in the original query order,
    /// with no AMS-injected key value or projection-readiness requirement.
    pub fn check_process_package_startable(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<PackageProcessStartabilityReceipt, CallbackFailure> {
        self.process_package_startability_receipt(package_name, user_id)
    }

    /// Repeats API-34 Package startability immediately before AMS publishes an async-spawn PID.
    ///
    /// This read-only path does not acquire Package's mutation or install lock. It checks the
    /// currently published snapshot and PackageFreezer view, without imposing an additional
    /// cross-call generation or metadata-equality requirement on the original decision.
    pub fn revalidate_process_package_startable(
        &self,
        receipt: &PackageProcessStartabilityReceipt,
    ) -> Result<(), CallbackFailure> {
        self.process_package_startability_receipt(
            receipt.package_name(),
            receipt.user_id(),
        )?;
        Ok(())
    }

    /// Shared resolveServiceAsUser metadata query for StorageSessionController's two callers.
    /// ComponentResolver remains the authority; neither supported-volume discovery nor user
    /// unlock materializes an APP artifact, ProcessStartSpec or runtime packages.list row.
    fn external_storage_service_candidates(snapshot: &super::PackageSnapshot,
        service_package: Option<&str>, user_id: u32, direct_boot_flags: u32)
        -> Result<Vec<ResolvedComponent>, String> {
        let manifests = snapshot.manifests.as_ref().ok_or_else(||
            "Package manifest authority is unavailable for ExternalStorageService".to_owned())?;
        let apps_filter = snapshot.apps_filter.as_ref().ok_or_else(||
            "Package AppsFilter authority is unavailable for ExternalStorageService".to_owned())?;
        let intent = Intent { action: Some(EXTERNAL_STORAGE_SERVICE_ACTION.to_owned()),
            package_name: service_package.map(str::to_owned), ..Intent::default() };
        let caller = snapshot.uid_owners.normalize_calling_uid(SYSTEM_UID as i32)
            .map_err(|error| error.to_string())?;
        Ok(ComponentResolver::new(&snapshot.settings, manifests, &snapshot.user_states, apps_filter)
            .query(&ComponentQuery { intent: intent.query(), kind: ComponentKind::Service,
                flags: direct_boot_flags | 0x0000_0004 /* GET_SERVICES */
                    | 0x0000_0080 /* GET_META_DATA */,
                user_id, calling_uid: caller }))
    }

    fn external_storage_service_projection(
        &self,
        query: &PackageExternalStorageServiceQuery,
    ) -> Result<Option<PackageExternalStorageServiceFacts>, String> {
        // User unlock is an independent authority. Read it before Package's snapshot lock, then
        // bind the resulting direct-Boot flags to the immutable service projection below.
        let direct_boot_flags = if self
            .users
            .is_user_unlocking_or_unlocked(query.connection_user_id)?
        {
            MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE
        } else {
            MATCH_DIRECT_BOOT_AWARE
        };
        let snapshot = self
            .package
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        if snapshot.generation == 0 {
            return Err("ExternalStorageService Package snapshot is unavailable".to_owned());
        }
        let user = snapshot
            .user_states
            .registry(query.connection_user_id)
            .ok_or_else(|| {
                format!(
                    "Android user {} has no Package state for ExternalStorageService",
                    query.connection_user_id
                )
            })?;
        let manifests = snapshot.manifests.as_ref().ok_or_else(|| {
            "Package manifest authority is unavailable for ExternalStorageService".to_owned()
        })?;
        let apps_filter = snapshot.apps_filter.as_ref().ok_or_else(|| {
            "Package AppsFilter authority is unavailable for ExternalStorageService".to_owned()
        })?;
        let system_calling_uid = i32::try_from(SYSTEM_UID)
            .map_err(|_| "system UID exceeds Package's signed query range".to_owned())?;
        let intent = Intent {
            action: Some(EXTERNAL_STORAGE_SERVICE_ACTION.to_owned()),
            package_name: Some(query.service_package_name.clone()),
            ..Intent::default()
        };
        // MATCH_SYSTEM_ONLY belongs only to provider discovery, not this Service query.
        let candidates = Self::external_storage_service_candidates(&snapshot,
            Some(&query.service_package_name), query.connection_user_id, direct_boot_flags)?;
        // API-34 ResolveIntentHelper.resolveServiceInternal returns query.get(0), including
        // equal-priority candidates. The ordinary ComponentResolver already owns that order.
        let Some(component) = candidates.first() else { return Ok(None); };
        if component.package_name != query.service_package_name {
            return Err(
                "ExternalStorageService resolver escaped its package restriction".to_owned(),
            );
        }
        let setting = snapshot
            .settings
            .package(&component.package_name)
            .ok_or_else(|| "ExternalStorageService package lost its Package setting".to_owned())?;
        let package = snapshot
            .packages
            .package(&component.package_name)
            .ok_or_else(|| "ExternalStorageService package has no runtime record".to_owned())?;
        let manifest = manifests.package(&component.package_name).ok_or_else(|| {
            "ExternalStorageService package has no reconciled manifest".to_owned()
        })?;
        let manifest_component = manifest
            .components
            .iter()
            .find(|candidate| {
                candidate.kind == ComponentKind::Service
                    && candidate.class_name == component.class_name
            })
            .ok_or_else(|| {
                "ExternalStorageService result has no exact manifest component".to_owned()
            })?;
        let state = user.state(&component.package_name);
        let hidden = user.is_hidden(&component.package_name);
        let application_manifest_enabled = manifest.application_enabled.unwrap_or(true);
        let application_effective_enabled =
            user.is_application_enabled(&component.package_name, application_manifest_enabled);
        let service_effective_enabled = user.is_component_enabled(
            &component.package_name,
            &component.class_name,
            application_manifest_enabled,
            manifest_component.enabled,
        );
        let visible_to_system_caller = !apps_filter.should_filter_application(
            system_calling_uid,
            &component.package_name,
            query.connection_user_id,
        );
        let action_matches = manifest_component.intent_filters.iter().any(|filter| {
            filter.actions.contains(EXTERNAL_STORAGE_SERVICE_ACTION)
                && native_framework::native_intent::intent_filter_match(filter, &intent.query(), false).is_some()
        });
        let direct_boot_matches = (direct_boot_flags & MATCH_DIRECT_BOOT_AWARE != 0
            && manifest_component.direct_boot_aware)
            || (direct_boot_flags & MATCH_DIRECT_BOOT_UNAWARE != 0
                && !manifest_component.direct_boot_aware);
        let shared_uid_name = snapshot
            .settings
            .shared_user_name(setting.app_id())
            .map(str::to_owned);
        if setting.app_id() >= PER_USER_RANGE
            || package.app_id() != setting.app_id()
            || package.version_code != setting.version_code()
            || setting.version_code() != manifest.version_code
            || component.uid
                != query
                    .connection_user_id
                    .checked_mul(PER_USER_RANGE)
                    .and_then(|base| base.checked_add(setting.app_id()))
                    .ok_or_else(|| "ExternalStorageService Android UID overflow".to_owned())?
            || component.process_name.is_empty()
            || !setting.is_system()
            || !component.system
            || !state.installed
            || hidden
            || state.instant_app
            || !application_effective_enabled
            || !service_effective_enabled
            || !visible_to_system_caller
            || !direct_boot_matches
            || !action_matches
            || component.permission.as_deref() != manifest_component.permission.as_deref()
            || setting.has_shared_user() != shared_uid_name.is_some()
        {
            return Err(format!(
                "ExternalStorageService {:?}/{} has inconsistent Package/user/action/permission identity",
                component.package_name, component.class_name
            ));
        }
        if let Some(shared_uid_name) = shared_uid_name.as_deref() {
            let shared_user = snapshot
                .settings
                .shared_user(shared_uid_name)
                .ok_or_else(|| {
                    "ExternalStorageService shared UID has no settings record".to_owned()
                })?;
            if shared_user.app_id() != setting.app_id() {
                return Err(
                    "ExternalStorageService shared UID appId disagrees with its package setting"
                        .to_owned(),
                );
            }
        }

        Ok(Some(PackageExternalStorageServiceFacts {
            package_generation: snapshot.generation,
            connection_user_id: query.connection_user_id,
            component: ComponentName::new(
                component.package_name.clone(),
                component.class_name.clone(),
            ),
            resolution_action: EXTERNAL_STORAGE_SERVICE_ACTION.to_owned(),
            service_permission: manifest_component.permission.as_deref().unwrap_or_default().to_owned(),
            service_process_name: component.process_name.clone(),
            package_name: component.package_name.clone(),
            package_app_id: setting.app_id(),
            service_uid: component.uid,
            shared_uid_name,
            installed: state.installed,
            hidden,
            instant_app: state.instant_app,
            application_effective_enabled,
            service_effective_enabled,
            direct_boot_aware: manifest_component.direct_boot_aware,
            system_app: setting.is_system(),
            visible_to_system_caller,
        }))
    }

    fn native_application_artifact<'a>(
        &self,
        snapshot: &'a super::PackageSnapshot,
        package_name: &str,
    ) -> Result<
        (
            &'a super::NativeApplicationArtifact,
            PackageProcessInstructionSet,
        ),
        String,
    > {
        native_application_artifact_from_snapshot(
            snapshot,
            package_name,
            self.abi_environment.as_ref(),
        )
    }

    fn application_bind_package_projection(
        &self,
        snapshot: &super::PackageSnapshot,
        query: &ApplicationBindPackageQuery,
    ) -> Result<ApplicationBindPackageProjection, String> {
        if snapshot.generation == 0
            || query.process_name.is_empty()
            || query.package_name.is_empty()
            || query.isolated && query.sdk_sandbox
            || query.process_uid / PER_USER_RANGE != query.user_id
            || query.package_uid / PER_USER_RANGE != query.user_id
            || !query.isolated && !query.sdk_sandbox && query.process_uid != query.package_uid
            || (query.isolated || query.sdk_sandbox) && query.process_uid == query.package_uid
        {
            return Err("invalid primary bindApplication Package query identity".to_owned());
        }
        if let Some(expected_generation) = query.expected_package_generation {
            if expected_generation == 0 || expected_generation != snapshot.generation {
                return Err(format!(
                    "bindApplication Package generation {expected_generation} is stale; live generation is {}",
                    snapshot.generation
                ));
            }
        }
        let user = snapshot
            .user_states
            .registry(query.user_id)
            .ok_or_else(|| format!("Android user {} has no Package state", query.user_id))?;
        let setting = snapshot
            .settings
            .package(&query.package_name)
            .ok_or_else(|| {
                format!(
                    "bindApplication package {:?} is unknown",
                    query.package_name
                )
            })?;
        let package = snapshot
            .packages
            .package(&query.package_name)
            .ok_or_else(|| {
                format!(
                    "bindApplication package {:?} has no runtime record",
                    query.package_name
                )
            })?;
        let manifests = snapshot.manifests.as_ref().ok_or_else(|| {
            "Package manifest authority is unavailable for bindApplication".to_owned()
        })?;
        let manifest = manifests.package(&query.package_name).ok_or_else(|| {
            format!(
                "bindApplication package {:?} has no reconciled manifest",
                query.package_name
            )
        })?;
        let state = user.state(&query.package_name);
        if !state.installed || user.is_hidden(&query.package_name) {
            return Err(format!(
                "bindApplication package {:?} is not available for user {}",
                query.package_name, query.user_id
            ));
        }
        if setting.app_id() >= PER_USER_RANGE || package.app_id() != setting.app_id() {
            return Err(format!(
                "bindApplication package {:?} has inconsistent appId facts",
                query.package_name
            ));
        }
        let package_uid = query
            .user_id
            .checked_mul(PER_USER_RANGE)
            .and_then(|base| base.checked_add(setting.app_id()))
            .ok_or_else(|| {
                format!(
                    "Android UID overflow for bindApplication package {:?}",
                    query.package_name
                )
            })?;
        if package_uid != query.package_uid {
            return Err(format!(
                "bindApplication package UID {} changed from requested UID {}",
                package_uid, query.package_uid
            ));
        }
        let shared_uid = setting.has_shared_user();
        if shared_uid
            != snapshot
                .settings
                .shared_user_name(setting.app_id())
                .is_some()
        {
            return Err(format!(
                "bindApplication package {:?} has incomplete shared-UID settings",
                query.package_name
            ));
        }
        let (artifact, selected_instruction_set) =
            self.native_application_artifact(snapshot, &query.package_name)?;
        let resource_query = super::resource_assets_consumer::PackageResourceAssetQuery::new(
            &query.package_name,
            query.user_id,
            i32::try_from(query.process_uid).map_err(|_| "bindApplication UID exceeds int")?,
            Some(snapshot.generation),
        )?;
        let resources = super::resource_assets_consumer::resource_assets_for_resolved_application(
            snapshot,
            &self.package,
            &resource_query,
        )?;
        let application_info_create_timestamp = i64::try_from(
            native_framework::native_handler_runtime::uptime_millis())
            .map_err(|_| "bind ApplicationInfo creation uptime overflow")?;
        let base_configuration_split_indices =
            if resources.isolated_split_loading() && !resources.splits().is_empty() {
                Some(
                    resources
                        .split_dependencies()
                        .iter()
                        .find(|node| node.asset_index() == 0)
                        .ok_or("Package omitted the base split dependency node")?
                        .configuration_asset_indices()
                        .to_vec(),
                )
            } else {
                None
            };
        Ok(ApplicationBindPackageProjection {
            native_libraries: self.native_library_namespace_info(snapshot,manifest,setting,query.user_id)?,
            application_info_flags: application_info_flags(snapshot, setting, user, &query.package_name),
            application_on_back_invoked_callback_enabled:
                manifest.application_enable_on_back_invoked_callback,
            application_profileable: manifest.profileable,
            requires_smallest_width_dp: manifest.requires_smallest_width_dp,
            compatible_width_limit_dp: manifest.compatible_width_limit_dp,
            largest_width_limit_dp: manifest.largest_width_limit_dp,
            network_security: ResolvedNetworkSecurityConfig {
                flags: setting.public_flags(),
                private_flags: setting.private_flags(),
                target_sdk: manifest.target_sdk_version,
                config_resource: manifest.network_security_config_resource_id,
                instant_app: state.instant_app,
                process_name: manifest.process_name.clone(),
            },
            application_classes: application_classes(manifest),
            package_generation: snapshot.generation,
            application_info_create_timestamp,
            process_name: query.process_name.clone(),
            package_name: query.package_name.clone(),
            package_volume_uuid: setting.volume_uuid().map(str::to_owned),
            package_system_app: setting.is_system(),
            package_debuggable: setting.public_flags() & APPLICATION_FLAG_DEBUGGABLE != 0,
            package_selected_instruction_set: selected_instruction_set,
            process_uid: query.process_uid,
            package_uid,
            user_id: query.user_id,
            isolated: query.isolated,
            sdk_sandbox: query.sdk_sandbox,
            loaded_package: loaded_package_facts(
                &query.package_name,
                manifest,
                shared_uid,
                setting.volume_uuid(),
                query.user_id,
            )?,
            base_resource_path: resources.base_resource_path().to_owned(),
            split_resource_paths: resources
                .splits()
                .iter()
                .map(|split| split.resource_path().to_owned())
                .collect(),
            shared_library_resource_paths: resources.shared_library_resource_paths().to_vec(),
            overlay_paths: resources
                .overlay_paths()
                .map_or_else(Vec::new, |paths| paths.overlay_paths().to_vec()),
            overlay_paths_present: resources.overlay_paths().is_some(),
            base_configuration_split_indices,
            native_runtime_path: artifact.runtime_executable_path().to_owned(),
            native_image_path: artifact.canonical_image_path().to_owned(),
            native_image_id: artifact.image_id(),
            default_to_device_protected_storage: manifest.default_to_device_protected_storage,
            // API-34 isolated processes never receive ordinary package app data. SDK sandbox
            // storage is selected later by its dedicated setSdkSandboxStorage owner and must not
            // be replaced with this package's ordinary CE/DE roots.
            app_data_allowed: !manifest.no_app_data_storage
                && !query.isolated
                && !query.sdk_sandbox,
        })
    }

    /// Resolves API 34's platform/SystemUI singleton choice from one immutable Package snapshot.
    fn backup_agent_singleton_package_projection(
        &self,
        snapshot: &super::PackageSnapshot,
        query: &BackupAgentSingletonPackageQuery,
    ) -> Result<BackupAgentSingletonPackageProjection, String> {
        if snapshot.generation == 0 {
            return Err(
                "BackupAgent singleton projection requires a nonzero Package generation".to_owned(),
            );
        }
        if let Some(expected_generation) = query.expected_package_generation {
            if expected_generation == 0 || expected_generation != snapshot.generation {
                return Err(format!(
                    "BackupAgent singleton generation {expected_generation} is stale; live Package generation is {}",
                    snapshot.generation
                ));
            }
        }
        let (instantiated_user_id, configured_system_ui_service_component) = if query.package_name
            == PLATFORM_PACKAGE_NAME
        {
            // Keep API 34's `PLATFORM_PACKAGE_NAME.equals(packageName) || ...` ordering: do
            // not look up or validate the SystemUI component after this branch succeeds.
            (SYSTEM_USER_ID, None)
        } else {
            let framework_config = snapshot.framework_package_config.as_ref().ok_or_else(|| {
                    "Package immutable framework-resource configuration is unavailable for BackupAgent singleton resolution"
                        .to_owned()
                })?;
            let component = ComponentName::unflatten(
                    framework_config.system_ui_service_component(),
                )
                .ok_or_else(|| {
                    format!(
                        "Package config_systemUIServiceComponent is not a flattened ComponentName: {:?}",
                        framework_config.system_ui_service_component()
                    )
                })?;
            let instantiated_user_id = if query.package_name == component.package_name() {
                SYSTEM_USER_ID
            } else {
                query.target_user_id
            };
            (instantiated_user_id, Some(component))
        };
        Ok(BackupAgentSingletonPackageProjection {
            package_generation: snapshot.generation,
            package_name: query.package_name.clone(),
            target_user_id: query.target_user_id,
            instantiated_user_id,
            configured_system_ui_service_component,
        })
    }

    /// Copies Package's `getApplicationInfo` and raw BackupAgent component-setting facts for one
    /// Package-singleton-selected instantiated user. This deliberately does not inspect Backup
    /// mode: mode/restricted bind decisions remain AMS/Backup authority.
    fn backup_agent_process_start_projection(
        &self,
        snapshot: &super::PackageSnapshot,
        query: &BackupAgentProcessStartQuery,
    ) -> Result<Option<PackageBackupAgentProcessStartProjection>, String> {
        if snapshot.generation == 0 {
            return Err(
                "BackupAgent process-start projection requires a nonzero Package generation"
                    .to_owned(),
            );
        }
        if let Some(expected_generation) = query.expected_package_generation {
            if expected_generation == 0 || expected_generation != snapshot.generation {
                return Err(format!(
                    "BackupAgent process-start generation {expected_generation} is stale; live Package generation is {}",
                    snapshot.generation
                ));
            }
        }

        // `ComputerEngine.getApplicationInfoInternal` returns null for a missing user. The
        // target user is AMS's BackupRecord key and need not be substituted for this lookup when
        // AMS has selected the system user for a platform/SystemUI singleton.
        let Some(user) = snapshot.user_states.registry(query.instantiated_user_id) else {
            return Ok(None);
        };
        let package_name = &query.package_name;
        let Some(setting) = snapshot.settings.package(package_name) else {
            return Ok(None);
        };
        let Some(package) = snapshot.packages.package(package_name) else {
            return Err(format!(
                "BackupAgent package {package_name:?} has settings but no runtime record"
            ));
        };
        let manifests = snapshot.manifests.as_ref().ok_or_else(|| {
            "Package manifest authority is not complete for BackupAgent process start".to_owned()
        })?;
        let manifest = manifests.package(package_name).ok_or_else(|| {
            format!("BackupAgent package {package_name:?} has no reconciled manifest")
        })?;
        if setting.app_id() >= PER_USER_RANGE {
            return Err(format!(
                "BackupAgent package {package_name:?} has invalid appId {}",
                setting.app_id()
            ));
        }
        if package.app_id() != setting.app_id() {
            return Err(format!(
                "BackupAgent package {package_name:?} runtime appId {} disagrees with settings appId {}",
                package.app_id(),
                setting.app_id()
            ));
        }
        if manifest.has_backup_agent != manifest.backup_agent_name.is_some() {
            return Err(format!(
                "BackupAgent package {package_name:?} has inconsistent manifest agent declaration"
            ));
        }

        // API 34's `getApplicationInfo(..., STOCK_PM_FLAGS, instantiatedUserId)` has neither
        // MATCH_UNINSTALLED_PACKAGES nor MATCH_KNOWN_PACKAGES. A disabled application is still
        // returned; `bindBackupAgent` separately examines only the raw declared-agent setting.
        let state = user.state(package_name);
        let hidden = user.is_hidden(package_name);
        if !state.installed || hidden {
            return Ok(None);
        }

        let shared_user_name = snapshot
            .settings
            .shared_user_name(setting.app_id())
            .map(str::to_owned);
        if setting.has_shared_user() != shared_user_name.is_some() {
            return Err(format!(
                "BackupAgent package {package_name:?} shared-UID settings are incomplete"
            ));
        }

        let uid = query
            .instantiated_user_id
            .checked_mul(PER_USER_RANGE)
            .and_then(|base| base.checked_add(setting.app_id()))
            .ok_or_else(|| {
                format!(
                    "Android UID overflow for BackupAgent package {package_name:?} user {}",
                    query.instantiated_user_id
                )
            })?;
        let process_manifest = manifest.processes.get(&manifest.process_name);
        let process_value =
            |value: fn(&crate::native_package_state::manifest::ManifestProcessInfo) -> i32,
             fallback: i32| {
                process_manifest
                    .map(value)
                    .filter(|value| *value != -1)
                    .unwrap_or(fallback)
            };
        let application_manifest_enabled = manifest.application_enabled.unwrap_or(true);
        let backup_agent_component_enabled_state =
            manifest.backup_agent_name.as_ref().map(|name| {
                // Settings.getComponentEnabledSettingLPr gives explicitly enabled components
                // precedence over explicitly disabled components, and otherwise returns DEFAULT.
                // Do not call `is_component_enabled`: that folds application enabled state and loses
                // the raw value which ActivityManagerService.bindBackupAgent checks.
                if user
                    .enabled_components(package_name)
                    .iter()
                    .any(|component| component == name)
                {
                    COMPONENT_ENABLED_STATE_ENABLED
                } else if user
                    .disabled_components(package_name)
                    .iter()
                    .any(|component| component == name)
                {
                    COMPONENT_ENABLED_STATE_DISABLED
                } else {
                    COMPONENT_ENABLED_STATE_DEFAULT
                }
            });
        let (artifact, selected_instruction_set) =
            self.native_application_artifact(snapshot, package_name)?;
        let process = PackageProcessStartFacts {
            application_code_path: Some(setting.code_path().to_owned()),
            application_label_fields: application_label_fields(snapshot, package_name, query.instantiated_user_id)?,
            package_name: package_name.clone(),
            process_name: manifest.process_name.clone(),
            application_info_flags: application_info_flags(snapshot, setting, user, package_name),
            uid,
            user_id: query.instantiated_user_id,
            runtime_path: artifact.runtime_executable_path().to_owned(),
            target_sdk_version: manifest.target_sdk_version,
            long_version_code: manifest.version_code,
            persistent: setting.public_flags() & APPLICATION_FLAG_PERSISTENT != 0,
            debuggable: manifest.debuggable,
            profileable_from_shell: manifest.profileable_from_shell,
            system_app: setting.is_system(),
            gwp_asan_mode: process_value(|value| value.gwp_asan_mode, manifest.gwp_asan_mode),
            memtag_mode: effective_memtag_mode(
                process_manifest.map(|value| value.memtag_mode),
                manifest.memtag_mode,
            ),
            allows_native_heap_pointer_tagging: allows_native_heap_pointer_tagging(
                setting.private_flags(),
            ),
            target_instruction_set: selected_instruction_set,
            native_heap_zero_initialized: process_value(
                |value| value.native_heap_zero_initialized,
                manifest.native_heap_zero_initialized,
            ),
            denied_permissions: process_manifest
                .map(|process| process.denied_permissions.iter().cloned().collect())
                .unwrap_or_default(),
            se_info: format!(
                "{}{}:complete",
                package.seinfo,
                if state.instant_app {
                    ":ephemeralapp"
                } else {
                    ""
                }
            ),
        };
        Ok(Some(PackageBackupAgentProcessStartProjection {
            package_generation: snapshot.generation,
            target_user_id: query.target_user_id,
            instantiated_user_id: query.instantiated_user_id,
            app_id: setting.app_id(),
            shared_user_name,
            allow_backup: manifest.allow_backup,
            backup_agent_name: manifest.backup_agent_name.clone(),
            backup_agent_component_enabled_state,
            application_enabled_state: user.enabled_state(package_name),
            application_manifest_enabled,
            application_effective_enabled: user
                .is_application_enabled(package_name, application_manifest_enabled),
            installed: state.installed,
            hidden,
            stopped: user.is_stopped(package_name),
            instant_app: state.instant_app,
            suspended: state.suspended,
            virtual_preload: state.virtual_preload,
            direct_boot_aware: manifest.direct_boot_aware,
            process,
        }))
    }

    /// Ensures a caller cannot detach a public fact carrier from the Package snapshot that
    /// produced it. The live projection is re-derived under one read lock rather than trusting a
    /// generation field alone.
    fn validate_backup_agent_process_start_projection(
        &self,
        snapshot: &super::PackageSnapshot,
        projection: &PackageBackupAgentProcessStartProjection,
    ) -> Result<(), String> {
        if projection.package_generation == 0 {
            return Err(
                "BackupAgent process-start projection has a zero Package generation".to_owned(),
            );
        }
        let query = BackupAgentProcessStartQuery {
            package_name: projection.process.package_name.clone(),
            target_user_id: projection.target_user_id,
            instantiated_user_id: projection.instantiated_user_id,
            expected_package_generation: Some(projection.package_generation),
        };
        let live = self
            .backup_agent_process_start_projection(snapshot, &query)?
            .ok_or_else(|| {
                "BackupAgent process-start projection is unavailable in the live Package snapshot"
                    .to_owned()
            })?;
        if live != *projection {
            return Err(
                "BackupAgent process-start projection does not match the live Package facts"
                    .to_owned(),
            );
        }
        Ok(())
    }

    /// Builds the existing ordinary app `ProcessStartSpec` after Package has validated the seed.
    /// Storage and PlatformCompat apply their owned fields at the existing AMS start boundary.
    fn process_start_spec_from_package_facts(
        &self,
        process: &PackageProcessStartFacts,
    ) -> Result<ProcessStartSpec, String> {
        let gids = self.process_gids_excluding(process.uid, &process.denied_permissions)?;
        Ok(Self::process_start_spec_from_package_facts_with_gids(process, gids))
    }

    fn process_start_spec_from_package_facts_with_gids(
        process: &PackageProcessStartFacts,
        gids: Vec<u32>,
    ) -> ProcessStartSpec {
        ProcessStartSpec {
            key: ProcessKey::new(process.process_name.clone(), process.uid),
            application_info_flags: process.application_info_flags,
            application_code_path: process.application_code_path.clone(),
            application_label_fields: process.application_label_fields.clone(),
            start_uid: process.uid,
            package_uid: process.uid,
            package_name: process.package_name.clone(),
            memory_safety_package_name: process.package_name.clone(),
            memory_safety_uid: process.uid,
            runtime_path: process.runtime_path.clone(),
            user_id: process.user_id,
            target_sdk_version: process.target_sdk_version,
            long_version_code: Some(process.long_version_code),
            disabled_compat_changes: Vec::new(),
            gids,
            se_info: process.se_info.clone(),
            // Storage is an independent ProcessList start-boundary authority and overwrites this
            // neutral carrier before specialization; Package never invents a storage profile.
            mount_external: 0,
            debuggable: process.debuggable,
            profileable_from_shell: process.profileable_from_shell,
            system_app: process.system_app,
            gwp_asan_mode: process.gwp_asan_mode,
            memtag_mode: process.memtag_mode,
            allows_native_heap_pointer_tagging: process.allows_native_heap_pointer_tagging,
            target_instruction_set: process.target_instruction_set.clone(),
            native_heap_zero_initialized: process.native_heap_zero_initialized,
            // PlatformCompat is an independent ProcessList start-boundary authority.
            native_memory_safety_flags: 0,
            denied_permissions: process.denied_permissions.clone(),
            persistent: process.persistent,
            isolated: false,
            sdk_sandbox: false,
        }
    }

    fn provider_registry(snapshot: &super::PackageSnapshot) -> Result<&ProviderRegistry, String> {
        snapshot
            .provider_registry
            .as_deref()
            .ok_or_else(|| "Package provider registration has not completed".to_owned())
    }

    fn provider_fact(
        &self,
        snapshot: &super::PackageSnapshot,
        registered: &RegisteredProvider,
        query: &ContentProviderQuery,
    ) -> Result<Option<PackageContentProviderInfo>, String> {
        let Some(metadata) = provider_metadata(snapshot, registered, query.user_id, query.flags)?
            else { return Ok(None); };
        self.provider_launch_fact(snapshot, metadata, query, false)
    }

    fn provider_launch_fact(
        &self,
        snapshot: &super::PackageSnapshot,
        metadata: ProviderMetadata<'_>,
        query: &ContentProviderQuery,
        package_info_query: bool,
    ) -> Result<Option<PackageContentProviderInfo>, String> {
        // PackageInfoUtils.generateProviderInfo applies ComponentParseUtils.isMatch after the
        // caller's package-level AppsFilter check. ComponentResolver's individual visibility
        // filter belongs only to queryContentProviders/resolveContentProvider.
        let matches = if package_info_query {
            metadata.matches_component(query.flags)
        } else {
            metadata.matches(snapshot, query.flags, query.calling_uid, query.user_id)?
        };
        if !matches {
            return Ok(None);
        }
        let effective_enabled = metadata.effective_enabled(query.flags);
        let ProviderMetadata {
            registered,
            manifest,
            setting,
            user,
            state,
            provider,
            uid,
            application_flags,
            application_private_flags,
        } = metadata;
        let package_name = &registered.package_name;
        let application_manifest_enabled = manifest.application_enabled.unwrap_or(true);
        let package = snapshot.packages.package(package_name).ok_or_else(|| {
            format!("registered provider package {package_name:?} has no runtime record")
        })?;
        let process_manifest = manifest.processes.get(registered.component.process_name.as_ref());
        let process_value =
            |value: fn(&crate::native_package_state::manifest::ManifestProcessInfo) -> i32,
             fallback: i32| {
                process_manifest
                    .map(value)
                    .filter(|value| *value != -1)
                    .unwrap_or(fallback)
            };
        // ActivityThread.installProvider reuses the system Context for its own framework
        // package. Its provider code is already linked into SystemServer, not an independently
        // loaded APP image. Other packages still require their real installed artifact.
        let (runtime_path, selected_instruction_set, native_image_path, native_image_id) = if package_name == PLATFORM_PACKAGE_NAME
            && registered.component.process_name.as_ref() == "system"
            && uid == SYSTEM_UID
            && query.user_id == SYSTEM_USER_ID
            && setting.is_system()
        {
            (
                SYSTEM_PROCESS_RUNTIME_PATH.to_owned(),
                self.abi_environment
                    .process_instruction_set(setting.primary_cpu_abi())
                    .map_err(|error| {
                        format!("framework provider has invalid selected ABI: {error}")
                    })?,
                None, None,
            )
        } else {
            let (artifact, instruction_set) =
                self.native_application_artifact(snapshot, package_name)?;
            (
                artifact.runtime_executable_path().to_owned(),
                instruction_set,
                Some(artifact.canonical_image_path().to_owned()), Some(artifact.image_id()),
            )
        };
        let process = PackageProcessStartFacts {
            application_code_path: Some(setting.code_path().to_owned()),
            application_label_fields: application_label_fields(snapshot, package_name, query.user_id)?,
            package_name: package_name.clone(),
            process_name: registered.component.process_name.to_string(),
            application_info_flags: ProcessApplicationInfoFlags {
                public: application_flags,
                private: application_private_flags,
            },
            uid,
            user_id: query.user_id,
            runtime_path,
            target_sdk_version: manifest.target_sdk_version,
            long_version_code: manifest.version_code,
            persistent: application_flags & APPLICATION_FLAG_PERSISTENT != 0,
            debuggable: manifest.debuggable,
            profileable_from_shell: manifest.profileable_from_shell,
            system_app: setting.is_system(),
            gwp_asan_mode: process_value(|value| value.gwp_asan_mode, manifest.gwp_asan_mode),
            memtag_mode: effective_memtag_mode(
                process_manifest.map(|value| value.memtag_mode),
                manifest.memtag_mode,
            ),
            allows_native_heap_pointer_tagging: allows_native_heap_pointer_tagging(
                setting.private_flags(),
            ),
            target_instruction_set: selected_instruction_set,
            native_heap_zero_initialized: process_value(
                |value| value.native_heap_zero_initialized,
                manifest.native_heap_zero_initialized,
            ),
            denied_permissions: process_manifest
                .map(|process| process.denied_permissions.iter().cloned().collect())
                .unwrap_or_default(),
            se_info: format!(
                "{}{}:complete",
                package.seinfo,
                if state.instant_app {
                    ":ephemeralapp"
                } else {
                    ""
                }
            ),
        };
        let loaded_package = loaded_package_facts(
            package_name,
            manifest,
            setting.has_shared_user(),
            setting.volume_uuid(),
            query.user_id,
        )?;
        let resource_query = super::resource_assets_consumer::PackageResourceAssetQuery::new(
            package_name, query.user_id, query.calling_uid, Some(snapshot.generation))?;
        let resources = super::resource_assets_consumer::resource_assets_for_resolved_provider(
            snapshot, &self.package, &resource_query)?;
        let base_configuration_split_indices = if resources.isolated_split_loading()
            && !resources.splits().is_empty() {
            Some(resources.split_dependencies().iter().find(|node| node.asset_index() == 0)
                .ok_or("Package omitted the provider base split dependency node")?
                .configuration_asset_indices().to_vec())
        } else { None };
        if registered
            .component
            .split_name
            .as_deref()
            .map_or(false, |name| {
                !loaded_package.split_code_paths.contains_key(name)
            })
        {
            return Err(format!(
                "provider package {package_name:?} component split is absent from its immutable code paths"
            ));
        }
        Ok(Some(PackageContentProviderInfo {
            native_libraries: self.native_library_namespace_info(snapshot,manifest,setting,query.user_id)?,
            package_generation: snapshot.generation,
            package_name: package_name.clone(),
            class_name: registered.component.class_name.clone(),
            process_name: registered.component.process_name.to_string(),
            split_name: registered.component.split_name.as_deref().map(str::to_owned),
            attribution_tags: registered.component.attribution_tags.to_vec(),
            declared_raw_authority: provider.raw_authority.clone(),
            declared_authority_segments: provider.authority_segments.clone(),
            registered_authority: registered.registered_authority.clone(),
            registered_authority_segments: registered
                .registered_authority
                .as_deref()
                .map(|value| java_provider_authority_split(value, ';'))
                .unwrap_or_default(),
            user_id: query.user_id,
            uid,
            installed: state.installed,
            hidden: user.is_hidden(package_name),
            stopped: user.is_stopped(package_name),
            instant_app: state.instant_app,
            suspended: state.suspended,
            virtual_preload: state.virtual_preload,
            enabled: registered.component.enabled,
            effective_enabled,
            application_enabled: application_manifest_enabled,
            application_effective_enabled: user
                .is_application_enabled(package_name, application_manifest_enabled),
            direct_boot_aware: registered.component.direct_boot_aware,
            exported: registered.component.exported,
            visible_to_instant_apps: registered.component.visible_to_instant_apps,
            read_permission: provider.read_permission.clone(),
            write_permission: provider.write_permission.clone(),
            grant_uri_permissions: provider.grant_uri_permissions,
            force_uri_permissions: provider.force_uri_permissions,
            uri_permission_patterns: provider.uri_permission_patterns.clone(),
            path_permissions: provider.path_permissions.clone(),
            multiprocess: provider.multiprocess,
            init_order: provider.init_order,
            provider_flags: registered.component.flags,
            single_user: registered.component.flags & 0x4000_0000 != 0,
            syncable: registered.syncable,
            system_app: setting.is_system(),
            safe_mode_eligible: setting.is_system(),
            target_sdk_version: manifest.target_sdk_version,
            package_version_code: manifest.version_code,
            application_flags,
            application_private_flags,
            provider_meta_data: registered.component.meta_data.clone(),
            application_meta_data: manifest.application_meta_data.clone(),
            loaded_package,
            native_image_path, native_image_id,
            base_resource_path: resources.base_resource_path().to_owned(),
            split_resource_paths: resources.splits().iter()
                .map(|split| split.resource_path().to_owned()).collect(),
            shared_library_resource_paths: resources.shared_library_resource_paths().to_vec(),
            overlay_paths: resources.overlay_paths()
                .map_or_else(Vec::new, |paths| paths.overlay_paths().to_vec()),
            base_configuration_split_indices,
            process,
        }))
    }

    fn validate_provider_process_gid_request(
        &self,
        snapshot: &super::PackageSnapshot,
        provider: &PackageContentProviderInfo,
    ) -> Result<(), String> {
        if provider.package_generation == 0 || provider.package_generation != snapshot.generation {
            return Err(format!(
                "content-provider process GID generation {} is stale; live Package generation is {}",
                provider.package_generation, snapshot.generation
            ));
        }
        let registry = Self::provider_registry(snapshot)?;
        let query = ContentProviderQuery {
            expected_package_generation: Some(provider.package_generation),
            process_name: None,
            uid: None,
            required_meta_data_key: None,
            user_id: provider.user_id,
            calling_uid: i32::try_from(SYSTEM_UID)
                .map_err(|_| "system UID exceeds the signed Package query range".to_owned())?,
            flags: MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE | MATCH_INSTANT,
            isolated_process: false,
            sdk_sandbox_process: false,
        };
        for registered in registry.variants.iter().filter(|registered| {
            registered.package_name == provider.package_name
                && registered.component.class_name == provider.class_name
                && registered.registered_authority == provider.registered_authority
                && registered.syncable == provider.syncable
        }) {
            if self.provider_fact(snapshot, registered, &query)?.as_ref() == Some(provider) {
                return Ok(());
            }
        }
        Err(
            "content-provider process GID request does not match the live ProviderInfo row"
                .to_owned(),
        )
    }

    /// Returns framework-res' exact system-process identity for
    /// `ActivityManagerService.setSystemProcess`. This record is never sent to the launcher; it
    /// installs the already-specialized system_server process after Package/User restoration.
    pub fn system_process_spec(&self) -> Result<SystemProcessStartProjection, String> {
        const FRAMEWORK_PACKAGE: &str = "android";
        const SYSTEM_UID: u32 = 1_000;
        const SYSTEM_USER_ID: u32 = 0;

        let (
            package_generation,
            process_name,
            application_code_path,
            application_label_fields,
            target_sdk_version,
            long_version_code,
            persistent,
            memtag_mode,
            allows_native_heap_pointer_tagging,
            target_instruction_set,
            se_info,
            application_info_flags,
        ) = {
            let snapshot = self
                .package
                .snapshot
                .read()
                .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
            let setting = snapshot
                .settings
                .package(FRAMEWORK_PACKAGE)
                .ok_or_else(|| "framework android package has no Package setting".to_owned())?;
            let package = snapshot
                .packages
                .package(FRAMEWORK_PACKAGE)
                .ok_or_else(|| "framework android package has no runtime record".to_owned())?;
            let manifest = snapshot
                .manifests
                .as_ref()
                .and_then(|manifests| manifests.package(FRAMEWORK_PACKAGE))
                .ok_or_else(|| "framework android package manifest is unavailable".to_owned())?;
            if setting.app_id() != SYSTEM_UID
                || package.uid != SYSTEM_UID
                || manifest.process_name != "system"
                || !manifest.persistent
                || setting.public_flags() & APPLICATION_FLAG_PERSISTENT == 0
            {
                return Err(
                    "framework android package has an invalid system-process identity".to_owned(),
                );
            }
            let process = manifest.processes.get(&manifest.process_name);
            (
                snapshot.generation,
                manifest.process_name.clone(),
                Some(setting.code_path().to_owned()),
                application_label_fields(&snapshot, FRAMEWORK_PACKAGE, SYSTEM_USER_ID)?,
                manifest.target_sdk_version,
                manifest.version_code,
                true,
                effective_memtag_mode(
                    process.map(|process| process.memtag_mode),
                    manifest.memtag_mode,
                ),
                allows_native_heap_pointer_tagging(setting.private_flags()),
                self.abi_environment
                    .process_instruction_set(setting.primary_cpu_abi())
                    .map_err(|error| {
                        format!(
                            "framework android package has invalid selected process ABI: {error}"
                        )
                    })?,
                format!("{}:complete", package.seinfo),
                application_info_flags(
                    &snapshot,
                    setting,
                    snapshot
                        .user_states
                        .registry(SYSTEM_USER_ID)
                        .ok_or_else(|| "system user has no Package state".to_owned())?,
                    FRAMEWORK_PACKAGE,
                ),
            )
        };
        // Permission is an external authority and must be called without Package's snapshot lock.
        // Reject the projection if Package changes while supplementary GIDs are being resolved.
        let gids = self.process_gids(SYSTEM_UID)?;
        {
            let snapshot = self
                .package
                .snapshot
                .read()
                .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
            if snapshot.generation != package_generation {
                return Err(format!(
                    "Package generation changed from {package_generation} to {} while resolving system process GIDs",
                    snapshot.generation
                ));
            }
        }
        Ok(SystemProcessStartProjection {
            package_generation,
            process: ProcessStartSpec {
                key: ProcessKey::new(process_name, SYSTEM_UID),
                application_info_flags,
                start_uid: SYSTEM_UID,
                package_uid: SYSTEM_UID,
                package_name: FRAMEWORK_PACKAGE.to_owned(),
                application_code_path,
                application_label_fields,
                memory_safety_package_name: FRAMEWORK_PACKAGE.to_owned(),
                memory_safety_uid: SYSTEM_UID,
                runtime_path: SYSTEM_PROCESS_RUNTIME_PATH.to_owned(),
                user_id: SYSTEM_USER_ID,
                target_sdk_version,
                long_version_code: Some(long_version_code),
                // SystemServer installed AppCompatCallbacks with an empty array immediately after
                // PlatformCompat publication, matching AOSP rather than a launched-app bind payload.
                disabled_compat_changes: Vec::new(),
                gids,
                se_info,
                mount_external: 0,
                debuggable: false,
                profileable_from_shell: false,
                system_app: true,
                gwp_asan_mode: -1,
                memtag_mode,
                allows_native_heap_pointer_tagging,
                target_instruction_set: target_instruction_set.clone(),
                native_heap_zero_initialized: -1,
                native_memory_safety_flags: 0,
                denied_permissions: Vec::new(),
                persistent,
                isolated: false,
                sdk_sandbox: false,
            },
            allows_native_heap_pointer_tagging,
            target_instruction_set,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn resolve_components(
        &self,
        intent: &Intent,
        resolved_type: Option<&str>,
        kind: ComponentKind,
        user_id: u32,
        calling_uid: u32,
        for_send: bool,
        allow_instant: bool,
    ) -> Result<Vec<OwnedResolvedComponent>, String> {
        let mut resolved_intent = intent.clone();
        if let Some(resolved_type) = resolved_type {
            resolved_intent.mime_type = Some(resolved_type.to_owned());
        }
        let raw_querying_uid = if for_send { SYSTEM_UID } else { calling_uid };
        let raw_querying_uid = i32::try_from(raw_querying_uid)
            .map_err(|_| format!("Android UID {raw_querying_uid} exceeds the signed range"))?;

        let computer = self.package.computer_snapshots.unfiltered(&self.package)?;
        let snapshot = &computer.state;
        if snapshot.generation == 0 {
            return Err("resolved component requires a nonzero Package generation".to_owned());
        }
        let sources = self.metadata_sources.lock()
            .map_err(|_| "Package metadata source lock poisoned".to_owned())?
            .clone().ok_or_else(|| "Package metadata sources missing before publication".to_owned())?;
        if !sources.users.exists(user_id)? { return Ok(Vec::new()); }
        // Both actual AMS callers pass STOCK_PM_FLAGS | MATCH_DEBUG_TRIAGED_MISSING.
        // Resolve policy stays distinct from updateFlagsForComponent's Direct Boot stage.
        let mut flags = 0x1000_0400;
        if allow_instant { flags |= MATCH_INSTANT; }
        if self.package.safe_mode.load(Ordering::Relaxed) { flags |= MATCH_SYSTEM_ONLY; }
        let flags = self.component_query_flags(flags, user_id)?;
        let querying_uid = snapshot
            .uid_owners
            .normalize_calling_uid(raw_querying_uid)
            .map_err(|error| error.to_string())?;
        let manifests = snapshot.manifests.as_ref().ok_or_else(|| {
            "Package manifest authority is not complete for ActivityManager".to_owned()
        })?;
        let apps_filter = snapshot.apps_filter.as_ref().ok_or_else(|| {
            "Package AppsFilter authority is not complete for ActivityManager".to_owned()
        })?;
        let components = ComponentResolver::new(
            &snapshot.settings,
            manifests,
            &snapshot.user_states,
            apps_filter,
        )
        .query(&ComponentQuery {
            intent: resolved_intent.query(),
            kind,
            flags,
            user_id,
            calling_uid: querying_uid,
        });

        components
            .into_iter()
            .map(|component| {
                let setting = snapshot
                    .settings
                    .package(&component.package_name)
                    .ok_or_else(|| {
                        format!(
                            "resolved component package {:?} has no active Package setting",
                            component.package_name
                        )
                    })?;
                let package = snapshot
                    .packages
                    .package(&component.package_name)
                    .ok_or_else(|| {
                        format!(
                            "resolved component package {:?} has no derived runtime record",
                            component.package_name
                        )
                    })?;
                let user = snapshot
                    .user_states
                    .registry(user_id)
                    .ok_or_else(|| format!("Android user {user_id} has no Package state"))?;
                let user_state = user.state(&component.package_name);
                let manifest = manifests.package(&component.package_name).ok_or_else(|| {
                    format!(
                        "resolved component package {:?} has no parsed manifest",
                        component.package_name
                    )
                })?;
                let manifest_component = manifest
                    .components
                    .iter()
                    .find(|candidate| {
                        candidate.kind == kind && candidate.class_name == component.class_name
                    })
                    .ok_or_else(|| {
                        format!(
                            "resolved component {:?}/{} has no matching manifest component",
                            component.package_name, component.class_name
                        )
                    })?;
                let attribution_tags = manifest.attribution_tags.iter().cloned().collect();
                let process = manifest.processes.get(&component.process_name);
                let component_package_name = component.package_name.clone();
                let service_code = if kind == ComponentKind::Service {
                    // The framework Service uses the same resident code and system
                    // ProcessRecord as framework providers. It has no independent APP image.
                    if component_package_name == PLATFORM_PACKAGE_NAME
                        && component.process_name == "system"
                        && component.uid == SYSTEM_UID
                        && user_id == SYSTEM_USER_ID
                        && setting.is_system()
                        && component.component_flags & SERVICE_FLAG_ISOLATED_PROCESS == 0
                    {
                        Some(ComponentServiceCode {
                            runtime_path: SYSTEM_PROCESS_RUNTIME_PATH.to_owned(),
                            target_instruction_set: self.abi_environment
                                .process_instruction_set(setting.primary_cpu_abi())
                                .map_err(|error| format!(
                                    "framework Service has invalid selected ABI: {error}"))?,
                            native_image: None,
                        })
                    } else {
                        let (artifact, target_instruction_set) =
                            self.native_application_artifact(snapshot, &component_package_name)?;
                        Some(ComponentServiceCode {
                            runtime_path: artifact.runtime_executable_path().to_owned(),
                            target_instruction_set,
                            native_image: Some(ResolvedServiceNativeImage {
                                canonical_image_path: artifact.canonical_image_path().to_owned(),
                                image_id: artifact.image_id(),
                            }),
                        })
                    }
                } else {
                    None
                };
                Ok(OwnedResolvedComponent {
                    application_code_path: Some(setting.code_path().to_owned()),
            application_label_fields: application_label_fields(snapshot, &component_package_name, user_id)?,
                    computer: Arc::clone(&computer),
                    // Only the actual Service path needs this projection; do not expand other
                    // component queries or issue a second, potentially different Package read.
                    service_package: if kind == ComponentKind::Service {
                        let facts = loaded_package_facts(&component_package_name, manifest,
                            setting.has_shared_user(), setting.volume_uuid(), user_id)?;
                        let resource_query = super::resource_assets_consumer::PackageResourceAssetQuery::new(
                            &component_package_name, user_id, querying_uid, Some(snapshot.generation))?;
                        let resources = super::resource_assets_consumer::resource_assets_for_resolved_application(
                            snapshot, &self.package, &resource_query)?;
                        let base_configuration_split_indices = if resources.isolated_split_loading()
                            && !resources.splits().is_empty() {
                            Some(resources.split_dependencies().iter().find(|node| node.asset_index() == 0)
                                .ok_or("Package omitted the base split dependency node")?
                                .configuration_asset_indices().to_vec())
                        } else { None };
                        Some(ResolvedServicePackage {
            native_libraries: self.native_library_namespace_info(snapshot,manifest,setting,user_id)?,
                            network_security: ResolvedNetworkSecurityConfig {
                                flags: setting.public_flags(), private_flags: setting.private_flags(),
                                target_sdk: manifest.target_sdk_version,
                                config_resource: manifest.network_security_config_resource_id,
                                instant_app: user_state.instant_app, process_name: manifest.process_name.clone(),
                            },
                            application_classes: application_classes(manifest),
                            shared_uid: facts.shared_uid,
                            base_code_path: facts.base_code_path,
                            split_code_paths: facts.split_code_paths,
                            data_dir: facts.data_dir,
                            credential_protected_data_dir: facts.credential_protected_data_dir,
                            device_protected_data_dir: facts.device_protected_data_dir,
                            default_to_device_protected_storage: facts.default_to_device_protected_storage,
                            native_image: service_code.as_ref()
                                .ok_or("Service code host was not selected")?
                                .native_image.clone(),
                            base_resource_path: resources.base_resource_path().to_owned(),
                            split_resource_paths: resources.splits().iter()
                                .map(|split| split.resource_path().to_owned()).collect(),
                            shared_library_resource_paths: resources.shared_library_resource_paths().to_vec(),
                            // Package's OverlayPaths already contains legacy APK resourceDirs,
                            // preserving combinedOverlayPaths order without an OMS/idmap lookup.
                            overlay_paths: resources.overlay_paths()
                                .map_or_else(Vec::new, |paths| paths.overlay_paths().to_vec()),
                            base_configuration_split_indices,
                        })
                    } else { None },
                    application_info_flags: application_info_flags(snapshot, setting, user,
                        &component.package_name),
                    component,
                    package_generation: snapshot.generation,
                    long_version_code: manifest.version_code,
                    intent_filters: manifest_component.intent_filters.clone(),
                    persistent: setting.public_flags() & APPLICATION_FLAG_PERSISTENT != 0,
                    instant_app: user_state.instant_app,
                    debuggable: manifest.debuggable,
                    profileable_from_shell: manifest.profileable_from_shell,
                    system_app: setting.is_system(),
                    gwp_asan_mode: process
                        .filter(|process| process.gwp_asan_mode != -1)
                        .map(|process| process.gwp_asan_mode)
                        .unwrap_or(manifest.gwp_asan_mode),
                    memtag_mode: effective_memtag_mode(
                        process.map(|process| process.memtag_mode),
                        manifest.memtag_mode,
                    ),
                    allows_native_heap_pointer_tagging: allows_native_heap_pointer_tagging(
                        setting.private_flags(),
                    ),
                    service_code,
                    native_heap_zero_initialized: process
                        .filter(|process| process.native_heap_zero_initialized != -1)
                        .map(|process| process.native_heap_zero_initialized)
                        .unwrap_or(manifest.native_heap_zero_initialized),
                    denied_permissions: process
                        .map(|process| process.denied_permissions.iter().cloned().collect())
                        .unwrap_or_default(),
                    se_info: format!(
                        "{}{}:complete",
                        package.seinfo,
                        if user_state.instant_app {
                            ":ephemeralapp"
                        } else {
                            ""
                        }
                    ),
                    attribution_tags,
                })
            })
            .collect()
    }

    /// Resolves one explicit service and reports the candidate's own intent-filter result.
    ///
    /// This is the Package-side position of API-34
    /// `PackageManagerServiceUtils.applyEnforceIntentFilterMatching`: normal component
    /// availability, direct-Boot, instant-app, and AppsFilter checks have already run under the
    /// same fresh Package snapshot, while an explicit component's filters are examined only after
    /// it becomes a candidate. `None` for the match fact means the component has no filters, so
    /// AOSP deliberately leaves it eligible without a PlatformCompat lookup.
    pub(crate) fn resolve_explicit_service_with_intent_filter_match(
        &self,
        intent: &Intent,
        user_id: u32,
        calling_uid: u32,
    ) -> Result<Option<(ResolvedService, Option<bool>)>, String> {
        let Some(component) = self
            .resolve_components(
                intent,
                intent.mime_type.as_deref(),
                ComponentKind::Service,
                user_id,
                calling_uid,
                false,
                false,
            )?
            .into_iter()
            .next()
        else {
            return Ok(None);
        };
        let intent_filter_match = (!component.intent_filters.is_empty()).then(|| {
            component.intent_filters.iter().any(|filter| {
                native_framework::native_intent::intent_filter_match(filter, &intent.query(), false).is_some()
            })
        });
        Ok(Some((
            self.resolved_service(component, user_id)?,
            intent_filter_match,
        )))
    }

    fn resolved_service(
        &self,
        component: OwnedResolvedComponent,
        _user_id: u32,
    ) -> Result<ResolvedService, String> {
        let code = component.service_code.as_ref().ok_or_else(|| {
            "Service resolution lacks its selected code host facts".to_owned()
        })?;
        Ok(ResolvedService {
            application_code_path: component.application_code_path.clone(),
            application_label_fields: component.application_label_fields.clone(),
            loaded_package: component.service_package.clone().ok_or_else(|| {
                "Service resolution lacks its selected ApplicationInfo".to_owned()
            })?,
            application_info_flags: component.application_info_flags,
            component: ComponentName::new(
                component.component.package_name.clone(),
                component.component.class_name.clone(),
            ),
            package_generation: component.package_generation,
            long_version_code: component.long_version_code,
            alias_component: None,
            defining_package_name: component.component.package_name.clone(),
            defining_uid: component.component.uid,
            package_name: component.component.package_name.clone(),
            uid: component.component.uid,
            process_name: component.component.process_name.clone(),
            runtime_path: code.runtime_path.clone(),
            target_sdk_version: component.component.target_sdk_version,
            service_flags: component.component.component_flags,
            foreground_service_type: component.component.foreground_service_type,
            permission: component.component.permission.clone(),
            exported: component.component.exported,
            instant_app: component.instant_app,
            persistent: component.persistent,
            debuggable: component.debuggable,
            profileable_from_shell: component.profileable_from_shell,
            system_app: component.system_app,
            gwp_asan_mode: component.gwp_asan_mode,
            memtag_mode: component.memtag_mode,
            allows_native_heap_pointer_tagging: component.allows_native_heap_pointer_tagging,
            target_instruction_set: code.target_instruction_set.clone(),
            native_heap_zero_initialized: component.native_heap_zero_initialized,
            denied_permissions: component.denied_permissions.clone(),
            // No new ProcessList specialization occurs for the resident framework process.
            // Do not turn a ServiceInfo query into an unnecessary Permission GID call.
            gids: if code.native_image.is_none() { None } else {
                Some(self.process_gids_excluding(component.component.uid,
                    &component.denied_permissions)?)
            },
            se_info: component.se_info,
        })
    }

    fn process_gids(&self, uid: u32) -> Result<Vec<u32>, String> {
        self.process_gids_excluding(uid, &[])
    }

    fn process_gids_excluding(
        &self,
        uid: u32,
        denied_permissions: &[String],
    ) -> Result<Vec<u32>, String> {
        process_gids_excluding_from_source(self.permission_gids.as_ref(), uid, denied_permissions)
    }

    fn set_package_stopped_state_internal(
        &self,
        package_name: &str,
        stopped: bool,
        user_id: u32,
    ) -> Result<(), String> {
        set_package_stopped_state_internal(&self.package, package_name, stopped, user_id)
    }
}

fn java_string_hash(value: &str) -> i32 {
    value.encode_utf16().fold(0i32, |hash, unit| {
        hash.wrapping_mul(31).wrapping_add(i32::from(unit))
    })
}

fn component_name_java_hash(package_name: &str, class_name: &str) -> i32 {
    java_string_hash(package_name).wrapping_add(java_string_hash(class_name))
}

fn java_provider_authority_split(value: &str, delimiter: char) -> Vec<String> {
    if value.is_empty() {
        return vec![String::new()];
    }
    let mut values = value
        .split(delimiter)
        .map(str::to_owned)
        .collect::<Vec<_>>();
    while values.last().map(String::is_empty).unwrap_or(false) {
        values.pop();
    }
    values
}

fn component_query_flags(sources: &super::package_binder::MetadataSources, flags: u32,
    user_id: u32) -> Result<u32, String> {
    if flags & (MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE) != 0 { return Ok(flags); }
    let sources = sources.lock().map_err(|_| "Package metadata source lock poisoned".to_owned())?
        .clone().ok_or_else(|| "Package metadata sources missing before publication".to_owned())?;
    let unlocked = (sources.user_is_unlocking_or_unlocked)(user_id)?;
    Ok(flags | if unlocked { MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE }
        else { MATCH_DIRECT_BOOT_AWARE })
}

#[cfg(native_services_image)]
struct UriGrantPackageSnapshot {
    computer: Arc<super::computer::Computer>,
    sources: super::package_binder::MetadataSources,
}

#[cfg(native_services_image)]
impl crate::native_uri_grants::UriGrantPackageSnapshot for UriGrantPackageSnapshot {
    fn resolve_provider(&self, authority: &str, source_user_id: i32, calling_uid: u32)
        -> Result<Option<crate::native_uri_grants::UriGrantProviderFacts>, String> {
        use crate::native_uri_grants::{ProviderPathPermission, UriGrantProviderFacts};
        let user = u32::try_from(source_user_id).map_err(|error| error.to_string())?;
        let snapshot = &self.computer.state;
        if !snapshot.user_states.contains_user(user) { return Ok(None); }
        let flags = component_query_flags(&self.sources, 0x1000_0800, user)?;
        let caller = snapshot.uid_owners.normalize_calling_uid(
            i32::try_from(calling_uid).map_err(|error| error.to_string())?)
            .map_err(|error| error.to_string())?;
        let registry = ActivityManagerPackageConsumer::provider_registry(snapshot)?;
        let Some(index) = registry.authorities.get(authority).copied() else { return Ok(None); };
        let Some(metadata) = provider_metadata(snapshot, &registry.variants[index], user, flags)?
            else { return Ok(None); };
        if !metadata.matches(snapshot, flags, caller, user)? { return Ok(None); }
        let provider = metadata.provider;
        Ok(Some(UriGrantProviderFacts {
            package_generation: snapshot.generation,
            package_name: metadata.registered.package_name.clone(),
            class_name: metadata.registered.component.class_name.clone(),
            authorities: java_provider_authority_split(metadata.registered.registered_authority.as_deref()
                .ok_or_else(|| "resolved provider has no authority".to_owned())?, ';'),
            uid: metadata.uid,
            exported: metadata.registered.component.exported,
            read_permission: provider.read_permission.clone(),
            write_permission: provider.write_permission.clone(),
            path_permissions: provider.path_permissions.iter().map(|permission| ProviderPathPermission {
                pattern: permission.pattern.clone(), read_permission: permission.read_permission.clone(),
                write_permission: permission.write_permission.clone(),
            }).collect(),
            grant_uri_permissions: provider.grant_uri_permissions,
            force_uri_permissions: provider.force_uri_permissions,
            uri_permission_patterns: provider.uri_permission_patterns.clone(),
        }))
    }

    fn package_uid(&self, package: &str, user: i32, include_uninstalled: bool)
        -> Result<Option<u32>, String> {
        super::package_uid_from_snapshot(&self.computer.state, package,
            u32::try_from(user).map_err(|error| error.to_string())?, !include_uninstalled)
    }
}

#[cfg(native_services_image)]
impl crate::native_uri_grants::UriGrantPackageSource for ActivityManagerPackageConsumer {
    fn snapshot(&self) -> Result<Box<dyn crate::native_uri_grants::UriGrantPackageSnapshot>, String> {
        Ok(Box::new(UriGrantPackageSnapshot {
            computer: self.package.computer_snapshots.unfiltered(&self.package)?,
            sources: self.metadata_sources.clone(),
        }))
    }

    fn grant_implicit_access(&self, user: i32, recipient: u32, provider: u32, retain: bool)
        -> Result<(), String> {
        self.package.grant_implicit_access_null_intent(user,
            i32::try_from(recipient).map_err(|error| error.to_string())?,
            i32::try_from(provider).map_err(|error| error.to_string())?, false, retain)
            .map_err(|error| error.to_string())
    }
}

impl ContentProviderPackageFactsSource for ActivityManagerPackageConsumer {
    fn notify_provider_package_use(&self, package: &str) -> Result<(), String> {
        self.package.notify_package_use(package, 4 /* NOTIFY_PACKAGE_USE_CONTENT_PROVIDER */)
            .map(|_| ())
    }
    fn resolve_content_provider_for_access(
        &self,
        authority: &str,
        user_id: i32,
        calling_uid: i32,
    ) -> Result<Option<ContentProviderAccessInfo>, String> {
        // ContentProviderHelper.checkContentProviderAccess uses these explicit flags even
        // while the user is locked. MATCH_DISABLED_COMPONENTS is intentional here.
        const FLAGS: u32 = 0x0000_0400 | 0x0000_0800 | 0x0000_0200
            | MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE;
        let user_id = u32::try_from(user_id)
            .map_err(|_| format!("Invalid userId {user_id}"))?;
        let snapshot = self.package.snapshot.read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        if !snapshot.user_states.contains_user(user_id) {
            return Ok(None);
        }
        let calling_uid = snapshot.uid_owners.normalize_calling_uid(calling_uid)
            .map_err(|error| error.to_string())?;
        let registry = Self::provider_registry(&snapshot)?;
        let Some(index) = registry.authorities.get(authority).copied() else {
            return Ok(None);
        };
        let Some(metadata) = provider_metadata(&snapshot, &registry.variants[index], user_id, FLAGS)?
            else { return Ok(None); };
        if !metadata.matches(&snapshot, FLAGS, calling_uid, user_id)? {
            return Ok(None);
        }
        Ok(Some(ContentProviderAccessInfo {
            class_name: metadata.registered.component.class_name.clone(),
            authority: metadata.registered.registered_authority.clone(),
            uid: metadata.uid,
            exported: metadata.registered.component.exported,
            read_permission: metadata.provider.read_permission.clone(),
            write_permission: metadata.provider.write_permission.clone(),
            path_permissions: metadata.provider.path_permissions.clone(),
        }))
    }

    fn get_package_info_providers(
        &self,
        package_name: &str,
        flags: u32,
        user_id: u32,
        calling_uid: i32,
    ) -> Result<Option<Vec<PackageContentProviderInfo>>, String> {
        const GET_PROVIDERS: u32 = 0x0000_0008;
        if flags != (GET_PROVIDERS | MATCH_DIRECT_BOOT_UNAWARE) {
            return Err("unlock Provider PackageInfo flags differ from the original call".into());
        }
        let snapshot = self.package.snapshot.read()
            .map_err(|_| "Package snapshot read lock poisoned for unlock providers".to_owned())?;
        if !snapshot.user_states.contains_user(user_id) {
            return Ok(None);
        }
        // getPackageInfoInternal resolves renamed/static-library names before visibility, and
        // null PackageInfo is distinct from a present package with no ProviderInfo array.
        let internal_name = snapshot.resolve_internal_package_name(
            package_name, None, calling_uid)?;
        let Some(manifest) = snapshot.manifests.as_ref()
            .and_then(|manifests| manifests.package(&internal_name)) else {
            return Ok(None);
        };
        if snapshot.packages.package(&internal_name).is_none()
            || snapshot.settings.package(&internal_name).is_none()
            || snapshot.filter_shared_library_metadata(&internal_name, calling_uid, user_id)?
            || snapshot.visibility().map_err(|error| error.to_string())?.filter_app_access(
                &internal_name, calling_uid, user_id, false)
                .map_err(|error| error.to_string())?
            || !snapshot.user_states.is_available_for_installed_query(user_id, &internal_name)
        {
            return Ok(None);
        }
        let query = ContentProviderQuery {
            expected_package_generation: Some(snapshot.generation),
            process_name: None,
            uid: None,
            required_meta_data_key: None,
            user_id,
            calling_uid,
            flags,
            isolated_process: false,
            sdk_sandbox_process: false,
        };
        let mut providers = Vec::new();
        for component in &manifest.components {
            if component.kind != ComponentKind::Provider {
                continue;
            }
            let provider = component.provider.as_ref().ok_or_else(|| format!(
                "provider component {}/{} lost its declaration",
                internal_name, component.class_name))?;
            // PackageInfoUtils iterates ParsedPackage.getProviders(), not ComponentResolver's
            // global authority variants or initOrder index. Keep original declaration order
            // and the raw ProviderInfo.authority even for unregistered/duplicate authorities.
            let registered = RegisteredProvider {
                package_name: internal_name.clone(),
                component: RegisteredProviderComponent::new(component, provider),
                registered_authority: Some(provider.raw_authority.clone()),
                syncable: provider.syncable,
            };
            let Some(metadata) = provider_metadata(&snapshot, &registered, user_id, flags)? else {
                continue;
            };
            if let Some(info) = self.provider_launch_fact(
                &snapshot, metadata, &query, true)? {
                providers.push(info);
            }
        }
        Ok(Some(providers))
    }

    fn take_system_content_provider_batch(
        &self,
        system_process: &SystemProcessStartProjection,
    ) -> Result<SystemContentProviderPackageBatch, String> {
        if system_process.package_generation == 0
            || system_process.process.key.process_name != "system"
            || system_process.process.key.uid != SYSTEM_UID
            || system_process.process.start_uid != SYSTEM_UID
            || system_process.process.package_uid != SYSTEM_UID
            || system_process.process.package_name != PLATFORM_PACKAGE_NAME
            || system_process.process.user_id != SYSTEM_USER_ID
            || !system_process.process.persistent
            || system_process.process.isolated
            || system_process.process.sdk_sandbox
        {
            return Err(
                "system ContentProvider batch is not joined to Package's system-process projection"
                    .to_owned(),
            );
        }
        if self
            .system_content_provider_batch_taken
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err("system ContentProvider Package batch was already taken".to_owned());
        }

        // Original generateApplicationProvidersLocked flags. The shared Package query below
        // performs updateFlagsForComponent against UserManagerInternal, including this system
        // batch; selecting a system ProcessRecord does not move User's state into AMS.
        let flags = 0x1000_0c00;
        let query = ContentProviderQuery {
            expected_package_generation: Some(system_process.package_generation),
            process_name: Some("system".to_owned()),
            uid: Some(SYSTEM_UID),
            required_meta_data_key: None,
            user_id: SYSTEM_USER_ID,
            calling_uid: i32::try_from(SYSTEM_UID)
                .map_err(|_| "system UID exceeds the signed Package query range".to_owned())?,
            flags,
            isolated_process: false,
            sdk_sandbox_process: false,
        };
        self.query_content_providers(&query)
            .map(SystemContentProviderPackageBatch::from_query)
    }

    fn system_content_provider_batch_is_current(
        &self,
        batch: &SystemContentProviderPackageBatch,
    ) -> Result<bool, String> {
        self.content_provider_generation_is_current(batch.package_generation)
    }

    fn resolve_content_provider(
        &self,
        authority: &str,
        query: &ContentProviderQuery,
    ) -> Result<Option<PackageContentProviderInfo>, String> {
        if query.isolated_process || query.sdk_sandbox_process {
            return Ok(None);
        }
        // Keep the original snapped Computer alive, with no Package snapshot lock held while
        // updateFlags calls the live User owner (and, for stopping/shutdown, Storage).
        let computer = self.package.computer_snapshots.unfiltered(&self.package)?;
        let snapshot = &computer.state;
        if query
            .expected_package_generation
            .map_or(false, |generation| generation != snapshot.generation)
        {
            return Err(format!(
                "content-provider generation {:?} is stale; live Package generation is {}",
                query.expected_package_generation, snapshot.generation
            ));
        }
        if !snapshot.user_states.contains_user(query.user_id) {
            return Ok(None);
        }
        let mut query = query.clone();
        query.flags = self.component_query_flags(query.flags, query.user_id)?;
        query.calling_uid = snapshot
            .uid_owners
            .normalize_calling_uid(query.calling_uid)
            .map_err(|error| error.to_string())?;
        let registry = Self::provider_registry(snapshot)?;
        let Some(index) = registry.authorities.get(authority).copied() else {
            return Ok(None);
        };
        self.provider_fact(snapshot, &registry.variants[index], &query)
    }

    fn query_content_providers(
        &self,
        query: &ContentProviderQuery,
    ) -> Result<ContentProviderPackageBatch, String> {
        // As with resolveContentProvider, retain one snapped Computer but no Package data
        // lock across the same UserManagerInternal getter.
        let computer = self.package.computer_snapshots.unfiltered(&self.package)?;
        let snapshot = &computer.state;
        if query
            .expected_package_generation
            .map_or(false, |generation| generation != snapshot.generation)
        {
            return Err(format!(
                "content-provider generation {:?} is stale; live Package generation is {}",
                query.expected_package_generation, snapshot.generation
            ));
        }
        if query.isolated_process || query.sdk_sandbox_process {
            return ContentProviderPackageBatch::new(snapshot.generation, Vec::new());
        }
        if !snapshot.user_states.contains_user(query.user_id) {
            return ContentProviderPackageBatch::new(snapshot.generation, Vec::new());
        }
        let mut query = query.clone();
        query.flags = self.component_query_flags(query.flags, query.user_id)?;
        query.calling_uid = snapshot
            .uid_owners
            .normalize_calling_uid(query.calling_uid)
            .map_err(|error| error.to_string())?;
        let registry = Self::provider_registry(snapshot)?;
        let mut result = Vec::new();
        for (_, _, index) in &registry.query_components {
            let registered = &registry.variants[*index];
            if registered.registered_authority.is_none()
                || query
                    .process_name
                    .as_deref()
                    .map_or(false, |name| name != registered.component.process_name.as_ref())
                || query.required_meta_data_key.as_ref().map_or(false, |key| {
                    !registered.component.meta_data.contains_key(key)
                })
            {
                continue;
            }
            if let (Some(_), Some(uid)) = (query.process_name.as_ref(), query.uid) {
                let setting = snapshot
                    .settings
                    .package(&registered.package_name)
                    .ok_or_else(|| {
                        format!(
                            "provider package {:?} has no Package setting",
                            registered.package_name
                        )
                    })?;
                if uid % PER_USER_RANGE != setting.app_id() % PER_USER_RANGE {
                    continue;
                }
            }
            if let Some(fact) = self.provider_fact(snapshot, registered, &query)? {
                result.push(fact);
            }
        }
        // Rust's slice sort is stable, preserving ComponentResolver's reverse ArrayMap order for
        // equal initOrder values exactly as Collections.sort does in API 34.
        result.sort_by_cached_key(|fact| std::cmp::Reverse(fact.init_order));
        ContentProviderPackageBatch::new(snapshot.generation, result)
    }

    fn content_provider_process_gids(
        &self,
        provider: &PackageContentProviderInfo,
    ) -> Result<ContentProviderProcessGids, String> {
        {
            let snapshot = self
                .package
                .snapshot
                .read()
                .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
            self.validate_provider_process_gid_request(&snapshot, provider)?;
        }
        // Permission is an independent owner and must never be called while Package's snapshot
        // lock is held. Reuse the exact process-GID projection already shared by service/process
        // starts, then reject the result if Package moved to another generation meanwhile.
        let gids =
            self.process_gids_excluding(provider.uid, &provider.process.denied_permissions)?;
        {
            let snapshot = self
                .package
                .snapshot
                .read()
                .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
            if snapshot.generation != provider.package_generation {
                return Err(format!(
                    "Package generation changed from {} to {} while resolving provider process GIDs",
                    provider.package_generation, snapshot.generation
                ));
            }
        }
        ContentProviderProcessGids::new(provider, gids)
    }

    fn content_provider_generation_is_current(&self, generation: u64) -> Result<bool, String> {
        let snapshot = self
            .package
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        Ok(generation != 0 && generation == snapshot.generation)
    }
}

impl PackageProcessStartabilitySource for ActivityManagerPackageConsumer {
    fn check_process_package_startable(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<PackageProcessStartabilityReceipt, CallbackFailure> {
        ActivityManagerPackageConsumer::check_process_package_startable(self, package_name, user_id)
    }

    fn revalidate_process_package_startable(
        &self,
        receipt: &PackageProcessStartabilityReceipt,
    ) -> Result<(), CallbackFailure> {
        ActivityManagerPackageConsumer::revalidate_process_package_startable(self, receipt)
    }
}

impl PackageExternalStorageServiceFactsSource for ActivityManagerPackageConsumer {
    fn supports_external_storage(
        &self,
        service_package_name: Option<&str>,
        user_id: u32,
    ) -> Result<bool, String> {
        {
            let snapshot = self
                .package
                .snapshot
                .read()
                .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
            if !snapshot.user_states.contains_user(user_id) {
                return Ok(false);
            }
        }
        let flags = if self.users.is_user_unlocking_or_unlocked(user_id)? {
            MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE
        } else { MATCH_DIRECT_BOOT_AWARE };
        let snapshot = self.package.snapshot.read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        // resolveService is a query, not ActiveServices' process-launch projection. In
        // particular the pre-init unrestricted package query must not require APP artifacts.
        Ok(!Self::external_storage_service_candidates(&snapshot, service_package_name,
            user_id, flags)?.is_empty())
    }

    fn discover_external_storage_provider(&self) -> Result<Option<SystemContentProviderMetadata>, CallbackFailure> {
        // StorageSessionController consumes ProviderInfo metadata, not getContentProvider's
        // eventual ProcessRecord/LoadedApk launch seed. Reuse the SAME existing metadata stage
        // and exact original flags; absence/disabled/visibility remain real query results.
        self.package.system_provider_metadata("media",
            MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE | MATCH_SYSTEM_ONLY)
            .map_err(external_storage_native_failure)
    }

    fn resolve_external_storage_service(
        &self,
        query: &PackageExternalStorageServiceQuery,
    ) -> Result<
        Option<(
            PackageExternalStorageServiceFacts,
            PackageExternalStorageServiceReceipt,
        )>,
        CallbackFailure,
    > {
        let Some(facts) = self.external_storage_service_projection(query)
            .map_err(external_storage_native_failure)? else { return Ok(None); };
        let receipt = PackageExternalStorageServiceReceipt {
            authority_identity: Arc::downgrade(&self.package.snapshot),
            package_generation: facts.package_generation,
            connection_user_id: facts.connection_user_id,
            package_name: facts.package_name.clone(),
            component: facts.component.clone(),
            service_uid: facts.service_uid,
        };
        Ok(Some((facts, receipt)))
    }

    fn external_storage_service_facts_are_current(
        &self,
        facts: &PackageExternalStorageServiceFacts,
        receipt: &PackageExternalStorageServiceReceipt,
    ) -> Result<bool, String> {
        if facts.package_generation == 0
            || receipt.package_generation != facts.package_generation
            || receipt.connection_user_id != facts.connection_user_id
            || receipt.package_name != facts.package_name
            || receipt.component != facts.component
            || receipt.service_uid != facts.service_uid
            || !Weak::ptr_eq(
                &receipt.authority_identity,
                &Arc::downgrade(&self.package.snapshot),
            )
        {
            return Ok(false);
        }
        {
            let snapshot = self
                .package
                .snapshot
                .read()
                .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
            if snapshot.generation != facts.package_generation {
                return Ok(false);
            }
        }
        let query = PackageExternalStorageServiceQuery::new(
            facts.package_name.clone(),
            facts.connection_user_id,
            facts.package_generation,
        )?;
        Ok(self.external_storage_service_projection(&query)?.as_ref() == Some(facts))
    }
}

impl ApplicationBindPackageFactsSource for ActivityManagerPackageConsumer {
    fn resolve_application_bind_package(
        &self,
        query: &ApplicationBindPackageQuery,
    ) -> Result<ApplicationBindPackageProjection, String> {
        let snapshot = self
            .package
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        self.application_bind_package_projection(&snapshot, query)
    }

    fn application_bind_package_is_current(
        &self,
        projection: &ApplicationBindPackageProjection,
    ) -> Result<bool, String> {
        if projection.package_generation == 0 {
            return Ok(false);
        }
        let snapshot = self
            .package
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        if snapshot.generation != projection.package_generation {
            return Ok(false);
        }
        let query = ApplicationBindPackageQuery {
            process_name: projection.process_name.clone(),
            package_name: projection.package_name.clone(),
            process_uid: projection.process_uid,
            package_uid: projection.package_uid,
            user_id: projection.user_id,
            isolated: projection.isolated,
            sdk_sandbox: projection.sdk_sandbox,
            expected_package_generation: Some(projection.package_generation),
        };
        // createTimestamp belongs to the already-generated ApplicationInfo object, not the
        // immutable Package snapshot. Revalidation compares every Package fact against a fresh
        // generation while retaining the original object's timestamp for bindApplication.
        let mut current = self.application_bind_package_projection(&snapshot, &query)?;
        current.application_info_create_timestamp = projection.application_info_create_timestamp;
        Ok(current == *projection)
    }
}

impl BackupAgentProcessStartPackageFactsSource for ActivityManagerPackageConsumer {
    fn resolve_backup_agent_process_start(
        &self,
        query: &BackupAgentProcessStartQuery,
    ) -> Result<Option<PackageBackupAgentProcessStartProjection>, String> {
        let snapshot = self
            .package
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        self.backup_agent_process_start_projection(&snapshot, query)
    }

    fn backup_agent_process_start_spec(
        &self,
        projection: &PackageBackupAgentProcessStartProjection,
    ) -> Result<ProcessStartSpec, String> {
        {
            let snapshot = self
                .package
                .snapshot
                .read()
                .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
            self.validate_backup_agent_process_start_projection(&snapshot, projection)?;
        }
        // Permission is an independent owner. As with provider and ordinary component starts,
        // it must be called after Package's read lock is released.
        let spec = self.process_start_spec_from_package_facts(&projection.process)?;
        {
            let snapshot = self
                .package
                .snapshot
                .read()
                .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
            self.validate_backup_agent_process_start_projection(&snapshot, projection)?;
        }
        Ok(spec)
    }

    fn backup_agent_process_start_is_current(
        &self,
        projection: &PackageBackupAgentProcessStartProjection,
    ) -> Result<bool, String> {
        if projection.package_generation == 0 {
            return Ok(false);
        }
        let snapshot = self
            .package
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        if snapshot.generation != projection.package_generation {
            return Ok(false);
        }
        let query = BackupAgentProcessStartQuery {
            package_name: projection.process.package_name.clone(),
            target_user_id: projection.target_user_id,
            instantiated_user_id: projection.instantiated_user_id,
            expected_package_generation: Some(projection.package_generation),
        };
        Ok(self
            .backup_agent_process_start_projection(&snapshot, &query)?
            .as_ref()
            == Some(projection))
    }
}

impl BackupAgentSingletonPackageSource for ActivityManagerPackageConsumer {
    fn resolve_backup_agent_singleton_package(
        &self,
        query: &BackupAgentSingletonPackageQuery,
    ) -> Result<BackupAgentSingletonPackageProjection, String> {
        let snapshot = self
            .package
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        self.backup_agent_singleton_package_projection(&snapshot, query)
    }

    fn backup_agent_singleton_package_is_current(
        &self,
        projection: &BackupAgentSingletonPackageProjection,
    ) -> Result<bool, String> {
        if projection.package_generation == 0 {
            return Ok(false);
        }
        let snapshot = self
            .package
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        if snapshot.generation != projection.package_generation {
            return Ok(false);
        }
        let query = BackupAgentSingletonPackageQuery {
            package_name: projection.package_name.clone(),
            target_user_id: projection.target_user_id,
            expected_package_generation: Some(projection.package_generation),
        };
        Ok(self.backup_agent_singleton_package_projection(&snapshot, &query)? == *projection)
    }
}

impl ProcessIsolatedUidSource for ActivityManagerPackageConsumer {
    fn isolated_uid_mapped(&self, isolated_uid: u32, owner_uid: u32) -> Result<(), String> {
        let isolated_uid = i32::try_from(isolated_uid)
            .map_err(|_| format!("isolated UID {isolated_uid} exceeds the signed range"))?;
        let owner_uid = i32::try_from(owner_uid)
            .map_err(|_| format!("owner UID {owner_uid} exceeds the signed range"))?;
        self.package.mutation_lock.with_lock(|| {
            let mut snapshot = self
                .package
                .snapshot
                .write()
                .map_err(|_| "Package snapshot write lock poisoned".to_owned())?;
            snapshot
                .uid_owners
                .add_isolated_uid(isolated_uid, owner_uid)
                .map_err(|error| error.to_string())?;
            // WatchedSparseIntArray.put always reports onChanged, including equal values.
            snapshot.on_computer_state_changed();
            Ok(())
        })
    }

    fn isolated_uid_unmapped(&self, isolated_uid: u32) {
        let Ok(isolated_uid) = i32::try_from(isolated_uid) else {
            return;
        };
        self.package.mutation_lock.with_lock(|| {
            if let Ok(mut snapshot) = self.package.snapshot.write() {
                if snapshot.uid_owners.remove_isolated_uid(isolated_uid) {
                    snapshot.on_computer_state_changed();
                }
            }
        });
    }
}

impl BroadcastPackageSource for ActivityManagerPackageConsumer {
    fn check_permission(
        &self,
        permission_name: &str,
        package_name: &str,
        user_id: i32,
    ) -> binder::Result<i32> {
        // PMS.checkPermission delegates without a Package snapshot lock. Permission
        // may resolve the package again, retaining the original Binder caller.
        self.permission_queries.check_package_permission(
            Some(package_name),
            Some(permission_name),
            user_id,
        )
    }

    fn package_belongs_to_uid(&self, package_name: &str, uid: u32) -> Result<bool, String> {
        package_belongs_to_uid(&self.package, package_name, uid)
    }

    fn is_protected_broadcast(&self, action: Option<&str>) -> Result<bool, String> {
        let action = action.map(|action| action.to_utf16_vec());
        self.package.is_protected_broadcast_utf16(action.as_deref())
    }

    fn is_package_instant_app(&self, package_name: &str, user_id: u32) -> Result<bool, String> {
        let snapshot = self
            .package
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        if snapshot.settings.package(package_name).is_none()
            || snapshot.packages.package(package_name).is_none()
        {
            return Ok(false);
        }
        Ok(snapshot
            .user_states
            .state(user_id, package_name)
            .map(|state| state.installed && state.instant_app)
            .unwrap_or(false))
    }

    fn is_package_available(&self, package_name: &str, user_id: u32) -> Result<bool, String> {
        let snapshot = self
            .package
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        if snapshot.settings.package(package_name).is_none()
            || snapshot.packages.package(package_name).is_none()
        {
            return Ok(false);
        }
        let Some(user_state) = snapshot.user_states.registry(user_id) else {
            return Ok(false);
        };
        Ok(user_state.state(package_name).installed && !user_state.is_hidden(package_name))
    }

    fn resolve_receivers(
        &self,
        intent: &Intent,
        resolved_type: Option<&str>,
        calling_uid: u32,
        user_id: u32,
    ) -> Result<Vec<ResolvedBroadcastReceiver>, String> {
        self.resolve_components(
            intent,
            resolved_type,
            ComponentKind::Receiver,
            user_id,
            calling_uid,
            true,
            false,
        )?
        .into_iter()
        .map(|component| {
            let package_name = &component.component.package_name;
            let version_code = component
                .computer
                .state
                .settings
                .package(package_name)
                .ok_or_else(|| {
                    format!("resolved receiver package {package_name:?} lost its query setting")
                })?
                .version_code();
            let process = ProcessRecordCreationInfo {
                key: ProcessKey::new(
                    component.component.process_name.clone(),
                    component.component.uid,
                ),
                application_info_flags: component.application_info_flags,
                application_code_path: component.application_code_path.clone(),
            application_label_fields: component.application_label_fields.clone(),
                start_uid: component.component.uid,
                package_uid: component.component.uid,
                package_name: package_name.clone(),
                user_id,
                target_sdk_version: component.component.target_sdk_version,
                long_version_code: Some(version_code),
                debuggable: component.debuggable,
                profileable_from_shell: component.profileable_from_shell,
                persistent: component.persistent,
                isolated: false,
                sdk_sandbox: false,
            };
            Ok(ResolvedBroadcastReceiver {
                component: ComponentName::new(
                    component.component.package_name.clone(),
                    component.component.class_name.clone(),
                ),
                package_generation: component.package_generation,
                process,
                permission: component.component.permission.clone(),
                exported: component.component.exported,
                visible_to_instant_app: component.component.visible_to_instant_apps,
                instant_app: component.instant_app,
                priority: component.component.priority,
                persistent: component.persistent,
                receiver_flags: component.component.component_flags,
                attribution_tags: component.attribution_tags.clone(),
                launch: Arc::new(PackageReceiverLaunchSource {
                    component,
                    user_id,
                    permission_gids: Arc::clone(&self.permission_gids),
                    abi_environment: Arc::clone(&self.abi_environment),
                }),
            })
        })
        .collect()
    }

    fn set_package_stopped_state(
        &self,
        package_name: &str,
        stopped: bool,
        user_id: u32,
    ) -> Result<(), String> {
        self.set_package_stopped_state_internal(package_name, stopped, user_id)
    }
}

impl crate::native_activity_manager_runtime::services::ServiceKnownInstallerSource
    for ActivityManagerPackageConsumer
{
    fn system_user_installer_package_names(&self) -> Result<Vec<String>, String> {
        // Same live KnownPackages/ComputerEngine filter used by other PMS consumers. Keep
        // Binder caller identity and the configured required-installer name with Package.
        self.package
            .permission_known_package_names(super::PackageKnownPackage::Installer)
    }
}

impl ServicePackageSource for ActivityManagerPackageConsumer {
    fn notify_package_use_for_service(&self, package_name: &str)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.package.notify_package_use(package_name, 1 /* NOTIFY_PACKAGE_USE_SERVICE */)
            .map(|_| ()).map_err(|message|
                native_framework::native_handler_runtime::CallbackFailure::new(
                    std::io::Error::new(std::io::ErrorKind::Other, message)))
    }

    fn is_device_provisioning_package(&self, package_name: &str) -> Result<bool, String> {
        Ok(package_name == self.device_provisioning_package.as_ref())
    }

    fn package_belongs_to_uid(&self, package_name: &str, uid: u32) -> Result<bool, String> {
        <Self as BroadcastPackageSource>::package_belongs_to_uid(self, package_name, uid)
    }

    fn package_uid_for_user(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<Option<u32>, String> {
        let snapshot = self
            .package
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        let Some(setting) = snapshot.settings.package(package_name) else {
            return Ok(None);
        };
        if snapshot.packages.package(package_name).is_none()
            || !snapshot
                .user_states
                .registry(user_id)
                .map(|registry| registry.state(package_name).installed)
                .unwrap_or(false)
        {
            return Ok(None);
        }
        user_id
            .checked_mul(PER_USER_RANGE)
            .and_then(|base| base.checked_add(setting.app_id()))
            .map(Some)
            .ok_or_else(|| format!("Android UID overflow for u{user_id} {package_name}"))
    }

    fn resolve_service(
        &self,
        intent: &Intent,
        user_id: u32,
        calling_uid: u32,
        allow_instant: bool,
    ) -> Result<Option<ResolvedService>, String> {
        let Some(component) = self
            .resolve_components(
                intent,
                intent.mime_type.as_deref(),
                ComponentKind::Service,
                user_id,
                calling_uid,
                false,
                allow_instant,
            )?
            .into_iter()
            .next()
        else {
            return Ok(None);
        };
        self.resolved_service(component, user_id).map(Some)
    }

    fn set_package_stopped_state_for_service(
        &self,
        package_name: &str,
        stopped: bool,
        user_id: u32,
    ) -> Result<(), ServicePackageStoppedStateError> {
        self.set_package_stopped_state_for_ams(package_name, stopped, user_id as i32)
            .map_err(|error| ServicePackageStoppedStateError::Original(error.into_callback_failure()))
    }
}

impl PendingIntentPackageSource for ActivityManagerPackageConsumer {
    fn package_belongs_to_uid(&self, package_name: &str, uid: u32) -> Result<bool, String> {
        <Self as BroadcastPackageSource>::package_belongs_to_uid(self, package_name, uid)
    }

    fn filter_app_access(
        &self,
        package_name: &str,
        calling_uid: u32,
        target_user_id: u32,
    ) -> Result<bool, String> {
        self.package
            .appops_filter_app_access(package_name, calling_uid, target_user_id)
    }
}

impl ProcessPackageVisibilitySource for ActivityManagerPackageConsumer {
    fn filter_app_access_uid(&self, uid: i32, calling_uid: i32)
        -> Result<bool, native_framework::native_handler_runtime::CallbackFailure> {
        self.package.filter_app_access_uid(uid, calling_uid)
    }

    fn filter_app_access(
        &self,
        package_name: &str,
        calling_uid: u32,
        target_user_id: u32,
    ) -> Result<bool, String> {
        self.package
            .appops_filter_app_access(package_name, calling_uid, target_user_id)
    }

    fn is_package_frozen(&self, package_name: &str, _uid: u32, _user_id: u32) -> bool {
        self.package.is_package_frozen(package_name)
    }
}

impl ActivityManagerAssociationPackageSource for ActivityManagerPackageConsumer {
    fn is_package_debuggable(&self, package_name: &str) -> Result<bool, String> {
        let snapshot = self
            .package
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        Ok(snapshot
            .packages
            .package(package_name)
            .map(|package| package.debuggable)
            .unwrap_or(false))
    }
}

impl IntentFirewallPackageSource for ActivityManagerPackageConsumer {
    fn is_uid_privileged(&self, uid: u32) -> Result<bool, String> {
        let mut app_id = uid % PER_USER_RANGE;
        if (20_000..=29_999).contains(&app_id) {
            app_id -= 10_000;
        }
        let snapshot = self
            .package
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        Ok(snapshot
            .packages
            .packages_for_app_id(app_id)
            .iter()
            .filter_map(|package_name| snapshot.settings.package(package_name))
            .any(|setting| setting.is_privileged()))
    }

    fn package_app_id(&self, package_name: &str) -> Result<Option<u32>, String> {
        let snapshot = self
            .package
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        Ok(snapshot
            .settings
            .package(package_name)
            .map(|setting| setting.app_id()))
    }

    fn signatures_match(&self, first_uid: u32, second_uid: u32) -> Result<bool, String> {
        let snapshot = self
            .package
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        let Some(first) = signing_facts(&snapshot, first_uid % PER_USER_RANGE) else {
            return Ok(false);
        };
        let Some(second) = signing_facts(&snapshot, second_uid % PER_USER_RANGE) else {
            return Ok(false);
        };
        if signatures_equal(&first.current, &second.current) {
            return Ok(true);
        }
        let first_compat = first
            .past
            .first()
            .map(|certificate| vec![certificate.clone()])
            .unwrap_or(first.current);
        let second_compat = second
            .past
            .first()
            .map(|certificate| vec![certificate.clone()])
            .unwrap_or(second.current);
        Ok(signatures_equal(&first_compat, &second_compat))
    }

    fn packages_for_uid(&self, uid: u32) -> Result<Vec<String>, String> {
        let user_id = uid / PER_USER_RANGE;
        let app_id = uid % PER_USER_RANGE;
        let snapshot = self
            .package
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        Ok(snapshot
            .packages
            .packages_for_app_id(app_id)
            .iter()
            .filter(|package_name| {
                snapshot
                    .user_states
                    .state(user_id, package_name)
                    .map(|state| state.installed)
                    .unwrap_or(false)
            })
            .cloned()
            .collect())
    }
}

struct SigningFacts {
    current: Vec<CertificateBytes>,
    past: Vec<CertificateBytes>,
}

fn signing_facts(snapshot: &super::PackageSnapshot, app_id: u32) -> Option<SigningFacts> {
    if let Some(shared_user_name) = snapshot.settings.shared_user_name(app_id) {
        let shared_user = snapshot.settings.shared_user(shared_user_name)?;
        return Some(SigningFacts {
            current: shared_user.current_signing_certificates().to_vec(),
            past: shared_user.past_signing_certificates().to_vec(),
        });
    }
    let package_name = snapshot.packages.packages_for_app_id(app_id).first()?;
    let setting = snapshot.settings.package(package_name)?;
    Some(SigningFacts {
        current: setting.current_signing_certificates().to_vec(),
        past: setting.past_signing_certificates().to_vec(),
    })
}

fn signatures_equal(first: &[CertificateBytes], second: &[CertificateBytes]) -> bool {
    !first.is_empty()
        && first.len() == second.len()
        && first.iter().all(|certificate| second.contains(certificate))
        && second.iter().all(|certificate| first.contains(certificate))
}

#[cfg(test)]
mod persistent_process_start_tests {
    use super::*;

    struct PermissionGids { fail_uid: bool, fail_denied: bool }

    impl ActivityManagerPermissionGidSource for PermissionGids {
        fn permission_gids_for_uid(&self, _uid: u32) -> Result<Vec<u32>, String> {
            if self.fail_uid { Err("uid GIDs unavailable".into()) }
            else { Ok(vec![3003, 3004]) }
        }

        fn permission_gids(&self, _permission: &str, _user_id: u32)
            -> Result<Vec<u32>, String> {
            if self.fail_denied { Err("denied permission GIDs unavailable".into()) }
            else { Ok(vec![3004]) }
        }
    }

    #[test]
    fn only_permission_producer_failures_take_persistent_catch_edge() {
        let denied = ["android.permission.TEST".to_owned()];
        let uid_error = process_gids_excluding_from_source_classified(
            &PermissionGids { fail_uid: true, fail_denied: false }, 10_000, &denied);
        assert!(matches!(uid_error,
            Err(PersistentProcessStartError::PermissionGidsProducer(_))));
        let denied_error = process_gids_excluding_from_source_classified(
            &PermissionGids { fail_uid: false, fail_denied: true }, 10_000, &denied);
        assert!(matches!(denied_error,
            Err(PersistentProcessStartError::PermissionGidsProducer(_))));
        let gids = process_gids_excluding_from_source_classified(
            &PermissionGids { fail_uid: false, fail_denied: false }, 10_000, &denied).unwrap();
        assert_eq!(gids, vec![3003, 50_000, 20_000, 9_997]);
    }
}

#[cfg(test)]
mod provider_tests {
    use super::*;
    use crate::native_package_state::manifest::ManifestProvider;

    fn provider_component(
        class_name: &str,
        raw_authority: &str,
        segments: &[&str],
        syncable: bool,
    ) -> ManifestComponent {
        ManifestComponent {
            kind: ComponentKind::Provider,
            class_name: class_name.to_owned(),
            process_name: "provider.pkg".into(),
            enabled: true,
            direct_boot_aware: false,
            flags: 0,
            foreground_service_type: 0,
            service_presentation: None,
            activity_theme_resource_id: 0,
            activity_launch_mode: 0,
            activity_document_launch_mode: 0,
            activity_max_recents: 8,
            activity_persistable_mode: 0,
            activity_screen_orientation: -1,
            activity_resize_mode: 4,
            // This fixture is a provider, not an Activity's parsed configuration policy.
            activity_soft_input_mode: 0,
            activity_config_changes: 0,
            activity_color_mode: 0,
            activity_ui_options: 0,
            activity_required_display_category: None,
            activity_lock_task_launch_mode: 0,
            activity_requested_vr_component: None,
            activity_task_affinity: None,
            activity_target_activity: None,
            activity_rotation_animation: -1,
            activity_private_flags: 0,
            activity_icon_resource_id: 0,
            activity_window_layout: None,
            activity_max_aspect_ratio_bits: 0,
            activity_supports_size_changes: false,
            activity_min_aspect_ratio_bits: 0,
            activity_parent_activity_name: None,
            permission: None,
            meta_data: Default::default(),
            label_resource_id: 0,
            non_localized_label: None,
            exported: true,
            visible_to_instant_apps: false,
            authorities: segments
                .iter()
                .filter(|authority| !authority.is_empty())
                .map(|authority| (*authority).to_owned())
                .collect(),
            provider: Some(Arc::new(ManifestProvider {
                raw_authority: raw_authority.to_owned(),
                authority_segments: segments
                    .iter()
                    .map(|authority| (*authority).to_owned())
                    .collect(),
                read_permission: None,
                write_permission: None,
                grant_uri_permissions: false,
                force_uri_permissions: false,
                uri_permission_patterns: Vec::new(),
                path_permissions: Vec::new(),
                multiprocess: false,
                init_order: 0,
                syncable,
            })),
            split_name: None,
            attribution_tags: Box::default(),
            intent_filters: Default::default(),
            intent_filter_presentation: Default::default(),
        }
    }

    #[test]
    fn authority_registration_is_global_first_wins_and_retains_syncable_clone_shape() {
        let mut registry = ProviderRegistry {
            variants: Vec::new(),
            authorities: BTreeMap::new(),
            query_components: Vec::new(),
            query_keys: BTreeSet::new(),
            next_insertion_order: 0,
        };
        registry
            .register_component(
                "provider.pkg",
                &provider_component(
                    "provider.pkg.First",
                    ";a;;a;b",
                    &["", "a", "", "a", "b"],
                    true,
                ),
            )
            .unwrap();
        let second_component = provider_component("provider.pkg.Second", "a;c", &["a", "c"], false);
        registry
            .register_component(
                "provider.pkg",
                &second_component,
            )
            .unwrap();

        let original = &registry.variants[*registry.authorities.get("").unwrap()];
        assert!(original.syncable);
        assert_eq!(original.registered_authority.as_deref(), Some(""));
        let clone = &registry.variants[*registry.authorities.get("a").unwrap()];
        assert!(!clone.syncable);
        assert!(Arc::ptr_eq(&original.component, &clone.component));
        assert_eq!(clone.registered_authority.as_deref(), Some(";a;b"));
        assert_eq!(registry.authorities.get("a"), registry.authorities.get("b"));
        let second = &registry.variants[*registry.authorities.get("c").unwrap()];
        assert_eq!(second.component.class_name, "provider.pkg.Second");
        assert_eq!(second.registered_authority.as_deref(), Some("c"));
        assert_eq!(registry.query_components.len(), 2);
        registry
            .register_component(
                "loser.pkg",
                &provider_component("loser.pkg.Shadowed", "a;c", &["a", "c"], false),
            )
            .unwrap();
        registry.finish_query_order();
        let shared = Arc::new(registry);
        let mut next = shared.clone();
        assert!(Arc::ptr_eq(&shared, &next));
        Arc::make_mut(&mut next).remove_package("provider.pkg");
        assert!(!Arc::ptr_eq(&shared, &next));
        assert!(shared.authorities.contains_key("c"));
        assert!(!next.authorities.contains_key("c")); // Do not promote the shadowed provider.
        assert!(!next.authorities.contains_key(""));
        assert_eq!(next.authorities.get("a"), next.authorities.get("b"));
        assert!(!next.variants[next.authorities["a"]].syncable); // Original clone survives.
        assert_eq!(next.query_components.len(), 1);
        assert_eq!(next.variants.len(), 2); // No unreachable provider rows accumulate.

        // queryProvider's metadata stage must work without runtime rows, images or an
        // AppsFilter. A disabled application still has metadata before the later isMatch.
        let settings = crate::native_package_state::settings::PackageSettingsRegistry::parse(
            br#"<packages><package name="provider.pkg" codePath="/system/app/Provider"
                publicFlags="1" privateFlags="0" userId="10001"/></packages>"#
                .as_slice(),
        )
        .unwrap();
        let mut snapshot = super::super::PackageSnapshot::with_settings(
            crate::native_package_state::package_list::PackageRegistry::default(),
            settings,
            crate::native_package_state::features::FeatureRegistry::default(),
        );
        let registered = &shared.variants[shared.authorities["c"]];
        let mut manifests = crate::native_package_state::manifest::PackageManifestRegistry::default();
        manifests
            .insert(PackageManifest {
                package_name: "provider.pkg".to_owned(),
                application_enabled: Some(false),
                target_sdk_version: 34,
                components: vec![second_component],
                ..PackageManifest::default()
            })
            .unwrap();
        snapshot.manifests = Some(manifests);
        snapshot.provider_registry = Some(shared.clone());
        let metadata = provider_metadata(&snapshot, registered, 0, 0)
            .unwrap()
            .unwrap();
        assert_eq!(metadata.uid, 10_001);
        assert!(!metadata.manifest.application_enabled.unwrap());
        assert_ne!(metadata.application_flags & APPLICATION_FLAG_INSTALLED, 0);

        // Storage's original metadata query must not require packages.list runtime rows or
        // Native images, and must return the application's process rather than the provider's.
        let mut storage_snapshot = snapshot.clone();
        storage_snapshot.apps_filter =
            Some(Arc::new(crate::native_package_state::apps_filter::AppsFilterState::default()));
        storage_snapshot.user_states.insert(
            1,
            crate::native_package_state::user_state::PackageUserStateRegistry::default(),
        );
        let disabled_owner =
            super::super::PackageManagerNativeService::new(storage_snapshot.clone());
        assert!(disabled_owner
            .snapshot_authority()
            .system_provider_metadata("c", MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE)
            .unwrap()
            .is_none());
        assert!(disabled_owner
            .snapshot_authority()
            .default_permission_provider_package("c", 0, 1000)
            .unwrap()
            .is_none());
        // Raw ProviderInfo precedes enabled filtering: even this disabled provider reaches
        // the unintegrated cross-user URI-grants edge, which must not be mistaken for null.
        assert!(disabled_owner
            .snapshot_authority()
            .default_permission_provider_package("c", 1, 1000)
            .unwrap_err()
            .to_string()
            .contains("UriGrantsManager"));
        let mut storage_manifest = metadata.manifest.clone();
        storage_manifest.application_enabled = Some(true);
        storage_manifest.process_name = "provider.pkg.application".to_owned();
        let mut storage_manifests =
            crate::native_package_state::manifest::PackageManifestRegistry::default();
        storage_manifests.insert(storage_manifest).unwrap();
        storage_snapshot.manifests = Some(storage_manifests);
        let storage_owner = super::super::PackageManagerNativeService::new(storage_snapshot);
        let storage = storage_owner
            .snapshot_authority()
            .system_provider_metadata("c", MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE)
            .unwrap()
            .unwrap();
        assert_eq!(storage.uid, 10_001);
        assert_eq!(storage.application_process_name, "provider.pkg.application");
        assert_ne!(
            storage.application_process_name,
            registered.component.process_name.as_ref()
        );
        assert!(storage_owner
            .snapshot_authority()
            .system_provider_metadata("absent", MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE)
            .unwrap()
            .is_none());
        assert_eq!(
            storage_owner
                .snapshot_authority()
                .default_permission_provider_package("c", 0, 1000)
                .unwrap()
                .as_deref(),
            Some("provider.pkg")
        );
        assert!(storage_owner
            .snapshot_authority()
            .default_permission_provider_package("absent", 1, 1000)
            .unwrap()
            .is_none());

        snapshot.user_states.insert(0,
            crate::native_package_state::user_state::PackageUserStateRegistry::parse(
                br#"<package-restrictions><pkg name="provider.pkg" inst="false"/></package-restrictions>"#
                    .as_slice()).unwrap());
        snapshot
            .visibility_state
            .set_hidden_until_installed("provider.pkg", true);
        assert!(
            provider_metadata(&snapshot, registered, 0, MATCH_UNINSTALLED_PACKAGES)
                .unwrap()
                .is_none()
        );
        for flags in [
            MATCH_HIDDEN_UNTIL_INSTALLED_COMPONENTS,
            MATCH_HIDDEN_UNTIL_INSTALLED_COMPONENTS | MATCH_UNINSTALLED_PACKAGES,
        ] {
            let metadata = provider_metadata(&snapshot, registered, 0, flags)
                .unwrap()
                .unwrap();
            assert_eq!(metadata.application_flags & APPLICATION_FLAG_INSTALLED, 0);
        }
        snapshot
            .visibility_state
            .set_hidden_until_installed("provider.pkg", false);
        assert!(
            provider_metadata(&snapshot, registered, 0, MATCH_UNINSTALLED_PACKAGES)
                .unwrap()
                .is_some()
        );
        assert!(provider_metadata(&snapshot, registered, 0, 0)
            .unwrap()
            .is_none());
    }

    #[test]
    fn effective_authority_split_matches_java_limit_zero() {
        assert_eq!(java_provider_authority_split("", ';'), vec![""]);
        assert!(java_provider_authority_split(";", ';').is_empty());
        assert_eq!(
            java_provider_authority_split(";a;b", ';'),
            vec!["", "a", "b"]
        );
    }

    #[test]
    fn empty_provider_batch_retains_its_nonzero_package_generation() {
        let batch = ContentProviderPackageBatch::new(17, Vec::new()).unwrap();
        assert_eq!(batch.package_generation(), 17);
        assert!(batch.providers().is_empty());
        assert!(ContentProviderPackageBatch::new(0, Vec::new()).is_err());
    }

    #[test]
    fn process_memtag_mode_overrides_application_unless_unspecified() {
        assert_eq!(effective_memtag_mode(Some(2), 1), 2);
        assert_eq!(effective_memtag_mode(Some(-1), 1), 1);
        assert_eq!(effective_memtag_mode(None, 1), 1);
    }
}
