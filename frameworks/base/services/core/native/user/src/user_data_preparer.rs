// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/pm/UserDataPreparer.java
// Copyright (C) 2017 The Android Open Source Project

//! Native `UserDataPreparer` storage sequencing.
//!
//! This is deliberately a User-owner state machine, not a storage daemon. It acquires Package's
//! existing install-lock capability, supplies the mature Storage/installd authorities, and
//! executes synchronously on the same lifecycle path as `UserManagerService`.

use super::registry::{ReconcileStorageUser, STORAGE_FLAG_CE, STORAGE_FLAG_DE};
use super::types::USER_SYSTEM;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Classification supplied by the operation's real owner, before any diagnostic string readout.
/// Unknown Native failures must never enter AOSP's catch(Exception) recovery/destruction path.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum UserDataPreparerOperationError {
    Exception(String),
    Error(String),
    NativeBoundary(String),
}

/// One entry from any of UserDataPreparer's five user-directory scans.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReconcileDirectoryEntry {
    pub path: PathBuf,
    pub is_directory: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum UserDataPreparerDiagnostic {
    PrepareFailed {
        volume_uuid: Option<String>,
        user_id: i32,
        error: String,
    },
    DestroyFailed {
        volume_uuid: Option<String>,
        user_id: i32,
        error: String,
    },
    RecoveryFailed {
        volume_uuid: Option<String>,
        user_id: i32,
        error: String,
    },
    SystemUserRecoveryRequested {
        error: String,
    },
    InvalidUserDirectory {
        path: PathBuf,
    },
    StaleUserDirectory {
        path: PathBuf,
        user_id: i32,
        error: String,
    },
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct UserDataPreparerReport {
    pub diagnostics: Vec<UserDataPreparerDiagnostic>,
    pub completion: Option<UserDataPreparerBatchCompletion>,
}

/// The API-34 UserDataPreparer entry point whose synchronous batch produced a completion.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum UserDataPreparerBatchOperation {
    Prepare {
        user_id: i32,
        requested_storage_flags: i32,
    },
    Destroy {
        user_id: i32,
        requested_storage_flags: i32,
    },
    Reconcile {
        volume_uuid: Option<String>,
    },
}

/// Whether the public UserDataPreparer entry point reached the end of its AOSP volume loop.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UserDataPreparerBatchStatus {
    Complete,
    /// A non-catchable Native boundary, RecoverySystem, or volume query stopped later volumes.
    /// The rows still
    /// describe every effect that ran before the synchronous exception escaped.
    Aborted,
}

/// Final readiness effect of one storage flag during one real UserDataPreparer batch.
///
/// `Invalidated` deliberately makes no claim that every byte was removed: AOSP logs and
/// continues when a destroy step fails.  It means that no consumer may retain an earlier
/// readiness claim for this flag after the attempted prepare/destroy sequence.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UserStorageFlagOutcome {
    Unchanged,
    Prepared,
    Invalidated,
}

/// Complete DE/CE result for one user and one volume touched by a batch.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UserVolumeStorageBatchResult {
    pub user_id: i32,
    pub volume_uuid: Option<String>,
    pub de: UserStorageFlagOutcome,
    pub ce: UserStorageFlagOutcome,
}

impl UserVolumeStorageBatchResult {
    fn new(user_id: i32, volume_uuid: Option<&str>) -> Self {
        Self {
            user_id,
            volume_uuid: owned_volume(volume_uuid),
            de: UserStorageFlagOutcome::Unchanged,
            ce: UserStorageFlagOutcome::Unchanged,
        }
    }

    fn set_outcome(&mut self, storage_flags: i32, outcome: UserStorageFlagOutcome) {
        if storage_flags & STORAGE_FLAG_DE != 0 {
            self.de = outcome;
        }
        if storage_flags & STORAGE_FLAG_CE != 0 {
            self.ce = outcome;
        }
    }
}

/// One synchronous prepare/destroy batch, or one locked reconcile cleanup result.
/// Completion records only actual per-volume effects; it is not a topology readiness gate.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UserDataPreparerBatchCompletion {
    pub operation: UserDataPreparerBatchOperation,
    pub status: UserDataPreparerBatchStatus,
    pub volumes: Vec<UserVolumeStorageBatchResult>,
}

/// Storage-owned completion edge used by UserDataPreparer.
///
/// Only effects that actually completed are published under the short Storage data lock.
/// No cached user/volume/path readiness or Handler round-trip may precede the original
/// internal prepare operation. No Integration-owned cache participates.
pub trait UserDataPreparerCompletionEffects: Send + Sync {
    fn complete_batch(
        &self,
        completion: &UserDataPreparerBatchCompletion,
    ) -> Result<(), String>;
}

