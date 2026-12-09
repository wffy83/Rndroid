// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Storage/AppData effects consumed by Package's install and staged-restore transaction.
//!
//! Package supplies immutable package/user-install facts. Storage supplies only its live
//! mounted-volume and User lifecycle projections, then calls the existing installd, vold, and
//! Keystore authorities. No Package or User state is copied into this owner.

use android_security_maintenance::aidl::android::security::maintenance::IKeystoreMaintenance::IKeystoreMaintenance;
use android_system_keystore2::aidl::android::system::keystore2::Domain::Domain;
use binder::{IBinder, Strong};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{c_char, CStr, CString};
use std::fmt;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

pub const STORAGE_FLAG_DE: i32 = 0x1;
pub const STORAGE_FLAG_CE: i32 = 0x2;
const STORAGE_FLAG_SDK: i32 = 0x8;
const PER_USER_RANGE: u32 = 100_000;
const FIRST_APPLICATION_APP_ID: u32 = 10_000;
const LAST_APPLICATION_APP_ID: u32 = 19_999;
const ERROR_CAPACITY: usize = 512;
const KEYSTORE_MAINTENANCE_SERVICE: &str = "android.security.maintenance";

#[repr(C)]
struct NativeCreateAppDataArgs {
    volume_uuid: *const c_char,
    package_name: *const c_char,
    user_id: i32,
    flags: i32,
    app_id: i32,
    se_info: *const c_char,
    target_sdk_version: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct NativeCreateAppDataResult {
    ce_data_inode: i64,
    exception_code: i32,
    exception_message: [c_char; ERROR_CAPACITY],
}

impl Default for NativeCreateAppDataResult {
    fn default() -> Self {
        Self {
            ce_data_inode: -1,
            exception_code: 0,
            exception_message: [0; ERROR_CAPACITY],
        }
    }
}

extern "C" {
    fn native_storage_installd_ping(error: *mut c_char, error_size: usize) -> i32;
    fn native_storage_create_app_data_batch(
        args: *const NativeCreateAppDataArgs,
        args_count: usize,
        results: *mut NativeCreateAppDataResult,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_destroy_app_data(
        volume_uuid: *const c_char,
        package_name: *const c_char,
        user_id: i32,
        flags: i32,
        ce_data_inode: i64,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_link_native_library_directory(
        volume_uuid: *const c_char,
        package_name: *const c_char,
        path: *const c_char,
        user_id: i32,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_restorecon_app_data(
        volume_uuid: *const c_char,
        package_name: *const c_char,
        user_id: i32,
        flags: i32,
        app_id: i32,
        se_info: *const c_char,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_migrate_app_data(
        volume_uuid: *const c_char,
        package_name: *const c_char,
        user_id: i32,
        target_storage_flag: i32,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_clear_app_data(
        volume_uuid: *const c_char,
        package_name: *const c_char,
        user_id: i32,
        flags: i32,
        ce_data_inode: i64,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_restore_app_data_snapshot(
        volume_uuid: *const c_char,
        package_name: *const c_char,
        app_id: i32,
        se_info: *const c_char,
        user_id: i32,
        snapshot_id: i32,
        flags: i32,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_destroy_app_profiles(
        package_name: *const c_char,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AppDataUserStorageFacts {
    pub user_id: u32,
    pub running: bool,
    pub unlocking_or_unlocked: bool,
    pub key_unlocked: bool,
    pub de_prepared: bool,
    pub ce_prepared: bool,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct AppDataStorageFacts {
    pub generation: u64,
    pub private_volumes_ready: bool,
    pub install_users_ready: bool,
    pub storage_keys_ready: bool,
    pub mounted_writable_private_volumes: BTreeSet<Option<String>>,
    pub users: BTreeMap<u32, AppDataUserStorageFacts>,
}

pub trait AppDataStorageFactsSource: Send + Sync {
    fn snapshot(&self) -> AppDataStorageFacts;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageAppDataSpec {
    pub volume_uuid: Option<String>,
    pub package_name: String,
    pub app_id: u32,
    pub se_info: String,
    pub target_sdk_version: i32,
    pub uses_sdk_libraries: bool,
    pub native_library_path_32: Option<PathBuf>,
    pub no_app_data_storage: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InstalledUserAppDataSpec {
    pub user_id: u32,
    pub instant_app: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PostCommitAppDataRequest {
    pub package: PackageAppDataSpec,
    /// Exact Package-owned set for which the package is installed. Stopped users remain present;
    /// Storage selects only running/unlocked users, matching AppDataHelper.
    pub installed_users: Vec<InstalledUserAppDataSpec>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PreparedAppDataUser {
    pub user_id: u32,
    pub storage_flags: i32,
    pub ce_data_inode: i64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AppDataEffectOperation {
    CreateBatch,
    CreateAppData,
    RecoveryDestroyAppData,
    RetryCreateAppData,
    LinkNativeLibraryDirectory,
    PrepareExternalAppDirs,
    RestoreconAppData,
    MigrateAppData,
    ClearAppData,
    RestoreAppDataSnapshot,
    DestroyAppData,
    DestroyAppProfiles,
    ClearKeystoreNamespace,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppDataEffectIssue {
    pub operation: AppDataEffectOperation,
    pub user_id: Option<u32>,
    pub message: String,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PostCommitAppDataReport {
    pub facts_generation: u64,
    pub prepared_users: Vec<PreparedAppDataUser>,
    pub issues: Vec<AppDataEffectIssue>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RollbackDataPolicy {
    Retain,
    Wipe,
    Restore,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StagedRollbackUser {
    pub user_id: u32,
    /// Rollback owns pending-backup/pending-restore state. This bit is true only when that owner
    /// requests CE now; Storage independently rejects CE while locked or unprepared.
    pub include_ce: bool,
    pub ce_data_inode: i64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StagedRollbackAppDataRequest {
    pub package: PackageAppDataSpec,
    pub snapshot_id: i32,
    pub policy: RollbackDataPolicy,
    pub users: Vec<StagedRollbackUser>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct AppDataEffectsReport {
    pub facts_generation: u64,
    pub issues: Vec<AppDataEffectIssue>,
}

#[derive(Clone, Debug)]
pub struct CreateAppDataCall {
    pub package: PackageAppDataSpec,
    pub user_id: u32,
    pub flags: i32,
    pub se_info: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CreateAppDataOutcome {
    pub ce_data_inode: i64,
    pub error: Option<String>,
}

pub trait AppDataAuthorityBackend: Send + Sync {
    fn ping(&self) -> Result<(), String>;
    fn create_app_data_batch(
        &self,
        calls: &[CreateAppDataCall],
    ) -> Result<Vec<CreateAppDataOutcome>, String>;
    fn destroy_app_data(
        &self,
        package: &PackageAppDataSpec,
        user_id: u32,
        flags: i32,
        ce_data_inode: i64,
    ) -> Result<(), String>;
    fn link_native_library_directory(
        &self,
        package: &PackageAppDataSpec,
        user_id: u32,
        path: &Path,
    ) -> Result<(), String>;
    fn prepare_external_app_dirs(
        &self,
        package_name: &str,
        user_id: u32,
        uid: u32,
    ) -> Result<(), String>;
    fn restorecon_app_data(
        &self,
        package: &PackageAppDataSpec,
        user_id: u32,
        flags: i32,
    ) -> Result<(), String>;
    fn migrate_app_data(
        &self,
        package: &PackageAppDataSpec,
        user_id: u32,
        target_storage_flag: i32,
    ) -> Result<(), String>;
    fn clear_app_data(
        &self,
        package: &PackageAppDataSpec,
        user_id: u32,
        flags: i32,
        ce_data_inode: i64,
    ) -> Result<(), String>;
    fn restore_app_data_snapshot(
        &self,
        package: &PackageAppDataSpec,
        user_id: u32,
        snapshot_id: i32,
        flags: i32,
    ) -> Result<(), String>;
    fn destroy_app_profiles(&self, package_name: &str) -> Result<(), String>;
}

pub trait AppDataKeystoreBackend: Send + Sync {
    fn ping(&self) -> Result<(), String>;
    fn clear_app_namespace(&self, uid: i64) -> Result<(), String>;
}

pub trait PackageInstallAppDataEffects: Send + Sync {
    fn ensure_ready(&self) -> Result<u64, AppDataEffectsError>;
    fn prepare_post_commit(
        &self,
        request: &PostCommitAppDataRequest,
    ) -> Result<PostCommitAppDataReport, AppDataEffectsError>;
    fn restore_staged_rollback(
        &self,
        request: &StagedRollbackAppDataRequest,
    ) -> Result<AppDataEffectsReport, AppDataEffectsError>;
    fn destroy_prepared_app_data(
        &self,
        package: &PackageAppDataSpec,
        users: &[PreparedAppDataUser],
        destroy_profiles: bool,
        clear_keystore: bool,
    ) -> Result<AppDataEffectsReport, AppDataEffectsError>;
}

pub struct StorageAppDataEffects {
    facts: Arc<dyn AppDataStorageFactsSource>,
    authority: Arc<dyn AppDataAuthorityBackend>,
    keystore: Arc<dyn AppDataKeystoreBackend>,
}

impl StorageAppDataEffects {
    pub fn native(facts: Arc<dyn AppDataStorageFactsSource>) -> Self {
        Self::with_backends(
            facts,
            Arc::new(NativeAppDataAuthority),
            Arc::new(NativeAppDataKeystore),
        )
    }

    pub fn with_backends(
        facts: Arc<dyn AppDataStorageFactsSource>,
        authority: Arc<dyn AppDataAuthorityBackend>,
        keystore: Arc<dyn AppDataKeystoreBackend>,
    ) -> Self {
        Self {
            facts,
            authority,
            keystore,
        }
    }

    fn ready_facts(&self) -> Result<AppDataStorageFacts, AppDataEffectsError> {
        let facts = self.facts.snapshot();
        if !facts.private_volumes_ready {
            return Err(AppDataEffectsError::DependencyNotReady(
                "StorageManager private volumes",
            ));
        }
        if !facts.install_users_ready {
            return Err(AppDataEffectsError::DependencyNotReady(
                "UserManager lifecycle facts",
            ));
        }
        if !facts.storage_keys_ready {
            return Err(AppDataEffectsError::DependencyNotReady(
                "Storage/vold unlocked-user facts",
            ));
        }
        Ok(facts)
    }

    pub fn restorecon_app_data(
        &self,
        package: &PackageAppDataSpec,
        user_id: u32,
        flags: i32,
    ) -> Result<(), AppDataEffectsError> {
        validate_package(package)?;
        validate_user_flags(self.ready_facts()?, package, user_id, flags)?;
        self.authority
            .restorecon_app_data(package, user_id, flags)
            .map_err(AppDataEffectsError::Authority)
    }

    pub fn migrate_app_data(
        &self,
        package: &PackageAppDataSpec,
        user_id: u32,
        target_storage_flag: i32,
    ) -> Result<(), AppDataEffectsError> {
        validate_package(package)?;
        if !matches!(target_storage_flag, STORAGE_FLAG_DE | STORAGE_FLAG_CE) {
            return Err(AppDataEffectsError::InvalidInput(
                "migrateAppData target must select exactly DE or CE".to_owned(),
            ));
        }
        validate_user_flags(self.ready_facts()?, package, user_id, target_storage_flag)?;
        self.authority
            .migrate_app_data(package, user_id, target_storage_flag)
            .map_err(AppDataEffectsError::Authority)
    }
}

impl PackageInstallAppDataEffects for StorageAppDataEffects {
    fn ensure_ready(&self) -> Result<u64, AppDataEffectsError> {
        let facts = self.ready_facts()?;
        self.authority
            .ping()
            .map_err(AppDataEffectsError::Authority)?;
        self.keystore
            .ping()
            .map_err(AppDataEffectsError::Authority)?;
        Ok(facts.generation)
    }

    fn prepare_post_commit(
        &self,
        request: &PostCommitAppDataRequest,
    ) -> Result<PostCommitAppDataReport, AppDataEffectsError> {
        validate_package(&request.package)?;
        let facts = self.ready_facts()?;
        require_volume(&facts, request.package.volume_uuid.as_ref())?;
        let users = validate_installed_users(&request.installed_users, &facts)?;
        let mut report = PostCommitAppDataReport {
            facts_generation: facts.generation,
            ..Default::default()
        };
        if request.package.no_app_data_storage {
            return Ok(report);
        }

        let calls = users
            .iter()
            .filter_map(|(installed, user)| {
                storage_flags_for_post_commit(user).map(|flags| CreateAppDataCall {
                    package: request.package.clone(),
                    user_id: installed.user_id,
                    flags: flags
                        | if request.package.uses_sdk_libraries {
                            STORAGE_FLAG_SDK
                        } else {
                            0
                        },
                    se_info: complete_se_info(&request.package.se_info, installed.instant_app),
                })
            })
            .collect::<Vec<_>>();
        if calls.is_empty() {
            return Ok(report);
        }

        let outcomes = match self.authority.create_app_data_batch(&calls) {
            Ok(outcomes) if outcomes.len() == calls.len() => outcomes,
            Ok(_) => {
                return Err(AppDataEffectsError::Authority(
                    "installd returned the wrong createAppDataBatched result count".to_owned(),
                ))
            }
            Err(error) => {
                for call in &calls {
                    report.issues.push(issue(
                        AppDataEffectOperation::CreateBatch,
                        Some(call.user_id),
                        error.clone(),
                    ));
                }
                return Ok(report);
            }
        };

        for (call, outcome) in calls.iter().zip(outcomes) {
            let initial_succeeded = outcome.error.is_none();
            let ce_data_inode = if let Some(error) = outcome.error {
                report.issues.push(issue(
                    AppDataEffectOperation::CreateAppData,
                    Some(call.user_id),
                    error,
                ));
                if let Err(error) = self.authority.destroy_app_data(
                    &call.package,
                    call.user_id,
                    call.flags & (STORAGE_FLAG_DE | STORAGE_FLAG_CE),
                    0,
                ) {
                    report.issues.push(issue(
                        AppDataEffectOperation::RecoveryDestroyAppData,
                        Some(call.user_id),
                        error,
                    ));
                }
                match self
                    .authority
                    .create_app_data_batch(std::slice::from_ref(call))
                {
                    Ok(mut retry) if retry.len() == 1 => {
                        let retry = retry.remove(0);
                        if let Some(error) = retry.error {
                            report.issues.push(issue(
                                AppDataEffectOperation::RetryCreateAppData,
                                Some(call.user_id),
                                error,
                            ));
                            None
                        } else {
                            Some(retry.ce_data_inode)
                        }
                    }
                    Ok(_) => {
                        report.issues.push(issue(
                            AppDataEffectOperation::RetryCreateAppData,
                            Some(call.user_id),
                            "installd returned the wrong retry result count".to_owned(),
                        ));
                        None
                    }
                    Err(error) => {
                        report.issues.push(issue(
                            AppDataEffectOperation::RetryCreateAppData,
                            Some(call.user_id),
                            error,
                        ));
                        None
                    }
                }
            } else {
                Some(outcome.ce_data_inode)
            };

            if let Some(ce_data_inode) = ce_data_inode {
                report.prepared_users.push(PreparedAppDataUser {
                    user_id: call.user_id,
                    storage_flags: call.flags & (STORAGE_FLAG_DE | STORAGE_FLAG_CE),
                    ce_data_inode,
                });
            }
            if call.flags & STORAGE_FLAG_CE != 0 {
                if let Some(path) = call.package.native_library_path_32.as_deref() {
                    if let Err(error) = self.authority.link_native_library_directory(
                        &call.package,
                        call.user_id,
                        path,
                    ) {
                        report.issues.push(issue(
                            AppDataEffectOperation::LinkNativeLibraryDirectory,
                            Some(call.user_id),
                            error,
                        ));
                    }
                }
            }

            // API-34 attaches this as `thenRun`, so an initially failed batched result does not
            // prepare external dirs even when the synchronous recovery create succeeds.
            if initial_succeeded {
                let live = self.ready_facts()?;
                let live_user = live.users.get(&call.user_id).ok_or(
                    AppDataEffectsError::IncompleteUserFacts {
                        user_id: call.user_id,
                    },
                )?;
                if live_user.unlocking_or_unlocked {
                    let uid = checked_uid(call.user_id, call.package.app_id)?;
                    if let Err(error) = self.authority.prepare_external_app_dirs(
                        &call.package.package_name,
                        call.user_id,
                        uid,
                    ) {
                        report.issues.push(issue(
                            AppDataEffectOperation::PrepareExternalAppDirs,
                            Some(call.user_id),
                            error,
                        ));
                    }
                }
            }
        }
        Ok(report)
    }

    fn restore_staged_rollback(
        &self,
        request: &StagedRollbackAppDataRequest,
    ) -> Result<AppDataEffectsReport, AppDataEffectsError> {
        validate_package(&request.package)?;
        if request.snapshot_id < 0 {
            return Err(AppDataEffectsError::InvalidInput(
                "rollback snapshot ID is negative".to_owned(),
            ));
        }
        let facts = self.ready_facts()?;
        require_volume(&facts, request.package.volume_uuid.as_ref())?;
        let mut seen = BTreeSet::new();
        let mut report = AppDataEffectsReport {
            facts_generation: facts.generation,
            ..Default::default()
        };
        let mut plans = Vec::with_capacity(request.users.len());
        for requested in &request.users {
            if !seen.insert(requested.user_id) {
                return Err(AppDataEffectsError::InvalidInput(format!(
                    "rollback repeats user {}",
                    requested.user_id
                )));
            }
            let user = facts.users.get(&requested.user_id).ok_or(
                AppDataEffectsError::IncompleteUserFacts {
                    user_id: requested.user_id,
                },
            )?;
            checked_i32(requested.user_id, "user ID").map_err(AppDataEffectsError::InvalidInput)?;
            let flags = STORAGE_FLAG_DE
                | if requested.include_ce {
                    if !user.key_unlocked || !user.ce_prepared {
                        return Err(AppDataEffectsError::CeUnavailable {
                            user_id: requested.user_id,
                        });
                    }
                    STORAGE_FLAG_CE
                } else {
                    0
                };
            plans.push((requested, flags));
        }
        // Validate the complete multi-user set before the first destructive restore/wipe.
        for (requested, flags) in plans {
            let result = match request.policy {
                RollbackDataPolicy::Retain => continue,
                RollbackDataPolicy::Wipe => self.authority.clear_app_data(
                    &request.package,
                    requested.user_id,
                    flags,
                    requested.ce_data_inode,
                ),
                RollbackDataPolicy::Restore => self.authority.restore_app_data_snapshot(
                    &request.package,
                    requested.user_id,
                    request.snapshot_id,
                    flags,
                ),
            };
            if let Err(message) = result {
                report.issues.push(issue(
                    if request.policy == RollbackDataPolicy::Wipe {
                        AppDataEffectOperation::ClearAppData
                    } else {
                        AppDataEffectOperation::RestoreAppDataSnapshot
                    },
                    Some(requested.user_id),
                    message,
                ));
            }
        }
        Ok(report)
    }

    fn destroy_prepared_app_data(
        &self,
        package: &PackageAppDataSpec,
        users: &[PreparedAppDataUser],
        destroy_profiles: bool,
        clear_keystore: bool,
    ) -> Result<AppDataEffectsReport, AppDataEffectsError> {
        validate_package(package)?;
        let facts = self.ready_facts()?;
        require_volume(&facts, package.volume_uuid.as_ref())?;
        let mut seen = BTreeSet::new();
        for user in users {
            if !seen.insert(user.user_id) || !valid_storage_flags(user.storage_flags) {
                return Err(AppDataEffectsError::InvalidInput(
                    "prepared AppData rollback has duplicate users or invalid flags".to_owned(),
                ));
            }
            if !facts.users.contains_key(&user.user_id) {
                return Err(AppDataEffectsError::IncompleteUserFacts {
                    user_id: user.user_id,
                });
            }
        }
        let mut report = AppDataEffectsReport {
            facts_generation: facts.generation,
            ..Default::default()
        };
        if destroy_profiles {
            if let Err(message) = self.authority.destroy_app_profiles(&package.package_name) {
                report.issues.push(issue(
                    AppDataEffectOperation::DestroyAppProfiles,
                    None,
                    message,
                ));
            }
        }
        for user in users {
            if let Err(message) = self.authority.destroy_app_data(
                package,
                user.user_id,
                user.storage_flags,
                user.ce_data_inode,
            ) {
                report.issues.push(issue(
                    AppDataEffectOperation::DestroyAppData,
                    Some(user.user_id),
                    message,
                ));
            }
            if clear_keystore {
                let uid = checked_uid(user.user_id, package.app_id)?;
                if let Err(message) = self.keystore.clear_app_namespace(i64::from(uid)) {
                    report.issues.push(issue(
                        AppDataEffectOperation::ClearKeystoreNamespace,
                        Some(user.user_id),
                        message,
                    ));
                }
            }
        }
        Ok(report)
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct NativeAppDataAuthority;

impl AppDataAuthorityBackend for NativeAppDataAuthority {
    fn ping(&self) -> Result<(), String> {
        unit_call(|error, size| unsafe { native_storage_installd_ping(error, size) })
    }

    fn create_app_data_batch(
        &self,
        calls: &[CreateAppDataCall],
    ) -> Result<Vec<CreateAppDataOutcome>, String> {
        let strings = calls
            .iter()
            .map(|call| {
                Ok((
                    optional_cstring(call.package.volume_uuid.as_deref())?,
                    required_cstring(&call.package.package_name, "package name")?,
                    required_cstring(&call.se_info, "seinfo")?,
                ))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let args = calls
            .iter()
            .zip(&strings)
            .map(|(call, strings)| {
                Ok(NativeCreateAppDataArgs {
                    volume_uuid: strings
                        .0
                        .as_ref()
                        .map_or(std::ptr::null(), |value| value.as_ptr()),
                    package_name: strings.1.as_ptr(),
                    user_id: checked_i32(call.user_id, "user ID")?,
                    flags: call.flags,
                    app_id: checked_i32(call.package.app_id, "appId")?,
                    se_info: strings.2.as_ptr(),
                    target_sdk_version: call.package.target_sdk_version,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        let mut results = vec![NativeCreateAppDataResult::default(); args.len()];
        let mut error = [0 as c_char; ERROR_CAPACITY];
        let status = unsafe {
            native_storage_create_app_data_batch(
                args.as_ptr(),
                args.len(),
                results.as_mut_ptr(),
                error.as_mut_ptr(),
                error.len(),
            )
        };
        status_result(status, &error)?;
        Ok(results
            .into_iter()
            .map(|result| CreateAppDataOutcome {
                ce_data_inode: result.ce_data_inode,
                error: (result.exception_code != 0).then(|| {
                    c_buffer(&result.exception_message).unwrap_or_else(|| {
                        format!("installd createAppData exception {}", result.exception_code)
                    })
                }),
            })
            .collect())
    }

    fn destroy_app_data(
        &self,
        package: &PackageAppDataSpec,
        user_id: u32,
        flags: i32,
        ce_data_inode: i64,
    ) -> Result<(), String> {
        package_unit_call(package, user_id, |uuid, name, user, error, size| unsafe {
            native_storage_destroy_app_data(uuid, name, user, flags, ce_data_inode, error, size)
        })
    }

    fn link_native_library_directory(
        &self,
        package: &PackageAppDataSpec,
        user_id: u32,
        path: &Path,
    ) -> Result<(), String> {
        let path = required_cstring(
            path.to_str()
                .ok_or_else(|| "native library path is not UTF-8".to_owned())?,
            "native library path",
        )?;
        package_unit_call(package, user_id, |uuid, name, user, error, size| unsafe {
            native_storage_link_native_library_directory(
                uuid,
                name,
                path.as_ptr(),
                user,
                error,
                size,
            )
        })
    }

    fn prepare_external_app_dirs(
        &self,
        package_name: &str,
        user_id: u32,
        uid: u32,
    ) -> Result<(), String> {
        let package_name = required_cstring(package_name, "package name")?;
        unit_call(|error, size| unsafe {
            super::native_storage_ensure_app_dirs_created(
                user_id,
                package_name.as_ptr(),
                uid,
                error,
                size,
            )
        })
    }

    fn restorecon_app_data(
        &self,
        package: &PackageAppDataSpec,
        user_id: u32,
        flags: i32,
    ) -> Result<(), String> {
        let se_info = required_cstring(&package.se_info, "seinfo")?;
        package_unit_call(package, user_id, |uuid, name, user, error, size| unsafe {
            native_storage_restorecon_app_data(
                uuid,
                name,
                user,
                flags,
                package.app_id as i32,
                se_info.as_ptr(),
                error,
                size,
            )
        })
    }

    fn migrate_app_data(
        &self,
        package: &PackageAppDataSpec,
        user_id: u32,
        target_storage_flag: i32,
    ) -> Result<(), String> {
        package_unit_call(package, user_id, |uuid, name, user, error, size| unsafe {
            native_storage_migrate_app_data(uuid, name, user, target_storage_flag, error, size)
        })
    }

    fn clear_app_data(
        &self,
        package: &PackageAppDataSpec,
        user_id: u32,
        flags: i32,
        ce_data_inode: i64,
    ) -> Result<(), String> {
        package_unit_call(package, user_id, |uuid, name, user, error, size| unsafe {
            native_storage_clear_app_data(uuid, name, user, flags, ce_data_inode, error, size)
        })
    }

    fn restore_app_data_snapshot(
        &self,
        package: &PackageAppDataSpec,
        user_id: u32,
        snapshot_id: i32,
        flags: i32,
    ) -> Result<(), String> {
        let se_info = required_cstring(&package.se_info, "seinfo")?;
        package_unit_call(package, user_id, |uuid, name, user, error, size| unsafe {
            native_storage_restore_app_data_snapshot(
                uuid,
                name,
                package.app_id as i32,
                se_info.as_ptr(),
                user,
                snapshot_id,
                flags,
                error,
                size,
            )
        })
    }

    fn destroy_app_profiles(&self, package_name: &str) -> Result<(), String> {
        let package_name = required_cstring(package_name, "package name")?;
        unit_call(|error, size| unsafe {
            native_storage_destroy_app_profiles(package_name.as_ptr(), error, size)
        })
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct NativeAppDataKeystore;

impl NativeAppDataKeystore {
    fn service(&self) -> Result<Strong<dyn IKeystoreMaintenance>, String> {
        binder::get_interface(KEYSTORE_MAINTENANCE_SERVICE)
            .map_err(|error| format!("Keystore maintenance is unavailable: {error}"))
    }
}

impl AppDataKeystoreBackend for NativeAppDataKeystore {
    fn ping(&self) -> Result<(), String> {
        self.service()?
            .as_binder()
            .ping_binder()
            .map_err(|error| format!("Keystore maintenance ping failed: {error}"))
    }

    fn clear_app_namespace(&self, uid: i64) -> Result<(), String> {
        self.service()?
            .clearNamespace(Domain::APP, uid)
            .map_err(|error| format!("Keystore clearNamespace failed: {error}"))
    }
}

fn validate_package(package: &PackageAppDataSpec) -> Result<(), AppDataEffectsError> {
    if package.package_name.is_empty()
        || package.package_name.contains('/')
        || package.package_name.as_bytes().contains(&0)
    {
        return Err(AppDataEffectsError::InvalidInput(
            "invalid package name".to_owned(),
        ));
    }
    if !(FIRST_APPLICATION_APP_ID..=LAST_APPLICATION_APP_ID).contains(&package.app_id) {
        return Err(AppDataEffectsError::InvalidInput(
            "AppData appId is outside the application range".to_owned(),
        ));
    }
    if package.se_info.is_empty() || package.se_info.as_bytes().contains(&0) {
        return Err(AppDataEffectsError::InvalidInput(
            "missing or invalid seinfo".to_owned(),
        ));
    }
    if package.target_sdk_version < 0 {
        return Err(AppDataEffectsError::InvalidInput(
            "negative target SDK".to_owned(),
        ));
    }
    if let Some(uuid) = &package.volume_uuid {
        if uuid.is_empty() || uuid.contains('/') || uuid.as_bytes().contains(&0) {
            return Err(AppDataEffectsError::InvalidInput(
                "invalid private-volume UUID".to_owned(),
            ));
        }
    }
    if let Some(path) = &package.native_library_path_32 {
        if !absolute_normal_path(path) {
            return Err(AppDataEffectsError::InvalidInput(
                "native library path is not an absolute normalized path".to_owned(),
            ));
        }
    }
    Ok(())
}

fn absolute_normal_path(path: &Path) -> bool {
    let mut components = path.components();
    matches!(components.next(), Some(Component::RootDir))
        && components.next().is_some()
        && components.all(|component| matches!(component, Component::Normal(_)))
}

fn validate_installed_users<'a>(
    installed: &'a [InstalledUserAppDataSpec],
    facts: &'a AppDataStorageFacts,
) -> Result<Vec<(&'a InstalledUserAppDataSpec, &'a AppDataUserStorageFacts)>, AppDataEffectsError> {
    let mut seen = BTreeSet::new();
    installed
        .iter()
        .map(|installed| {
            if !seen.insert(installed.user_id) {
                return Err(AppDataEffectsError::InvalidInput(format!(
                    "Package install repeats user {}",
                    installed.user_id
                )));
            }
            let facts = facts.users.get(&installed.user_id).ok_or(
                AppDataEffectsError::IncompleteUserFacts {
                    user_id: installed.user_id,
                },
            )?;
            checked_i32(installed.user_id, "user ID").map_err(AppDataEffectsError::InvalidInput)?;
            checked_uid(installed.user_id, FIRST_APPLICATION_APP_ID)?;
            if (facts.running || facts.unlocking_or_unlocked || facts.key_unlocked)
                && !facts.de_prepared
            {
                return Err(AppDataEffectsError::DependencyNotReady(
                    "device-encrypted user storage",
                ));
            }
            // API 34 deliberately reports unlocking-or-unlocked from Storage key state while an
            // AMS user is STOPPING/SHUTDOWN, where `running` is already false.
            Ok((installed, facts))
        })
        .collect()
}

fn storage_flags_for_post_commit(user: &AppDataUserStorageFacts) -> Option<i32> {
    if !user.de_prepared {
        None
    } else if user.key_unlocked && user.ce_prepared {
        Some(STORAGE_FLAG_DE | STORAGE_FLAG_CE)
    } else if user.running {
        Some(STORAGE_FLAG_DE)
    } else {
        None
    }
}

fn validate_user_flags(
    facts: AppDataStorageFacts,
    package: &PackageAppDataSpec,
    user_id: u32,
    flags: i32,
) -> Result<(), AppDataEffectsError> {
    require_volume(&facts, package.volume_uuid.as_ref())?;
    if !valid_storage_flags(flags) {
        return Err(AppDataEffectsError::InvalidInput(
            "invalid CE/DE storage flags".to_owned(),
        ));
    }
    let user = facts
        .users
        .get(&user_id)
        .ok_or(AppDataEffectsError::IncompleteUserFacts { user_id })?;
    if flags & STORAGE_FLAG_CE != 0 && (!user.key_unlocked || !user.ce_prepared) {
        return Err(AppDataEffectsError::CeUnavailable { user_id });
    }
    Ok(())
}

fn valid_storage_flags(flags: i32) -> bool {
    flags != 0 && flags & !(STORAGE_FLAG_DE | STORAGE_FLAG_CE) == 0
}

fn require_volume(
    facts: &AppDataStorageFacts,
    volume_uuid: Option<&String>,
) -> Result<(), AppDataEffectsError> {
    let volume = volume_uuid.cloned();
    if facts.mounted_writable_private_volumes.contains(&volume) {
        Ok(())
    } else {
        Err(AppDataEffectsError::VolumeUnavailable(volume))
    }
}

fn complete_se_info(base: &str, instant_app: bool) -> String {
    if instant_app {
        format!("{base}:ephemeralapp:complete")
    } else {
        format!("{base}:complete")
    }
}

fn checked_uid(user_id: u32, app_id: u32) -> Result<u32, AppDataEffectsError> {
    user_id
        .checked_mul(PER_USER_RANGE)
        .and_then(|base| base.checked_add(app_id))
        .ok_or_else(|| AppDataEffectsError::InvalidInput("application UID overflow".to_owned()))
}

fn issue(
    operation: AppDataEffectOperation,
    user_id: Option<u32>,
    message: String,
) -> AppDataEffectIssue {
    AppDataEffectIssue {
        operation,
        user_id,
        message,
    }
}

fn checked_i32(value: u32, description: &str) -> Result<i32, String> {
    i32::try_from(value).map_err(|_| format!("{description} exceeds installd range"))
}

fn required_cstring(value: &str, description: &str) -> Result<CString, String> {
    if value.is_empty() {
        return Err(format!("{description} is empty"));
    }
    CString::new(value).map_err(|_| format!("{description} contains an embedded NUL"))
}

fn optional_cstring(value: Option<&str>) -> Result<Option<CString>, String> {
    value
        .map(|value| required_cstring(value, "volume UUID"))
        .transpose()
}

fn package_unit_call(
    package: &PackageAppDataSpec,
    user_id: u32,
    call: impl FnOnce(*const c_char, *const c_char, i32, *mut c_char, usize) -> i32,
) -> Result<(), String> {
    let uuid = optional_cstring(package.volume_uuid.as_deref())?;
    let package_name = required_cstring(&package.package_name, "package name")?;
    let user_id = checked_i32(user_id, "user ID")?;
    unit_call(|error, size| {
        call(
            uuid.as_ref().map_or(std::ptr::null(), |uuid| uuid.as_ptr()),
            package_name.as_ptr(),
            user_id,
            error,
            size,
        )
    })
}

fn unit_call(call: impl FnOnce(*mut c_char, usize) -> i32) -> Result<(), String> {
    let mut error = [0 as c_char; ERROR_CAPACITY];
    status_result(call(error.as_mut_ptr(), error.len()), &error)
}

fn status_result(status: i32, error: &[c_char]) -> Result<(), String> {
    if status == 0 {
        Ok(())
    } else {
        Err(c_buffer(error).unwrap_or_else(|| format!("native AppData status {status}")))
    }
}

fn c_buffer(buffer: &[c_char]) -> Option<String> {
    if buffer.is_empty() || buffer[0] == 0 {
        return None;
    }
    // SAFETY: all bridge output buffers are fixed-size, zero-filled, and NUL-terminated.
    Some(
        unsafe { CStr::from_ptr(buffer.as_ptr()) }
            .to_string_lossy()
            .into_owned(),
    )
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AppDataEffectsError {
    DependencyNotReady(&'static str),
    IncompleteUserFacts { user_id: u32 },
    CeUnavailable { user_id: u32 },
    VolumeUnavailable(Option<String>),
    InvalidInput(String),
    Authority(String),
}

impl fmt::Display for AppDataEffectsError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DependencyNotReady(owner) => write!(formatter, "{owner} is not ready"),
            Self::IncompleteUserFacts { user_id } => {
                write!(
                    formatter,
                    "AppData user facts are incomplete for user {user_id}"
                )
            }
            Self::CeUnavailable { user_id } => {
                write!(
                    formatter,
                    "CE storage is locked or unprepared for user {user_id}"
                )
            }
            Self::VolumeUnavailable(None) => {
                formatter.write_str("internal private storage is not mounted writable")
            }
            Self::VolumeUnavailable(Some(uuid)) => {
                write!(formatter, "private volume {uuid:?} is not mounted writable")
            }
            Self::InvalidInput(message) | Self::Authority(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for AppDataEffectsError {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::Mutex;

    #[derive(Clone)]
    struct FakeFacts(Arc<Mutex<AppDataStorageFacts>>);

    impl AppDataStorageFactsSource for FakeFacts {
        fn snapshot(&self) -> AppDataStorageFacts {
            self.0.lock().unwrap().clone()
        }
    }

    #[derive(Default)]
    struct FakeAuthority {
        calls: Mutex<Vec<String>>,
        batches: Mutex<VecDeque<Result<Vec<CreateAppDataOutcome>, String>>>,
        destroy_error: Mutex<Option<String>>,
    }

    impl AppDataAuthorityBackend for FakeAuthority {
        fn ping(&self) -> Result<(), String> {
            self.calls.lock().unwrap().push("ping".to_owned());
            Ok(())
        }

        fn create_app_data_batch(
            &self,
            calls: &[CreateAppDataCall],
        ) -> Result<Vec<CreateAppDataOutcome>, String> {
            self.calls.lock().unwrap().push(format!(
                "create:{}",
                calls
                    .iter()
                    .map(|call| call.user_id.to_string())
                    .collect::<Vec<_>>()
                    .join(",")
            ));
            self.batches.lock().unwrap().pop_front().unwrap_or_else(|| {
                Ok(calls
                    .iter()
                    .map(|_| CreateAppDataOutcome {
                        ce_data_inode: 42,
                        error: None,
                    })
                    .collect())
            })
        }

        fn destroy_app_data(
            &self,
            _package: &PackageAppDataSpec,
            user_id: u32,
            flags: i32,
            _ce_data_inode: i64,
        ) -> Result<(), String> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("destroy:{user_id}:{flags}"));
            self.destroy_error
                .lock()
                .unwrap()
                .clone()
                .map_or(Ok(()), Err)
        }

        fn link_native_library_directory(
            &self,
            _package: &PackageAppDataSpec,
            user_id: u32,
            _path: &Path,
        ) -> Result<(), String> {
            self.calls.lock().unwrap().push(format!("link:{user_id}"));
            Ok(())
        }

        fn prepare_external_app_dirs(
            &self,
            _package_name: &str,
            user_id: u32,
            _uid: u32,
        ) -> Result<(), String> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("external:{user_id}"));
            Ok(())
        }

        fn restorecon_app_data(
            &self,
            _package: &PackageAppDataSpec,
            user_id: u32,
            flags: i32,
        ) -> Result<(), String> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("restorecon:{user_id}:{flags}"));
            Ok(())
        }

        fn migrate_app_data(
            &self,
            _package: &PackageAppDataSpec,
            user_id: u32,
            flags: i32,
        ) -> Result<(), String> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("migrate:{user_id}:{flags}"));
            Ok(())
        }

        fn clear_app_data(
            &self,
            _package: &PackageAppDataSpec,
            user_id: u32,
            flags: i32,
            _ce_data_inode: i64,
        ) -> Result<(), String> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("clear:{user_id}:{flags}"));
            Ok(())
        }

        fn restore_app_data_snapshot(
            &self,
            _package: &PackageAppDataSpec,
            user_id: u32,
            _snapshot_id: i32,
            flags: i32,
        ) -> Result<(), String> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("restore:{user_id}:{flags}"));
            Ok(())
        }

        fn destroy_app_profiles(&self, _package_name: &str) -> Result<(), String> {
            self.calls.lock().unwrap().push("profiles".to_owned());
            Ok(())
        }
    }

    #[derive(Default)]
    struct FakeKeystore {
        calls: Mutex<Vec<i64>>,
    }

    impl AppDataKeystoreBackend for FakeKeystore {
        fn ping(&self) -> Result<(), String> {
            Ok(())
        }

        fn clear_app_namespace(&self, uid: i64) -> Result<(), String> {
            self.calls.lock().unwrap().push(uid);
            Ok(())
        }
    }

    fn facts() -> AppDataStorageFacts {
        AppDataStorageFacts {
            generation: 7,
            private_volumes_ready: true,
            install_users_ready: true,
            storage_keys_ready: true,
            mounted_writable_private_volumes: BTreeSet::from([None, Some("adopted".to_owned())]),
            users: BTreeMap::from([
                (
                    0,
                    AppDataUserStorageFacts {
                        user_id: 0,
                        running: true,
                        unlocking_or_unlocked: true,
                        key_unlocked: true,
                        de_prepared: true,
                        ce_prepared: true,
                    },
                ),
                (
                    10,
                    AppDataUserStorageFacts {
                        user_id: 10,
                        running: true,
                        unlocking_or_unlocked: false,
                        key_unlocked: false,
                        de_prepared: true,
                        ce_prepared: false,
                    },
                ),
            ]),
        }
    }

    fn package() -> PackageAppDataSpec {
        PackageAppDataSpec {
            volume_uuid: None,
            package_name: "com.example.app".to_owned(),
            app_id: 10_042,
            se_info: "default:targetSdkVersion=34".to_owned(),
            target_sdk_version: 34,
            uses_sdk_libraries: true,
            native_library_path_32: Some(PathBuf::from("/data/app/lib")),
            no_app_data_storage: false,
        }
    }

    fn effects(
        facts: AppDataStorageFacts,
        authority: Arc<FakeAuthority>,
        keystore: Arc<FakeKeystore>,
    ) -> StorageAppDataEffects {
        StorageAppDataEffects::with_backends(
            Arc::new(FakeFacts(Arc::new(Mutex::new(facts)))),
            authority,
            keystore,
        )
    }

    #[test]
    fn post_commit_preserves_batch_recovery_and_external_callback_order() {
        let authority = Arc::new(FakeAuthority::default());
        authority.batches.lock().unwrap().extend([
            Ok(vec![
                CreateAppDataOutcome {
                    ce_data_inode: 11,
                    error: None,
                },
                CreateAppDataOutcome {
                    ce_data_inode: -1,
                    error: Some("bad owner".to_owned()),
                },
            ]),
            Ok(vec![CreateAppDataOutcome {
                ce_data_inode: -1,
                error: None,
            }]),
        ]);
        let effects = effects(
            facts(),
            authority.clone(),
            Arc::new(FakeKeystore::default()),
        );
        let report = effects
            .prepare_post_commit(&PostCommitAppDataRequest {
                package: package(),
                installed_users: vec![
                    InstalledUserAppDataSpec {
                        user_id: 0,
                        instant_app: false,
                    },
                    InstalledUserAppDataSpec {
                        user_id: 10,
                        instant_app: true,
                    },
                ],
            })
            .unwrap();

        assert_eq!(report.facts_generation, 7);
        assert_eq!(report.prepared_users.len(), 2);
        assert_eq!(report.issues.len(), 1);
        assert_eq!(
            authority.calls.lock().unwrap().as_slice(),
            [
                "create:0,10",
                "link:0",
                "external:0",
                "destroy:10:1",
                "create:10",
            ]
        );
    }

    #[test]
    fn missing_user_or_unmounted_volume_fails_before_authority_call() {
        let authority = Arc::new(FakeAuthority::default());
        let effects = effects(
            facts(),
            authority.clone(),
            Arc::new(FakeKeystore::default()),
        );
        let mut request = PostCommitAppDataRequest {
            package: package(),
            installed_users: vec![InstalledUserAppDataSpec {
                user_id: 11,
                instant_app: false,
            }],
        };
        assert!(matches!(
            effects.prepare_post_commit(&request),
            Err(AppDataEffectsError::IncompleteUserFacts { user_id: 11 })
        ));
        request.package.volume_uuid = Some("missing".to_owned());
        request.installed_users[0].user_id = 0;
        assert!(matches!(
            effects.prepare_post_commit(&request),
            Err(AppDataEffectsError::VolumeUnavailable(_))
        ));
        assert!(authority.calls.lock().unwrap().is_empty());
    }

    #[test]
    fn staged_restore_rejects_ce_while_locked_without_partial_wipe() {
        let authority = Arc::new(FakeAuthority::default());
        let effects = effects(
            facts(),
            authority.clone(),
            Arc::new(FakeKeystore::default()),
        );
        let error = effects
            .restore_staged_rollback(&StagedRollbackAppDataRequest {
                package: package(),
                snapshot_id: 8,
                policy: RollbackDataPolicy::Restore,
                users: vec![StagedRollbackUser {
                    user_id: 10,
                    include_ce: true,
                    ce_data_inode: 0,
                }],
            })
            .unwrap_err();
        assert_eq!(error, AppDataEffectsError::CeUnavailable { user_id: 10 });
        assert!(authority.calls.lock().unwrap().is_empty());
    }

    #[test]
    fn explicit_abort_cleanup_orders_profiles_before_user_data_and_keystore() {
        let authority = Arc::new(FakeAuthority::default());
        let keystore = Arc::new(FakeKeystore::default());
        let effects = effects(facts(), authority.clone(), keystore.clone());
        let report = effects
            .destroy_prepared_app_data(
                &package(),
                &[
                    PreparedAppDataUser {
                        user_id: 0,
                        storage_flags: STORAGE_FLAG_DE | STORAGE_FLAG_CE,
                        ce_data_inode: 11,
                    },
                    PreparedAppDataUser {
                        user_id: 10,
                        storage_flags: STORAGE_FLAG_DE,
                        ce_data_inode: -1,
                    },
                ],
                true,
                true,
            )
            .unwrap();
        assert!(report.issues.is_empty());
        assert_eq!(
            authority.calls.lock().unwrap().as_slice(),
            ["profiles", "destroy:0:3", "destroy:10:1"]
        );
        assert_eq!(
            keystore.calls.lock().unwrap().as_slice(),
            [10_042, 1_010_042]
        );
    }
}
