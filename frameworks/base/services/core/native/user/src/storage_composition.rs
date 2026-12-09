// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android production composition for API-34 `UserDataPreparer`.
//!
//! User retains the call order while Environment, Storage/vold, installd, system properties and
//! RecoverySystem retain their existing authorities. The adapters below are immutable handles;
//! they own no mounted-volume state, registry, queue, cache or worker.

use super::{
    NativeUserAuthority, NativeUserInstalldClient, UnpublishedNativeUserService, UserServiceError,
    UserStorageKeyEffects,
};
use native_framework::AndroidUserStorageEnvironment;
use crate::native_recovery_system::UserDataRecoveryAuthority;
use crate::native_storage_process::{
    StorageManagerUserStorageVoldProducer, StorageUserDataPreparerBatchCompletion,
    StorageUserDataPreparerBatchOperation, StorageUserDataPreparerBatchStatus,
    StorageUserStorageFlagOutcome, StorageUserVolumeBatchResult,
    UserDataPreparerCompletionProducer, StorageUserDataError,
};
use crate::native_user_state::{
    ReconcileDirectoryEntry, UserDataInstallerBackend, UserDataPreparerBatchCompletion,
    UserDataPreparerBatchOperation, UserDataPreparerBatchStatus, UserDataPreparerCompletionEffects,
    UserStorageBackend, UserStorageFlagOutcome, UserVolumeStorageBatchResult,
    UserDataPreparerOperationError, STORAGE_FLAG_CE,
    STORAGE_FLAG_DE,
};
use std::sync::Arc;

/// Real authorities consumed by User's production `UserDataPreparer` composition.
///
/// `storage_keys` remains Storage's already-complete `UserStorageKeyEffects` capability because
/// its key-state/currentness projection is broader than UserDataPreparer's raw IVold calls. The
/// remaining Storage operations are derived solely from the two handles returned by the same
/// `StorageManagerProductionComposition`. Reconciliation does not call RecoverySystem. Its
/// binding is needed only by the terminal system-user preparation failure path, not while
/// constructing the Environment/Storage/installd references used for a directory scan.
pub struct NativeUserStorageProductionInputs {
    pub storage_keys: Arc<dyn UserStorageKeyEffects>,
    pub storage_vold: StorageManagerUserStorageVoldProducer,
    pub completion: UserDataPreparerCompletionProducer,
    pub environment: AndroidUserStorageEnvironment,
    pub recovery: Option<Arc<dyn UserDataRecoveryAuthority>>,
}

impl UnpublishedNativeUserService {
    /// Attaches every UserDataPreparer production dependency exactly once as one User transition.
    ///
    /// Integration passes the live owner handles without adapting fields, paths or generations.
    /// A duplicate or mixed prior attachment fails without changing any late-owner slot.
    pub fn attach_user_data_storage_production(
        &self,
        inputs: NativeUserStorageProductionInputs,
    ) -> Result<(), UserServiceError> {
        attach_user_data_storage_production(&self.authority(), inputs)
    }
}

fn attach_user_data_storage_production(
    authority: &Arc<NativeUserAuthority>,
    inputs: NativeUserStorageProductionInputs,
) -> Result<(), UserServiceError> {
    let storage = Arc::new(NativeUserStorageBackend {
        vold: inputs.storage_vold,
        environment: inputs.environment,
        recovery: inputs.recovery,
    });
    let completion = Arc::new(NativeUserDataPreparerCompletion {
        storage: inputs.completion,
    });
    let installer: Arc<dyn UserDataInstallerBackend> = Arc::new(NativeUserInstalldClient::new());
    authority.attach_user_data_storage_production(
        inputs.storage_keys,
        storage,
        completion,
        installer,
    )
}

struct NativeUserStorageBackend {
    vold: StorageManagerUserStorageVoldProducer,
    environment: AndroidUserStorageEnvironment,
    recovery: Option<Arc<dyn UserDataRecoveryAuthority>>,
}

impl UserStorageBackend for NativeUserStorageBackend {
    fn writable_private_volume_uuids(&self) -> Result<Vec<String>, String> {
        self.vold
            .writable_private_volume_uuids()
            .map_err(|error| error.to_string())
    }

    fn prepare_user_storage(
        &self,
        volume_uuid: Option<&str>,
        user_id: i32,
        serial_number: i32,
        storage_flags: i32,
    ) -> Result<(), UserDataPreparerOperationError> {
        self.vold
            .prepare_user_storage(volume_uuid, user_id, serial_number, storage_flags)
            .map_err(user_data_operation_error)
    }

    fn destroy_user_storage(
        &self,
        volume_uuid: Option<&str>,
        user_id: i32,
        storage_flags: i32,
    ) -> Result<(), UserDataPreparerOperationError> {
        self.vold
            .destroy_user_storage(volume_uuid, user_id, storage_flags)
            .map_err(user_data_operation_error)
    }

