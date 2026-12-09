// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Production `StagingManagerRollbackEndpoint` for Android 14's Rollback owner.
//!
//! API 34 deliberately uses two existing edges here: `RollbackManagerInternal` for synchronous
//! staged-session notification and asynchronous user-data work, and the public Rollback Binder
//! query for resolving a committed staged rollback. Both edges reach the same Rollback runtime;
//! this adapter owns and caches no rollback state.

use native_rollback_manager::{
    NativeRollbackHealthAdapter, NativeRollbackManagerClient, NativeRollbackPackageInstallerAdapter,
};
use native_staging_manager::{
    RollbackDataRequest, StagingManagerDiagnostics, StagingManagerRollbackEndpoint,
    StagingManagerWtfReporter,
};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct CommittedRollback {
    rollback_id: i32,
    committed_session_id: i32,
}

trait RollbackBackend: Send + Sync {
    fn ensure_ready(&self) -> Result<(), String>;
    fn notify_staged_session(&self, session_id: i32) -> Result<i32, String>;
    fn recently_committed_rollbacks(&self) -> Result<Vec<CommittedRollback>, String>;
    fn snapshot_and_restore_user_data(&self, request: RollbackDataRequest) -> Result<(), String>;
}

struct NativeRollbackBackend {
    local: NativeRollbackPackageInstallerAdapter,
    binder: NativeRollbackManagerClient,
}

impl RollbackBackend for NativeRollbackBackend {
    fn ensure_ready(&self) -> Result<(), String> {
        // Staged rollback ID lookup uses RollbackManager's public Binder path in API 34. Query it
        // here so readiness cannot be published before the service, permission edge, and shared
        // owner Handler are usable. The returned snapshot is deliberately discarded.
        self.binder
            .recently_committed_rollbacks()
            .map(|_| ())
            .map_err(|error| format!("rollback Binder authority is unavailable: {error:?}"))
    }

    fn notify_staged_session(&self, session_id: i32) -> Result<i32, String> {
        self.local
            .notify_staged_session(session_id)
            .map_err(|error| format!("Rollback notifyStagedSession({session_id}) failed: {error}"))
    }

    fn recently_committed_rollbacks(&self) -> Result<Vec<CommittedRollback>, String> {
        self.binder
            .recently_committed_rollbacks()
            .map(|rollbacks| {
                rollbacks
                    .into_iter()
                    .map(|rollback| CommittedRollback {
                        rollback_id: rollback.rollbackId,
                        committed_session_id: rollback.committedSessionId,
                    })
                    .collect()
            })
            .map_err(|error| format!("Rollback getRecentlyCommittedRollbacks failed: {error:?}"))
    }

    fn snapshot_and_restore_user_data(&self, request: RollbackDataRequest) -> Result<(), String> {
        let se_info = owner_se_info(request.se_info);
        self.local
            .snapshot_and_restore_user_data(
                request.package_name,
                request.user_ids,
                request.app_id,
                request.ce_data_inode,
                se_info,
                request.token,
            )
            .map_err(|error| format!("Rollback snapshotAndRestoreUserData failed: {error}"))
    }
}

fn owner_se_info(se_info: Option<String>) -> String {
    // API 34 passes null for the APEX container itself because Rollback's APEX data path does not
    // consume seInfo. The Native Rollback local edge uses a Rust String and represents that one
    // intentionally absent value as empty; APK-in-APEX seInfo remains byte-for-byte unchanged.
    se_info.unwrap_or_default()
}

/// Narrow StagingManager adapter over the already-composed Native Rollback authority.
///
/// The supplied local adapter must be the `package_installer` member of the one
/// `NativeRollbackSystemServerComposition`. The Binder client is lazy, retains only its death-
/// monitored connection, and drops that connection on `DEAD_OBJECT`; it never retries a failed
/// transaction or retains a rollback result.
pub struct NativeRollbackStagingEndpoint {
    backend: Arc<dyn RollbackBackend>,
}

