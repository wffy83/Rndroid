// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Package-owned half of API-34's framework-loaded system application installation.
//!
//! `ActivityManagerService.setSystemProcess` asks Package for the installed `android`
//! `ApplicationInfo`, then updates ActivityThread's already framework-loaded package. The D03
//! identity/code projection must be available at that point; it cannot wait for the later boot
//! AppData work. Package therefore keeps its boot AppData facts in a separately joined D05
//! projection. The running system-server executable and Storage path verification remain
//! separate owner joins.

use super::PackageSnapshotAuthority;
use crate::native_package_state::package_list::PER_USER_RANGE;
use std::collections::BTreeMap;

const FRAMEWORK_PACKAGE_NAME: &str = "android";
const SYSTEM_APP_ID: u32 = 1_000;
const SYSTEM_USER_ID: u32 = 0;
const STORAGE_DE: i32 = 0x1;
const STORAGE_CE: i32 = 0x2;

/// Identity used to join Package's projection to the independently owned system-runtime and
/// Storage/D05 facts without importing either owner's carrier type.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageSystemApplicationJoinKey {
    package_generation: u64,
    package_name: String,
    uid: u32,
    user_id: u32,
}

impl PackageSystemApplicationJoinKey {
    /// Package generation which must still be current when the joined result is installed.
    pub fn package_generation(&self) -> u64 {
        self.package_generation
    }

    /// Exact framework package name.
    pub fn package_name(&self) -> &str {
        &self.package_name
    }

    /// Full per-user UID of the framework package.
    pub fn uid(&self) -> u32 {
        self.uid
    }

    /// Android user owning the framework package projection.
    pub fn user_id(&self) -> u32 {
        self.user_id
    }
}

/// Package's boot-time AppData facts for the framework package.
///
/// `preparation_succeeded` reports only Package's completed installd create/recovery sequence.
/// AOSP logs an exhausted retry and continues Package boot, so failure is retained as a fact and
/// is never promoted to readiness. Storage remains responsible for canonical CE/DE paths, key
/// state, and its own nonzero generation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageSystemApplicationAppDataFacts {
    /// Effective `ApplicationInfo.dataDir` retained in Package's validated packages.list row.
    pub data_dir: String,
    /// Manifest policy selecting device-protected storage for the default application context.
    pub default_to_device_protected_storage: bool,
    /// Whether the manifest permits ordinary application data.
    pub app_data_allowed: bool,
    /// Whether this package required an installd preparation operation.
    pub preparation_required: bool,
    /// Package generation which published the boot AppData preparation attempt.
    pub preparation_generation: u64,
    /// Whether Package requested device-encrypted preparation from installd.
    pub device_protected_storage_requested: bool,
    /// Whether Package requested credential-encrypted preparation from installd.
    pub credential_protected_storage_requested: bool,
    /// Whether the requested Package-owned create/recovery sequence completed successfully.
    pub preparation_succeeded: bool,
}

/// One later Package AppData projection joined to an already accepted system-application
/// identity/code generation.
///
/// This is intentionally separate from [`PackageSystemApplicationProjection`].  A host obtains
/// the latter before `ActivityManagerService.setSystemProcess`; only the later AppData/Storage
/// phase may request this projection, and it must use the exact Package generation it received
/// from the early projection.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageSystemApplicationAppDataProjection {
    /// The previously accepted D03 Package identity/code generation.
    pub join_key: PackageSystemApplicationJoinKey,
    /// Package's completed boot AppData attempt for that exact identity/code generation.
    pub app_data: PackageSystemApplicationAppDataFacts,
}

impl PackageSystemApplicationAppDataProjection {
    /// Returns the D03 Package identity/code join key retained by this later projection.
    pub fn join_key(&self) -> &PackageSystemApplicationJoinKey {
        &self.join_key
    }
}

/// One immutable Package generation for API-34's framework-loaded `android` application.
///
/// This intentionally contains no selected ISA, application-image path, image ID, process
/// `startSeq`, executable path, or D05-derived CE/DE path. Those are not Package snapshot facts.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageSystemApplicationProjection {
    /// Nonzero Package snapshot generation covering every Package-owned field.
    pub package_generation: u64,
    /// Manifest package name; always the validated framework package.
    pub package_name: String,
    /// Full per-user Android UID.
    pub uid: u32,
    /// Android user; API-34 system application installation uses system user zero.
    pub user_id: u32,
    /// Manifest target SDK.
    pub target_sdk_version: i32,
    /// Same user-zero ApplicationInfo flags, including its original state bits.
    pub application_flags: u32,
    /// Same manifest-derived ApplicationInfo privateFlagsExt callback projection.
    pub application_on_back_invoked_callback_enabled: bool,
    /// Same ApplicationInfo.processName, not the selected ProcessRecord's name.
    pub application_process_name: String,
    /// Original ApplicationInfo.FLAG_DEBUGGABLE from this manifest generation.
    pub debuggable: bool,
    /// Persisted shared-user name bound to the framework package's appId.
    pub shared_uid_name: String,
    /// Whether Package Settings binds the framework package to that shared user.
    pub shared_uid: bool,
    /// Exact framework base APK path selected by Package scan/reconciliation.
    pub base_code_path: String,
    /// Exact split-name to split-code-path map from the same manifest snapshot.
    pub split_code_paths: BTreeMap<String, String>,
    /// Ordered ApplicationInfo.sharedLibraryFiles from this PackageSetting, including
    /// code-only files. ResourcesManager, not this projection, selects resource APKs.
    pub shared_library_files: Vec<String>,
}