    fn enforce_user_serial_numbers(
        &self,
        volume_uuid: Option<&str>,
        user_id: i32,
        serial_number: i32,
        storage_flags: i32,
    ) -> Result<(), String> {
        self.environment.enforce_user_serial_numbers(
            volume_uuid,
            user_id,
            serial_number,
            storage_flags & STORAGE_FLAG_DE != 0,
            storage_flags & STORAGE_FLAG_CE != 0,
        )
    }

    fn enforce_serial_number(
        &self,
        directory: &std::path::Path,
        serial_number: i32,
    ) -> Result<(), String> {
        self.environment
            .enforce_serial_number(directory, serial_number)
    }

    fn destroy_internal_user_system_data(
        &self,
        user_id: i32,
        storage_flags: i32,
    ) -> Result<(), String> {
        self.environment.destroy_internal_user_system_data(
            user_id,
            storage_flags & STORAGE_FLAG_DE != 0,
            storage_flags & STORAGE_FLAG_CE != 0,
        )
    }

    fn set_system_property(&self, name: &str, value: &str) -> Result<(), String> {
        rustutils::system_properties::write(name, value).map_err(|error| error.to_string())
    }

    fn reboot_prompt_and_wipe_user_data(&self, reason: &str) -> Result<(), String> {
        self.recovery.as_ref()
            .ok_or_else(|| "UserDataPreparer terminal RecoverySystem binding is unfinished".to_owned())?
            .reboot_prompt_and_wipe_user_data(reason)
    }

    fn list_user_directories(
        &self,
        volume_uuid: Option<&str>,
    ) -> Result<Vec<ReconcileDirectoryEntry>, String> {
        self.environment
            .list_user_directories(volume_uuid)
            .map(|entries| {
                entries
                    .into_iter()
                    .map(|entry| ReconcileDirectoryEntry {
                        path: entry.path,
                        is_directory: entry.is_directory,
                    })
                    .collect()
            })
    }
}

fn user_data_operation_error(error: StorageUserDataError) -> UserDataPreparerOperationError {
    match error {
        StorageUserDataError::Exception(error) =>
            UserDataPreparerOperationError::Exception(error.to_string()),
        StorageUserDataError::Error(error) =>
            UserDataPreparerOperationError::Error(error.to_string()),
        StorageUserDataError::NativeBoundary(error) =>
            UserDataPreparerOperationError::NativeBoundary(error.to_string()),
    }
}

struct NativeUserDataPreparerCompletion {
    storage: UserDataPreparerCompletionProducer,
}

impl UserDataPreparerCompletionEffects for NativeUserDataPreparerCompletion {
    fn complete_batch(
        &self,
        completion: &UserDataPreparerBatchCompletion,
    ) -> Result<(), String> {
        self.storage
            .complete_batch(storage_completion(completion))
            .map(|_| ())
            .map_err(|error| error.to_string())
    }
}

fn storage_completion(
    completion: &UserDataPreparerBatchCompletion,
) -> StorageUserDataPreparerBatchCompletion {
    StorageUserDataPreparerBatchCompletion {
        operation: match &completion.operation {
            UserDataPreparerBatchOperation::Prepare {
                user_id,
                requested_storage_flags,
            } => StorageUserDataPreparerBatchOperation::Prepare {
                user_id: *user_id,
                requested_storage_flags: *requested_storage_flags,
            },
            UserDataPreparerBatchOperation::Destroy {
                user_id,
                requested_storage_flags,
            } => StorageUserDataPreparerBatchOperation::Destroy {
                user_id: *user_id,
                requested_storage_flags: *requested_storage_flags,
            },
            UserDataPreparerBatchOperation::Reconcile { volume_uuid } => {
                StorageUserDataPreparerBatchOperation::Reconcile {
                    volume_uuid: volume_uuid.clone(),
                }
            }
        },
        status: match completion.status {
            UserDataPreparerBatchStatus::Complete => StorageUserDataPreparerBatchStatus::Complete,
            UserDataPreparerBatchStatus::Aborted => StorageUserDataPreparerBatchStatus::Aborted,
        },
        volumes: completion
            .volumes
            .iter()
            .map(storage_volume_result)
            .collect(),
    }
}

fn storage_volume_result(result: &UserVolumeStorageBatchResult) -> StorageUserVolumeBatchResult {
    StorageUserVolumeBatchResult {
        user_id: result.user_id,
        volume_uuid: result.volume_uuid.clone(),
        de: storage_flag_outcome(result.de),
        ce: storage_flag_outcome(result.ce),
    }
}

fn storage_flag_outcome(outcome: UserStorageFlagOutcome) -> StorageUserStorageFlagOutcome {
    match outcome {
        UserStorageFlagOutcome::Unchanged => StorageUserStorageFlagOutcome::Unchanged,
        UserStorageFlagOutcome::Prepared => StorageUserStorageFlagOutcome::Prepared,
        UserStorageFlagOutcome::Invalidated => StorageUserStorageFlagOutcome::Invalidated,
    }
}