impl NativeRollbackStagingEndpoint {
    /// Binds StagingManager to the PackageInstaller-facing member of the sole Rollback authority.
    pub fn new(local: NativeRollbackPackageInstallerAdapter) -> Self {
        Self {
            backend: Arc::new(NativeRollbackBackend {
                local,
                binder: NativeRollbackManagerClient::connect(),
            }),
        }
    }

    #[cfg(test)]
    fn with_backend(backend: Arc<dyn RollbackBackend>) -> Self {
        Self { backend }
    }
}

impl StagingManagerRollbackEndpoint for NativeRollbackStagingEndpoint {
    fn ensure_ready(&self) -> Result<(), String> {
        self.backend.ensure_ready()
    }

    fn notify_staged_session(&self, session_id: i32) -> Result<i32, String> {
        self.backend.notify_staged_session(session_id)
    }

    fn rollback_id_for_commit_session(&self, session_id: i32) -> Result<i32, String> {
        self.backend
            .recently_committed_rollbacks()?
            .into_iter()
            .find(|rollback| rollback.committed_session_id == session_id)
            .map(|rollback| rollback.rollback_id)
            .ok_or_else(|| format!("Could not find rollback id for commit session: {session_id}"))
    }

    fn snapshot_and_restore_user_data(&self, request: RollbackDataRequest) -> Result<(), String> {
        self.backend.snapshot_and_restore_user_data(request)
    }
}

/// Production diagnostics sink for API-34 `StagingManager`.
///
/// Ordinary diagnostics go to Android's existing native log authority. APEXd boot-revert
/// attribution is forwarded to the `watchdog` member of the one composed Rollback owner, which
/// retains `WatchdogRollbackLogger`'s logging-parent lookup, stats atom, test-property, and owner
/// Handler semantics. This adapter retains no failure reason, package attribution, generation,
/// queue, or reporting state.
pub struct NativeStagingManagerDiagnosticsSink {
    rollback_health: NativeRollbackHealthAdapter,
    wtf_reporter: Arc<dyn StagingManagerWtfReporter>,
}

impl NativeStagingManagerDiagnosticsSink {
    /// Binds diagnostics to the exact Rollback health adapter produced by system-server
    /// composition. Constructing this value performs no lookup and publishes no readiness.
    pub fn new(
        rollback_health: NativeRollbackHealthAdapter,
        wtf_reporter: Arc<dyn StagingManagerWtfReporter>,
    ) -> Self {
        Self {
            rollback_health,
            wtf_reporter,
        }
    }
}

impl StagingManagerDiagnostics for NativeStagingManagerDiagnosticsSink {
    fn report(&self, message: &str) {
        log::error!("StagingManager: {message}");
    }

    fn warning(&self, message: &str) {
        log::warn!("StagingManager: {message}");
    }

    fn wtf(&self, message: &str) {
        // Slog.wtf logs immediately, then asynchronously reports a system-server WTF through
        // RuntimeInit/AMS. The external endpoint owns DropBox and fatal-policy behavior; a
        // reporting failure is diagnostic-only and cannot replace checkpoint recovery.
        log::error!("StagingManager: {message}");
        if let Err(error) = self
            .wtf_reporter
            .report_system_server_wtf("StagingManager", message)
        {
            log::error!("StagingManager: failed to report system-server WTF: {error}");
        }
    }

