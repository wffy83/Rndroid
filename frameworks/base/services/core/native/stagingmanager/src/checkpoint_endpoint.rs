// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original InstallLocationUtils.getStorageManager -> IStorageManager checkpoint calls.

use crate::native_staging_manager::{CheckpointStatus, StagingManagerCheckpointEndpoint};
use native_framework::native_storage_listener_client::StorageListenerRegistrar;
use binder::Strong;
use std::sync::Arc;

trait CheckpointBackend: Send + Sync {
    fn ensure_ready(&self) -> Result<(), String>;
    fn supports(&self) -> Result<bool, String>;
    fn needs(&self) -> Result<bool, String>;
    fn start(&self, boot_attempts: i32) -> Result<(), String>;
    fn commit(&self) -> Result<(), String>;
    fn abort(&self, reason: &str, retry: bool) -> Result<(), String>;
}

#[derive(Default)]
struct NativeCheckpointBackend;

impl NativeCheckpointBackend {
    fn mount(&self) -> Result<Strong<dyn StorageListenerRegistrar>, String> {
        native_framework::native_install_location_utils::get_storage_manager()
            .map_err(|error| error.to_string())
    }
}

impl CheckpointBackend for NativeCheckpointBackend {
    fn ensure_ready(&self) -> Result<(), String> {
        self.mount().map(|_| ())
    }

    fn supports(&self) -> Result<bool, String> {
        self.mount()?.supports_checkpoint().map_err(|error| format!("{error:?}"))
    }

    fn needs(&self) -> Result<bool, String> {
        self.mount()?.needs_checkpoint().map_err(|error| format!("{error:?}"))
    }

    fn start(&self, boot_attempts: i32) -> Result<(), String> {
        self.mount()?.start_checkpoint(boot_attempts).map_err(|error| format!("{error:?}"))
    }

    fn commit(&self) -> Result<(), String> {
        self.mount()?.commit_changes().map_err(|error| format!("{error:?}"))
    }

    fn abort(&self, reason: &str, retry: bool) -> Result<(), String> {
        self.mount()?.abort_changes(reason, retry).map_err(|error| format!("{error:?}"))
    }
}

/// No local Binder/result cache. StorageManager retains its original mVold connection and owns
/// permission checks; StagingManager must not replace either with a direct vold client.
pub struct StorageManagerStagingCheckpointEndpoint {
    backend: Arc<dyn CheckpointBackend>,
}

impl Default for StorageManagerStagingCheckpointEndpoint {
    fn default() -> Self {
        Self::new()
    }
}

impl StorageManagerStagingCheckpointEndpoint {
    /// Original Framework mount-service lookup per InstallLocationUtils invocation.
    pub fn new() -> Self {
        Self {
            backend: Arc::new(NativeCheckpointBackend::default()),
        }
    }

    #[cfg(test)]
    fn with_backend(backend: Arc<dyn CheckpointBackend>) -> Self {
        Self { backend }
    }
}

impl StagingManagerCheckpointEndpoint for StorageManagerStagingCheckpointEndpoint {
    fn ensure_ready(&self) -> Result<(), String> {
        self.backend
            .ensure_ready()
            .map_err(|error| format!("StorageManager checkpoint authority is unavailable: {error}"))
    }

    fn status(&self) -> Result<CheckpointStatus, String> {
        // API 34 deliberately performs two live calls in this order. `needsCheckpoint` must also
        // run when `supportsCheckpoint` returned false because vold owns its first-query state.
        let supported = self
            .backend
            .supports()
            .map_err(|error| format!("vold supportsCheckpoint failed: {error}"))?;
        let needed = self
            .backend
            .needs()
            .map_err(|error| format!("vold needsCheckpoint failed: {error}"))?;
        Ok(CheckpointStatus { supported, needed })
    }

    fn start(&self, boot_attempts: i32) -> Result<(), String> {
        self.backend
            .start(boot_attempts)
            .map_err(|error| format!("vold startCheckpoint({boot_attempts}) failed: {error}"))
    }

    fn commit(&self) -> Result<(), String> {
        self.backend
            .commit()
            .map_err(|error| format!("vold commitChanges failed: {error}"))
    }

    fn abort(&self, reason: &str, retry: bool) -> Result<(), String> {
        self.backend.abort(reason, retry).map_err(|error| {
            format!("vold abortChanges({reason:?}, retry={retry}) failed: {error}")
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::Mutex;

    #[derive(Default)]
    struct FakeCheckpoint {
        calls: Mutex<Vec<String>>,
        readiness: Mutex<VecDeque<Result<(), String>>>,
        supported: bool,
        needed: bool,
    }

    impl CheckpointBackend for FakeCheckpoint {
        fn ensure_ready(&self) -> Result<(), String> {
            self.calls.lock().unwrap().push("ping".to_owned());
            self.readiness.lock().unwrap().pop_front().unwrap_or(Ok(()))
        }

        fn supports(&self) -> Result<bool, String> {
            self.calls.lock().unwrap().push("supports".to_owned());
            Ok(self.supported)
        }

        fn needs(&self) -> Result<bool, String> {
            self.calls.lock().unwrap().push("needs".to_owned());
            Ok(self.needed)
        }

        fn start(&self, boot_attempts: i32) -> Result<(), String> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("start:{boot_attempts}"));
            Ok(())
        }

        fn commit(&self) -> Result<(), String> {
            self.calls.lock().unwrap().push("commit".to_owned());
            Ok(())
        }

        fn abort(&self, reason: &str, retry: bool) -> Result<(), String> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("abort:{reason}:{retry}"));
            Ok(())
        }
    }

    #[test]
    fn status_queries_both_live_values_in_api34_order() {
        let backend = Arc::new(FakeCheckpoint {
            supported: false,
            needed: true,
            ..Default::default()
        });
        let endpoint = StorageManagerStagingCheckpointEndpoint::with_backend(backend.clone());
        assert_eq!(
            endpoint.status().unwrap(),
            CheckpointStatus {
                supported: false,
                needed: true,
            }
        );
        assert_eq!(
            backend.calls.lock().unwrap().as_slice(),
            ["supports", "needs"]
        );
    }

    #[test]
    fn retry_reason_and_retry_flag_are_forwarded_without_translation() {
        let backend = Arc::new(FakeCheckpoint::default());
        let endpoint = StorageManagerStagingCheckpointEndpoint::with_backend(backend.clone());
        endpoint.start(-7).unwrap();
        endpoint.abort("abort-staged-install", false).unwrap();
        endpoint.commit().unwrap();
        assert_eq!(
            backend.calls.lock().unwrap().as_slice(),
            ["start:-7", "abort:abort-staged-install:false", "commit"]
        );
    }

    #[test]
    fn vold_death_failure_is_not_latched_across_generations() {
        let backend = Arc::new(FakeCheckpoint::default());
        backend
            .readiness
            .lock()
            .unwrap()
            .extend([Err("DEAD_OBJECT".to_owned()), Ok(())]);
        let endpoint = StorageManagerStagingCheckpointEndpoint::with_backend(backend.clone());
        assert!(endpoint.ensure_ready().unwrap_err().contains("DEAD_OBJECT"));
        endpoint.ensure_ready().unwrap();
        assert_eq!(backend.calls.lock().unwrap().as_slice(), ["ping", "ping"]);
    }
}
