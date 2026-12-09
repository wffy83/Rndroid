// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Serialized RollbackManager owner runtime and cross-owner effect boundaries.

#[cfg(native_services_image)]
use native_framework::native_binder_process;

use crate::health::RollbackHealthObserver;
use crate::persistence::RollbackStore;
use crate::state::{
    rollback_data_policy, CommitPackage, CommitPlan, DataOperation, InstallSession,
    InstalledPackage, PackageRollbackRecord, RollbackAuthority, RollbackRecord, RollbackState,
    VersionedPackage, DATA_POLICY_RESTORE, DATA_POLICY_RETAIN, STATUS_FAILURE,
    STATUS_FAILURE_INSTALL, STATUS_FAILURE_ROLLBACK_UNAVAILABLE, STATUS_SUCCESS, STORAGE_CE,
    STORAGE_DE, INSTALL_APEX, INSTALL_ENABLE_ROLLBACK, INSTALL_INSTANT_APP,
};
use chrono::{SecondsFormat, TimeZone, Utc};
use native_binder_process::BinderCallingIdentity;
use native_rollback_manager_aidl::aidl::com::android::server::rollback::nativerollback::INativeRollbackStatusCallback::INativeRollbackStatusCallback;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};

pub const DEFAULT_ROLLBACK_LIFETIME_MILLIS: i64 = 14 * 24 * 60 * 60 * 1_000;
pub const HANDLER_THREAD_TIMEOUT_MILLIS: i64 = 10 * 60 * 1_000;
pub const MANAGE_ROLLBACKS: &str = "android.permission.MANAGE_ROLLBACKS";
pub const TEST_MANAGE_ROLLBACKS: &str = "android.permission.TEST_MANAGE_ROLLBACKS";
pub const DUMP: &str = "android.permission.DUMP";
pub const ENABLE_ROLLBACK_SUCCEEDED: i32 = 1;
pub const ENABLE_ROLLBACK_FAILED: i32 = -1;
const HEALTH_REASON_NATIVE_CRASH_DURING_BOOT: i32 = 5;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HealthEvent {
    Initiate,
    Success,
    Failure,
    BootTriggered,
}

pub trait RollbackScheduler: Send + Sync {
    /// Registers this exact RollbackManagerServiceHandler with the system Watchdog. The host
    /// supplies the existing owner loop; this contract never creates a thread or Looper.
    fn monitor_with_system_watchdog(&self, timeout_millis: i64) -> Result<(), String>;
    fn run(&self, task: Box<dyn FnOnce() + Send>) -> Result<(), String>;
    fn post(&self, task: Box<dyn FnOnce() + Send>) -> Result<(), String>;
    fn post_delayed(&self, delay_millis: i64, task: Box<dyn FnOnce() + Send>)
        -> Result<(), String>;
    fn block(&self, millis: i64) -> Result<(), String>;
}

/// A PackageInstaller parent session which has been fully populated but not submitted yet.
///
/// Android changes the rollback to COMMITTED immediately before `Session.commit()`.  Keeping
/// preparation and submission separate prevents an inline/fast completion from racing that state
/// transition and keeps PackageInstaller's session authority outside this owner.
pub trait PreparedRollbackCommit: Send {
    fn session_id(&self) -> i32;
    /// Calls PackageInstaller.Session.commit. `Err` is the synchronous IOException-equivalent and
    /// must not invoke `completion`; `Ok` transfers exactly one eventual install result to it.
    fn commit(
        self: Box<Self>,
        completion: Box<dyn FnOnce(bool, String) + Send>,
    ) -> Result<(), String>;
}

pub trait RollbackClockConfig: Send + Sync {
    fn wall_clock_millis(&self) -> i64;
    fn elapsed_realtime_millis(&self) -> i64;
    fn is_device_upgrading(&self) -> bool;
    fn is_system_server_restart(&self) -> bool;
    fn rollback_lifetime_millis(&self) -> i64;
    fn is_rollback_test(&self) -> bool;
}

pub trait RollbackPackageState: Send + Sync {
    /// Returns PackageInstaller session state plus package/version/manifest policy parsed from the
    /// resolved base code path, not caller-supplied package metadata.
    fn session(&self, session_id: i32) -> Result<Option<InstallSession>, String>;
    /// Uses MATCH_ANY_USER then MATCH_APEX. For an APEX, `apks_in_apex` contains every embedded
    /// APK and its installed version; failure to resolve any listed APK is an error.
    fn installed_package(&self, package_name: &str) -> Result<Option<InstalledPackage>, String>;
    fn installer_has_permission(
        &self,
        installer_package: &str,
        permission: &str,
    ) -> Result<bool, String>;
    fn rollback_allowed(&self, package_name: &str) -> Result<bool, String>;
    fn extension_versions(&self) -> Result<BTreeMap<i32, i32>, String>;
    fn extension_reduction_violates(
        &self,
        rollback_versions: &BTreeMap<i32, i32>,
    ) -> Result<bool, String>;
    fn resolve_installer(&self, package_name: &str, user_id: i32)
        -> Result<Option<String>, String>;
}

/// One atomic Storage-owned projection of the API-34 credential-lock predicate inputs.
///
/// `vold_connection_generation` identifies the live death-linked Storage/vold attachment from
/// which both facts were read. It is never a Rollback generation and must be nonzero. Rollback
/// deliberately receives the two source facts instead of a User lifecycle approximation or a
/// fail-open boolean.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StorageCredentialProjection {
    pub user_id: i32,
    pub file_encrypted: bool,
    pub user_key_unlocked: bool,
    pub vold_connection_generation: u64,
}

impl StorageCredentialProjection {
    fn credential_locked(self) -> bool {
        self.file_encrypted && !self.user_key_unlocked
    }
}

/// Rollback's narrow consumer contract for StorageManager credential facts.
///
/// The Storage adapter must take every requested user's `file_encrypted`, `user_key_unlocked`, and
/// `vold_connection_generation` from one atomic Storage Handler snapshot, preserving input order.
/// It must return `Err` while Storage is not attached and on vold death, stale generation, or the
/// RemoteException-equivalent. The batch currentness check must atomically validate the same
/// death-linked generation and facts immediately before Rollback consumes the decisions.
pub trait RollbackStorageCredentialState: Send + Sync {
    fn credential_projections(
        &self,
        user_ids: &[i32],
    ) -> Result<Vec<StorageCredentialProjection>, String>;
    fn require_credential_projections_current(
        &self,
        projections: &[StorageCredentialProjection],
    ) -> Result<(), String>;
}

pub trait RollbackHealthEnvironment: Send + Sync {
    fn is_persistent_system_app(&self, package_name: &str) -> Result<bool, String>;
    fn automatic_rollback_denied(&self, package: &VersionedPackage) -> Result<bool, String>;
    /// Returns WatchdogRollbackLogger's LOGGING_PARENT for module/APK-in-APEX failures.
    fn health_logging_package(
        &self,
        failed_package: &VersionedPackage,
    ) -> Result<Option<VersionedPackage>, String>;
    fn failing_native_process(&self) -> String;
}

pub trait RollbackEnvironment:
    RollbackClockConfig
    + RollbackPackageState
    + RollbackStorageCredentialState
    + RollbackHealthEnvironment
    + Send
    + Sync
{
}

impl<T> RollbackEnvironment for T where
    T: RollbackClockConfig
        + RollbackPackageState
        + RollbackStorageCredentialState
        + RollbackHealthEnvironment
        + Send
        + Sync
{
}

pub trait RollbackSecurityEffects: Send + Sync {
    fn has_permission(&self, uid: i32, pid: i32, permission: &str) -> Result<bool, String>;
    /// Exact AppOpsManager.checkPackage equivalent for the Binder calling uid.
    fn check_package(&self, uid: i32, package_name: &str) -> Result<(), String>;
}

