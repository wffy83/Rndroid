// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AppOps mode authority and scheduled mutation boundary.

use super::{
    is_restricted_due_to_suspend, AppOpsActivityManagerQueueError,
    AppOpsActivityManagerQueueHandle, AppOpsAsyncWriteSubmitter, AppOpsAudioRestrictions,
    AppOpsManagementEnvironment, AppOpsModeWatcherError, AppOpsModeWatchers,
    AppOpsOperationEventSink, AppOpsRestrictionAuthority, AppOpsRestrictionBypass,
    AppOpsRestrictionError, AppOpsUidStateTracker,
};
use crate::native_appops_state::{
    AppOpCatalog, AppOpsFiles, AppOpsMutationError, AppOpsReadError, AppOpsState, AppOpsStateError,
    UidModeMutation, CURRENT_VERSION,
    MODE_ALLOWED, NO_FILE_VERSION, NO_VERSION,
};
use native_framework::native_async_task_executor::AsyncTaskExecutor;
use std::collections::BTreeSet;
use std::fmt;
use std::io;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

// API-34 AppOpsCheckingServiceImpl upgrade keys.  The catalog remains the authority for their
// permission names and defaults; these numeric keys only select the three historical migrations.
const OP_RUN_IN_BACKGROUND: u32 = 63;
const OP_RUN_ANY_IN_BACKGROUND: u32 = 70;
const OP_SCHEDULE_EXACT_ALARM: u32 = 107;
const OP_USE_FULL_SCREEN_INTENT: u32 = 133;
const FLAG_PERMISSION_USER_SET: u32 = 1 << 0;

struct AuthorityInner {
    state: Mutex<AppOpsState>,
    catalog: AppOpCatalog,
    files: AppOpsFiles,
    persistence_lock: Mutex<()>,
    diagnostics: Arc<Mutex<Vec<AppOpsOwnerDiagnostic>>>,
}

/// Package-verified inputs to Android 14 `checkOperationUnchecked`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AppOpsVerifiedCheck<'a> {
    /// Full Android UID already verified against the package.
    pub uid: u32,
    /// Resolved package name.
    pub package_name: &'a str,
    /// Optional verified attribution tag.
    pub attribution_tag: Option<&'a str>,
    /// Requested API-34 operation before switch conversion.
    pub code: u32,
    /// Whether the caller requested raw foreground mode.
    pub raw: bool,
    /// PackageManager suspension state.
    pub package_suspended: bool,
    /// Verified package restriction-bypass properties.
    pub app_bypass: Option<AppOpsRestrictionBypass>,
}

/// Binder-verified `resetAllModes` scope. `requested_uid == None` preserves AOSP's `-1`
/// behavior, including the package-not-found case resetting every UID-level override.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AppOpsResetRequest<'a> {
    /// Incoming user after `ActivityManager.handleIncomingUser`, or `-1` for all users.
    pub requested_user_id: i32,
    /// Optional requested package name.
    pub requested_package_name: Option<&'a str>,
    /// PackageManager result for the requested package, or `None` for AOSP `INVALID_UID`.
    pub requested_uid: Option<u32>,
}

/// One reset change reported to StorageManager/AppOps internal consumers.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppOpsResetChange {
    /// Switch operation whose raw mode changed.
    pub code: u32,
    /// Full Android UID.
    pub uid: u32,
    /// Package receiving the synchronous notification.
    pub package_name: String,
    /// Raw mode before reset.
    pub previous_mode: i32,
    /// Mode reported by API-34 reset notifications (the op default, even for role grants).
    pub reported_mode: i32,
}

/// Package/Role/DevicePolicy/Storage facts used only by `resetAllModes`.
pub trait AppOpsResetEnvironment: Send + Sync {
    /// PackageManager package order for a full UID.
    fn packages_for_uid(&self, uid: u32) -> Result<Vec<String>, String>;
    /// Resolves one currently installed package for a user.
    fn package_uid(&self, user_id: u32, package_name: &str) -> Result<Option<u32>, String>;
    /// Whether a UID app-op permission is currently granted by role.
    fn is_uid_op_granted_by_role(&self, uid: u32, code: u32) -> Result<bool, String>;
    /// Whether a package app-op permission is currently granted by role.
    fn is_package_op_granted_by_role(
        &self,
        package_name: &str,
        uid: u32,
        code: u32,
    ) -> Result<bool, String>;
    /// Whether DevicePolicyManager owns reset for this operation.
    fn should_defer_reset_to_device_policy(&self, code: u32) -> Result<bool, String>;
    /// Performs the deferred DevicePolicyManager reset before AppOps state publication.
    fn defer_reset_to_device_policy(
        &self,
        code: u32,
        requested_package_name: Option<&str>,
        requested_user_id: i32,
    ) -> Result<(), String>;
    /// Synchronous post-publication `StorageManagerInternal.onAppOpsChanged` equivalent.
    fn notify_mode_changed_sync(&self, change: &AppOpsResetChange) -> Result<(), String>;
}

/// Observable reset result.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AppOpsResetResult {
    /// Whether at least one persisted raw mode changed.
    pub changed: bool,
    /// Number of deduplicated synchronous package change notifications.
    pub change_count: usize,
    /// Number of package operation resets delegated to DevicePolicyManager.
    pub deferred_count: usize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct AppOpsKnownPackageOps {
    pub(crate) uid: u32,
    pub(crate) package_name: String,
    pub(crate) codes: Vec<u32>,
}

pub(crate) struct AppOpsResetOutcome {
    pub(crate) result: AppOpsResetResult,
    pub(crate) package_notifications: Vec<(u32, u32, String, bool)>,
    changes: Vec<AppOpsResetChange>,
}

struct UidResetPlan {
    uid: u32,
    code: u32,
    previous_mode: i32,
    new_mode: i32,
    reported_mode: i32,
    package_names: Vec<String>,
}

enum PackageResetPlan {
    DevicePolicy {
        code: u32,
    },
    AppOps {
        code: u32,
        uid: u32,
        user_id: u32,
        package_name: String,
        new_mode: i32,
        default_mode: i32,
    },
}

/// Shared AppOps state/file authority without Handler scheduling policy.
#[derive(Clone)]
pub struct AppOpsModeAuthority {
    inner: Arc<AuthorityInner>,
}

impl AppOpsModeAuthority {
    /// Loads the AppOps `AtomicFile` authority and retains its API-34 catalog.
    pub fn load(files: AppOpsFiles, catalog: AppOpCatalog) -> Result<Self, AppOpsReadError> {
        let state = files.read(&catalog)?;
        Ok(Self::new(state, files, catalog))
    }

    /// Creates an authority from an already-loaded state.
    pub fn new(state: AppOpsState, files: AppOpsFiles, catalog: AppOpCatalog) -> Self {
        Self {
            inner: Arc::new(AuthorityInner {
                state: Mutex::new(state),
                catalog,
                files,
                persistence_lock: Mutex::new(()),
                diagnostics: Arc::new(Mutex::new(Vec::new())),
            }),
        }
    }

    /// Creates the AppOps mode-write adapter for the one process-shared AsyncTask pool.
    ///
    /// The returned adapter captures this authority, never an owner Handler, so due writes leave
    /// the ActivityManager thread before taking the file/state locks just as AOSP's
    /// `AsyncTask.doInBackground` does.
    pub fn async_task_write_submitter(
        &self,
        executor: Arc<AsyncTaskExecutor>,
    ) -> Arc<dyn AppOpsAsyncWriteSubmitter> {
        Arc::new(AppOpsModeAsyncTaskSubmitter {
            authority: self.clone(),
            executor,
        })
    }

    /// Returns an immutable snapshot of the current AppOps mode authority.
    pub fn snapshot(&self) -> AppOpsState {
        lock_unpoisoned(&self.inner.state).clone()
    }

    /// Returns raw UID override, package override, or operation default mode.
    pub fn raw_mode(
        &self,
        uid: u32,
        package_name: &str,
        code: u32,
    ) -> Result<i32, AppOpsStateError> {
        let switch_code = self.inner.catalog.switch_code(code)?;
        lock_unpoisoned(&self.inner.state).raw_mode(
            uid,
            package_name,
            switch_code,
            &self.inner.catalog,
        )
    }

    /// Snapshots under the AppOps state lock and atomically persists under the file lock.
    pub fn write_current_state(&self) -> io::Result<()> {
        let _file = lock_unpoisoned(&self.inner.persistence_lock);
        let snapshot = lock_unpoisoned(&self.inner.state).clone();
        self.inner.files.write(&snapshot)
    }

    /// Implements `reloadNonHistoricalState`: synchronously writes the current checking state,
    /// reads it through the normal recovery/parser path, then atomically replaces memory.
    pub fn write_and_reload_current_state(&self) -> Result<(), String> {
        let _file = lock_unpoisoned(&self.inner.persistence_lock);
        let snapshot = lock_unpoisoned(&self.inner.state).clone();
        self.inner
            .files
            .write(&snapshot)
            .map_err(|error| format!("AppOps state write before reload failed: {error}"))?;
        let restored = self
            .inner
            .files
            .read(&self.inner.catalog)
            .map_err(|error| format!("AppOps state reload failed: {error}"))?;
        *lock_unpoisoned(&self.inner.state) = restored;
        Ok(())
    }
}

