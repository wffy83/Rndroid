// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! StorageManager's production implementation of User's key/CE facts contract.
//!
//! The adapter retains only handles into the unique Storage production composition. It owns no
//! user/key registry, cache, Handler or Binder connection.

use crate::native_storage_process::{
    StorageManagerDestroyUserKeyError, StorageManagerMutationEndpoint,
    StorageManagerProductionComposition, StorageManagerUserStorageVoldProducer,
    UserPackageInstallStorageFactsAdapter,
};
use crate::native_user_package_install_user_facts::PackageInstallStorageFacts;
use crate::native_user_service::{UserStorageKeyDestroyError, UserStorageKeyEffects};
use std::sync::Arc;

/// Returns the complete Storage capability consumed by User's production attachment.
///
/// The supplied composition must be the retained, active StorageManager composition. Every
/// operation either uses its active-generation IVold producer or executes synchronously on its
/// existing Handler; package-install facts come from the same immutable snapshot authority.
pub fn compose_user_storage_key_effects(
    composition: &StorageManagerProductionComposition,
) -> Arc<dyn UserStorageKeyEffects> {
    let snapshots = composition.snapshot_adapter();
    Arc::new(StorageManagerUserStorageKeyEffects {
        vold: composition.user_storage_vold_producer(),
        mutations: composition.mutation_endpoint(),
        package_install_facts: snapshots.package_install_user_storage_facts_adapter(),
    })
}

struct StorageManagerUserStorageKeyEffects {
    vold: StorageManagerUserStorageVoldProducer,
    mutations: StorageManagerMutationEndpoint,
    package_install_facts: UserPackageInstallStorageFactsAdapter,
}

impl UserStorageKeyEffects for StorageManagerUserStorageKeyEffects {
    fn create_user_key(
        &self,
        user_id: i32,
        serial_number: i32,
        ephemeral: bool,
    ) -> Result<(), String> {
        checked_user_id(user_id)?;
        self.vold
            .create_user_key(user_id, serial_number, ephemeral)
            .map_err(|error| error.to_string())
    }

    fn destroy_user_key(&self, user_id: i32) -> Result<(), UserStorageKeyDestroyError> {
        checked_user_id(user_id).map_err(UserStorageKeyDestroyError::Failure)?;
        match self.vold.destroy_user_key(user_id) {
            Ok(()) => Ok(()),
            Err(StorageManagerDestroyUserKeyError::KeyUnavailable(error)) => {
                Err(UserStorageKeyDestroyError::KeyUnavailable(error))
            }
            Err(StorageManagerDestroyUserKeyError::Failure(error)) => {
                Err(UserStorageKeyDestroyError::Failure(error))
            }
        }
    }

    fn mark_ce_storage_prepared(&self, user_id: i32) -> Result<(), String> {
        self.mutations
            .mark_ce_storage_prepared(checked_user_id(user_id)?)
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    fn is_user_key_unlocked(&self, user_id: i32) -> Result<bool, String> {
        checked_user_id(user_id)?;
        self.vold
            .is_user_key_unlocked(user_id)
            .map_err(|error| error.to_string())
    }

    fn package_install_user_storage_facts(
        &self,
        user_ids: &[u32],
    ) -> Result<PackageInstallStorageFacts, String> {
        self.package_install_facts
            .package_install_user_storage_facts(user_ids)
            .map_err(|error| error.to_string())
    }
}

fn checked_user_id(user_id: i32) -> Result<u32, String> {
    u32::try_from(user_id).map_err(|_| format!("negative Android user ID {user_id}"))
}