    fn log_apex_revert(&self, failed_package_names: &[String], native_failure_reason: &str) {
        // API 34 invokes WatchdogRollbackLogger only after ACTION_BOOT_COMPLETED and does not let
        // logging failure affect the already-decided staged recovery result. The Rollback local
        // endpoint preserves its owner Handler and exact Package logging-parent/stats route.
        if let Err(error) = self.rollback_health.log_apex_revert(
            failed_package_names.to_vec(),
            native_failure_reason.to_owned(),
        ) {
            log::error!("StagingManager: failed to report apexd boot revert: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::{Mutex, MutexGuard};

    #[derive(Default)]
    struct FakeRollback {
        calls: Mutex<Vec<String>>,
        readiness: Mutex<VecDeque<Result<(), String>>>,
        notify_result: Mutex<i32>,
        committed: Mutex<Vec<CommittedRollback>>,
    }

    impl FakeRollback {
        fn calls(&self) -> MutexGuard<'_, Vec<String>> {
            self.calls.lock().unwrap()
        }
    }

    impl RollbackBackend for FakeRollback {
        fn ensure_ready(&self) -> Result<(), String> {
            self.calls().push("ready".to_owned());
            self.readiness.lock().unwrap().pop_front().unwrap_or(Ok(()))
        }

        fn notify_staged_session(&self, session_id: i32) -> Result<i32, String> {
            self.calls().push(format!("notify:{session_id}"));
            Ok(*self.notify_result.lock().unwrap())
        }

        fn recently_committed_rollbacks(&self) -> Result<Vec<CommittedRollback>, String> {
            self.calls().push("committed".to_owned());
            Ok(self.committed.lock().unwrap().clone())
        }

        fn snapshot_and_restore_user_data(
            &self,
            request: RollbackDataRequest,
        ) -> Result<(), String> {
            self.calls().push(format!(
                "data:{}:{:?}:{}:{}:{:?}:{}",
                request.package_name,
                request.user_ids,
                request.app_id,
                request.ce_data_inode,
                request.se_info,
                request.token
            ));
            Ok(())
        }
    }

    #[test]
    fn staged_notification_and_data_request_are_forwarded_without_state() {
        let backend = Arc::new(FakeRollback::default());
        *backend.notify_result.lock().unwrap() = 73;
        let endpoint = NativeRollbackStagingEndpoint::with_backend(backend.clone());
        assert_eq!(endpoint.notify_staged_session(41).unwrap(), 73);
        endpoint
            .snapshot_and_restore_user_data(RollbackDataRequest {
                package_name: "com.android.apex".to_owned(),
                user_ids: vec![0, 10],
                app_id: 0,
                ce_data_inode: 0,
                se_info: None,
                token: 0,
            })
            .unwrap();
        assert_eq!(
            backend.calls().as_slice(),
            ["notify:41", "data:com.android.apex:[0, 10]:0:0:None:0"]
        );
    }

    #[test]
    fn committed_session_lookup_uses_each_fresh_owner_snapshot() {
        let backend = Arc::new(FakeRollback::default());
        backend.committed.lock().unwrap().extend([
            CommittedRollback {
                rollback_id: 9,
                committed_session_id: 100,
            },
            CommittedRollback {
                rollback_id: 11,
                committed_session_id: 200,
            },
        ]);
        let endpoint = NativeRollbackStagingEndpoint::with_backend(backend.clone());
        assert_eq!(endpoint.rollback_id_for_commit_session(200).unwrap(), 11);
        assert_eq!(
            endpoint.rollback_id_for_commit_session(300).unwrap_err(),
            "Could not find rollback id for commit session: 300"
        );
        assert_eq!(backend.calls().as_slice(), ["committed", "committed"]);
    }

    #[test]
    fn readiness_failure_is_not_latched_after_owner_reconnect() {
        let backend = Arc::new(FakeRollback::default());
        backend
            .readiness
            .lock()
            .unwrap()
            .extend([Err("DEAD_OBJECT".to_owned()), Ok(())]);
        let endpoint = NativeRollbackStagingEndpoint::with_backend(backend.clone());
        assert_eq!(endpoint.ensure_ready().unwrap_err(), "DEAD_OBJECT");
        endpoint.ensure_ready().unwrap();
        assert_eq!(backend.calls().as_slice(), ["ready", "ready"]);
    }

    #[test]
    fn apex_absent_se_info_folds_only_at_the_local_rust_boundary() {
        assert_eq!(owner_se_info(None), "");
        assert_eq!(
            owner_se_info(Some("platform:targetSdkVersion=34".to_owned())),
            "platform:targetSdkVersion=34"
        );
    }
}