/// AppOps mode owner that couples accepted mutations to the ActivityManager owner write queue.
#[derive(Clone)]
pub struct AppOpsModeOwner {
    authority: AppOpsModeAuthority,
    activity_manager_queue: AppOpsActivityManagerQueueHandle,
    mode_watchers: Option<Arc<AppOpsModeWatchers>>,
    transaction_gate: Arc<native_monitor_client::Monitor>,
    operation_owner_sink: Arc<Mutex<Option<Weak<dyn AppOpsOperationEventSink>>>>,
    diagnostics: Arc<Mutex<Vec<AppOpsOwnerDiagnostic>>>,
}

struct AppOpsModeAsyncTaskSubmitter {
    authority: AppOpsModeAuthority,
    executor: Arc<AsyncTaskExecutor>,
}

impl AppOpsAsyncWriteSubmitter for AppOpsModeAsyncTaskSubmitter {
    fn submit_appops_async_write(&self) -> Result<(), String> {
        let authority = self.authority.clone();
        self.executor
            .execute_async_task(move || {
                if let Err(error) = authority.write_current_state() {
                    lock_unpoisoned(&authority.inner.diagnostics).push(
                        AppOpsOwnerDiagnostic::PersistenceWriteFailed(error.to_string()),
                    );
                }
            })
            .map_err(|error| error.to_string())
    }
}

impl AppOpsModeOwner {
    /// Creates the mode owner around one authority and its AppOps ActivityManager-queue producer.
    pub fn new(
        authority: AppOpsModeAuthority,
        activity_manager_queue: AppOpsActivityManagerQueueHandle,
    ) -> Self {
        let diagnostics = Arc::clone(&authority.inner.diagnostics);
        Self {
            authority,
            activity_manager_queue,
            mode_watchers: None,
            transaction_gate: Arc::new(native_monitor_client::Monitor::new()),
            operation_owner_sink: Arc::new(Mutex::new(None)),
            diagnostics,
        }
    }

    /// Creates the complete mode owner with its ActivityManager owner watcher authority.
    pub fn new_with_mode_watchers(
        authority: AppOpsModeAuthority,
        activity_manager_queue: AppOpsActivityManagerQueueHandle,
        mode_watchers: Arc<AppOpsModeWatchers>,
    ) -> Self {
        let diagnostics = Arc::clone(&authority.inner.diagnostics);
        Self {
            authority,
            activity_manager_queue,
            mode_watchers: Some(mode_watchers),
            transaction_gate: Arc::new(native_monitor_client::Monitor::new()),
            operation_owner_sink: Arc::new(Mutex::new(None)),
            diagnostics,
        }
    }