/// Narrow Storage authority used by `UserDataPreparer`.
///
/// `None` is the internal private volume, matching the nullable `volumeUuid` used by AOSP.
/// Implementations retain all Binder identity and SELinux behavior of their existing owner.
pub trait UserStorageBackend: Send + Sync {
    /// Returns writable adopted private volume UUIDs; internal storage is deliberately absent.
    fn writable_private_volume_uuids(&self) -> Result<Vec<String>, String>;

    fn prepare_user_storage(
        &self,
        volume_uuid: Option<&str>,
        user_id: i32,
        serial_number: i32,
        storage_flags: i32,
    ) -> Result<(), UserDataPreparerOperationError>;

    fn destroy_user_storage(
        &self,
        volume_uuid: Option<&str>,
        user_id: i32,
        storage_flags: i32,
    ) -> Result<(), UserDataPreparerOperationError>;

    /// Enforces `user.serial` over the exact directory set selected by AOSP for this volume and
    /// DE/CE flag combination.
    fn enforce_user_serial_numbers(
        &self,
        volume_uuid: Option<&str>,
        user_id: i32,
        serial_number: i32,
        storage_flags: i32,
    ) -> Result<(), String>;

    /// Enforces `user.serial` for one concrete directory during stale-user reconciliation.
    fn enforce_serial_number(&self, directory: &Path, serial_number: i32) -> Result<(), String>;

    /// Deletes UserManager-owned internal system-directory contents before vold removes the
    /// storage root.  It covers `/data/system/users`, `system_de`, and `system_ce` exactly as
    /// selected by `storage_flags`.
    fn destroy_internal_user_system_data(
        &self,
        user_id: i32,
        storage_flags: i32,
    ) -> Result<(), String>;

    fn set_system_property(&self, name: &str, value: &str) -> Result<(), String>;

    /// Requests recovery's destructive system-user prompt after both prepare attempts failed.
    fn reboot_prompt_and_wipe_user_data(&self, reason: &str) -> Result<(), String>;

    /// Lists the union of `data/user_de`, `data/user`, `system_de`, `system_ce`, and `misc_ce`
    /// directories for a mounted volume.  The Storage owner owns the concrete Environment paths.
    fn list_user_directories(
        &self,
        volume_uuid: Option<&str>,
    ) -> Result<Vec<ReconcileDirectoryEntry>, String>;
}

/// Narrow installd authority used by `UserDataPreparer` while Package's install lock is held.
pub trait UserDataInstallerBackend: Send + Sync {
    fn create_user_data(
        &self,
        volume_uuid: Option<&str>,
        user_id: i32,
        serial_number: i32,
        storage_flags: i32,
    ) -> Result<(), UserDataPreparerOperationError>;

    fn destroy_user_data(
        &self,
        volume_uuid: Option<&str>,
        user_id: i32,
        storage_flags: i32,
    ) -> Result<(), UserDataPreparerOperationError>;
}

/// Opaque guard for PackageManagerService's one existing `mInstallLock`.
///
/// UserDataPreparer retains this guard only while executing the API-34 scope selected by the
/// caller.  It never receives Package state, an installd client, or an installation operation.
pub trait UserDataPreparerPackageLockGuard {}

/// PackageManagerService's narrow `mInstallLock` capability consumed by UserDataPreparer.
///
/// `prepare_user_data` and `destroy_user_data` acquire this once before the original Storage
/// operations, then retain it through every internal/adopted-volume call, recovery retry, and
/// completed-effect publication. `reconcile_users` intentionally mirrors API 34's
/// narrower scope: it acquires once for each stale-user `destroyUserDataLI` operation, not while
/// scanning user directories.  The Package owner validates the user/flag tuple and fails closed
/// when its matching authority is unavailable.
pub trait UserDataPreparerPackageLock: Send + Sync {
    fn acquire_user_data_preparer_batch(
        &self,
        user_id: i32,
        storage_flags: i32,
    ) -> Result<Box<dyn UserDataPreparerPackageLockGuard + '_>, String>;
}

/// Mechanical API-34 `UserDataPreparer`, parameterized only by the existing Android authorities
/// it calls, Package's existing install-lock capability, and Storage's completion edge.  It
/// neither owns a Looper nor starts a thread.
pub struct UserDataPreparer<S, I, C, L> {
    storage: S,
    installer: I,
    completion: C,
    package_lock: L,
}