pub trait RollbackPackageInstallerEffects: Send + Sync {
    /// Creates the Android 14 PackageInstaller parent/children and stages every code path, but
    /// does not call Session.commit. The parent is FULL_INSTALL + REQUEST_DOWNGRADE +
    /// MULTI_PACKAGE + INSTALL_REASON_ROLLBACK (and STAGED when requested); each non-apk-in-apex
    /// child carries its exact installer, required installed version, APEX/staged flags, and uses
    /// hard-link staging with PackageInstaller's copy fallback.
    /// The caller package must also be resolved in the rollback's target user, matching
    /// createPackageContextAsUser; a missing target-user package is a preparation failure.
    fn prepare_commit(&self, plan: CommitPlan) -> Result<Box<dyn PreparedRollbackCommit>, String>;
    fn reset_device_config(&self, package_names: &[String]);
    /// Calls PackageManagerInternal.finishPackageInstall(token, false).
    fn finish_package_install(&self, token: i32);
    /// Delivers ACTION_ROLLBACK_COMMITTED to every user, protected by MANAGE_ROLLBACKS.
    fn broadcast_rollback_committed(&self);
}

pub trait RollbackAppDataEffects: Send + Sync {
    /// Exact installd snapshotAppData boundary. `storage_flags` is CE/DE as chosen by this owner.
    fn snapshot_apk_data(&self, operation: &DataOperation) -> Result<bool, String>;
    fn snapshot_apex_ce_data(
        &self,
        user_id: i32,
        rollback_id: i32,
        package_name: &str,
    ) -> Result<bool, String>;
    /// Exact installd restoreAppDataSnapshot boundary.
    fn restore_apk_data(&self, operation: &DataOperation) -> Result<(), String>;
    /// Exact installd clearAppData boundary for ROLLBACK_DATA_POLICY_WIPE.
    fn clear_apk_data(&self, operation: &DataOperation) -> Result<(), String>;
    fn restore_apex_ce_data(&self, user_id: i32, rollback_id: i32, package_name: &str);
    /// Cleanup connectors are idempotent: an already-absent snapshot is success so a durable
    /// DELETED tombstone can resume safely after system_server or device restart.
    fn destroy_app_snapshot(&self, operation: &DataOperation) -> Result<(), String>;
    fn destroy_apex_de_snapshots(&self, rollback_id: i32) -> Result<(), String>;
    fn destroy_apex_ce_snapshots(&self, user_id: i32, rollback_id: i32) -> Result<(), String>;
    fn destroy_apex_ce_snapshots_not_specified(
        &self,
        user_id: i32,
        rollback_ids: &[i32],
    ) -> Result<(), String>;
    fn destroy_apk_ce_snapshots_not_specified(
        &self,
        user_id: i32,
        rollback_ids: &[i32],
    ) -> Result<(), String>;
}

pub trait RollbackHealthEffects: Send + Sync {
    fn start_observing_health(&self, packages: &[String], duration_millis: i64);
    fn schedule_native_crash_poll(&self);
    /// Sets `sys.attempting_reboot=true` before requesting "Rollback staged install" reboot.
    fn reboot_for_staged_rollback(&self);
    fn package_watchdog_dump_lines(&self) -> Vec<String>;
}

/// Rollback-owned Watchdog stats/property diagnostics.
///
/// This is separate from PackageWatchdog and reboot effects so production composition cannot
/// satisfy the stats atom with an external logger or an Android-log-only placeholder.
pub trait RollbackHealthDiagnosticsEffects: Send + Sync {
    fn log_health_event(
        &self,
        logging_package: Option<&VersionedPackage>,
        event: HealthEvent,
        reason: i32,
        failing_package_or_process: &str,
    );
}

pub trait RollbackDiagnostics: Send + Sync {
    fn diagnostic(&self, message: &str);
}

pub trait RollbackEffects:
    RollbackSecurityEffects
    + RollbackPackageInstallerEffects
    + RollbackAppDataEffects
    + RollbackHealthEffects
    + RollbackHealthDiagnosticsEffects
    + RollbackDiagnostics
    + Send
    + Sync
{
}

impl<T> RollbackEffects for T where
    T: RollbackSecurityEffects
        + RollbackPackageInstallerEffects
        + RollbackAppDataEffects
        + RollbackHealthEffects
        + RollbackHealthDiagnosticsEffects
        + RollbackDiagnostics
        + Send
        + Sync
{
}

pub(crate) struct RollbackRuntime {
    authority: Mutex<RollbackAuthority>,
    store: Arc<RollbackStore>,
    scheduler: Arc<dyn RollbackScheduler>,
    health_scheduler: Arc<dyn RollbackScheduler>,
    environment: Arc<dyn RollbackEnvironment>,
    effects: Arc<dyn RollbackEffects>,
    health: Arc<RollbackHealthObserver>,
    expiration_generation: Mutex<u64>,
    enable_sleep_durations: Mutex<VecDeque<i64>>,
}

impl RollbackRuntime {
    pub(crate) fn from_store(
        store: Arc<RollbackStore>,
        scheduler: Arc<dyn RollbackScheduler>,
        health_scheduler: Arc<dyn RollbackScheduler>,
        environment: Arc<dyn RollbackEnvironment>,
        effects: Arc<dyn RollbackEffects>,
        health: Arc<RollbackHealthObserver>,
    ) -> Result<Arc<Self>, String> {
        scheduler.monitor_with_system_watchdog(HANDLER_THREAD_TIMEOUT_MILLIS)?;
        let authority = RollbackAuthority::new(
            Vec::new(),
            DEFAULT_ROLLBACK_LIFETIME_MILLIS,
            environment.wall_clock_millis(),
            environment.elapsed_realtime_millis(),
        );
        let runtime = Arc::new(Self {
            authority: Mutex::new(authority),
            store,
            scheduler,
            health_scheduler,
            environment: environment.clone(),
            effects,
            health,
            expiration_generation: Mutex::new(0),
            enable_sleep_durations: Mutex::new(VecDeque::new()),
        });
        runtime.run(move |runtime| {
            // RollbackManagerServiceImpl loads and reconciles persistence on its exact owner
            // Handler.  A root I/O failure is a construction failure, never an empty authority.
            let rollbacks = runtime.store.load()?;
            if runtime.environment.is_device_upgrading() {
                for mut rollback in rollbacks {
                    rollback.state = RollbackState::Deleted;
                    rollback.state_description = "Fingerprint changed".to_owned();
                    // A durable tombstone is mandatory before the old-fingerprint rollback can be
                    // hidden. External cleanup may be retried on a later system_server start and
                    // must not prevent the new-fingerprint authority from coming up.
                    runtime.persist(&rollback)?;
                    runtime.finish_delete_record_diagnosed(rollback);
                }
            } else {
                let mut active = Vec::with_capacity(rollbacks.len());
                for rollback in rollbacks {
                    if rollback.state == RollbackState::Deleted {
                        // A crash can leave a durable deletion tombstone. Finish its external
                        // snapshot/history cleanup now; a transient owner failure leaves the
                        // tombstone for the next system_server start without hiding active peers.
                        runtime.finish_delete_record_diagnosed(rollback);
                    } else {
                        active.push(rollback);
                    }
                }
                runtime.authority().reload(active);
            }
            Ok(())
        })?;
        Ok(runtime)
    }