    pub(super) fn bind_operation_owner_sink(
        &self,
        sink: Weak<dyn AppOpsOperationEventSink>,
    ) -> Result<(), &'static str> {
        let mut slot = lock_unpoisoned(&self.operation_owner_sink);
        if slot.as_ref().and_then(Weak::upgrade).is_some() {
            return Err("AppOps mode owner started-operation sink is already bound");
        }
        *slot = Some(sink);
        Ok(())
    }

    pub(crate) fn transaction_gate(&self) -> Arc<native_monitor_client::Monitor> {
        self.transaction_gate.clone()
    }

    pub(crate) fn mode_watchers(&self) -> Option<Arc<AppOpsModeWatchers>> {
        self.mode_watchers.clone()
    }

    /// Returns the shared state/file authority used by the asynchronous persistence consumer.
    pub fn authority(&self) -> AppOpsModeAuthority {
        self.authority.clone()
    }

    /// Returns an immutable current mode snapshot.
    pub fn snapshot(&self) -> AppOpsState {
        self.authority.snapshot()
    }

    /// Runs API-34 `AppOpsCheckingServiceImpl.systemReady()`'s persisted-mode upgrade before
    /// `AppOpsService.initializeUidStates()`.  Package, User, and Permission facts remain live
    /// owner queries; a missing projection rejects the upgrade before its one fast-write commit
    /// rather than inventing a boot inventory or permission-flag substitute.
    ///
    /// The transaction gate is held across the same synchronous owner-call window represented by
    /// Java's re-entrant AppOps service monitor.  The non-reentrant state mutex is deliberately
    /// acquired only after reverse-owner queries complete, so a failed external attachment cannot
    /// strand an AppOps state lock.  Same-thread AppOps re-entry remains serialized by the gate
    /// and the current state is cloned only at publication time.
    pub fn upgrade_checking_state(
        &self,
        management: &dyn AppOpsManagementEnvironment,
    ) -> Result<(), AppOpsOwnerError> {
        let old_version = self.authority.snapshot().version_at_boot();
        if old_version == NO_FILE_VERSION || old_version >= CURRENT_VERSION {
            return Ok(());
        }
        management
            .ensure_ready()
            .map_err(AppOpsOwnerError::Environment)?;

        let upgrade_run_any = old_version == NO_VERSION;
        let upgrade_exact_alarm = matches!(old_version, NO_VERSION | 1);
        let reset_full_screen_intent = matches!(old_version, NO_VERSION | 1 | 2 | 3);

        let _transaction = self.transaction_gate.enter();

        // `upgradeLocked` invokes each fall-through migration independently.  Preserve that
        // source-query order instead of sharing a user snapshot between them: User remains the
        // owner of the exact cached `getUserIds()` view at each API-34 call site.
        let exact_alarm_uids = if upgrade_exact_alarm {
            let permission_name = self
                .authority
                .inner
                .catalog
                .permission_for_code(OP_SCHEDULE_EXACT_ALARM)
                .ok_or_else(|| {
                    AppOpsOwnerError::Environment(
                        "API-34 OP_SCHEDULE_EXACT_ALARM has no AppOps permission mapping"
                            .to_owned(),
                    )
                })?;
            let packages = management
                .checking_upgrade_app_op_permission_packages(permission_name)
                .map_err(AppOpsOwnerError::Environment)?;
            let user_ids = management
                .checking_upgrade_user_ids()
                .map_err(AppOpsOwnerError::Environment)?;
            let mut uids = Vec::new();
            for package_name in packages {
                for user_id in &user_ids {
                    // Package's `INVALID_UID` is a real no-package result.  Native state cannot
                    // represent the Java negative sentinel, so it is skipped rather than being
                    // turned into a fabricated UID entry.
                    if let Some(uid) = management
                        .package_uid(*user_id, &package_name)
                        .map_err(AppOpsOwnerError::Environment)?
                    {
                        uids.push(uid);
                    }
                }
            }
            uids
        } else {
            Vec::new()
        };

        let full_screen_intent_uids = if reset_full_screen_intent {
            let permission_name = self
                .authority
                .inner
                .catalog
                .permission_for_code(OP_USE_FULL_SCREEN_INTENT)
                .ok_or_else(|| {
                    AppOpsOwnerError::Environment(
                        "API-34 OP_USE_FULL_SCREEN_INTENT has no AppOps permission mapping"
                            .to_owned(),
                    )
                })?;
            let packages = management
                .checking_upgrade_app_op_permission_packages(permission_name)
                .map_err(AppOpsOwnerError::Environment)?;
            let user_ids = management
                .checking_upgrade_user_ids()
                .map_err(AppOpsOwnerError::Environment)?;
            let mut uids = Vec::new();
            for package_name in packages {
                for user_id in &user_ids {
                    let Some(uid) = management
                        .package_uid(*user_id, &package_name)
                        .map_err(AppOpsOwnerError::Environment)?
                    else {
                        continue;
                    };
                    let flags = management
                        .checking_upgrade_permission_flags(permission_name, &package_name, *user_id)
                        .map_err(AppOpsOwnerError::Environment)?;
                    if flags & FLAG_PERMISSION_USER_SET == 0 {
                        uids.push(uid);
                    }
                }
            }
            uids
        } else {
            Vec::new()
        };

        let mut state = lock_unpoisoned(&self.authority.inner.state);
        let mut next = state.clone();

        if upgrade_run_any {
            // Only persisted non-default source entries exist in `AppOpsState`, matching the
            // SparseIntArray invariant in AppOpsCheckingServiceImpl.
            let uid_copies = next
                .uid_modes()
                .iter()
                .filter_map(|(uid, modes)| {
                    modes
                        .get(&OP_RUN_IN_BACKGROUND)
                        .copied()
                        .map(|mode| (*uid, mode))
                })
                .collect::<Vec<_>>();
            for (uid, mode) in uid_copies {
                next.set_uid_mode(
                    uid,
                    OP_RUN_ANY_IN_BACKGROUND,
                    mode,
                    &self.authority.inner.catalog,
                )
                .map_err(AppOpsOwnerError::State)?;
            }

            let package_copies = next
                .user_package_modes()
                .iter()
                .flat_map(|(user_id, packages)| {
                    packages.iter().filter_map(|(package_name, modes)| {
                        modes
                            .get(&OP_RUN_IN_BACKGROUND)
                            .copied()
                            .map(|mode| (*user_id, package_name.clone(), mode))
                    })
                })
                .collect::<Vec<_>>();
            for (user_id, package_name, mode) in package_copies {
                next.set_package_mode(
                    user_id,
                    &package_name,
                    OP_RUN_ANY_IN_BACKGROUND,
                    mode,
                    &self.authority.inner.catalog,
                )
                .map_err(AppOpsOwnerError::State)?;
            }
        }

        if upgrade_exact_alarm {
            let default_mode = self
                .authority
                .inner
                .catalog
                .default_mode(OP_SCHEDULE_EXACT_ALARM)
                .map_err(AppOpsOwnerError::State)?;
            for uid in exact_alarm_uids {
                let old_mode = next
                    .uid_modes()
                    .get(&uid)
                    .and_then(|modes| modes.get(&OP_SCHEDULE_EXACT_ALARM))
                    .copied()
                    .unwrap_or(default_mode);
                if old_mode == default_mode {
                    next.set_uid_mode(
                        uid,
                        OP_SCHEDULE_EXACT_ALARM,
                        MODE_ALLOWED,
                        &self.authority.inner.catalog,
                    )
                    .map_err(AppOpsOwnerError::State)?;
                }
            }
        }

        if reset_full_screen_intent {
            let default_mode = self
                .authority
                .inner
                .catalog
                .default_mode(OP_USE_FULL_SCREEN_INTENT)
                .map_err(AppOpsOwnerError::State)?;
            for uid in full_screen_intent_uids {
                next.set_uid_mode(
                    uid,
                    OP_USE_FULL_SCREEN_INTENT,
                    default_mode,
                    &self.authority.inner.catalog,
                )
                .map_err(AppOpsOwnerError::State)?;
            }
        }

        // AppOpsCheckingServiceImpl calls `scheduleFastWriteLocked()` for every legacy document,
        // even if no migration changed an entry.  Accept the real AMS-Handler write before
        // publishing the cloned checking state; no mode watcher, operation, or Storage callback
        // belongs to this checking-service-only migration.
        self.activity_manager_queue
            .schedule_fast_write()
            .map_err(AppOpsOwnerError::Queue)?;
        *state = next;
        Ok(())
    }

    /// Returns raw UID override, package override, or operation default mode.
    pub fn raw_mode(
        &self,
        uid: u32,
        package_name: &str,
        code: u32,
    ) -> Result<i32, AppOpsOwnerError> {
        self.authority
            .raw_mode(uid, package_name, code)
            .map_err(AppOpsOwnerError::State)
    }

    /// Returns the API-34 default for a requested operation without consulting mutable state.
    pub fn default_mode(&self, code: u32) -> Result<i32, AppOpsOwnerError> {
        self.authority
            .inner
            .catalog
            .default_mode(code)
            .map_err(AppOpsOwnerError::State)
    }

    /// Whether reading this API-34 operation requires `MANAGE_APPOPS`.
    pub fn operation_restricts_read(&self, code: u32) -> Result<bool, AppOpsOwnerError> {
        self.authority
            .inner
            .catalog
            .restricts_read(code)
            .map_err(AppOpsOwnerError::State)
    }

    /// Resolves AppOpsManager.opToPermission without asking Permission to duplicate op metadata.
    pub fn permission_name_for_code(&self, code: u32) -> Option<&'static str> {
        self.authority.inner.catalog.permission_for_code(code)
    }

    /// Resolves one API-34 public app-op string to its numeric owner code.
    pub fn code_for_name(&self, op_name: &str) -> Option<u32> {
        self.authority.inner.catalog.code_for_name(op_name)
    }

    /// Returns the canonical API-34 public name for one operation code.
    pub fn public_name(&self, code: u32) -> Result<&'static str, AppOpsOwnerError> {
        self.authority
            .inner
            .catalog
            .public_name(code)
            .map_err(AppOpsOwnerError::State)
    }

    /// Resolves a requested operation to the API-34 controlling switch operation.
    pub fn switch_code(&self, code: u32) -> Result<u32, AppOpsOwnerError> {
        self.authority
            .inner
            .catalog
            .switch_code(code)
            .map_err(AppOpsOwnerError::State)
    }

    /// Whether AppOpsManager requires unconditional runtime-note collection for this operation.
    pub fn force_collect_notes(&self, code: u32) -> Result<bool, AppOpsOwnerError> {
        self.authority
            .inner
            .catalog
            .force_collect_notes(code)
            .map_err(AppOpsOwnerError::State)
    }

    /// Evaluates a verified, unrestricted package check through switch-mode precedence and the
    /// API-34 UID foreground tracker. Package ownership, suspension, and user/global restrictions
    /// remain the Binder service's preceding checks.
    pub fn evaluated_mode_unrestricted(
        &self,
        uid: u32,
        package_name: &str,
        code: u32,
        uid_state_tracker: &AppOpsUidStateTracker,
    ) -> Result<i32, AppOpsOwnerError> {
        let switch_code = self
            .authority
            .inner
            .catalog
            .switch_code(code)
            .map_err(AppOpsOwnerError::State)?;
        let raw_mode = lock_unpoisoned(&self.authority.inner.state)
            .raw_mode(
                uid,
                package_name,
                switch_code,
                &self.authority.inner.catalog,
            )
            .map_err(AppOpsOwnerError::State)?;
        Ok(uid_state_tracker.eval_mode(uid, switch_code, raw_mode))
    }

    pub(crate) fn operation_mode_decision_ungated(
        &self,
        uid: u32,
        package_name: &str,
        code: u32,
    ) -> Result<AppOpsOperationModeDecision, AppOpsOwnerError> {
        i32::try_from(uid)
            .map_err(|_| AppOpsOwnerError::State(AppOpsStateError::InvalidUid(uid)))?;
        let switch_code = self
            .authority
            .inner
            .catalog
            .switch_code(code)
            .map_err(AppOpsOwnerError::State)?;
        let default_mode = self
            .authority
            .inner
            .catalog
            .default_mode(switch_code)
            .map_err(AppOpsOwnerError::State)?;
        let state = lock_unpoisoned(&self.authority.inner.state);
        if let Some(mode) = state
            .uid_modes()
            .get(&uid)
            .and_then(|modes| modes.get(&switch_code))
            .copied()
        {
            return Ok(AppOpsOperationModeDecision {
                switch_code,
                raw_mode: mode,
                uid_override: true,
            });
        }
        let user_id = uid / crate::native_appops_state::PER_USER_RANGE;
        let raw_mode = state
            .user_package_modes()
            .get(&user_id)
            .and_then(|packages| packages.get(package_name))
            .and_then(|modes| modes.get(&switch_code))
            .copied()
            .unwrap_or(default_mode);
        Ok(AppOpsOperationModeDecision {
            switch_code,
            raw_mode,
            uid_override: false,
        })
    }

    pub(crate) fn package_mode_for_operation_ungated(
        &self,
        uid: u32,
        package_name: &str,
        code: u32,
    ) -> Result<i32, AppOpsOwnerError> {
        i32::try_from(uid)
            .map_err(|_| AppOpsOwnerError::State(AppOpsStateError::InvalidUid(uid)))?;
        let switch_code = self
            .authority
            .inner
            .catalog
            .switch_code(code)
            .map_err(AppOpsOwnerError::State)?;
        let default_mode = self
            .authority
            .inner
            .catalog
            .default_mode(switch_code)
            .map_err(AppOpsOwnerError::State)?;
        Ok(lock_unpoisoned(&self.authority.inner.state)
            .user_package_modes()
            .get(&(uid / crate::native_appops_state::PER_USER_RANGE))
            .and_then(|packages| packages.get(package_name))
            .and_then(|modes| modes.get(&switch_code))
            .copied()
            .unwrap_or(default_mode))
    }

    pub(crate) fn package_mode_and_default_for_operation_ungated(
        &self,
        uid: u32,
        package_name: &str,
        code: u32,
    ) -> Result<(i32, i32), AppOpsOwnerError> {
        i32::try_from(uid)
            .map_err(|_| AppOpsOwnerError::State(AppOpsStateError::InvalidUid(uid)))?;
        let switch_code = self
            .authority
            .inner
            .catalog
            .switch_code(code)
            .map_err(AppOpsOwnerError::State)?;
        let default_mode = self
            .authority
            .inner
            .catalog
            .default_mode(switch_code)
            .map_err(AppOpsOwnerError::State)?;
        let mode = lock_unpoisoned(&self.authority.inner.state)
            .user_package_modes()
            .get(&(uid / crate::native_appops_state::PER_USER_RANGE))
            .and_then(|packages| packages.get(package_name))
            .and_then(|modes| modes.get(&switch_code))
            .copied()
            .unwrap_or(default_mode);
        Ok((mode, default_mode))
    }

    /// Implements Android 14 `checkOperationUnchecked` after the Binder service has verified the
    /// UID/package pair and attribution identity. Suspend and user/global restrictions run on the
    /// requested op before switch-mode precedence and optional UID foreground evaluation.
    pub fn check_mode_after_package_verification(
        &self,
        request: AppOpsVerifiedCheck<'_>,
        restrictions: &AppOpsRestrictionAuthority,
        uid_state_tracker: &AppOpsUidStateTracker,
    ) -> Result<i32, AppOpsOwnerError> {
        let _transaction = self.transaction_gate.enter();
        self.authority
            .inner
            .catalog
            .public_name(request.code)
            .map_err(AppOpsOwnerError::State)?;
        if is_restricted_due_to_suspend(request.code, request.package_suspended) {
            return Ok(crate::native_appops_state::MODE_IGNORED);
        }
        if restrictions
            .is_restricted_ungated(
                request.uid,
                request.code,
                request.package_name,
                request.attribution_tag,
                request.app_bypass,
                true,
            )
            .map_err(AppOpsOwnerError::Restriction)?
        {
            return Ok(crate::native_appops_state::MODE_IGNORED);
        }
        let switch_code = self
            .authority
            .inner
            .catalog
            .switch_code(request.code)
            .map_err(AppOpsOwnerError::State)?;
        let mode = lock_unpoisoned(&self.authority.inner.state)
            .raw_mode(
                request.uid,
                request.package_name,
                switch_code,
                &self.authority.inner.catalog,
            )
            .map_err(AppOpsOwnerError::State)?;
        if request.raw {
            Ok(mode)
        } else {
            Ok(uid_state_tracker.eval_mode(request.uid, switch_code, mode))
        }
    }

    /// Implements `checkAudioOperationImpl` after Binder UID/package/op verification: camera/Zen
    /// restrictions take precedence, then the ordinary AppOps check performs suspend, user/global
    /// restriction, switch-mode, and foreground evaluation.
    pub fn check_audio_mode_after_package_verification(
        &self,
        request: AppOpsVerifiedCheck<'_>,
        usage: i32,
        audio_restrictions: &AppOpsAudioRestrictions,
        restrictions: &AppOpsRestrictionAuthority,
        uid_state_tracker: &AppOpsUidStateTracker,
    ) -> Result<i32, AppOpsOwnerError> {
        let audio_mode = audio_restrictions.check_audio_restriction(
            request.code,
            usage,
            request.uid,
            request.package_name,
        );
        if audio_mode != crate::native_appops_state::MODE_ALLOWED {
            return Ok(audio_mode);
        }
        self.check_mode_after_package_verification(request, restrictions, uid_state_tracker)
    }

    /// Applies one UID mode after the normal delayed write is accepted.
    pub fn set_uid_mode(&self, uid: u32, code: u32, mode: i32) -> Result<bool, AppOpsOwnerError> {
        self.set_uid_mode_with_previous(uid, code, mode)
            .map(|previous| previous.is_some())
    }

    /// Applies one UID mode and atomically returns Android's legacy StorageManager previous mode.
    pub fn set_uid_mode_with_previous(
        &self,
        uid: u32,
        code: u32,
        mode: i32,
    ) -> Result<Option<i32>, AppOpsOwnerError> {
        self.set_uid_mode_internal(uid, code, mode, None)
    }

    /// Applies a trusted `AppOpsManagerInternal.setUidModeFromPermissionPolicy` mutation.
    /// PermissionPolicy's own mode callback is omitted from asynchronous watcher delivery, while
    /// every other AppOps watcher, started-operation update, and durable checking-state effect
    /// remains on the normal AppOps path.  Permission's REVOKED_COMPAT projection intentionally
    /// does not run for this API-34 internal entry point.
    pub(crate) fn set_uid_mode_from_permission_policy(
        &self,
        uid: u32,
        code: u32,
        mode: i32,
        watcher_to_ignore: Option<u64>,
    ) -> Result<Option<i32>, AppOpsOwnerError> {
        self.set_uid_mode_internal(uid, code, mode, watcher_to_ignore)
    }

    fn set_uid_mode_internal(
        &self,
        uid: u32,
        code: u32,
        mode: i32,
        watcher_to_ignore: Option<u64>,
    ) -> Result<Option<i32>, AppOpsOwnerError> {
        let transaction = self.transaction_gate.enter();
        let code = self
            .authority
            .inner
            .catalog
            .switch_code(code)
            .map_err(AppOpsOwnerError::State)?;
        let mut state = lock_unpoisoned(&self.authority.inner.state);
        let previous_mode = state
            .uid_modes()
            .get(&uid)
            .and_then(|modes| modes.get(&code))
            .copied()
            // Deliberate AppOpsService legacy behavior, not opToDefaultMode(code).
            .unwrap_or(crate::native_appops_state::MODE_DEFAULT);
        let mut next = state.clone();
        let changed = next
            .set_uid_mode(uid, code, mode, &self.authority.inner.catalog)
            .map_err(AppOpsOwnerError::State)?;
        if changed {
            self.activity_manager_queue
                .schedule_write()
                .map_err(AppOpsOwnerError::Queue)?;
            *state = next;
        }
        if changed {
            drop(state);
            self.publish_uid_mode_operation(uid);
            self.update_started_operation_mode(code, mode, uid);
            drop(transaction);
            if let Some(watchers) = &self.mode_watchers {
                self.record_watcher_result(watchers.notify_uid_mode_changed(
                    code,
                    uid,
                    false,
                    watcher_to_ignore,
                ));
            }
        } else {
            drop(state);
            drop(transaction);
        }
        Ok(changed.then_some(previous_mode))
    }

    /// Applies one package mode after AppOpsCheckingService's normal delayed write is accepted.
    pub fn set_package_mode(
        &self,
        user_id: u32,
        package_name: &str,
        code: u32,
        mode: i32,
    ) -> Result<bool, AppOpsOwnerError> {
        self.set_package_mode_internal(user_id, package_name, code, mode, None, None)
            .map(|previous| previous.is_some())
    }

    /// Applies one package mode for a verified full UID and posts op/package watcher callbacks.
    pub fn set_package_mode_for_uid(
        &self,
        uid: u32,
        package_name: &str,
        code: u32,
        mode: i32,
    ) -> Result<bool, AppOpsOwnerError> {
        self.set_package_mode_for_uid_with_previous(uid, package_name, code, mode)
            .map(|previous| previous.is_some())
    }

    /// Applies one verified package mode and atomically returns its previous effective package
    /// mode when changed. UID-level overrides intentionally do not affect this value.
    pub fn set_package_mode_for_uid_with_previous(
        &self,
        uid: u32,
        package_name: &str,
        code: u32,
        mode: i32,
    ) -> Result<Option<i32>, AppOpsOwnerError> {
        i32::try_from(uid)
            .map_err(|_| AppOpsOwnerError::State(AppOpsStateError::InvalidUid(uid)))?;
        self.set_package_mode_internal(
            uid / crate::native_appops_state::PER_USER_RANGE,
            package_name,
            code,
            mode,
            Some(uid),
            None,
        )
    }

    /// Applies a trusted `AppOpsManagerInternal.setModeFromPermissionPolicy` mutation without
    /// the ordinary Permission REVOKED_COMPAT side effect and without feeding its registered
    /// PermissionPolicy callback back into the policy service.
    pub(crate) fn set_package_mode_from_permission_policy(
        &self,
        uid: u32,
        package_name: &str,
        code: u32,
        mode: i32,
        watcher_to_ignore: Option<u64>,
    ) -> Result<Option<i32>, AppOpsOwnerError> {
        i32::try_from(uid)
            .map_err(|_| AppOpsOwnerError::State(AppOpsStateError::InvalidUid(uid)))?;
        self.set_package_mode_internal(
            uid / crate::native_appops_state::PER_USER_RANGE,
            package_name,
            code,
            mode,
            Some(uid),
            watcher_to_ignore,
        )
    }

    fn set_package_mode_internal(
        &self,
        user_id: u32,
        package_name: &str,
        code: u32,
        mode: i32,
        notify_uid: Option<u32>,
        watcher_to_ignore: Option<u64>,
    ) -> Result<Option<i32>, AppOpsOwnerError> {
        let transaction = self.transaction_gate.enter();
        let code = self
            .authority
            .inner
            .catalog
            .switch_code(code)
            .map_err(AppOpsOwnerError::State)?;
        let mut state = lock_unpoisoned(&self.authority.inner.state);
        let default_mode = self
            .authority
            .inner
            .catalog
            .default_mode(code)
            .map_err(AppOpsOwnerError::State)?;
        let previous_mode = state
            .user_package_modes()
            .get(&user_id)
            .and_then(|packages| packages.get(package_name))
            .and_then(|modes| modes.get(&code))
            .copied()
            .unwrap_or(default_mode);
        let mut next = state.clone();
        let changed = next
            .set_package_mode(
                user_id,
                package_name,
                code,
                mode,
                &self.authority.inner.catalog,
            )
            .map_err(AppOpsOwnerError::State)?;
        if changed {
            // AppOpsCheckingServiceImpl owns appops.xml and keeps its normal 30-minute write.
            // AppOpsService separately accelerates appops_accesses.xml through the operation
            // sink after publication; the two callbacks must never replace each other.
            self.activity_manager_queue
                .schedule_write()
                .map_err(AppOpsOwnerError::Queue)?;
            *state = next;
        }
        drop(state);
        if let Some(uid) = notify_uid {
            // AppOpsService always performs getOpLocked(..., edit=true), even when the requested
            // mode equals the existing mode. That edit owns the empty runtime Op container and
            // the independent appops_accesses.xml scheduling decision.
            self.publish_package_mode_operation(
                code,
                uid,
                package_name,
                changed,
                mode == self
                    .authority
                    .inner
                    .catalog
                    .default_mode(code)
                    .unwrap_or(crate::native_appops_state::MODE_DEFAULT),
            );
            if changed {
                self.update_started_operation_mode(code, mode, uid);
            }
        }
        if changed {
            drop(transaction);
            if let (Some(watchers), Some(uid)) = (&self.mode_watchers, notify_uid) {
                self.record_watcher_result(watchers.notify_package_mode_changed(
                    code,
                    uid,
                    package_name,
                    watcher_to_ignore,
                ));
            }
        } else {
            drop(transaction);
        }
        Ok(changed.then_some(previous_mode))
    }

    /// Applies a complete optimistic PermissionController UID-mode batch atomically.
    pub fn apply_uid_mode_batch(
        &self,
        uid: u32,
        package_name: &str,
        mutations: &[UidModeMutation],
    ) -> Result<bool, AppOpsOwnerError> {
        let transaction = self.transaction_gate.enter();
        let mut state = lock_unpoisoned(&self.authority.inner.state);
        let mut next = state.clone();
        let changed = next
            .apply_uid_mode_batch(uid, package_name, mutations, &self.authority.inner.catalog)
            .map_err(AppOpsOwnerError::Mutation)?;
        let changed_codes = if changed {
            mutations
                .iter()
                .filter_map(|mutation| {
                    self.authority
                        .inner
                        .catalog
                        .permission_op_code(&mutation.op_name)
                })
                .filter_map(|code| self.authority.inner.catalog.switch_code(code).ok())
                .filter_map(|code| {
                    let default_mode = self
                        .authority
                        .inner
                        .catalog
                        .default_mode(code)
                        .unwrap_or(crate::native_appops_state::MODE_DEFAULT);
                    let old_mode = state
                        .uid_modes()
                        .get(&uid)
                        .and_then(|modes| modes.get(&code))
                        .copied()
                        .unwrap_or(default_mode);
                    let new_mode = next
                        .uid_modes()
                        .get(&uid)
                        .and_then(|modes| modes.get(&code))
                        .copied()
                        .unwrap_or(default_mode);
                    (old_mode != new_mode).then_some((code, new_mode))
                })
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        if changed {
            self.activity_manager_queue
                .schedule_write()
                .map_err(AppOpsOwnerError::Queue)?;
            *state = next;
        }
        drop(state);
        if changed {
            self.publish_uid_mode_operation(uid);
        }
        for (code, mode) in &changed_codes {
            self.update_started_operation_mode(*code, *mode, uid);
        }
        drop(transaction);
        if let Some(watchers) = &self.mode_watchers {
            for (code, _) in &changed_codes {
                self.record_watcher_result(
                    watchers.notify_uid_mode_changed(*code, uid, false, None),
                );
            }
        }
        Ok(changed)
    }

    /// Applies one fully validated runtime-permission restore batch through the same AppOps
    /// delayed-write, publication, started-operation, and watcher path as other UID mode changes.
    /// Permission grants and flags deliberately remain outside this owner.
    pub fn apply_runtime_permission_backup_uid_mode_batch<F>(
        &self,
        uid: u32,
        package_name: &str,
        mutations: &[UidModeMutation],
        management: &dyn AppOpsManagementEnvironment,
        revalidate_package: F,
    ) -> Result<bool, AppOpsOwnerError>
    where
        F: FnOnce() -> Result<(), String>,
    {
        management
            .ensure_ready()
            .map_err(AppOpsOwnerError::Environment)?;

        let transaction = self.transaction_gate.enter();
        let mut state = lock_unpoisoned(&self.authority.inner.state);
        let mut planned = state.clone();
        let changed = planned
            .apply_uid_mode_batch(uid, package_name, mutations, &self.authority.inner.catalog)
            .map_err(AppOpsOwnerError::Mutation)?;
        if !changed {
            drop(state);
            drop(transaction);
            return Ok(false);
        }

        // This legacy optimistic Permission batch still schedules before reverse-owner calls;
        // its full original mutation/callback order remains to be migrated. Scheduling is not
        // a commit gate: the original write scheduler ignores Handler.postDelayed returning false.
        self.activity_manager_queue
            .schedule_write()
            .map_err(AppOpsOwnerError::Queue)?;

        let mut seen = BTreeSet::new();
        let mut canonical = Vec::new();
        for mutation in mutations {
            let requested_code = self
                .authority
                .inner
                .catalog
                .permission_op_code(&mutation.op_name)
                .ok_or_else(|| {
                    AppOpsOwnerError::Mutation(AppOpsMutationError::UnknownPermissionOp(
                        mutation.op_name.clone(),
                    ))
                })?;
            let code = self
                .authority
                .inner
                .catalog
                .switch_code(requested_code)
                .map_err(AppOpsOwnerError::State)?;
            if seen.insert(code) {
                canonical.push((code, mutation.mode));
            }
        }
        drop(state);
        drop(transaction);

        // AppOpsService.updatePermissionRevokedCompat runs under the original setUidMode caller
        // identity and clears identity only around each Permission flag write. The injected
        // management projection preserves those scopes and Package's first-package/shared-UID
        // selection. Do this once per controlling switch; agreeing permission aliases are the
        // second no-op setUidMode call in Java and cannot change the resulting flag projection.
        for (code, mode) in &canonical {
            management
                .update_permission_revoked_compat(uid, *code, *mode)
                .map_err(AppOpsOwnerError::Environment)?;
        }
        revalidate_package().map_err(AppOpsOwnerError::Environment)?;

        // No AppOps transaction/state lock crosses the reverse owner call. Re-enter the owner and
        // first revalidate the live Package/User identity, then re-apply every stale precondition
        // to live AppOps state before publication. A concurrent package removal or reentrant
        // AppOps mutation is never overwritten by the earlier clone. The already accepted delayed
        // write remains valid for this commit and no second Handler message is created.
        let transaction = self.transaction_gate.enter();
        state = lock_unpoisoned(&self.authority.inner.state);
        let mut next = state.clone();
        let changed = next
            .apply_uid_mode_batch(uid, package_name, mutations, &self.authority.inner.catalog)
            .map_err(AppOpsOwnerError::Mutation)?;
        if !changed {
            drop(state);
            drop(transaction);
            return Ok(false);
        }
        let changes = canonical
            .iter()
            .filter_map(|(code, mode)| {
                let old_mode = state
                    .uid_modes()
                    .get(&uid)
                    .and_then(|modes| modes.get(code))
                    .copied()
                    // Deliberate AppOpsService legacy value used by notifyOpChangedSync.
                    .unwrap_or(crate::native_appops_state::MODE_DEFAULT);
                let new_mode = next
                    .uid_modes()
                    .get(&uid)
                    .and_then(|modes| modes.get(code))
                    .copied()
                    .unwrap_or_else(|| {
                        self.authority
                            .inner
                            .catalog
                            .default_mode(*code)
                            .unwrap_or(crate::native_appops_state::MODE_DEFAULT)
                    });
                (old_mode != new_mode).then_some((*code, *mode, old_mode))
            })
            .collect::<Vec<_>>();
        *state = next;
        drop(state);

        self.publish_uid_mode_operation(uid);
        for (code, mode, _) in &changes {
            self.update_started_operation_mode(*code, *mode, uid);
        }
        drop(transaction);
        if let Some(watchers) = &self.mode_watchers {
            for (code, _, _) in &changes {
                self.record_watcher_result(
                    watchers.notify_uid_mode_changed(*code, uid, false, None),
                );
            }
        }
        for (code, mode, previous_mode) in changes {
            if let Err(error) = management.notify_mode_changed(code, uid, None, mode, previous_mode)
            {
                // This callback follows AppOps publication in API 34 and therefore cannot be a
                // transactional failure or a retry signal: a retry would fail the stale-mode
                // precondition and strand PermissionController's staged record. Retain the host
                // attachment failure for diagnostics while keeping the authoritative commit.
                lock_unpoisoned(&self.diagnostics)
                    .push(AppOpsOwnerDiagnostic::ManagementNotificationFailed(error));
            }
        }
        Ok(true)
    }

    /// Removes UID modes, then schedules the original 10-second fast write.
    pub fn remove_uid(&self, uid: u32) -> Result<bool, AppOpsOwnerError> {
        let _transaction = self.transaction_gate.enter();
        self.remove_uid_state_ungated(uid, &[], false)
    }

    /// Removes package modes, then schedules the original 10-second fast write.
    pub fn remove_package(
        &self,
        user_id: u32,
        package_name: &str,
    ) -> Result<bool, AppOpsOwnerError> {
        let _transaction = self.transaction_gate.enter();
        self.remove_package_state_ungated(user_id, package_name, false)
    }

    pub(crate) fn remove_package_state_ungated(
        &self,
        user_id: u32,
        package_name: &str,
        recent_access_changed: bool,
    ) -> Result<bool, AppOpsOwnerError> {
        let mut state = lock_unpoisoned(&self.authority.inner.state);
        let exists = state
            .user_package_modes()
            .get(&user_id)
            .map_or(false, |packages| packages.contains_key(package_name));
        if exists {
            state.remove_package(user_id, package_name);
        }
        drop(state);
        self.activity_manager_queue
            .schedule_removal_writes(exists, recent_access_changed)
            .map_err(AppOpsOwnerError::Queue)?;
        Ok(exists)
    }

    pub(crate) fn remove_uid_state_ungated(
        &self,
        uid: u32,
        package_names: &[String],
        recent_access_changed: bool,
    ) -> Result<bool, AppOpsOwnerError> {
        let user_id = uid / crate::native_appops_state::PER_USER_RANGE;
        let uid_mode_exists = {
            let mut state = lock_unpoisoned(&self.authority.inner.state);
            let exists = state.uid_modes().contains_key(&uid);
            if exists { state.remove_uid(uid); }
            exists
        };
        // UidState.clear calls removeUid first, then removePackage for each original key.
        // Preserve each write scheduling point and its committed prefix on failure.
        self.activity_manager_queue.schedule_removal_writes(uid_mode_exists, false)
            .map_err(AppOpsOwnerError::Queue)?;
        let mut mode_changed = uid_mode_exists;
        for package_name in package_names {
            mode_changed |= self.remove_package_state_ungated(user_id, package_name, false)?;
        }
        self.activity_manager_queue
            .schedule_removal_writes(false, recent_access_changed)
            .map_err(AppOpsOwnerError::Queue)?;
        Ok(mode_changed)
    }

    pub(crate) fn remove_user_state_ungated(
        &self,
        user_id: u32,
        recent_access_changed: bool,
    ) -> Result<bool, AppOpsOwnerError> {
        let mut state = lock_unpoisoned(&self.authority.inner.state);
        let mode_changed = state
            .uid_modes()
            .keys()
            .any(|uid| *uid / crate::native_appops_state::PER_USER_RANGE == user_id)
            || state.user_package_modes().contains_key(&user_id);
        if mode_changed {
            state.remove_user(user_id);
        }
        self.activity_manager_queue
            .schedule_removal_writes(mode_changed, recent_access_changed)
            .map_err(AppOpsOwnerError::Queue)?;
        Ok(mode_changed)
    }

    /// Writes current state synchronously, used only for AppOps shutdown flush.
    pub fn write_current_state(&self) -> io::Result<()> {
        self.authority.write_current_state()
    }

    /// Synchronously round-trips the non-historical mode authority for the MANAGE_APPOPS TestApi.
    pub fn reload_non_historical_state(&self) -> Result<(), String> {
        self.authority.write_and_reload_current_state()
    }

    pub(crate) fn reset_all_modes_ungated<E>(
        &self,
        request: AppOpsResetRequest<'_>,
        known_package_ops: &[AppOpsKnownPackageOps],
        environment: &E,
    ) -> Result<AppOpsResetOutcome, AppOpsOwnerError>
    where
        E: AppOpsResetEnvironment + ?Sized,
    {
        // Java holds one reentrant AppOpsService monitor here. Rust's narrow state mutex must not
        // cross a Package, Permission, DevicePolicy, or Storage owner call: DevicePolicy resets
        // INTERACT_ACROSS_PROFILES by synchronously re-entering AppOps.setUidMode on this thread.
        // Keep a read snapshot only for stable API-34 reverse traversal and mutate live fields
        // individually below, so a recursive mutation is never overwritten by a staged clone.
        let snapshot = self.authority.snapshot();
        let mut uid_plans = Vec::new();
        let mut package_plans = Vec::new();
        let mut predicted_mode_change = false;
        let mut predicted_package_runtime_change = false;

        for (uid, modes) in snapshot.uid_modes().iter().rev() {
            if request
                .requested_uid
                .map_or(false, |requested| requested != *uid)
            {
                continue;
            }
            for (&code, &previous_mode) in modes.iter().rev() {
                if !self
                    .authority
                    .inner
                    .catalog
                    .allows_reset(code)
                    .map_err(AppOpsOwnerError::State)?
                {
                    continue;
                }
                let new_mode = if environment
                    .is_uid_op_granted_by_role(*uid, code)
                    .map_err(AppOpsOwnerError::Environment)?
                {
                    crate::native_appops_state::MODE_ALLOWED
                } else {
                    self.authority
                        .inner
                        .catalog
                        .default_mode(code)
                        .map_err(AppOpsOwnerError::State)?
                };
                let reported_mode = self
                    .authority
                    .inner
                    .catalog
                    .default_mode(code)
                    .map_err(AppOpsOwnerError::State)?;
                let package_names = environment
                    .packages_for_uid(*uid)
                    .map_err(AppOpsOwnerError::Environment)?;
                predicted_mode_change |= previous_mode != new_mode;
                uid_plans.push(UidResetPlan {
                    uid: *uid,
                    code,
                    previous_mode,
                    new_mode,
                    reported_mode,
                    package_names,
                });
            }
        }

        let mut containers = known_package_ops.to_vec();
        for (user_id, packages) in snapshot.user_package_modes() {
            for (package_name, modes) in packages {
                let Some(uid) = environment
                    .package_uid(*user_id, package_name)
                    .map_err(AppOpsOwnerError::Environment)?
                else {
                    continue;
                };
                if let Some(container) = containers.iter_mut().find(|container| {
                    container.uid == uid && container.package_name == *package_name
                }) {
                    for code in modes.keys() {
                        if !container.codes.contains(code) {
                            container.codes.push(*code);
                        }
                    }
                } else {
                    containers.push(AppOpsKnownPackageOps {
                        uid,
                        package_name: package_name.clone(),
                        codes: modes.keys().copied().collect(),
                    });
                }
            }
        }
        let mut uids = containers
            .iter()
            .map(|container| container.uid)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        uids.sort_unstable_by(|left, right| right.cmp(left));
        for uid in uids {
            let user_id = uid / crate::native_appops_state::PER_USER_RANGE;
            if request.requested_user_id >= 0 && request.requested_user_id as u32 != user_id {
                continue;
            }
            for container in containers.iter().filter(|container| container.uid == uid) {
                if request.requested_package_name.map_or(false, |requested| {
                    requested != container.package_name.as_str()
                }) {
                    continue;
                }
                let mut codes = container.codes.clone();
                codes.sort_unstable_by(|left, right| right.cmp(left));
                codes.dedup();
                for code in codes {
                    if environment
                        .should_defer_reset_to_device_policy(code)
                        .map_err(AppOpsOwnerError::Environment)?
                    {
                        package_plans.push(PackageResetPlan::DevicePolicy { code });
                        continue;
                    }
                    if !self
                        .authority
                        .inner
                        .catalog
                        .allows_reset(code)
                        .map_err(AppOpsOwnerError::State)?
                    {
                        continue;
                    }
                    let default_mode = self
                        .authority
                        .inner
                        .catalog
                        .default_mode(code)
                        .map_err(AppOpsOwnerError::State)?;
                    let previous_mode = snapshot
                        .user_package_modes()
                        .get(&user_id)
                        .and_then(|packages| packages.get(&container.package_name))
                        .and_then(|modes| modes.get(&code))
                        .copied()
                        .unwrap_or(default_mode);
                    let new_mode = if environment
                        .is_package_op_granted_by_role(&container.package_name, uid, code)
                        .map_err(AppOpsOwnerError::Environment)?
                    {
                        crate::native_appops_state::MODE_ALLOWED
                    } else {
                        default_mode
                    };
                    if previous_mode == new_mode {
                        continue;
                    }
                    predicted_mode_change = true;
                    predicted_package_runtime_change = true;
                    package_plans.push(PackageResetPlan::AppOps {
                        code,
                        uid,
                        user_id,
                        package_name: container.package_name.clone(),
                        new_mode,
                        default_mode,
                    });
                }
            }
        }

        // Queue acceptance remains the Native mutation commit boundary. No DevicePolicy effect is
        // issued before it; production delivery still performs the actual writes asynchronously
        // after the complete reentrant reset call has returned.
        self.activity_manager_queue
            .schedule_reset_writes(predicted_mode_change, predicted_package_runtime_change)
            .map_err(AppOpsOwnerError::Queue)?;

        let mut package_notifications = Vec::new();
        let mut changes = Vec::new();
        let mut change_keys = BTreeSet::new();
        let mut changed = false;
        for plan in uid_plans {
            {
                let mut state = lock_unpoisoned(&self.authority.inner.state);
                changed |= state
                    .set_uid_mode(
                        plan.uid,
                        plan.code,
                        plan.new_mode,
                        &self.authority.inner.catalog,
                    )
                    .map_err(AppOpsOwnerError::State)?;
            }
            for package_name in plan.package_names {
                // Android 14 ChangeRec de-duplicates only by op/package, deliberately not UID.
                if change_keys.insert((plan.code, package_name.clone())) {
                    changes.push(AppOpsResetChange {
                        code: plan.code,
                        uid: plan.uid,
                        package_name,
                        previous_mode: plan.previous_mode,
                        reported_mode: plan.reported_mode,
                    });
                }
            }
        }

        let mut deferred_count = 0;
        for plan in package_plans {
            match plan {
                PackageResetPlan::DevicePolicy { code } => {
                    deferred_count += 1;
                    environment
                        .defer_reset_to_device_policy(
                            code,
                            request.requested_package_name,
                            request.requested_user_id,
                        )
                        .map_err(AppOpsOwnerError::Environment)?;
                }
                PackageResetPlan::AppOps {
                    code,
                    uid,
                    user_id,
                    package_name,
                    new_mode,
                    default_mode,
                } => {
                    let previous_mode = {
                        let mut state = lock_unpoisoned(&self.authority.inner.state);
                        let previous_mode = state
                            .user_package_modes()
                            .get(&user_id)
                            .and_then(|packages| packages.get(&package_name))
                            .and_then(|modes| modes.get(&code))
                            .copied()
                            .unwrap_or(default_mode);
                        if previous_mode == new_mode {
                            continue;
                        }
                        changed |= state
                            .set_package_mode(
                                user_id,
                                &package_name,
                                code,
                                new_mode,
                                &self.authority.inner.catalog,
                            )
                            .map_err(AppOpsOwnerError::State)?;
                        previous_mode
                    };
                    package_notifications.push((
                        code,
                        uid,
                        package_name.clone(),
                        new_mode == default_mode,
                    ));
                    if change_keys.insert((code, package_name.clone())) {
                        changes.push(AppOpsResetChange {
                            code,
                            uid,
                            package_name,
                            previous_mode,
                            reported_mode: default_mode,
                        });
                    }
                }
            }
        }

        Ok(AppOpsResetOutcome {
            result: AppOpsResetResult {
                changed,
                change_count: changes.len(),
                deferred_count,
            },
            package_notifications,
            changes,
        })
    }

    pub(crate) fn dispatch_reset_outcome<E>(
        &self,
        outcome: AppOpsResetOutcome,
        environment: &E,
    ) -> Result<AppOpsResetResult, AppOpsOwnerError>
    where
        E: AppOpsResetEnvironment + ?Sized,
    {
        if let Some(watchers) = &self.mode_watchers {
            let watcher_changes = outcome
                .changes
                .iter()
                .map(|change| (change.code, change.uid, change.package_name.clone()))
                .collect::<Vec<_>>();
            self.record_watcher_result(watchers.notify_reset_mode_changes(&watcher_changes));
        }
        for change in &outcome.changes {
            environment
                .notify_mode_changed_sync(change)
                .map_err(AppOpsOwnerError::Environment)?;
        }
        Ok(outcome.result)
    }

    /// Processes the AppOpsService callback after a committed UID foreground-state change.
    pub fn on_uid_state_changed(&self, uid: u32, foreground_mode_may_change: bool) {
        let transaction = self.transaction_gate.enter();
        if foreground_mode_may_change {
            if let Some(watchers) = &self.mode_watchers {
                match watchers.packages_for_uid(uid) {
                    Err(error) => self.push_watcher_diagnostic(error),
                    Ok(package_names) => {
                        let user_id = uid / crate::native_appops_state::PER_USER_RANGE;
                        let state = self.authority.snapshot();
                        let mut foreground_codes = BTreeSet::new();
                        if let Some(modes) = state.uid_modes().get(&uid) {
                            foreground_codes.extend(modes.iter().filter_map(|(code, mode)| {
                                (*mode == crate::native_appops_state::MODE_FOREGROUND).then_some(*code)
                            }));
                        }
                        if let Some(packages) = state.user_package_modes().get(&user_id) {
                            for package_name in &package_names {
                                if let Some(modes) = packages.get(package_name) {
                                    foreground_codes.extend(modes.iter().filter_map(
                                        |(code, mode)| {
                                            (*mode == crate::native_appops_state::MODE_FOREGROUND)
                                                .then_some(*code)
                                        },
                                    ));
                                }
                            }
                        }

                        for code in foreground_codes {
                            match watchers.has_foreground_watcher(code) {
                                Ok(false) => continue,
                                Err(error) => {
                                    self.push_watcher_diagnostic(error);
                                    continue;
                                }
                                Ok(true) => {}
                            }
                            let uid_mode_is_foreground = state
                                .uid_modes()
                                .get(&uid)
                                .and_then(|modes| modes.get(&code))
                                .map_or(false, |mode| {
                                    *mode == crate::native_appops_state::MODE_FOREGROUND
                                });
                            if uid_mode_is_foreground {
                                self.record_watcher_result(
                                    watchers.notify_uid_mode_changed(code, uid, true, None),
                                );
                                continue;
                            }
                            for package_name in &package_names {
                                let package_mode_is_foreground = state
                                    .user_package_modes()
                                    .get(&user_id)
                                    .and_then(|packages| packages.get(package_name))
                                    .and_then(|modes| modes.get(&code))
                                    .map_or(false, |mode| {
                                        *mode == crate::native_appops_state::MODE_FOREGROUND
                                    });
                                if package_mode_is_foreground {
                                    self.record_watcher_result(
                                        watchers.notify_foreground_package_mode_changed(
                                            code,
                                            uid,
                                            package_name,
                                        ),
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
        if let Some(sink) = lock_unpoisoned(&self.operation_owner_sink)
            .as_ref()
            .and_then(Weak::upgrade)
        {
            let _ = sink.on_uid_state_changed(uid);
        }
        drop(transaction);
    }

    /// Drains owner-level watcher setup diagnostics. Remote callback failures remain ignored like
    /// AOSP `RemoteException`.
    pub fn drain_diagnostics(&self) -> Vec<AppOpsOwnerDiagnostic> {
        std::mem::take(&mut lock_unpoisoned(&self.diagnostics))
    }

    fn record_watcher_result(&self, result: Result<usize, AppOpsModeWatcherError>) {
        if let Err(error) = result {
            self.push_watcher_diagnostic(error);
        }
    }

    fn push_watcher_diagnostic(&self, error: AppOpsModeWatcherError) {
        lock_unpoisoned(&self.diagnostics).push(AppOpsOwnerDiagnostic::ModeWatcher(error));
    }

    fn update_started_operation_mode(&self, code: u32, mode: i32, uid: u32) {
        if mode == crate::native_appops_state::MODE_ERRORED {
            return;
        }
        if let Some(sink) = lock_unpoisoned(&self.operation_owner_sink)
            .as_ref()
            .and_then(Weak::upgrade)
        {
            let _ = sink.update_started_op_mode_for_uid(
                code,
                mode == crate::native_appops_state::MODE_IGNORED,
                uid,
            );
        }
    }

    fn publish_uid_mode_operation(&self, uid: u32) {
        if let Some(sink) = lock_unpoisoned(&self.operation_owner_sink)
            .as_ref()
            .and_then(Weak::upgrade)
        {
            let _ = sink.on_uid_mode_edited(uid);
        }
    }

    fn publish_package_mode_operation(
        &self,
        code: u32,
        uid: u32,
        package_name: &str,
        changed: bool,
        is_default: bool,
    ) {
        if let Some(sink) = lock_unpoisoned(&self.operation_owner_sink)
            .as_ref()
            .and_then(Weak::upgrade)
        {
            let _ = sink.on_package_mode_edited(code, uid, package_name, changed, is_default);
        }
    }
}

pub(crate) struct AppOpsOperationModeDecision {
    pub(crate) switch_code: u32,
    pub(crate) raw_mode: i32,
    pub(crate) uid_override: bool,
}

/// Retained non-fatal AppOps owner diagnostic.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AppOpsOwnerDiagnostic {
    /// A post-mutation watcher lookup could not be prepared.
    ModeWatcher(AppOpsModeWatcherError),
    /// An asynchronous `appops.xml` AtomicFile write failed after successful submission.
    PersistenceWriteFailed(String),
    /// A post-publication management observer failed and could not safely drive a retry.
    ManagementNotificationFailed(String),
}

/// Rejected AppOps owner lookup or mutation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AppOpsOwnerError {
    /// API-34 catalog or state validation failed.
    State(AppOpsStateError),
    /// Optimistic PermissionController precondition failed.
    Mutation(AppOpsMutationError),
    /// Global/user restriction lookup failed.
    Restriction(AppOpsRestrictionError),
    /// ActivityManager owner Handler rejected persistence scheduling.
    Queue(AppOpsActivityManagerQueueError),
    /// A mandatory Package/Permission/Role/DevicePolicy/Storage projection failed.
    Environment(String),
}

impl fmt::Display for AppOpsOwnerError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::State(error) => error.fmt(formatter),
            Self::Mutation(error) => error.fmt(formatter),
            Self::Restriction(error) => error.fmt(formatter),
            Self::Queue(error) => error.fmt(formatter),
            Self::Environment(error) => formatter.write_str(error),
        }
    }
}

impl std::error::Error for AppOpsOwnerError {}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{
        AppOpsActivityManagerQueue, AppOpsModeWatcherCallback, AppOpsModeWatcherEnvironment,
        AppOpsModeWatcherRegistration, AppOpsModeWatchers, AppOpsUidStateEnvironment,
        AppOpsUidStateSettleTimes, PROCESS_CAPABILITY_FOREGROUND_LOCATION,
        WATCH_FOREGROUND_CHANGES,
    };
    use crate::native_appops_state::{MODE_DEFAULT, MODE_FOREGROUND, MODE_IGNORED};
    use std::fs;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temporary_directory(name: &str) -> std::path::PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "native-appops-owner-{name}-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn catalog() -> AppOpCatalog {
        AppOpCatalog::api34(MODE_DEFAULT).unwrap()
    }

    struct WatcherEnvironment;

    impl AppOpsModeWatcherEnvironment for WatcherEnvironment {
        fn packages_for_uid(&self, _uid: u32) -> Result<Vec<String>, String> {
            Ok(vec!["com.example".to_owned()])
        }

        fn may_read_restricted_op(&self, _calling_pid: i32, _calling_uid: u32) -> bool {
            true
        }
    }

    struct UidEnvironment;

    impl AppOpsUidStateEnvironment for UidEnvironment {
        fn is_pending_top_uid(&self, _uid: u32) -> bool {
            false
        }

        fn is_temp_allowlisted_for_fgs_while_in_use(&self, _uid: u32) -> bool {
            false
        }
    }

    #[test]
    fn write_post_rejection_does_not_rollback_owner_mutation() {
        let root = temporary_directory("closed");
        let authority = AppOpsModeAuthority::new(
            AppOpsState::default(),
            AppOpsFiles::for_data_root(&root),
            catalog(),
        );
        let main = AppOpsActivityManagerQueue::attach_current_thread(Arc::new(|| Ok(()))).unwrap();
        let owner = AppOpsModeOwner::new(authority, main.handle());
        main.quit(false);
        assert!(owner.set_uid_mode(10_123, 26, MODE_FOREGROUND).unwrap());
        assert_eq!(owner.snapshot().uid_modes()[&10_123][&26], MODE_FOREGROUND);
        assert!(main.handle().is_write_scheduled());
        assert!(owner.remove_uid(10_123).unwrap());
        assert!(!owner.snapshot().uid_modes().contains_key(&10_123));
        assert!(main.handle().is_fast_write_scheduled());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn public_mode_boundary_uses_the_api34_switch_operation() {
        let root = temporary_directory("switch-op");
        let authority = AppOpsModeAuthority::new(
            AppOpsState::default(),
            AppOpsFiles::for_data_root(&root),
            catalog(),
        );
        let main = AppOpsActivityManagerQueue::attach_current_thread(Arc::new(|| Ok(()))).unwrap();
        let owner = AppOpsModeOwner::new(authority, main.handle());

        // OP_GPS (2) and OP_WIFI_SCAN (10) are controlled by OP_COARSE_LOCATION (0).
        assert!(owner.set_uid_mode(10_123, 2, MODE_IGNORED).unwrap());
        assert_eq!(
            owner.raw_mode(10_123, "com.example", 0).unwrap(),
            MODE_IGNORED
        );
        assert_eq!(
            owner.raw_mode(10_123, "com.example", 2).unwrap(),
            MODE_IGNORED
        );
        assert_eq!(owner.snapshot().uid_modes()[&10_123].get(&2), None);
        assert_eq!(owner.snapshot().uid_modes()[&10_123][&0], MODE_IGNORED);

        assert!(owner
            .set_package_mode(0, "com.example", 10, MODE_FOREGROUND)
            .unwrap());
        // UID overrides retain AOSP precedence over package overrides.
        assert_eq!(
            owner.raw_mode(10_123, "com.example", 10).unwrap(),
            MODE_IGNORED
        );
        assert_eq!(
            owner.snapshot().user_package_modes()[&0]["com.example"].get(&10),
            None
        );
        assert_eq!(
            owner.snapshot().user_package_modes()[&0]["com.example"][&0],
            MODE_FOREGROUND
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn unrestricted_mode_check_combines_switch_precedence_and_uid_capability() {
        let root = temporary_directory("evaluated-mode");
        let authority = AppOpsModeAuthority::new(
            AppOpsState::default(),
            AppOpsFiles::for_data_root(&root),
            catalog(),
        );
        let main = AppOpsActivityManagerQueue::attach_current_thread(Arc::new(|| Ok(()))).unwrap();
        let tracker = AppOpsUidStateTracker::attach(
            main.handle(),
            Arc::new(UidEnvironment),
            AppOpsUidStateSettleTimes::default(),
        )
        .unwrap();
        let owner = AppOpsModeOwner::new(authority, main.handle());
        owner.set_uid_mode(10_001, 2, MODE_FOREGROUND).unwrap();
        tracker
            .update_uid_proc_state(10_001, 10, PROCESS_CAPABILITY_FOREGROUND_LOCATION)
            .unwrap();
        assert_eq!(
            owner
                .evaluated_mode_unrestricted(10_001, "com.example", 2, &tracker)
                .unwrap(),
            crate::native_appops_state::MODE_ALLOWED
        );

        tracker.update_uid_proc_state(10_001, 10, 0).unwrap();
        assert_eq!(
            owner
                .evaluated_mode_unrestricted(10_001, "com.example", 2, &tracker)
                .unwrap(),
            MODE_IGNORED
        );

        let restrictions = AppOpsRestrictionAuthority::new(catalog());
        assert_eq!(
            owner
                .check_mode_after_package_verification(
                    AppOpsVerifiedCheck {
                        uid: 10_001,
                        package_name: "com.example",
                        attribution_tag: None,
                        code: 2,
                        raw: true,
                        package_suspended: false,
                        app_bypass: None,
                    },
                    &restrictions,
                    &tracker,
                )
                .unwrap(),
            MODE_FOREGROUND
        );
        restrictions.set_global_restriction(1, 2, true).unwrap();
        assert_eq!(
            owner
                .check_mode_after_package_verification(
                    AppOpsVerifiedCheck {
                        uid: 10_001,
                        package_name: "com.example",
                        attribution_tag: None,
                        code: 2,
                        raw: true,
                        package_suspended: false,
                        app_bypass: None,
                    },
                    &restrictions,
                    &tracker,
                )
                .unwrap(),
            MODE_IGNORED
        );
        restrictions.clear_global_token(1);
        restrictions
            .set_user_restriction(2, &[0], 0, true, None)
            .unwrap();
        assert_eq!(
            owner
                .check_mode_after_package_verification(
                    AppOpsVerifiedCheck {
                        uid: 10_001,
                        package_name: "com.example",
                        attribution_tag: None,
                        code: 0,
                        raw: true,
                        package_suspended: false,
                        app_bypass: Some(AppOpsRestrictionBypass {
                            system_uid: true,
                            ..AppOpsRestrictionBypass::default()
                        }),
                    },
                    &restrictions,
                    &tracker,
                )
                .unwrap(),
            MODE_FOREGROUND
        );
        assert_eq!(
            owner
                .check_mode_after_package_verification(
                    AppOpsVerifiedCheck {
                        uid: 10_001,
                        package_name: "com.example",
                        attribution_tag: None,
                        code: 26,
                        raw: false,
                        package_suspended: true,
                        app_bypass: None,
                    },
                    &restrictions,
                    &tracker,
                )
                .unwrap(),
            MODE_IGNORED
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn mode_mutation_and_uid_foreground_transition_use_activity_manager_owner_watcher_queue() {
        let root = temporary_directory("mode-watchers");
        let authority = AppOpsModeAuthority::new(
            AppOpsState::default(),
            AppOpsFiles::for_data_root(&root),
            catalog(),
        );
        let main = AppOpsActivityManagerQueue::attach_current_thread(Arc::new(|| Ok(()))).unwrap();
        let watchers =
            AppOpsModeWatchers::attach(main.handle(), catalog(), Arc::new(WatcherEnvironment))
                .unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let callback_calls = calls.clone();
        let callback: Arc<dyn AppOpsModeWatcherCallback> =
            Arc::new(move |_op, _uid, _package_name: Option<&str>| {
                callback_calls.fetch_add(1, Ordering::SeqCst);
                Ok(())
            });
        watchers
            .start_watching(AppOpsModeWatcherRegistration {
                watcher_id: 1,
                requested_op: 26,
                package_name: Some("com.example".to_owned()),
                may_watch_package: true,
                flags: WATCH_FOREGROUND_CHANGES,
                watched_uid: None,
                calling_uid: 1_000,
                calling_pid: 20,
                callback,
            })
            .unwrap();
        let owner = AppOpsModeOwner::new_with_mode_watchers(authority, main.handle(), watchers);

        assert!(owner.set_uid_mode(10_001, 26, MODE_FOREGROUND).unwrap());
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert_eq!(main.dispatch_ready().unwrap(), 1);
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        owner.on_uid_state_changed(10_001, true);
        assert_eq!(main.dispatch_ready().unwrap(), 1);
        assert_eq!(calls.load(Ordering::SeqCst), 2);

        assert!(owner
            .apply_uid_mode_batch(
                10_001,
                "com.example",
                &[UidModeMutation {
                    op_name: "android:camera".to_owned(),
                    expected_mode: MODE_FOREGROUND,
                    mode: MODE_IGNORED,
                }],
            )
            .unwrap());
        assert_eq!(main.dispatch_ready().unwrap(), 1);
        assert_eq!(calls.load(Ordering::SeqCst), 3);
        assert!(owner.drain_diagnostics().is_empty());
        fs::remove_dir_all(root).unwrap();
    }
}