impl<S, I, C, L> UserDataPreparer<S, I, C, L>
where
    S: UserStorageBackend,
    I: UserDataInstallerBackend,
    C: UserDataPreparerCompletionEffects,
    L: UserDataPreparerPackageLock,
{
    pub fn new(
        storage: S,
        installer: I,
        completion: C,
        package_lock: L,
    ) -> Self {
        Self {
            storage,
            installer,
            completion,
            package_lock,
        }
    }

    /// Prepares internal storage before every writable adopted volume.  A volume failure is
    /// destroyed and retried once with DE included, exactly like `prepareUserDataLI`.
    pub fn prepare_user_data(
        &self,
        user_id: i32,
        serial_number: i32,
        storage_flags: i32,
    ) -> Result<UserDataPreparerReport, String> {
        // API 34 enters PackageManagerService's one mInstallLock before obtaining the mounted
        // volume list. Keep it through the final completion edge too: releasing it earlier
        // would permit another Package install/app-data transaction to interleave one User batch.
        let _package_guard = self
            .package_lock
            .acquire_user_data_preparer_batch(user_id, storage_flags)?;
        let mut report = UserDataPreparerReport::default();
        let mut results = Vec::new();
        let mut internal = UserVolumeStorageBatchResult::new(user_id, None);
        let mut operation_result = self.prepare_user_data_li(
            None,
            user_id,
            serial_number,
            storage_flags,
            true,
            &mut internal,
            &mut report,
        );
        results.push(internal);
        // API 34 queries the current adopted volumes only after the internal prepare/recovery
        // returns. Keep completed effects in the receipt even if this subsequent query fails.
        let volumes = if operation_result.is_ok() {
            match self.storage.writable_private_volume_uuids() {
                Ok(volumes) => volumes,
                Err(error) => {
                    operation_result = Err(error);
                    Vec::new()
                }
            }
        } else {
            Vec::new()
        };
        if operation_result.is_ok() {
            for volume_uuid in volumes {
                let mut result = UserVolumeStorageBatchResult::new(user_id, Some(&volume_uuid));
                if let Err(error) = self.prepare_user_data_li(
                    Some(&volume_uuid),
                    user_id,
                    serial_number,
                    storage_flags,
                    true,
                    &mut result,
                    &mut report,
                ) {
                    results.push(result);
                    let completion = UserDataPreparerBatchCompletion {
                        operation: UserDataPreparerBatchOperation::Prepare {
                            user_id,
                            requested_storage_flags: storage_flags,
                        },
                        status: UserDataPreparerBatchStatus::Aborted,
                        volumes: results,
                    };
                    let completion_result = self.finish_batch(&completion);
                    return Err(combine_batch_errors(error, completion_result.err()));
                }
                results.push(result);
            }
        }
        let completion = UserDataPreparerBatchCompletion {
            operation: UserDataPreparerBatchOperation::Prepare {
                user_id,
                requested_storage_flags: storage_flags,
            },
            status: if operation_result.is_ok() {
                UserDataPreparerBatchStatus::Complete
            } else {
                UserDataPreparerBatchStatus::Aborted
            },
            volumes: results,
        };
        let completion_result = self.finish_batch(&completion);
        report.completion = Some(completion);
        if let Err(error) = operation_result {
            return Err(combine_batch_errors(error, completion_result.err()));
        }
        completion_result?;
        Ok(report)
    }

    /// Destroys adopted volumes before internal storage, matching `destroyUserData`.
    pub fn destroy_user_data(
        &self,
        user_id: i32,
        storage_flags: i32,
    ) -> Result<UserDataPreparerReport, String> {
        // As above, this is one all-volume API-34 batch, not a lock around individual installd
        // calls. Adopted volumes are destroyed first while retaining the same Package guard.
        let _package_guard = self
            .package_lock
            .acquire_user_data_preparer_batch(user_id, storage_flags)?;
        let volumes = self.storage.writable_private_volume_uuids()?;
        let mut report = UserDataPreparerReport::default();
        let mut results = Vec::with_capacity(volumes.len() + 1);
        let mut operation_result = Ok(());
        for volume_uuid in volumes {
            let mut result = UserVolumeStorageBatchResult::new(user_id, Some(&volume_uuid));
            operation_result = self.destroy_user_data_li(
                Some(&volume_uuid),
                user_id,
                storage_flags,
                &mut result,
                &mut report,
            );
            results.push(result);
            if operation_result.is_err() {
                break;
            }
        }
        if operation_result.is_ok() {
            let mut internal = UserVolumeStorageBatchResult::new(user_id, None);
            operation_result = self.destroy_user_data_li(
                None, user_id, storage_flags, &mut internal, &mut report);
            results.push(internal);
        }
        let completion = UserDataPreparerBatchCompletion {
            operation: UserDataPreparerBatchOperation::Destroy {
                user_id,
                requested_storage_flags: storage_flags,
            },
            status: if operation_result.is_ok() {
                UserDataPreparerBatchStatus::Complete
            } else {
                UserDataPreparerBatchStatus::Aborted
            },
            volumes: results,
        };
        let completion_result = self.finish_batch(&completion);
        report.completion = Some(completion);
        if let Err(error) = operation_result {
            return Err(combine_batch_errors(error, completion_result.err()));
        }
        completion_result?;
        Ok(report)
    }

    /// Reconciles a mounted volume against User's exact live-user/serial snapshot.
    pub fn reconcile_users(
        &self,
        volume_uuid: Option<&str>,
        valid_users: &[ReconcileStorageUser],
    ) -> Result<UserDataPreparerReport, String> {
        let valid_users: BTreeMap<i32, i32> = valid_users
            .iter()
            .map(|user| (user.user_id, user.serial_number))
            .collect();
        let entries = self.storage.list_user_directories(volume_uuid)?;
        let mut report = UserDataPreparerReport::default();
        for entry in entries {
            // File.isDirectory is evaluated while consuming the list, after any preceding
            // stale-user cleanup; the directory may no longer exist by then.
            if !entry.path.is_dir() {
                continue;
            }
            let Some(user_id) = parse_user_id(&entry.path) else {
                report
                    .diagnostics
                    .push(UserDataPreparerDiagnostic::InvalidUserDirectory { path: entry.path });
                continue;
            };
            let destroy_error = match valid_users.get(&user_id) {
                None => Some("no matching user was found".into()),
                Some(serial_number) => self
                    .storage
                    .enforce_serial_number(&entry.path, *serial_number)
                    .err(),
            };
            if let Some(error) = destroy_error {
                report
                    .diagnostics
                    .push(UserDataPreparerDiagnostic::StaleUserDirectory {
                        path: entry.path,
                        user_id,
                        error,
                    });
                let mut result = UserVolumeStorageBatchResult::new(user_id, volume_uuid);
                // API-34 `reconcileUsers` scans without mInstallLock, then acquires it only for
                // each actual `destroyUserDataLI` invocation. Do not broaden this to a local
                // User lock or one lock per raw installd call.
                let _package_guard = self
                    .package_lock
                    .acquire_user_data_preparer_batch(user_id, STORAGE_FLAG_DE | STORAGE_FLAG_CE)?;
                let operation_result = self.destroy_user_data_li(
                    volume_uuid,
                    user_id,
                    STORAGE_FLAG_DE | STORAGE_FLAG_CE,
                    &mut result,
                    &mut report,
                );
                // This operation only invalidates already recorded data. It must not require
                // unrelated users' or volumes' preparation.
                // Publish before releasing mInstallLock, so a later prepare is not invalidated
                // by an old cleanup result. No directory was touched on an empty scan.
                let completion_result = self.finish_batch(&UserDataPreparerBatchCompletion {
                    operation: UserDataPreparerBatchOperation::Reconcile {
                        volume_uuid: owned_volume(volume_uuid),
                    },
                    status: UserDataPreparerBatchStatus::Complete,
                    volumes: vec![result],
                });
                if let Err(error) = operation_result {
                    return Err(combine_batch_errors(error, completion_result.err()));
                }
                completion_result?;
            }
        }
        Ok(report)
    }


    fn finish_batch(&self, completion: &UserDataPreparerBatchCompletion) -> Result<(), String> {
        self.completion.complete_batch(completion)
    }

    #[allow(clippy::too_many_arguments)]
    fn prepare_user_data_li(
        &self,
        volume_uuid: Option<&str>,
        user_id: i32,
        serial_number: i32,
        storage_flags: i32,
        allow_recover: bool,
        result: &mut UserVolumeStorageBatchResult,
        report: &mut UserDataPreparerReport,
    ) -> Result<(), String> {
        // A failure after any individual effect makes the selected readiness untrustworthy until
        // the whole sequence succeeds.  This is a completion fact only; it does not change the
        // API-34 calls or their order.
        result.set_outcome(storage_flags, UserStorageFlagOutcome::Invalidated);
        let prepared = (|| {
            self.storage.prepare_user_storage(
                volume_uuid,
                user_id,
                serial_number,
                storage_flags,
            )?;
            // The concrete Environment implementation reports the original serial/xattr
            // IOException or invalid-argument exception, not a missing Native owner bridge.
            self.storage.enforce_user_serial_numbers(
                volume_uuid,
                user_id,
                serial_number,
                storage_flags,
            ).map_err(UserDataPreparerOperationError::Exception)?;
            self.installer
                .create_user_data(volume_uuid, user_id, serial_number, storage_flags)?;
            if storage_flags & STORAGE_FLAG_CE != 0 && user_id == USER_SYSTEM {
                self.storage
                    .set_system_property("sys.user.0.ce_available", "true")
                    .map_err(UserDataPreparerOperationError::Exception)?;
            }
            Ok::<(), UserDataPreparerOperationError>(())
        })();
        let error = match prepared {
            Ok(()) => {
                result.set_outcome(storage_flags, UserStorageFlagOutcome::Prepared);
                return Ok(());
            }
            Err(UserDataPreparerOperationError::NativeBoundary(error)
                | UserDataPreparerOperationError::Error(error)) => return Err(error),
            Err(UserDataPreparerOperationError::Exception(error)) => error,
        };
        report
            .diagnostics
            .push(UserDataPreparerDiagnostic::PrepareFailed {
                volume_uuid: owned_volume(volume_uuid),
                user_id,
                error: error.clone(),
            });
        self.destroy_user_data_li(volume_uuid, user_id, storage_flags, result, report)?;
        if allow_recover {
            return self.prepare_user_data_li(
                volume_uuid,
                user_id,
                serial_number,
                storage_flags | STORAGE_FLAG_DE,
                false,
                result,
                report,
            );
        }
        report
            .diagnostics
            .push(UserDataPreparerDiagnostic::RecoveryFailed {
                volume_uuid: owned_volume(volume_uuid),
                user_id,
                error,
            });
        if user_id == USER_SYSTEM {
            let reason = "prepareUserData failed for system user";
            return match self.storage.reboot_prompt_and_wipe_user_data(reason) {
                Ok(()) => {
                    report.diagnostics.push(
                        UserDataPreparerDiagnostic::SystemUserRecoveryRequested {
                            error: reason.into(),
                        },
                    );
                    Ok(())
                }
                Err(recovery_error) => {
                    report.diagnostics.push(
                        UserDataPreparerDiagnostic::SystemUserRecoveryRequested {
                            error: recovery_error.clone(),
                        },
                    );
                    return Err(format!("error rebooting into recovery: {recovery_error}"));
                }
            };
        }
        Ok(())
    }

    fn destroy_user_data_li(
        &self,
        volume_uuid: Option<&str>,
        user_id: i32,
        storage_flags: i32,
        result: &mut UserVolumeStorageBatchResult,
        report: &mut UserDataPreparerReport,
    ) -> Result<(), String> {
        result.set_outcome(storage_flags, UserStorageFlagOutcome::Invalidated);
        // AOSP keeps this in one try block: failure of an earlier operation skips later work on
        // this volume, logs, and continues with other volumes.
        let result = (|| {
            self.installer
                .destroy_user_data(volume_uuid, user_id, storage_flags)?;
            if volume_uuid.is_none() {
                self.storage
                    .destroy_internal_user_system_data(user_id, storage_flags)
                    .map_err(UserDataPreparerOperationError::Exception)?;
            }
            self.storage
                .destroy_user_storage(volume_uuid, user_id, storage_flags)
        })();
        match result {
            Ok(()) => Ok(()),
            Err(UserDataPreparerOperationError::NativeBoundary(error)
                | UserDataPreparerOperationError::Error(error)) => Err(error),
            Err(UserDataPreparerOperationError::Exception(error)) => {
                report
                    .diagnostics
                    .push(UserDataPreparerDiagnostic::DestroyFailed {
                        volume_uuid: owned_volume(volume_uuid),
                        user_id,
                        error,
                    });
                Ok(())
            }
        }
    }
}

fn combine_batch_errors(operation_error: String, completion_error: Option<String>) -> String {
    match completion_error {
        Some(completion_error) => format!(
            "{operation_error}; UserDataPreparer completion also failed: {completion_error}"
        ),
        None => operation_error,
    }
}

fn parse_user_id(path: &Path) -> Option<i32> {
    path.file_name()?.to_str()?.parse().ok()
}

fn owned_volume(volume_uuid: Option<&str>) -> Option<String> {
    volume_uuid.map(str::to_owned)
}