impl PackageSystemApplicationProjection {
    /// Returns the typed identity used for later runtime and Storage/D05 joins.
    pub fn join_key(&self) -> PackageSystemApplicationJoinKey {
        PackageSystemApplicationJoinKey {
            package_generation: self.package_generation,
            package_name: self.package_name.clone(),
            uid: self.uid,
            user_id: self.user_id,
        }
    }
}

impl PackageSnapshotAuthority {
    /// Projects the framework-loaded system application from one Package snapshot read.
    pub fn system_application_projection(
        &self,
    ) -> Result<PackageSystemApplicationProjection, String> {
        let snapshot = self.snapshot.read().map_err(|_| {
            "Package snapshot read lock poisoned for system application projection".to_owned()
        })?;
        system_application_projection(&snapshot)
    }

    /// Re-derives the complete projection from the live snapshot and rejects stale joins.
    pub fn system_application_projection_is_current(
        &self,
        projection: &PackageSystemApplicationProjection,
    ) -> Result<bool, String> {
        if projection.package_generation == 0 {
            return Ok(false);
        }
        let snapshot = self.snapshot.read().map_err(|_| {
            "Package snapshot read lock poisoned for system application revalidation".to_owned()
        })?;
        if snapshot.generation != projection.package_generation {
            return Ok(false);
        }
        Ok(system_application_projection(&snapshot)? == *projection)
    }

    /// Projects Package's completed framework AppData attempt only after the caller has an
    /// accepted D03 identity/code join key from [`Self::system_application_projection`].
    ///
    /// This deliberately remains unavailable until Package's existing boot AppData transaction
    /// has published its result. It does not make the early system-application projection wait
    /// for AppData or Storage/D05.
    pub fn system_application_app_data_projection(
        &self,
        join_key: &PackageSystemApplicationJoinKey,
    ) -> Result<PackageSystemApplicationAppDataProjection, String> {
        let snapshot = self.snapshot.read().map_err(|_| {
            "Package snapshot read lock poisoned for system application AppData projection"
                .to_owned()
        })?;
        system_application_app_data_projection(&snapshot, join_key)
    }

    /// Re-derives the later AppData projection from the live snapshot and rejects either a stale
    /// Package identity/code generation or changed Package-owned AppData facts.
    pub fn system_application_app_data_projection_is_current(
        &self,
        projection: &PackageSystemApplicationAppDataProjection,
    ) -> Result<bool, String> {
        if projection.join_key.package_generation == 0 {
            return Ok(false);
        }
        let snapshot = self.snapshot.read().map_err(|_| {
            "Package snapshot read lock poisoned for system application AppData revalidation"
                .to_owned()
        })?;
        if snapshot.generation != projection.join_key.package_generation {
            return Ok(false);
        }
        Ok(system_application_app_data_projection(&snapshot, &projection.join_key)? == *projection)
    }
}