    fn authority(&self) -> MutexGuard<'_, RollbackAuthority> {
        self.authority
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn run<T: Send + 'static>(
        self: &Arc<Self>,
        operation: impl FnOnce(&Arc<Self>) -> Result<T, String> + Send + 'static,
    ) -> Result<T, String> {
        let result = Arc::new(Mutex::new(None));
        let output = result.clone();
        let runtime = self.clone();
        self.scheduler.run(Box::new(move || {
            *output
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(operation(&runtime));
        }))?;
        let completed = result
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
        completed
            .ok_or_else(|| "rollback owner queue returned without executing task".to_owned())?
    }

    pub fn available(self: &Arc<Self>) -> Result<Vec<native_rollback_manager_aidl::aidl::com::android::server::rollback::nativerollback::NativeRollbackInfo::NativeRollbackInfo>, String>{
        self.run(|runtime| Ok(runtime.authority().available()))
    }

    pub fn committed(self: &Arc<Self>) -> Result<Vec<native_rollback_manager_aidl::aidl::com::android::server::rollback::nativerollback::NativeRollbackInfo::NativeRollbackInfo>, String>{
        self.run(|runtime| Ok(runtime.authority().committed()))
    }

    pub fn dump_lines(self: &Arc<Self>) -> Result<Vec<String>, String> {
        self.run(|runtime| {
            let mut lines = Vec::new();
            let active = runtime.authority().snapshot();
            for rollback in active {
                append_dump_record(&mut lines, &rollback, "");
            }
            lines.push(String::new());
            let history = runtime.store.load_history()?;
            if !history.is_empty() {
                lines.push("Historical rollbacks:".to_owned());
                for rollback in history {
                    append_dump_record(&mut lines, &rollback, "  ");
                }
                lines.push(String::new());
            }
            lines.extend(runtime.effects.package_watchdog_dump_lines());
            Ok(lines)
        })
    }

    pub fn request_enable(
        self: &Arc<Self>,
        session_id: i32,
        token: i32,
        callback: Box<dyn FnOnce(i32, i32) + Send>,
    ) -> Result<(), String> {
        let runtime = self.clone();
        self.scheduler.post(Box::new(move || {
            let success = match runtime.enable_on_owner(session_id) {
                Ok(success) => success,
                Err(error) => {
                    runtime.effects.diagnostic(&error);
                    false
                }
            };
            let result = if success {
                ENABLE_ROLLBACK_SUCCEEDED
            } else {
                ENABLE_ROLLBACK_FAILED
            };
            callback(token, result);
        }))
    }

    fn enable_on_owner(self: &Arc<Self>, session_id: i32) -> Result<bool, String> {
        let sleep_millis = self
            .enable_sleep_durations
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .pop_front()
            .unwrap_or(0);
        if sleep_millis > 0 {
            self.scheduler.block(sleep_millis)?;
        }
        let session = self
            .environment
            .session(session_id)?
            .ok_or_else(|| format!("session {session_id} not found"))?;
        let parent_id = session.parent_session_id.unwrap_or(session.session_id);
        let parent = self
            .environment
            .session(parent_id)?
            .ok_or_else(|| format!("parent session {parent_id} not found"))?;
        let existing_id = {
            self.authority()
                .find_for_session(session_id)
                .map(|rollback| rollback.rollback_id)
        };
        let rollback_id = if let Some(rollback_id) = existing_id {
            rollback_id
        } else {
            let versions = self.environment.extension_versions()?;
            let now_millis = self.environment.wall_clock_millis();
            self.authority().create(&parent, versions, now_millis)?
        };
        if session.install_flags & INSTALL_ENABLE_ROLLBACK == 0 {
            return Ok(false);
        }
        if session.install_flags & INSTALL_INSTANT_APP != 0 {
            return Ok(false);
        }
        let Some(package_name) = session.package_name.clone() else { return Ok(false) };
        if session.resolved_base_code_path.is_none() {
            return Ok(false);
        }
        let installer = session
            .installer_package_name
            .as_deref()
            .ok_or_else(|| "installer package name required to enable rollback".to_owned())?;
        let allowed = self.environment.rollback_allowed(&package_name)?
            && self
                .environment
                .installer_has_permission(installer, MANAGE_ROLLBACKS)?;
        let testing = self
            .environment
            .installer_has_permission(installer, TEST_MANAGE_ROLLBACKS)?;
        if !allowed && !testing {
            return Ok(false);
        }
        let is_apex = session.install_flags & INSTALL_APEX != 0;
        let policy = rollback_data_policy(
            session.rollback_data_policy,
            session.manifest_rollback_data_policy,
        );
        if !session.staged && is_apex && policy != DATA_POLICY_RETAIN {
            return Ok(false);
        }
        let installed = match self.environment.installed_package(&package_name)? {
            Some(installed) => installed,
            None => return Ok(false),
        };
        if is_apex {
            for embedded in &installed.apks_in_apex {
                let record = PackageRollbackRecord {
                    version_rolled_back_from: VersionedPackage {
                        package_name: embedded.package_name.clone(),
                        version_code: 0,
                    },
                    version_rolled_back_to: embedded.clone(),
                    pending_backups: Vec::new(),
                    pending_restores: Vec::new(),
                    is_apex: false,
                    is_apk_in_apex: true,
                    snapshotted_users: Vec::new(),
                    rollback_data_policy: policy,
                };
                if self.authority().add_package(rollback_id, record).is_err() {
                    return Ok(false);
                }
            }
        }
        let mut code_paths = vec![installed.source_dir.clone()];
        code_paths.extend(installed.split_source_dirs.clone());
        let fail_hard_link_for_test = self.environment.is_rollback_test();
        for path in code_paths {
            if self
                .store
                .backup_package_code_path(rollback_id, &package_name, path, fail_hard_link_for_test)
                .is_err()
            {
                return Ok(false);
            }
        }
        let all_enabled = self.authority().add_package(
            rollback_id,
            PackageRollbackRecord {
                version_rolled_back_from: VersionedPackage {
                    package_name: package_name.clone(),
                    version_code: session.version_code,
                },
                version_rolled_back_to: VersionedPackage {
                    package_name,
                    version_code: installed.version_code,
                },
                pending_backups: Vec::new(),
                pending_restores: Vec::new(),
                is_apex,
                is_apk_in_apex: false,
                snapshotted_users: Vec::new(),
                rollback_data_policy: policy,
            },
        )?;
        if all_enabled {
            let rollback = self.authority().complete_enable(rollback_id)?;
            if let Err(error) = self.persist(&rollback) {
                let removed = self
                    .authority()
                    .remove(rollback_id, "Unable to persist enabled rollback");
                if let Some(rollback) = removed {
                    self.delete_record_diagnosed(rollback);
                }
                return Err(error);
            }
        }
        Ok(true)
    }

    pub fn cancel_enable(self: &Arc<Self>, session_id: i32) -> Result<(), String> {
        let runtime = self.clone();
        self.scheduler.post(Box::new(move || {
            let id = runtime
                .authority()
                .find_for_session(session_id)
                .filter(|rollback| rollback.state == RollbackState::Enabling)
                .map(|rollback| rollback.rollback_id);
            if let Some(id) = id {
                let removed = runtime.authority().remove(id, "Rollback canceled");
                if let Some(rollback) = removed {
                    runtime.delete_record_diagnosed(rollback);
                }
            }
        }))
    }

    pub fn session_finished(
        self: &Arc<Self>,
        session_id: i32,
        success: bool,
    ) -> Result<(), String> {
        let runtime = self.clone();
        self.scheduler.post(Box::new(move || {
            let rollback = runtime.authority().find_for_session(session_id).cloned();
            let Some(rollback) = rollback else { return };
            if rollback.state != RollbackState::Enabling
                || rollback.original_session_id != session_id
            {
                return;
            }
            if !success {
                let removed = runtime.authority().remove(
                    rollback.rollback_id,
                    &format!("Session {session_id} failed"),
                );
                if let Some(rollback) = removed {
                    runtime.delete_record_diagnosed(rollback);
                }
            } else if !rollback.staged {
                let complete = runtime.authority().complete_enable(rollback.rollback_id);
                if complete.is_err() {
                    let removed = runtime.authority().remove(
                        rollback.rollback_id,
                        "Failed to enable rollback for all packages in session",
                    );
                    if let Some(rollback) = removed {
                        runtime.delete_record_diagnosed(rollback);
                    }
                } else if let Err(error) = runtime.make_available(rollback.rollback_id) {
                    runtime.effects.diagnostic(&error);
                }
            }
        }))
    }

    fn make_available(self: &Arc<Self>, rollback_id: i32) -> Result<(), String> {
        let now_millis = self.environment.wall_clock_millis();
        let rollback = self.authority().make_available(rollback_id, now_millis)?;
        if let Err(error) = self.persist(&rollback) {
            let removed = self
                .authority()
                .remove(rollback_id, "Unable to persist available rollback");
            if let Some(rollback) = removed {
                self.delete_record_diagnosed(rollback);
            }
            return Err(error);
        }
        let health = self.health.clone();
        let effects = self.effects.clone();
        let rollback_for_health = rollback.clone();
        self.health_scheduler.post(Box::new(move || {
            if let Err(error) = health.notify_available(&rollback_for_health) {
                effects.diagnostic(&error);
            }
        }))?;
        self.effects
            .start_observing_health(&rollback.package_names(), self.current_lifetime());
        self.schedule_expiration();
        Ok(())
    }

    pub fn notify_staged(self: &Arc<Self>, session_id: i32) -> Result<i32, String> {
        self.run(move |runtime| {
            Ok(runtime
                .authority()
                .find_for_session(session_id)
                .map_or(-1, |rollback| rollback.rollback_id))
        })
    }

    pub fn commit(
        self: &Arc<Self>,
        rollback_id: i32,
        causes: Vec<VersionedPackage>,
        caller_package: String,
        callback: binder::Strong<dyn INativeRollbackStatusCallback>,
    ) -> Result<(), String> {
        let runtime = self.clone();
        self.scheduler.post(Box::new(move || {
            runtime.commit_on_owner(rollback_id, causes, caller_package, callback);
        }))
    }

    fn commit_on_owner(
        self: &Arc<Self>,
        rollback_id: i32,
        causes: Vec<VersionedPackage>,
        caller_package: String,
        callback: binder::Strong<dyn INativeRollbackStatusCallback>,
    ) {
        let Some(rollback) = self.authority().find_by_id(rollback_id).cloned() else {
            send_status(&callback, STATUS_FAILURE_ROLLBACK_UNAVAILABLE, "Rollback unavailable");
            return;
        };
        if rollback.state != RollbackState::Available {
            send_status(
                &callback,
                STATUS_FAILURE_ROLLBACK_UNAVAILABLE,
                "Rollback unavailable",
            );
            return;
        }
        let contains_apex = rollback.packages.iter().any(|package| package.is_apex);
        let extension_reduction_violates = if contains_apex {
            match self
                .environment
                .extension_reduction_violates(&rollback.extension_versions)
            {
                Ok(violates) => violates,
                Err(error) => {
                    self.effects.diagnostic(&error);
                    true
                }
            }
        } else {
            false
        };
        if extension_reduction_violates {
            send_status(
                &callback,
                STATUS_FAILURE,
                "Rollback may violate a minExtensionVersion constraint",
            );
            return;
        }
        let mut packages = Vec::new();
        for package in &rollback.packages {
            if package.is_apk_in_apex {
                continue;
            }
            let code_paths = self
                .store
                .package_code_paths(rollback_id, package.package_name());
            if code_paths.is_empty() {
                send_status(
                    &callback,
                    STATUS_FAILURE,
                    "Backup copy of package is inaccessible",
                );
                return;
            }
            let installer = rollback
                .installer_package_name
                .clone()
                .filter(|name| !name.is_empty());
            let installer = match installer {
                Some(installer) => Some(installer),
                None => match self
                    .environment
                    .resolve_installer(package.package_name(), rollback.user_id)
                {
                    Ok(installer) => installer,
                    Err(error) => {
                        self.effects.diagnostic(&error);
                        None
                    }
                },
            };
            packages.push(CommitPackage {
                package_name: package.package_name().to_owned(),
                required_installed_version: package.version_rolled_back_from.version_code,
                installer_package_name: installer,
                is_apex: package.is_apex,
                code_paths,
            });
        }
        let _identity = BinderCallingIdentity::clear();
        let prepared = self.effects.prepare_commit(CommitPlan {
            rollback_id,
            user_id: rollback.user_id,
            caller_package_name: caller_package,
            staged: rollback.staged,
            packages,
        });
        let prepared = match prepared {
            Ok(prepared) => prepared,
            Err(error) => {
                send_status(&callback, STATUS_FAILURE, &error);
                return;
            }
        };
        // RescueParty flags are cleared only after every child has been created and populated,
        // matching Rollback.commit's ordering. A failed preparation must not reset package flags.
        self.effects.reset_device_config(&rollback.package_names());
        let session_id = prepared.session_id();
        let started_rollback = match self
            .authority()
            .mark_commit_started(rollback_id, session_id)
        {
            Ok(rollback) => rollback,
            Err(error) => {
                self.effects.diagnostic(&error);
                send_status(
                    &callback,
                    STATUS_FAILURE_ROLLBACK_UNAVAILABLE,
                    "Rollback unavailable",
                );
                return;
            }
        };

        let runtime = self.clone();
        let completion_callback = callback.clone();
        if let Err(error) = prepared.commit(Box::new(move |success, message| {
            let runtime_for_task = runtime.clone();
            let causes = causes.clone();
            let callback = completion_callback.clone();
            let callback_on_post_failure = callback.clone();
            let post_result = runtime.scheduler.post(Box::new(move || {
                runtime_for_task.complete_commit(
                    rollback_id,
                    session_id,
                    success,
                    message,
                    causes,
                    started_rollback,
                    callback,
                );
            }));
            if let Err(error) = post_result {
                runtime.effects.diagnostic(&error);
                send_status(&callback_on_post_failure, STATUS_FAILURE, &error);
            }
        })) {
            // This matches AOSP's IOException path after setState(COMMITTED): the in-memory
            // rollback remains committed, while the last durable record remains available.
            send_status(&callback, STATUS_FAILURE, &error);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn complete_commit(
        &self,
        rollback_id: i32,
        committed_session_id: i32,
        success: bool,
        message: String,
        causes: Vec<VersionedPackage>,
        mut started_rollback: RollbackRecord,
        callback: binder::Strong<dyn INativeRollbackStatusCallback>,
    ) {
        let rollback = match self.authority().complete_commit(
            rollback_id,
            committed_session_id,
            success,
            causes.clone(),
        ) {
            Ok(rollback) => rollback,
            Err(error) => {
                self.effects.diagnostic(&error);
                // Expiration/full-removal can detach the active record while PackageInstaller
                // still owns the submitted session. AOSP's result receiver retains that Rollback
                // object, so it still reports the terminal result and, on success, makes the
                // committed record durable for boot recovery.
                if !success {
                    send_status(
                        &callback,
                        STATUS_FAILURE_INSTALL,
                        &format!("Rollback downgrade install failed: {message}"),
                    );
                    return;
                }
                started_rollback.state = RollbackState::Committed;
                started_rollback.state_description.clear();
                started_rollback.committed_session_id = committed_session_id;
                started_rollback.restore_user_data_in_progress = started_rollback.staged;
                started_rollback.cause_packages.extend(causes);
                started_rollback
            }
        };
        if !success {
            send_status(
                &callback,
                STATUS_FAILURE_INSTALL,
                &format!("Rollback downgrade install failed: {message}"),
            );
            return;
        }
        // Make COMMITTED durable before removing the only rollback code copy. A crash after the
        // save can only leave harmless code files; deleting first could recover an AVAILABLE
        // record whose code paths no longer exist.
        if self.persist(&rollback).is_ok() {
            if let Err(error) = self.store.delete_package_code_paths(&rollback) {
                self.effects.diagnostic(&error);
            }
        }
        send_status(&callback, STATUS_SUCCESS, "");
        self.effects.broadcast_rollback_committed();
    }

    pub fn snapshot_and_restore(
        self: &Arc<Self>,
        package_name: String,
        user_ids: Vec<i32>,
        app_id: i32,
        se_info: String,
        token: i32,
    ) -> Result<(), String> {
        let runtime = self.clone();
        self.scheduler.post(Box::new(move || {
            if let Err(error) = runtime
                .snapshot_data(&package_name, &user_ids)
                .and_then(|()| runtime.restore_data(&package_name, &user_ids, app_id, &se_info))
            {
                // API 34's PackageInstaller callback is one-way and has no app-data error result.
                // Preserve that Handler ordering while terminating this owner operation and
                // surfacing the Storage failure instead of manufacturing a lock state.
                runtime.effects.diagnostic(&format!(
                    "snapshot/restore credential projection failed for {package_name}: {error}"
                ));
            }
            if token > 0 {
                runtime.effects.finish_package_install(token);
            }
        }))
    }

    fn snapshot_data(&self, package_name: &str, user_ids: &[i32]) -> Result<(), String> {
        let ids: Vec<_> = self
            .authority()
            .snapshot()
            .into_iter()
            .filter(|rollback| rollback.state == RollbackState::Enabling)
            .filter(|rollback| {
                rollback.packages.iter().any(|package| {
                    package.package_name() == package_name
                        && package.rollback_data_policy == DATA_POLICY_RESTORE
                })
            })
            .map(|rollback| rollback.rollback_id)
            .collect();
        if ids.is_empty() {
            return Ok(());
        }
        let user_states = self.credential_decisions(user_ids)?;
        for rollback_id in ids {
            self.require_credential_decisions_current(&user_states)?;
            let mut authority = self.authority();
            let Some(rollback) = authority.find_by_id_mut(rollback_id) else { continue };
            let Some(package) = rollback
                .packages
                .iter_mut()
                .find(|package| package.package_name() == package_name)
            else {
                continue;
            };
            if package.rollback_data_policy != DATA_POLICY_RESTORE {
                continue;
            }
            let mut operations = Vec::with_capacity(user_states.len());
            for state in &user_states {
                let storage_flags = if state.locked {
                    STORAGE_DE
                } else {
                    STORAGE_DE | STORAGE_CE
                };
                if state.locked {
                    package.pending_backups.push(state.projection.user_id);
                }
                operations.push(data_operation(
                    rollback_id,
                    package,
                    state.projection.user_id,
                    0,
                    "",
                    storage_flags,
                ));
                package.snapshotted_users.push(state.projection.user_id);
            }
            drop(authority);
            // installd/apexd are cross-owner calls.  The rollback worker remains serialized, but
            // its state mutex is never held across Binder or callback-capable code.
            for operation in &operations {
                let _ = self.do_snapshot(operation);
            }
            let snapshot = self.authority().find_by_id(rollback_id).cloned();
            let Some(snapshot) = snapshot else { continue };
            let _ = self.persist(&snapshot);
        }
        Ok(())
    }

    fn restore_data(
        &self,
        package_name: &str,
        user_ids: &[i32],
        app_id: i32,
        se_info: &str,
    ) -> Result<(), String> {
        let id = self
            .authority()
            .snapshot()
            .into_iter()
            .find(|rollback| {
                rollback.restore_user_data_in_progress && rollback.includes_package(package_name)
            })
            .map(|rollback| rollback.rollback_id);
        let Some(rollback_id) = id else { return Ok(()) };
        let user_states = self.credential_decisions(user_ids)?;
        self.require_credential_decisions_current(&user_states)?;
        let (changed, operations) = {
            let mut authority = self.authority();
            let Some(rollback) = authority.find_by_id_mut(rollback_id) else {
                return Ok(());
            };
            let Some(package) = rollback
                .packages
                .iter_mut()
                .find(|package| package.package_name() == package_name)
            else {
                return Ok(());
            };
            let mut changed = false;
            let mut operations = Vec::with_capacity(user_states.len());
            for state in &user_states {
                let user_id = state.projection.user_id;
                let mut storage_flags = STORAGE_DE;
                if let Some(index) = package
                    .pending_backups
                    .iter()
                    .position(|user| *user == user_id)
                {
                    package.pending_backups.remove(index);
                    changed = true;
                } else if state.locked {
                    package.pending_restores.push(crate::state::RestoreInfo {
                        user_id,
                        app_id,
                        se_info: se_info.to_owned(),
                    });
                    changed = true;
                } else {
                    storage_flags |= STORAGE_CE;
                }
                operations.push(data_operation(
                    rollback_id,
                    package,
                    user_id,
                    app_id,
                    se_info,
                    storage_flags,
                ));
            }
            (changed, operations)
        };
        for operation in &operations {
            let _ = self.do_restore_or_wipe(operation);
        }
        if changed {
            let snapshot = self.authority().find_by_id(rollback_id).cloned();
            if let Some(snapshot) = snapshot {
                let _ = self.persist(&snapshot);
            }
        }
        Ok(())
    }

    fn credential_decisions(&self, user_ids: &[i32]) -> Result<Vec<CredentialDecision>, String> {
        let projections = self
            .environment
            .credential_projections(user_ids)
            .map_err(|error| format!("Storage credential projection: {error}"))?;
        if projections.len() != user_ids.len() {
            return Err(format!(
                "Storage credential projection count mismatch: requested {}, received {}",
                user_ids.len(),
                projections.len()
            ));
        }
        let mut decisions = Vec::with_capacity(projections.len());
        let mut generation = None;
        for (&user_id, projection) in user_ids.iter().zip(projections) {
            if projection.user_id != user_id {
                return Err(format!(
                    "Storage credential projection user mismatch: requested {user_id}, received {}",
                    projection.user_id
                ));
            }
            if projection.vold_connection_generation == 0 {
                return Err(format!(
                    "Storage credential projection for user {user_id} has no live generation"
                ));
            }
            if let Some(generation) = generation {
                if projection.vold_connection_generation != generation {
                    return Err(format!(
                        "Storage credential projection batch crossed generations: {generation} then {}",
                        projection.vold_connection_generation
                    ));
                }
            } else {
                generation = Some(projection.vold_connection_generation);
            }
            decisions.push(CredentialDecision {
                locked: projection.credential_locked(),
                projection,
            });
        }
        self.require_credential_decisions_current(&decisions)?;
        Ok(decisions)
    }

    fn require_credential_decisions_current(
        &self,
        decisions: &[CredentialDecision],
    ) -> Result<(), String> {
        let projections: Vec<_> = decisions
            .iter()
            .map(|decision| decision.projection)
            .collect();
        self.environment
            .require_credential_projections_current(&projections)
            .map_err(|error| format!("Storage credential projection is not current: {error}"))
    }

    pub fn user_unlocking(self: &Arc<Self>, user_id: i32) -> Result<(), String> {
        let rollback_ids = self.run(move |runtime| runtime.user_unlocking_on_owner(user_id))?;
        let effects = self.effects.clone();
        self.scheduler.post(Box::new(move || {
            // RollbackManagerServiceImpl destroys apexd CE snapshots first, then installd CE
            // snapshots, after the synchronous pending backup/restore barrier has completed.
            if let Err(error) =
                effects.destroy_apex_ce_snapshots_not_specified(user_id, &rollback_ids)
            {
                effects.diagnostic(&error);
            }
            if let Err(error) =
                effects.destroy_apk_ce_snapshots_not_specified(user_id, &rollback_ids)
            {
                effects.diagnostic(&error);
            }
        }))
    }

    fn user_unlocking_on_owner(&self, user_id: i32) -> Result<Vec<i32>, String> {
        let ids: Vec<_> = self
            .authority()
            .snapshot()
            .iter()
            .map(|item| item.rollback_id)
            .collect();
        for rollback_id in &ids {
            let mut found = false;
            let package_names = self
                .authority()
                .find_by_id(*rollback_id)
                .map(RollbackRecord::package_names)
                .unwrap_or_default();
            for package_name in package_names {
                let pending = {
                    let authority = self.authority();
                    authority.find_by_id(*rollback_id).and_then(|rollback| {
                        rollback
                            .packages
                            .iter()
                            .find(|package| package.package_name() == package_name)
                            .map(|package| {
                                (
                                    package.pending_backups.contains(&user_id),
                                    package
                                        .pending_restores
                                        .iter()
                                        .find(|item| item.user_id == user_id)
                                        .cloned(),
                                )
                            })
                    })
                };
                let Some((has_backup, restore_info)) = pending else { continue };
                let has_restore = restore_info.is_some();
                if has_backup || has_restore {
                    found = true;
                }
                if has_backup && has_restore {
                    self.remove_pending_backup(*rollback_id, &package_name, user_id);
                    self.remove_pending_restore(*rollback_id, &package_name, user_id);
                    continue;
                }
                if has_backup {
                    let operation = self.data_operation_for_package(
                        *rollback_id,
                        &package_name,
                        user_id,
                        0,
                        "",
                        STORAGE_CE,
                    );
                    let Some(operation) = operation else { continue };
                    if self.do_snapshot(&operation) {
                        self.remove_pending_backup(*rollback_id, &package_name, user_id);
                    }
                }
                if let Some(restore_info) = restore_info {
                    let operation = self.data_operation_for_package(
                        *rollback_id,
                        &package_name,
                        user_id,
                        restore_info.app_id,
                        &restore_info.se_info,
                        STORAGE_CE,
                    );
                    let Some(operation) = operation else { continue };
                    if self.do_restore_or_wipe(&operation) {
                        self.remove_pending_restore(*rollback_id, &package_name, user_id);
                    }
                }
            }
            if found {
                let snapshot = self.authority().find_by_id(*rollback_id).cloned();
                if let Some(snapshot) = snapshot {
                    let _ = self.persist(&snapshot);
                }
            }
        }
        Ok(ids)
    }

    fn data_operation_for_package(
        &self,
        rollback_id: i32,
        package_name: &str,
        user_id: i32,
        app_id: i32,
        se_info: &str,
        storage_flags: i32,
    ) -> Option<DataOperation> {
        let authority = self.authority();
        let rollback = authority.find_by_id(rollback_id)?;
        let package = rollback
            .packages
            .iter()
            .find(|package| package.package_name() == package_name)?;
        Some(data_operation(
            rollback_id,
            package,
            user_id,
            app_id,
            se_info,
            storage_flags,
        ))
    }

    fn remove_pending_backup(&self, rollback_id: i32, package_name: &str, user_id: i32) {
        let mut authority = self.authority();
        let Some(package) = authority
            .find_by_id_mut(rollback_id)
            .and_then(|rollback| {
                rollback
                    .packages
                    .iter_mut()
                    .find(|package| package.package_name() == package_name)
            })
        else {
            return;
        };
        if let Some(index) = package
            .pending_backups
            .iter()
            .position(|user| *user == user_id)
        {
            package.pending_backups.remove(index);
        }
    }

    fn remove_pending_restore(&self, rollback_id: i32, package_name: &str, user_id: i32) {
        let mut authority = self.authority();
        let Some(package) = authority
            .find_by_id_mut(rollback_id)
            .and_then(|rollback| {
                rollback
                    .packages
                    .iter_mut()
                    .find(|package| package.package_name() == package_name)
            })
        else {
            return;
        };
        if let Some(index) = package
            .pending_restores
            .iter()
            .position(|restore| restore.user_id == user_id)
        {
            package.pending_restores.remove(index);
        }
    }

    fn do_snapshot(&self, operation: &DataOperation) -> bool {
        if operation.is_apex {
            if operation.storage_flags & STORAGE_CE == 0 {
                return true;
            }
            match self.effects.snapshot_apex_ce_data(
                operation.user_id,
                operation.rollback_id,
                &operation.package_name,
            ) {
                Ok(success) => success,
                Err(error) => {
                    self.effects.diagnostic(&error);
                    false
                }
            }
        } else {
            match self.effects.snapshot_apk_data(operation) {
                Ok(success) => success,
                Err(error) => {
                    self.effects.diagnostic(&error);
                    false
                }
            }
        }
    }

    fn do_restore_or_wipe(&self, operation: &DataOperation) -> bool {
        if operation.is_apex {
            if operation.policy == crate::state::DATA_POLICY_RESTORE
                && operation.storage_flags & STORAGE_CE != 0
            {
                // ApexManager.restoreCeData's boolean result is deliberately ignored by the
                // Android 14 helper; the pending restore is considered consumed after dispatch.
                self.effects.restore_apex_ce_data(
                    operation.user_id,
                    operation.rollback_id,
                    &operation.package_name,
                );
            }
            // Android 14 deliberately performs no APEX WIPE operation here; RETAIN is also a
            // no-op.
            return true;
        }

        match operation.policy {
            crate::state::DATA_POLICY_RESTORE => diagnose_operation(
                self.effects.as_ref(),
                self.effects.restore_apk_data(operation),
            ),
            crate::state::DATA_POLICY_WIPE => diagnose_operation(
                self.effects.as_ref(),
                self.effects.clear_apk_data(operation),
            ),
            _ => true,
        }
    }

    pub fn package_replaced(self: &Arc<Self>, package_name: String) -> Result<(), String> {
        let runtime = self.clone();
        self.scheduler.post(Box::new(move || {
            let version = match runtime.environment.installed_package(&package_name) {
                Ok(package) => package.map_or(-1, |package| package.version_code),
                Err(error) => {
                    runtime.effects.diagnostic(&error);
                    return;
                }
            };
            let deleted = runtime.authority().replace_package(&package_name, version);
            for rollback in deleted {
                runtime.delete_record_diagnosed(rollback);
            }
        }))
    }

    pub fn package_removed(self: &Arc<Self>, package_name: String) -> Result<(), String> {
        let reason = format!("Package {package_name} removed");
        let runtime = self.clone();
        self.scheduler.post(Box::new(move || {
            let deleted = runtime
                .authority()
                .remove_for_package(&package_name, &reason);
            for rollback in deleted {
                runtime.delete_record_diagnosed(rollback);
            }
        }))
    }

    pub fn expire_package(
        self: &Arc<Self>,
        package_name: String,
        reason: String,
    ) -> Result<(), String> {
        self.run(move |runtime| {
            let deleted = runtime
                .authority()
                .remove_for_package(&package_name, &reason);
            for rollback in deleted {
                runtime.delete_record(rollback)?;
            }
            Ok(())
        })
    }

    pub fn reload(self: &Arc<Self>) -> Result<(), String> {
        self.run(|runtime| {
            let persisted = runtime.store.load()?;
            runtime.authority().reload(persisted);
            Ok(())
        })
    }

    pub fn block_owner(self: &Arc<Self>, millis: i64) -> Result<(), String> {
        let runtime = self.clone();
        self.scheduler.post(Box::new(move || {
            runtime
                .enable_sleep_durations
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .push_back(millis);
        }))
    }

    pub fn time_changed(self: &Arc<Self>) -> Result<(), String> {
        let runtime = self.clone();
        self.scheduler.post(Box::new(move || {
            // Capture both clocks on the rollback owner, matching the broadcast receiver's
            // Handler hop before calculateRelativeBootTime().
            let wall_clock_millis = runtime.environment.wall_clock_millis();
            let elapsed_realtime_millis = runtime.environment.elapsed_realtime_millis();
            runtime
                .authority()
                .on_time_changed(wall_clock_millis, elapsed_realtime_millis);
            let rollbacks = runtime.authority().snapshot();
            for rollback in rollbacks {
                let _ = runtime.persist(&rollback);
            }
        }))
    }

    pub fn rollback_lifetime_changed(self: &Arc<Self>) -> Result<(), String> {
        let runtime = self.clone();
        self.scheduler.post(Box::new(move || {
            let lifetime_millis = runtime.environment.rollback_lifetime_millis();
            runtime
                .authority()
                .set_lifetime(lifetime_millis, DEFAULT_ROLLBACK_LIFETIME_MILLIS);
            runtime.run_expiration();
        }))
    }

    fn current_lifetime(&self) -> i64 {
        self.authority().lifetime_millis()
    }

    fn run_expiration(self: &Arc<Self>) {
        self.bump_expiration_generation();
        let now = self.environment.wall_clock_millis();
        let (expired, next) = self.authority().expire(now);
        for rollback in expired {
            self.delete_record_diagnosed(rollback);
        }
        if let Some(deadline) = next {
            self.schedule_expiration_at(deadline.saturating_sub(now));
        }
    }

    fn schedule_expiration(self: &Arc<Self>) {
        let now = self.environment.wall_clock_millis();
        let next = self.authority().next_expiration_millis();
        if let Some(deadline) = next {
            self.schedule_expiration_at(deadline.saturating_sub(now));
        }
    }

    fn schedule_expiration_at(self: &Arc<Self>, delay_millis: i64) {
        let generation = self.bump_expiration_generation();
        let runtime = self.clone();
        if let Err(error) = self.scheduler.post_delayed(
            delay_millis.max(0),
            Box::new(move || {
                let current = *runtime
                    .expiration_generation
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                if current == generation {
                    runtime.run_expiration();
                }
            }),
        ) {
            self.effects.diagnostic(&error);
        }
    }

    fn bump_expiration_generation(&self) -> u64 {
        let mut generation = self
            .expiration_generation
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *generation = generation.wrapping_add(1);
        *generation
    }

    pub fn boot_completed(self: &Arc<Self>) -> Result<(), String> {
        let runtime = self.clone();
        self.scheduler
            .post(Box::new(move || runtime.boot_completed_on_owner()))
    }

    fn boot_completed_on_owner(self: &Arc<Self>) {
        let lifetime_millis = self.environment.rollback_lifetime_millis();
        self.authority()
            .set_lifetime(lifetime_millis, DEFAULT_ROLLBACK_LIFETIME_MILLIS);
        // Android runs expiration from the DeviceConfig refresh before reconciling staged
        // sessions.  In particular, an expired committed staged rollback must be deleted rather
        // than first being marked restore-complete.
        self.run_expiration();
        let staged: Vec<_> = self
            .authority()
            .snapshot()
            .into_iter()
            .filter(|rollback| rollback.staged)
            .collect();
        let mut apex_packages = BTreeSet::new();
        for rollback in staged {
            let session = match self.environment.session(rollback.original_session_id) {
                Ok(session) => session,
                Err(error) => {
                    self.effects.diagnostic(&error);
                    continue;
                }
            };
            if session
                .as_ref()
                .map_or(true, |session| session.staged_failed)
            {
                if rollback.state == RollbackState::Enabling {
                    let deleted = self.authority().remove(
                        rollback.rollback_id,
                        &format!(
                            "Session {} not existed or failed",
                            rollback.original_session_id
                        ),
                    );
                    if let Some(deleted) = deleted {
                        self.delete_record_diagnosed(deleted);
                    }
                }
                continue;
            }
            if session
                .as_ref()
                .map_or(false, |session| session.staged_applied)
            {
                if rollback.state == RollbackState::Enabling {
                    if let Err(error) = self.make_available(rollback.rollback_id) {
                        self.effects.diagnostic(&error);
                    }
                } else if rollback.restore_user_data_in_progress {
                    let updated = self.authority().set_restore_complete(rollback.rollback_id);
                    if let Some(updated) = updated {
                        let _ = self.persist(&updated);
                    }
                }
            }
            apex_packages.extend(rollback.apex_package_names());
        }
        for package in apex_packages {
            match self.environment.installed_package(&package) {
                Ok(Some(installed)) => {
                    let replaced = self
                        .authority()
                        .replace_package(&package, installed.version_code);
                    for rollback in replaced {
                        self.delete_record_diagnosed(rollback);
                    }
                }
                Ok(None) => {}
                Err(error) => self.effects.diagnostic(&error),
            }
        }
        let health = self.health.clone();
        let effects = self.effects.clone();
        let environment = self.environment.clone();
        let has_available = !self.authority().available().is_empty();
        let committed: Vec<_> = self
            .authority()
            .snapshot()
            .into_iter()
            .filter(|rollback| rollback.state == RollbackState::Committed)
            .collect();
        if let Err(error) = self.health_scheduler.post(Box::new(move || {
            if has_available {
                effects.schedule_native_crash_poll();
            }
            for (rollback_id, logging_package_name) in health.pop_last_staged_rollbacks() {
                let Some(rollback) = committed
                    .iter()
                    .find(|rollback| rollback.rollback_id == rollback_id)
                else {
                    effects.diagnostic(&format!(
                        "rollback info not found for last staged rollback: {rollback_id}"
                    ));
                    continue;
                };
                let session = match environment.session(rollback.committed_session_id) {
                    Ok(Some(session)) => session,
                    Ok(None) => {
                        effects.diagnostic(&format!(
                            "on boot completed, could not load session id {}",
                            rollback.committed_session_id
                        ));
                        continue;
                    }
                    Err(error) => {
                        effects.diagnostic(&error);
                        continue;
                    }
                };
                let logging_package = if logging_package_name.is_empty() {
                    None
                } else {
                    rollback
                        .packages
                        .iter()
                        .find(|package| package.package_name() == logging_package_name)
                        .map(|package| package.version_rolled_back_from.clone())
                };
                if session.staged_applied {
                    effects.log_health_event(logging_package.as_ref(), HealthEvent::Success, 0, "");
                } else if session.staged_failed {
                    effects.log_health_event(logging_package.as_ref(), HealthEvent::Failure, 0, "");
                }
            }
        })) {
            self.effects.diagnostic(&error);
        }
    }

    pub fn health_impact(self: &Arc<Self>, failed: Option<&VersionedPackage>, reason: i32) -> i32 {
        let failed = failed.cloned();
        self.run(move |runtime| {
            let snapshot = runtime.authority().snapshot();
            Ok(runtime.health.impact(&snapshot, failed.as_ref(), reason))
        })
        // A dead Rollback owner must not make PackageWatchdog conclude that no mitigation exists.
        // The high-impact fallback asks Watchdog to execute, whose asynchronous path records the
        // actual owner failure rather than publishing a false healthy observation.
        .unwrap_or(crate::health::USER_IMPACT_LEVEL_70)
    }

    pub fn may_observe_package(self: &Arc<Self>, package_name: &str) -> bool {
        let package_name = package_name.to_owned();
        self.run(move |runtime| {
            let any_available = !runtime.authority().available().is_empty();
            if !any_available {
                return Ok(false);
            }
            match runtime.environment.is_persistent_system_app(&package_name) {
                Ok(persistent) => Ok(persistent),
                Err(error) => {
                    runtime.effects.diagnostic(&error);
                    Ok(false)
                }
            }
        })
        .unwrap_or(false)
    }

    pub fn execute_health_mitigation(
        self: &Arc<Self>,
        failed: Option<VersionedPackage>,
        reason: i32,
    ) -> Result<(), String> {
        let runtime = self.clone();
        self.health_scheduler.post(Box::new(move || {
            let snapshot = match runtime.run(|runtime| Ok(runtime.authority().snapshot())) {
                Ok(snapshot) => snapshot,
                Err(error) => {
                    runtime.effects.diagnostic(&error);
                    return;
                }
            };
            let selected: Vec<_> = runtime
                .health
                .select(&snapshot, failed.as_ref(), reason)
                .into_iter()
                .filter(
                    |(_, cause)| match runtime.environment.automatic_rollback_denied(cause) {
                        Ok(denied) => !denied,
                        Err(error) => {
                            runtime.effects.diagnostic(&error);
                            false
                        }
                    },
                )
                .collect();
            let ids: Vec<_> = selected.iter().map(|(id, _)| *id).collect();
            runtime.health.mark_pending(&snapshot, &ids);
            for (rollback_id, cause) in selected {
                let staged = snapshot
                    .iter()
                    .find(|rollback| rollback.rollback_id == rollback_id)
                    .map_or(false, |rollback| rollback.staged);
                let logging_package = match runtime.environment.health_logging_package(&cause) {
                    Ok(package) => package,
                    Err(error) => {
                        runtime.effects.diagnostic(&error);
                        None
                    }
                };
                let failing_package_or_process =
                    if reason == crate::health::FAILURE_REASON_NATIVE_CRASH {
                        runtime.environment.failing_native_process()
                    } else {
                        cause.package_name.clone()
                    };
                runtime.effects.log_health_event(
                    logging_package.as_ref(),
                    HealthEvent::Initiate,
                    reason,
                    &failing_package_or_process,
                );
                let callback = HealthStatusCallback::into_binder(
                    runtime.clone(),
                    rollback_id,
                    staged,
                    logging_package,
                    reason,
                    failing_package_or_process,
                );
                let callback_on_post_failure = callback.clone();
                if let Err(error) =
                    runtime.commit(rollback_id, vec![cause], "android".to_owned(), callback)
                {
                    runtime.effects.diagnostic(&error);
                    send_status(&callback_on_post_failure, STATUS_FAILURE, &error);
                }
            }
        }))
    }

    pub fn log_apex_revert(
        self: &Arc<Self>,
        failed_package_names: Vec<String>,
        failing_native_process: String,
    ) -> Result<(), String> {
        let runtime = self.clone();
        self.health_scheduler.run(Box::new(move || {
            // ArraySet preserves the failed-package traversal order while deduplicating equal
            // VersionedPackage values, including one null entry when any lookup fails.
            let mut logging_packages: Vec<Option<VersionedPackage>> = Vec::new();
            for failed_package_name in failed_package_names {
                let failed_package = VersionedPackage {
                    package_name: failed_package_name,
                    version_code: 0,
                };
                let logging_package =
                    match runtime.environment.health_logging_package(&failed_package) {
                        Ok(package) => package,
                        Err(error) => {
                            runtime.effects.diagnostic(&format!(
                                "Unable to discover logging parent package {}: {error}",
                                failed_package.package_name
                            ));
                            None
                        }
                    };
                if !logging_packages.contains(&logging_package) {
                    logging_packages.push(logging_package);
                }
            }
            for logging_package in logging_packages {
                runtime.effects.log_health_event(
                    logging_package.as_ref(),
                    HealthEvent::Success,
                    HEALTH_REASON_NATIVE_CRASH_DURING_BOOT,
                    &failing_native_process,
                );
            }
        }))
    }

    fn persist(&self, rollback: &RollbackRecord) -> Result<(), String> {
        self.store.save(rollback).map_err(|error| {
            self.effects.diagnostic(&error);
            error
        })
    }

    fn delete_record(&self, rollback: RollbackRecord) -> Result<(), String> {
        // The tombstone is the crash-recovery authority for external snapshot cleanup. It must be
        // durable before any installd/apexd resource is destroyed.
        self.persist(&rollback).map_err(|error| {
            format!(
                "persist rollback {} deletion tombstone: {error}",
                rollback.rollback_id
            )
        })?;
        self.finish_delete_record(rollback)
    }

    fn finish_delete_record(&self, rollback: RollbackRecord) -> Result<(), String> {
        let mut contains_apex = false;
        let mut apex_users = BTreeSet::new();
        let mut app_operations = Vec::new();
        for package in &rollback.packages {
            if package.is_apex {
                contains_apex = true;
                apex_users.extend(package.snapshotted_users.iter().copied());
            } else {
                for &user_id in &package.snapshotted_users {
                    app_operations.push(data_operation(
                        rollback.rollback_id,
                        package,
                        user_id,
                        0,
                        "",
                        STORAGE_DE | STORAGE_CE,
                    ));
                }
            }
        }
        let apex_user_ids: Vec<_> = apex_users.iter().copied().collect();
        let apex_credentials = if contains_apex {
            self.credential_decisions(&apex_user_ids)?
        } else {
            Vec::new()
        };
        let mut cleanup_failures = Vec::new();
        for operation in &app_operations {
            if let Err(error) = self.effects.destroy_app_snapshot(operation) {
                self.effects.diagnostic(&error);
                cleanup_failures.push(error);
            }
        }
        if contains_apex {
            if let Err(error) = self.effects.destroy_apex_de_snapshots(rollback.rollback_id) {
                self.effects.diagnostic(&error);
                cleanup_failures.push(error);
            }
            self.require_credential_decisions_current(&apex_credentials)?;
            for decision in &apex_credentials {
                if !decision.locked {
                    if let Err(error) = self.effects.destroy_apex_ce_snapshots(
                        decision.projection.user_id,
                        rollback.rollback_id,
                    ) {
                        self.effects.diagnostic(&error);
                        cleanup_failures.push(error);
                    }
                }
            }
        }
        if !cleanup_failures.is_empty() {
            return Err(format!(
                "rollback {} snapshot cleanup incomplete: {}",
                rollback.rollback_id,
                cleanup_failures.join("; ")
            ));
        }
        // History is diagnostic-only in AOSP and must not retain a production tombstone or block
        // boot. The active tombstone remains authoritative until cleanup, not until history I/O.
        if let Err(error) = self.store.save_history(&rollback) {
            self.effects.diagnostic(&error);
        }
        self.store.delete(rollback.rollback_id)
    }

    fn delete_record_diagnosed(&self, rollback: RollbackRecord) {
        if let Err(error) = self.delete_record(rollback) {
            self.effects.diagnostic(&error);
        }
    }

    fn finish_delete_record_diagnosed(&self, rollback: RollbackRecord) {
        if let Err(error) = self.finish_delete_record(rollback) {
            self.effects.diagnostic(&error);
        }
    }
}

struct CredentialDecision {
    projection: StorageCredentialProjection,
    locked: bool,
}

fn diagnose_operation(effects: &dyn RollbackEffects, result: Result<(), String>) -> bool {
    match result {
        Ok(()) => true,
        Err(error) => {
            effects.diagnostic(&error);
            false
        }
    }
}

fn data_operation(
    rollback_id: i32,
    package: &PackageRollbackRecord,
    user_id: i32,
    app_id: i32,
    se_info: &str,
    storage_flags: i32,
) -> DataOperation {
    DataOperation {
        rollback_id,
        package_name: package.package_name().to_owned(),
        user_id,
        app_id,
        se_info: se_info.to_owned(),
        storage_flags,
        policy: package.rollback_data_policy,
        is_apex: package.is_apex,
    }
}

fn append_dump_record(lines: &mut Vec<String>, rollback: &RollbackRecord, indent: &str) {
    lines.push(format!("{indent}{}:", rollback.rollback_id));
    let detail = format!("{indent}  ");
    lines.push(format!("{detail}-state: {}", rollback.state.as_str()));
    lines.push(format!(
        "{detail}-stateDescription: {}",
        rollback.state_description
    ));
    let timestamp = Utc
        .timestamp_millis_opt(rollback.timestamp_millis)
        .single()
        .map(|value| value.to_rfc3339_opts(SecondsFormat::AutoSi, true))
        .unwrap_or_else(|| rollback.timestamp_millis.to_string());
    lines.push(format!("{detail}-timestamp: {timestamp}"));
    lines.push(format!("{detail}-isStaged: {}", rollback.staged));
    lines.push(format!(
        "{detail}-originalSessionId: {}",
        rollback.original_session_id
    ));
    lines.push(format!("{detail}-packages:"));
    for package in &rollback.packages {
        lines.push(format!(
            "{detail}  {} {} -> {}",
            package.package_name(),
            package.version_rolled_back_from.version_code,
            package.version_rolled_back_to.version_code
        ));
    }
    if rollback.state == RollbackState::Committed {
        lines.push(format!("{detail}-causePackages:"));
        for package in &rollback.cause_packages {
            lines.push(format!(
                "{detail}  {} {}",
                package.package_name, package.version_code
            ));
        }
        lines.push(format!(
            "{detail}-committedSessionId: {}",
            rollback.committed_session_id
        ));
    }
    if !rollback.extension_versions.is_empty() {
        lines.push(format!("{detail}-extensionVersions:"));
        let extensions = rollback
            .extension_versions
            .iter()
            .map(|(sdk, extension)| format!("{sdk}={extension}"))
            .collect::<Vec<_>>()
            .join(", ");
        lines.push(format!("{detail}  {{{extensions}}}"));
    }
}

fn send_status(
    callback: &binder::Strong<dyn INativeRollbackStatusCallback>,
    status: i32,
    message: &str,
) {
    let _identity = BinderCallingIdentity::clear();
    let _ = callback.r#onFinished(status, message);
}

struct HealthStatusCallback {
    runtime: Arc<RollbackRuntime>,
    rollback_id: i32,
    staged: bool,
    logging_package: Option<VersionedPackage>,
    reason: i32,
    failing_package_or_process: String,
}

impl HealthStatusCallback {
    fn into_binder(
        runtime: Arc<RollbackRuntime>,
        rollback_id: i32,
        staged: bool,
        logging_package: Option<VersionedPackage>,
        reason: i32,
        failing_package_or_process: String,
    ) -> binder::Strong<dyn INativeRollbackStatusCallback> {
        use binder::BinderFeatures;
        use native_rollback_manager_aidl::aidl::com::android::server::rollback::nativerollback::INativeRollbackStatusCallback::BnNativeRollbackStatusCallback;
        BnNativeRollbackStatusCallback::new_binder(
            Self {
                runtime,
                rollback_id,
                staged,
                logging_package,
                reason,
                failing_package_or_process,
            },
            BinderFeatures::default(),
        )
    }
}

impl binder::Interface for HealthStatusCallback {}

impl INativeRollbackStatusCallback for HealthStatusCallback {
    fn r#onFinished(&self, status: i32, _message: &str) -> binder::Result<()> {
        let runtime = self.runtime.clone();
        let rollback_id = self.rollback_id;
        let staged = self.staged;
        let logging_package = self.logging_package.clone();
        let reason = self.reason;
        let failing_package_or_process = self.failing_package_or_process.clone();
        if let Err(error) = self.runtime.health_scheduler.post(Box::new(move || {
            if status == STATUS_SUCCESS {
                if staged {
                    runtime.effects.log_health_event(
                        logging_package.as_ref(),
                        HealthEvent::BootTriggered,
                        reason,
                        &failing_package_or_process,
                    );
                    if let Err(error) = runtime.health.record_staged_success(
                        rollback_id,
                        logging_package
                            .as_ref()
                            .map(|package| package.package_name.as_str()),
                    ) {
                        runtime.effects.diagnostic(&error);
                    }
                } else {
                    runtime.effects.log_health_event(
                        logging_package.as_ref(),
                        HealthEvent::Success,
                        reason,
                        &failing_package_or_process,
                    );
                }
            } else {
                runtime.effects.log_health_event(
                    logging_package.as_ref(),
                    HealthEvent::Failure,
                    reason,
                    &failing_package_or_process,
                );
            }
            if staged && runtime.health.mark_staged_handled(rollback_id) {
                runtime.effects.reboot_for_staged_rollback();
            }
        })) {
            self.runtime.effects.diagnostic(&format!(
                "failed to dispatch rollback health completion: {error}"
            ));
        }
        Ok(())
    }
}
