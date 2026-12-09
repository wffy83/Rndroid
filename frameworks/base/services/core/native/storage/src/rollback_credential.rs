// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! StorageManager's production implementation of Rollback's credential projection contract.
//!
//! This adapter retains only a handle into the unique Storage production composition. It owns no
//! cache, User registry, Handler, Binder connection, or thread.

use native_rollback_manager::{RollbackStorageCredentialState, StorageCredentialProjection};
use native_storage_process::{
    StorageManagerCredentialFact, StorageManagerProductionComposition,
    StorageManagerUserStorageVoldProducer,
};
use std::sync::Arc;

/// Composes Rollback's credential dependency from the retained StorageManager authority.
///
/// Integration calls this only after constructing the unique
/// [`StorageManagerProductionComposition`], then passes the result as
/// `NativeRollbackSystemServerDependencies.storage_credentials`. Construction does not require
/// vold to be connected: an early call remains observably different from a live Binder failure
/// because the underlying Storage producer returns its exact error.
pub fn compose_rollback_storage_credential_state(
    composition: &StorageManagerProductionComposition,
) -> Arc<dyn RollbackStorageCredentialState> {
    Arc::new(StorageManagerRollbackCredentialState {
        vold: composition.user_storage_vold_producer(),
    })
}

struct StorageManagerRollbackCredentialState {
    vold: StorageManagerUserStorageVoldProducer,
}

impl RollbackStorageCredentialState for StorageManagerRollbackCredentialState {
    fn credential_projections(
        &self,
        user_ids: &[i32],
    ) -> Result<Vec<StorageCredentialProjection>, String> {
        self.vold
            .credential_projection_batch(user_ids)
            .map(|facts| facts.into_iter().map(rollback_projection).collect())
            .map_err(|error| error.to_string())
    }

    fn require_credential_projections_current(
        &self,
        projections: &[StorageCredentialProjection],
    ) -> Result<(), String> {
        let facts: Vec<_> = projections.iter().copied().map(storage_fact).collect();
        self.vold
            .require_credential_projection_batch_current(&facts)
            .map_err(|error| error.to_string())
    }
}

fn rollback_projection(fact: StorageManagerCredentialFact) -> StorageCredentialProjection {
    StorageCredentialProjection {
        user_id: fact.user_id,
        file_encrypted: fact.file_encrypted,
        user_key_unlocked: fact.user_key_unlocked,
        vold_connection_generation: fact.vold_connection_generation,
    }
}

fn storage_fact(projection: StorageCredentialProjection) -> StorageManagerCredentialFact {
    StorageManagerCredentialFact {
        user_id: projection.user_id,
        file_encrypted: projection.file_encrypted,
        user_key_unlocked: projection.user_key_unlocked,
        vold_connection_generation: projection.vold_connection_generation,
    }
}