fn system_application_projection(
    snapshot: &super::PackageSnapshot,
) -> Result<PackageSystemApplicationProjection, String> {
    if snapshot.generation == 0 {
        return Err("system application projection has no Package generation".to_owned());
    }
    let setting = snapshot
        .settings
        .package(FRAMEWORK_PACKAGE_NAME)
        .ok_or_else(|| "framework android package has no Package setting".to_owned())?;
    let record = snapshot
        .packages
        .package(FRAMEWORK_PACKAGE_NAME)
        .ok_or_else(|| "framework android package has no packages.list record".to_owned())?;
    let manifest = snapshot
        .manifests
        .as_ref()
        .and_then(|manifests| manifests.package(FRAMEWORK_PACKAGE_NAME))
        .ok_or_else(|| "framework android package manifest authority is incomplete".to_owned())?;
    let user = snapshot
        .user_states
        .registry(SYSTEM_USER_ID)
        .ok_or_else(|| "framework android package has no system-user Package state".to_owned())?;
    let user_state = user.state(FRAMEWORK_PACKAGE_NAME);
    let uid = SYSTEM_USER_ID
        .checked_mul(PER_USER_RANGE)
        .and_then(|base| base.checked_add(setting.app_id()))
        .ok_or_else(|| "framework android package UID overflow".to_owned())?;
    let shared_uid_name = snapshot
        .settings
        .shared_user_name(setting.app_id())
        .ok_or_else(|| "framework android package has no shared-UID authority".to_owned())?;
    if setting.app_id() != SYSTEM_APP_ID
        || record.uid != SYSTEM_APP_ID
        || uid != SYSTEM_APP_ID
        || !setting.has_shared_user()
        || shared_uid_name != "android.uid.system"
        || !user_state.installed
        || manifest.package_name != FRAMEWORK_PACKAGE_NAME
        || manifest.target_sdk_version < 0
    {
        return Err("framework android package identity is inconsistent".to_owned());
    }

    let base_code_path = manifest
        .base_apk_path
        .to_str()
        .filter(|path| manifest.base_apk_path.is_absolute() && !path.is_empty())
        .ok_or_else(|| "framework android package has an invalid base code path".to_owned())?
        .to_owned();
    let split_code_paths = manifest
        .split_code_paths
        .iter()
        .map(|(name, path)| {
            if name.is_empty() {
                return Err("framework android package has an empty split name".to_owned());
            }
            path.to_str()
                .filter(|value| path.is_absolute() && !value.is_empty())
                .map(|path| (name.clone(), path.to_owned()))
                .ok_or_else(|| {
                    format!("framework android package split {name:?} has an invalid code path")
                })
        })
        .collect::<Result<BTreeMap<_, _>, _>>()?;
    let shared_library_files = setting.uses_library_files().iter().map(|path| {
        path.to_str().map(str::to_owned)
            .ok_or_else(|| "framework android shared-library path is not UTF-8".to_owned())
    }).collect::<Result<Vec<_>, _>>()?;

    Ok(PackageSystemApplicationProjection {
        package_generation: snapshot.generation,
        package_name: FRAMEWORK_PACKAGE_NAME.to_owned(),
        uid,
        user_id: SYSTEM_USER_ID,
        target_sdk_version: manifest.target_sdk_version,
        application_flags: super::activity_manager_consumer::application_info_flags(
            snapshot, setting, user, FRAMEWORK_PACKAGE_NAME).public,
        application_on_back_invoked_callback_enabled:
            manifest.application_enable_on_back_invoked_callback,
        application_process_name: manifest.process_name.clone(),
        debuggable: manifest.debuggable,
        shared_uid_name: shared_uid_name.to_owned(),
        shared_uid: true,
        base_code_path,
        split_code_paths,
        shared_library_files,
    })
}

fn system_application_app_data_projection(
    snapshot: &super::PackageSnapshot,
    join_key: &PackageSystemApplicationJoinKey,
) -> Result<PackageSystemApplicationAppDataProjection, String> {
    let identity = system_application_projection(snapshot)?;
    let current_join_key = identity.join_key();
    if current_join_key != *join_key {
        return Err(
            "framework android Package identity/code generation changed before AppData attachment"
                .to_owned(),
        );
    }

    let record = snapshot
        .packages
        .package(FRAMEWORK_PACKAGE_NAME)
        .ok_or_else(|| "framework android package has no packages.list record".to_owned())?;
    let manifest = snapshot
        .manifests
        .as_ref()
        .and_then(|manifests| manifests.package(FRAMEWORK_PACKAGE_NAME))
        .ok_or_else(|| "framework android package manifest authority is incomplete".to_owned())?;
    let plan = snapshot.app_data_boot_plan.as_ref().ok_or_else(|| {
        "framework android Package boot AppData authority is not complete".to_owned()
    })?;
    let preparation = plan
        .core_package_preparations
        .get(FRAMEWORK_PACKAGE_NAME)
        .ok_or_else(|| {
            "framework android package has no boot AppData preparation result".to_owned()
        })?;
    if plan.preparation_generation == 0
        || preparation.no_app_data_storage != manifest.no_app_data_storage
        || record.data_dir.is_empty()
        || !record.data_dir.starts_with('/')
    {
        return Err("framework android Package/AppData projection is inconsistent".to_owned());
    }

    Ok(PackageSystemApplicationAppDataProjection {
        join_key: current_join_key,
        app_data: PackageSystemApplicationAppDataFacts {
            data_dir: record.data_dir.clone(),
            default_to_device_protected_storage: manifest.default_to_device_protected_storage,
            app_data_allowed: !manifest.no_app_data_storage,
            preparation_required: !preparation.no_app_data_storage,
            preparation_generation: plan.preparation_generation,
            device_protected_storage_requested: plan.storage_flags & STORAGE_DE != 0,
            credential_protected_storage_requested: plan.storage_flags & STORAGE_CE != 0,
            preparation_succeeded: !preparation.no_app_data_storage && preparation.prepared,
        },
    })
}
