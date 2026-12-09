// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Backup's API-34 partial-wakelock client adapter.
//!
//! `UserBackupManagerService` creates one reference-counted
//! `PowerManager.PARTIAL_WAKE_LOCK` for each user Backup Handler, with the
//! exact tag `*backup*-<userId>-<handlerThreadId>`.  This adapter keeps that
//! observable tag and package attribution while using a separate Binder token
//! and `PartialWakeLockClient` for each native Backup operation.  A separate
//! token is necessary because native Backup operations can end independently;
//! it does *not* create a second Power state table or a Backup-side reference
//! count.
//!
//! The Power implementation is intentionally behind a narrow bridge.  The
//! currently frozen Power owner has no published Soong target yet, so the
//! eventual composition implements [`BackupPowerClientFactory`] directly with
//! `native_power_wakelock::PartialWakeLockClient` constructed from a
//! `BoundPartialWakeLockPort` that captured system-server Binder identity.  No
//! product fallback, synthetic Power state, or permissive client is supplied
//! here.

#![forbid(unsafe_code)]

use std::sync::{Arc, Mutex, MutexGuard};

#[cfg(not(test))]
use native_backup::{BackupRestoreWakeLock, BackupRestoreWakeLockLease};

// This source is intentionally not in a Soong module yet.  The test contract
// mirrors the two public `native_backup` traits so host-static tests can verify
// the adapter without building or changing the shared Android OUT tree.
#[cfg(test)]
mod backup_core_test_contract {
    pub trait BackupRestoreWakeLockLease: Send + 'static {
        fn release(&mut self) -> Result<(), String>;
    }

    pub trait BackupRestoreWakeLock: Send + Sync + 'static {
        fn is_user_ready(&self, user_id: i32) -> Result<bool, String>;

        fn acquire(
            &self,
            user_id: i32,
            operation_id: u64,
        ) -> Result<Box<dyn BackupRestoreWakeLockLease>, String>;
    }
}

#[cfg(test)]
use backup_core_test_contract::{BackupRestoreWakeLock, BackupRestoreWakeLockLease};

/// `PowerManager.PARTIAL_WAKE_LOCK`.
pub const PARTIAL_WAKE_LOCK: u32 = 0x0000_0001;
/// `Display.INVALID_DISPLAY` used by API-34 `PowerManager.newWakeLock(flags, tag)`.
pub const INVALID_DISPLAY: i32 = -1;
/// Package name supplied by the system Context used by `UserBackupManagerService`.
pub const SYSTEM_CONTEXT_PACKAGE: &str = "android";

/// API-34 Backup task families that acquire the per-user Backup wakelock.
///
/// The operation kind is deliberately not added to the Power tag: Java's one
/// per-user `WakeLock` uses the same `*backup*-user-thread` tag for each of
/// these paths.  It is retained only to enforce the one KeyValue-only
/// `WorkSource` transition below and to make a terminal lease auditable.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BackupWakeLockOperation {
    KeyValueBackup,
    FullTransportBackup,
    UnifiedRestore,
    RestoreAtInstall,
    TransportInitialization,
    TransportClear,
    TransportGetRestoreSets,
    AdbBackup,
    AdbRestore,
}

/// One accepted Backup task about to take ownership of a partial wakelock.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BackupWakeLockAcquireRequest {
    pub user_id: i32,
    /// Positive Backup operation identity.  The task owner keeps this through
    /// terminal/cancel/timeout/transport-death cleanup.
    pub operation_id: u64,
    pub operation: BackupWakeLockOperation,
}

impl BackupWakeLockAcquireRequest {
    fn validate(self) -> Result<(), String> {
        if self.user_id < 0 {
            return Err(format!("invalid concrete Backup user {}", self.user_id));
        }
        if self.operation_id == 0 {
            return Err("Backup wakelock operation id must be positive".to_owned());
        }
        Ok(())
    }
}

/// Returns the exact API-34 `UserBackupManagerService` wake-lock tag.
pub fn backup_wake_lock_tag(user_id: i32, handler_thread_id: u64) -> Result<String, String> {
    if user_id < 0 {
        return Err(format!("invalid concrete Backup user {user_id}"));
    }
    if handler_thread_id == 0 {
        return Err("Backup Handler thread id must be positive".to_owned());
    }
    Ok(format!("*backup*-{user_id}-{handler_thread_id}"))
}

/// One exact `new WorkSource(packageInfo.applicationInfo.uid)` attribution.
///
/// API 34 Backup sets this only around `KeyValueBackupTask.extractAgentData()`
/// and clears it in that method's `finally` block.  There is no package name,
/// work chain, or history tag in that Java call.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BackupKeyValueWorkSource {
    pub uid: u32,
}

/// Opaque live Binder token used as the Power wake-lock token.
///
/// The production implementation wraps an actual local `IBinder`; its stable
/// identity must be the same identity passed to the frozen Power owner, not a
/// string or a process-local operation number.  A fresh invocation of the
/// token factory must return a fresh live Binder object.  Power still owns
/// Binder-death cleanup for remote tokens; because API-34 `Binder.linkToDeath`
/// is a no-op for a same-process local Binder, this adapter also has the
/// explicit lease/finalizer cleanup that a system-server WakeLock requires.
pub trait BackupWakeLockToken: Send + Sync + 'static {
    fn binder_token_identity(&self) -> u64;
}

/// Creates the one independent Binder token required by each adapter lease.
///
/// This belongs at the Binder/Power boundary because only that boundary can
/// create an actual Binder and arrange its death recipient.  The adapter does
/// not fabricate token IDs or retain a token registry.
pub trait BackupWakeLockTokenFactory: Send + Sync + 'static {
    fn create_token(
        &self,
        request: BackupWakeLockAcquireRequest,
    ) -> Result<Arc<dyn BackupWakeLockToken>, String>;
}

/// The immutable request handed to the direct Power-client bridge.
///
/// A production [`BackupPowerClientFactory`] translates this losslessly to
/// `PartialWakeLockRequest` and creates the frozen Power owner's
/// `PartialWakeLockClient`.  `reference_counted` must be applied through that
/// client even though `WakeLock` defaults to true, so the Java contract is
/// explicit at this cross-owner seam.  A present `work_source` maps to exactly
/// one Power `WorkSourceEntry { uid, package_name: None }` and no chain; it is
/// the native form of `new WorkSource(uid)`.
pub struct BackupPowerWakeLockRequest {
    pub token: Arc<dyn BackupWakeLockToken>,
    pub user_id: i32,
    pub operation_id: u64,
    pub operation: BackupWakeLockOperation,
    pub flags: u32,
    pub tag: String,
    pub package_name: String,
    pub work_source: Option<BackupKeyValueWorkSource>,
    pub history_tag: Option<String>,
    pub display_id: i32,
    pub reference_counted: bool,
}

/// Narrow object view of the frozen Power owner's `PartialWakeLockClient`.
///
/// This trait deliberately exposes no Power authority, record map, UID state,
/// notifier, BatteryStats, AppOps, suspend blocker, or HAL operation.  The
/// production implementation must delegate each method to one real
/// `PartialWakeLockClient`; it may not implement client counting itself.
pub trait BackupPartialWakeLockClient: Send + Sync + 'static {
    fn set_reference_counted(&self, value: bool) -> Result<(), String>;
    fn acquire(&self) -> Result<(), String>;
    fn release_with_flags(&self, flags: u32) -> Result<(), String>;
    fn set_work_source(&self, work_source: Option<BackupKeyValueWorkSource>) -> Result<(), String>;
}

/// Required bridge from Backup into the already-bound shared Power owner.
///
/// `assert_system_server_binding()` proves that the implementation received a
/// `BoundPartialWakeLockPort` after Binder identity was captured and cleared
/// at the system-server boundary.  It must reject an app-caller-bound port.
/// `create_partial_wake_lock_client()` must create exactly one actual frozen
/// Power `PartialWakeLockClient` for the supplied token/request and preserve
/// its Power-handler/death/permission semantics.
pub trait BackupPowerClientFactory: Send + Sync + 'static {
    fn is_power_ready(&self) -> Result<bool, String>;
    fn assert_system_server_binding(&self) -> Result<(), String>;
    fn create_partial_wake_lock_client(
        &self,
        request: BackupPowerWakeLockRequest,
    ) -> Result<Arc<dyn BackupPartialWakeLockClient>, String>;
}

/// Existing per-user Backup Handler boundary used for wakelock mutations.
///
/// `execute_sync` must execute `task` on the API-34 per-user Backup Handler
/// before returning.  A call already on that Handler must execute inline; a
/// cross-thread caller must enqueue to the existing Handler and wait.  It may
/// not start another executor, looper, or thread.  The in-closure assertion is
/// required so a broken implementation cannot report success without actually
/// serializing the mutation onto that Handler.  Returning `Err` means `task`
/// did not run; task-level errors are instead returned through the completion
/// slot.  This distinction permits the lease destructor to mirror API-34
/// `WakeLock.finalize()` if the Handler has already rejected cleanup.
pub trait BackupWakeLockHandler: Send + Sync + 'static {
    fn is_user_running(&self, user_id: i32) -> Result<bool, String>;
    fn handler_thread_id(&self, user_id: i32) -> Result<u64, String>;
    fn execute_sync(
        &self,
        user_id: i32,
        task: Box<dyn FnOnce() + Send + 'static>,
    ) -> Result<(), String>;
    fn assert_current_handler(&self, user_id: i32) -> Result<(), String>;
}

/// All mandatory dependencies for [`BackupPowerWakeLockAdapter`].
///
/// There is intentionally no default/no-op dependency set.  If the user
/// lifecycle, Backup Handler, bound Power port, or Binder-token factory is not
/// live, acquisition fails before any task is handed off.
pub struct BackupPowerWakeLockAdapterDependencies {
    pub handler: Arc<dyn BackupWakeLockHandler>,
    pub power_clients: Arc<dyn BackupPowerClientFactory>,
    pub tokens: Arc<dyn BackupWakeLockTokenFactory>,
}

/// Backup's zero-Power-state adapter.  It stores only immutable owner bridges;
/// every active operation owns its own [`BackupWakeLockLease`].
pub struct BackupPowerWakeLockAdapter {
    handler: Arc<dyn BackupWakeLockHandler>,
    power_clients: Arc<dyn BackupPowerClientFactory>,
    tokens: Arc<dyn BackupWakeLockTokenFactory>,
}

impl BackupPowerWakeLockAdapter {
    pub fn new(dependencies: BackupPowerWakeLockAdapterDependencies) -> Self {
        Self {
            handler: dependencies.handler,
            power_clients: dependencies.power_clients,
            tokens: dependencies.tokens,
        }
    }

    /// Checks only mandatory lifecycle and Power-binding readiness.  It does
    /// not acquire a lock, allocate a token, or cache a user entry.
    pub fn is_user_ready(&self, user_id: i32) -> Result<bool, String> {
        if user_id < 0 {
            return Ok(false);
        }
        if !self.handler.is_user_running(user_id)? {
            return Ok(false);
        }
        if self.handler.handler_thread_id(user_id)? == 0 {
            return Ok(false);
        }
        self.power_clients.assert_system_server_binding()?;
        self.power_clients.is_power_ready()
    }

    /// Acquires before the existing Backup Handler accepts/hands off the task.
    ///
    /// On an error no lease is returned, so the caller must not submit work.
    /// The returned lease is transferred to the task's terminal owner; its
    /// terminal, cancellation, timeout, transport-death, submission-failure,
    /// and user-stop methods all issue the ordinary API-34 `release()` path
    /// exactly once.
    pub fn acquire_operation(
        &self,
        request: BackupWakeLockAcquireRequest,
    ) -> Result<BackupWakeLockLease, String> {
        request.validate()?;
        if !self.is_user_ready(request.user_id)? {
            return Err(format!(
                "Backup user {} wakelock dependencies are not ready",
                request.user_id
            ));
        }
        let handler_thread_id = self.handler.handler_thread_id(request.user_id)?;
        let tag = backup_wake_lock_tag(request.user_id, handler_thread_id)?;
        let token_factory = Arc::clone(&self.tokens);
        let power_clients = Arc::clone(&self.power_clients);
        let handler = Arc::clone(&self.handler);
        let lease_handler = Arc::clone(&handler);

        run_on_backup_handler(&handler, request.user_id, move || {
            let token = token_factory.create_token(request)?;
            let generation = token.binder_token_identity();
            if generation == 0 {
                return Err("Backup wakelock token has no stable Binder identity".to_owned());
            }
            let client =
                power_clients.create_partial_wake_lock_client(BackupPowerWakeLockRequest {
                    token: Arc::clone(&token),
                    user_id: request.user_id,
                    operation_id: request.operation_id,
                    operation: request.operation,
                    flags: PARTIAL_WAKE_LOCK,
                    tag: tag.clone(),
                    package_name: SYSTEM_CONTEXT_PACKAGE.to_owned(),
                    work_source: None,
                    history_tag: None,
                    display_id: INVALID_DISPLAY,
                    reference_counted: true,
                })?;
            // PowerManager.WakeLock defaults to true.  Set it explicitly so
            // this adapter cannot accidentally change that behavior if the
            // implementation is reconstructed at the seam.
            client.set_reference_counted(true)?;
            client.acquire()?;
            Ok(BackupWakeLockLease {
                request,
                tag,
                generation,
                token,
                client,
                handler: lease_handler,
                state: Arc::new(Mutex::new(LeaseState::Held {
                    work_source_attached: false,
                })),
            })
        })
    }
}

/// Why a Backup task reaches a wakelock terminal edge.
///
/// All variants use release flags `0`: API-34 Backup calls ordinary
/// `WakeLock.release()` even after an operation timeout.  Power's private
/// timeout flag only belongs to `WakeLock.acquire(timeout)`'s own releaser and
/// is not a Backup operation timeout signal.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BackupWakeLockReleaseReason {
    Terminal,
    Cancelled,
    TimedOut,
    TransportDied,
    UserStopped,
    SubmissionFailed,
    LeaseDropped,
}

/// Result of a generation-aware release attempt.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BackupWakeLockReleaseOutcome {
    Released,
    AlreadyReleased,
    IgnoredLateGeneration,
}

enum LeaseState {
    Held { work_source_attached: bool },
    Released,
    ReleaseFaulted(String),
}

/// Operation-owned RAII lease over one real `PartialWakeLockClient`.
///
/// This object is intentionally not cloneable and no adapter-level map tracks
/// it.  Task owners keep it through their terminal callback; the stable Binder
/// token identity is also its callback generation.  An old callback cannot
/// release a newer task because it must present this lease's generation.  If a
/// caller loses an unreleased lease, `Drop` makes one best-effort dispatch onto
/// the live Backup Handler.  If that Handler has already stopped, it mirrors
/// API-34 `WakeLock.finalize()` and releases through the same Power client;
/// relying on local-Binder death would be incorrect because local
/// `Binder.linkToDeath()` is a no-op.
pub struct BackupWakeLockLease {
    request: BackupWakeLockAcquireRequest,
    tag: String,
    generation: u64,
    // Retain the actual Binder token through terminal release.  This is not a
    // Power map; it is the RAII ownership edge for this one operation.
    token: Arc<dyn BackupWakeLockToken>,
    client: Arc<dyn BackupPartialWakeLockClient>,
    handler: Arc<dyn BackupWakeLockHandler>,
    state: Arc<Mutex<LeaseState>>,
}

impl BackupWakeLockLease {
    pub fn user_id(&self) -> i32 {
        self.request.user_id
    }

    pub fn operation_id(&self) -> u64 {
        self.request.operation_id
    }

    pub fn operation(&self) -> BackupWakeLockOperation {
        self.request.operation
    }

    pub fn tag(&self) -> &str {
        &self.tag
    }

    /// Stable Binder-token generation to capture in an asynchronous callback.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The token identity retained by this lease.  This is primarily useful to
    /// wire a terminal/death callback without creating a Backup-side map.
    pub fn binder_token_identity(&self) -> u64 {
        self.token.binder_token_identity()
    }

    /// Applies the one API-34 KV Backup `WorkSource` transition.  Full,
    /// restore, transport, and ADB tasks must not attribute their wakelock to
    /// an arbitrary UID because Java only does this around KV agent extraction.
    pub fn set_key_value_work_source(&mut self, package_uid: u32) -> Result<(), String> {
        if self.request.operation != BackupWakeLockOperation::KeyValueBackup {
            return Err(
                "Backup WorkSource is only valid for key/value agent extraction".to_owned(),
            );
        }
        let state = Arc::clone(&self.state);
        let client = Arc::clone(&self.client);
        run_on_backup_handler(&self.handler, self.request.user_id, move || {
            let mut state = lock(&state, "wakelock lease state")?;
            match &*state {
                LeaseState::Held { .. } => {}
                LeaseState::Released => {
                    return Err("set WorkSource after Backup wakelock release".to_owned())
                }
                LeaseState::ReleaseFaulted(error) => return Err(error.clone()),
            }
            client.set_work_source(Some(BackupKeyValueWorkSource { uid: package_uid }))?;
            *state = LeaseState::Held {
                work_source_attached: true,
            };
            Ok(())
        })
    }

    /// Clears the KV `WorkSource` in the same `finally` ordering used by
    /// `KeyValueBackupTask.extractAgentData()`.
    pub fn clear_key_value_work_source(&mut self) -> Result<(), String> {
        let state = Arc::clone(&self.state);
        let client = Arc::clone(&self.client);
        run_on_backup_handler(&self.handler, self.request.user_id, move || {
            let mut state = lock(&state, "wakelock lease state")?;
            let attached = match &*state {
                LeaseState::Held {
                    work_source_attached,
                } => *work_source_attached,
                LeaseState::Released => return Ok(()),
                LeaseState::ReleaseFaulted(error) => return Err(error.clone()),
            };
            if attached {
                client.set_work_source(None)?;
                *state = LeaseState::Held {
                    work_source_attached: false,
                };
            }
            Ok(())
        })
    }

    /// Runs one KV agent-data extraction while the lock is attributed exactly
    /// as API 34 does.  Clearing the source is attempted even if `operation`
    /// fails, matching Java's `finally` block.
    pub fn with_key_value_work_source<T, F>(
        &mut self,
        package_uid: u32,
        operation: F,
    ) -> Result<T, String>
    where
        F: FnOnce() -> Result<T, String>,
    {
        self.set_key_value_work_source(package_uid)?;
        let operation_result = operation();
        let clear_result = self.clear_key_value_work_source();
        match (operation_result, clear_result) {
            (Ok(value), Ok(())) => Ok(value),
            (Err(operation_error), Ok(())) => Err(operation_error),
            (Ok(_), Err(clear_error)) => Err(clear_error),
            (Err(operation_error), Err(clear_error)) => Err(format!(
                "key/value agent extraction failed: {operation_error}; WorkSource clear failed: {clear_error}"
            )),
        }
    }

    pub fn release_for_terminal(&mut self) -> Result<BackupWakeLockReleaseOutcome, String> {
        self.release_if_generation(self.generation, BackupWakeLockReleaseReason::Terminal)
    }

    pub fn release_for_cancel(&mut self) -> Result<BackupWakeLockReleaseOutcome, String> {
        self.release_if_generation(self.generation, BackupWakeLockReleaseReason::Cancelled)
    }

    pub fn release_for_timeout(&mut self) -> Result<BackupWakeLockReleaseOutcome, String> {
        self.release_if_generation(self.generation, BackupWakeLockReleaseReason::TimedOut)
    }

    pub fn release_for_transport_death(&mut self) -> Result<BackupWakeLockReleaseOutcome, String> {
        self.release_if_generation(self.generation, BackupWakeLockReleaseReason::TransportDied)
    }

    /// User-stop callers must invoke this before the per-user Backup Handler is
    /// quit.  This mirrors `BackupHandler.MSG_STOP`: release active Backup
    /// leases, then stop accepting later messages.  It is intentionally lease
    /// based because Power owner `user_stopped(user)` tracks the *caller UID*;
    /// Backup's system-server caller UID cannot distinguish secondary users.
    pub fn release_for_user_stop(&mut self) -> Result<BackupWakeLockReleaseOutcome, String> {
        self.release_if_generation(self.generation, BackupWakeLockReleaseReason::UserStopped)
    }

    pub fn release_for_submission_failure(
        &mut self,
    ) -> Result<BackupWakeLockReleaseOutcome, String> {
        self.release_if_generation(
            self.generation,
            BackupWakeLockReleaseReason::SubmissionFailed,
        )
    }

    /// Releases only if an asynchronous callback still belongs to this exact
    /// Binder-token generation.  A mismatch is a harmless late callback and
    /// never touches the new operation's client.
    pub fn release_if_generation(
        &mut self,
        generation: u64,
        _reason: BackupWakeLockReleaseReason,
    ) -> Result<BackupWakeLockReleaseOutcome, String> {
        if generation != self.generation {
            return Ok(BackupWakeLockReleaseOutcome::IgnoredLateGeneration);
        }
        let state = Arc::clone(&self.state);
        let client = Arc::clone(&self.client);
        run_on_backup_handler(&self.handler, self.request.user_id, move || {
            let mut state = lock(&state, "wakelock lease state")?;
            match &*state {
                LeaseState::Released => return Ok(BackupWakeLockReleaseOutcome::AlreadyReleased),
                LeaseState::ReleaseFaulted(error) => return Err(error.clone()),
                LeaseState::Held { .. } => {}
            }

            // Java's KV extraction clears `WorkSource` in a finally block.
            // Still attempt ordinary release if that clear fails so a broken
            // accounting update cannot leave CPU ownership held forever.
            let work_source_attached = matches!(
                &*state,
                LeaseState::Held {
                    work_source_attached: true
                }
            );
            let mut first_error = None;
            if work_source_attached {
                if let Err(error) = client.set_work_source(None) {
                    first_error = Some(error);
                }
            }
            match client.release_with_flags(0) {
                Ok(()) => {
                    *state = LeaseState::Released;
                    match first_error {
                        Some(error) => Err(error),
                        None => Ok(BackupWakeLockReleaseOutcome::Released),
                    }
                }
                Err(release_error) => {
                    let error = match first_error {
                        Some(work_source_error) => format!(
                            "Backup WorkSource clear failed: {work_source_error}; wakelock release failed: {release_error}"
                        ),
                        None => release_error,
                    };
                    // Do not send a second release after an ambiguous Power
                    // transaction.  Once this lease and its token are dropped,
                    // the real Binder-death recipient is the authoritative
                    // fallback cleanup path.
                    *state = LeaseState::ReleaseFaulted(error.clone());
                    Err(error)
                }
            }
        })
    }

    /// Last-resort same-process cleanup matching `PowerManager.WakeLock`'s
    /// finalizer.  It is used only after `execute_sync` failed to complete the
    /// normal Backup-Handler mutation.  The actual `PartialWakeLockClient`
    /// still serializes this operation through Power's Handler/lock topology.
    ///
    /// Keep the lease mutex throughout this one client call: the lease is not
    /// cloneable, and this prevents a destructor fallback from issuing a
    /// second release after an ambiguous terminal result.
    fn release_after_handler_loss(&self) {
        let mut state = match self.state.lock() {
            Ok(state) => state,
            Err(_) => return,
        };
        let work_source_attached = match &*state {
            LeaseState::Held {
                work_source_attached,
            } => *work_source_attached,
            LeaseState::Released | LeaseState::ReleaseFaulted(_) => return,
        };
        let mut first_error = None;
        if work_source_attached {
            if let Err(error) = self.client.set_work_source(None) {
                first_error = Some(error);
            }
        }
        match self.client.release_with_flags(0) {
            Ok(()) => *state = LeaseState::Released,
            Err(release_error) => {
                let error = match first_error {
                    Some(work_source_error) => format!(
                        "Backup finalizer WorkSource clear failed: {work_source_error}; wakelock release failed: {release_error}"
                    ),
                    None => release_error,
                };
                *state = LeaseState::ReleaseFaulted(error);
            }
        }
    }
}

impl Drop for BackupWakeLockLease {
    fn drop(&mut self) {
        if self
            .release_if_generation(self.generation, BackupWakeLockReleaseReason::LeaseDropped)
            .is_err()
        {
            self.release_after_handler_loss();
        }
    }
}

impl BackupRestoreWakeLockLease for BackupWakeLockLease {
    fn release(&mut self) -> Result<(), String> {
        self.release_for_terminal().map(|_| ())
    }
}

impl BackupRestoreWakeLock for BackupPowerWakeLockAdapter {
    fn is_user_ready(&self, user_id: i32) -> Result<bool, String> {
        Self::is_user_ready(self, user_id)
    }

    fn acquire(
        &self,
        user_id: i32,
        operation_id: u64,
    ) -> Result<Box<dyn BackupRestoreWakeLockLease>, String> {
        Ok(Box::new(self.acquire_operation(
            BackupWakeLockAcquireRequest {
                user_id,
                operation_id,
                operation: BackupWakeLockOperation::UnifiedRestore,
            },
        )?))
    }
}

fn lock<'a, T>(mutex: &'a Mutex<T>, what: &str) -> Result<MutexGuard<'a, T>, String> {
    mutex
        .lock()
        .map_err(|_| format!("Backup Power adapter {what} lock poisoned"))
}

/// Executes and proves a mutation occurred on the existing per-user Backup
/// Handler.  A successful executor return without a completed closure is a
/// fail-closed error, never implicit success.
fn run_on_backup_handler<T, F>(
    handler: &Arc<dyn BackupWakeLockHandler>,
    user_id: i32,
    operation: F,
) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    let completion = Arc::new(Mutex::new(None));
    let completion_for_handler = Arc::clone(&completion);
    let assertion_handler = Arc::clone(handler);
    handler.execute_sync(
        user_id,
        Box::new(move || {
            let result = assertion_handler
                .assert_current_handler(user_id)
                .and_then(|_| operation());
            if let Ok(mut completion) = completion_for_handler.lock() {
                *completion = Some(result);
            }
        }),
    )?;
    let mut completion = lock(&completion, "handler completion")?;
    let result = completion
        .take()
        .ok_or_else(|| "Backup Handler returned without executing wakelock mutation".to_owned())?;
    drop(completion);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

    #[derive(Clone, Debug, Eq, PartialEq)]
    struct RecordedRequest {
        token: u64,
        user_id: i32,
        operation_id: u64,
        operation: BackupWakeLockOperation,
        flags: u32,
        tag: String,
        package_name: String,
        work_source: Option<BackupKeyValueWorkSource>,
        history_tag: Option<String>,
        display_id: i32,
        reference_counted: bool,
    }

    #[derive(Clone, Debug, Eq, PartialEq)]
    enum Event {
        ReferenceCounted(bool),
        Acquired,
        WorkSource(Option<BackupKeyValueWorkSource>),
        Released(u32),
    }

    type ReleasePath = fn(&mut BackupWakeLockLease) -> Result<BackupWakeLockReleaseOutcome, String>;

    struct TestHandler {
        running: AtomicBool,
        thread_id: u64,
        execute: AtomicBool,
        asserted: AtomicU64,
    }

    impl TestHandler {
        fn new(thread_id: u64) -> Self {
            Self {
                running: AtomicBool::new(true),
                thread_id,
                execute: AtomicBool::new(true),
                asserted: AtomicU64::new(0),
            }
        }
    }

    impl BackupWakeLockHandler for TestHandler {
        fn is_user_running(&self, _user_id: i32) -> Result<bool, String> {
            Ok(self.running.load(Ordering::SeqCst))
        }

        fn handler_thread_id(&self, _user_id: i32) -> Result<u64, String> {
            Ok(self.thread_id)
        }

        fn execute_sync(
            &self,
            _user_id: i32,
            task: Box<dyn FnOnce() + Send + 'static>,
        ) -> Result<(), String> {
            if self.execute.load(Ordering::SeqCst) {
                task();
            }
            Ok(())
        }

        fn assert_current_handler(&self, _user_id: i32) -> Result<(), String> {
            self.asserted.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    }

    struct TestToken(u64);

    impl BackupWakeLockToken for TestToken {
        fn binder_token_identity(&self) -> u64 {
            self.0
        }
    }

    struct TestTokenFactory {
        next: AtomicU64,
    }

    impl TestTokenFactory {
        fn new() -> Self {
            Self {
                next: AtomicU64::new(100),
            }
        }
    }

    impl BackupWakeLockTokenFactory for TestTokenFactory {
        fn create_token(
            &self,
            _request: BackupWakeLockAcquireRequest,
        ) -> Result<Arc<dyn BackupWakeLockToken>, String> {
            Ok(Arc::new(TestToken(
                self.next.fetch_add(1, Ordering::SeqCst),
            )))
        }
    }

    #[derive(Default)]
    struct TestClient {
        events: Mutex<Vec<Event>>,
    }

    impl TestClient {
        fn events(&self) -> Vec<Event> {
            lock(&self.events, "test client events").unwrap().clone()
        }
    }

    impl BackupPartialWakeLockClient for TestClient {
        fn set_reference_counted(&self, value: bool) -> Result<(), String> {
            lock(&self.events, "test client events")?.push(Event::ReferenceCounted(value));
            Ok(())
        }

        fn acquire(&self) -> Result<(), String> {
            lock(&self.events, "test client events")?.push(Event::Acquired);
            Ok(())
        }

        fn release_with_flags(&self, flags: u32) -> Result<(), String> {
            lock(&self.events, "test client events")?.push(Event::Released(flags));
            Ok(())
        }

        fn set_work_source(
            &self,
            work_source: Option<BackupKeyValueWorkSource>,
        ) -> Result<(), String> {
            lock(&self.events, "test client events")?.push(Event::WorkSource(work_source));
            Ok(())
        }
    }

    struct TestPowerFactory {
        ready: AtomicBool,
        binding_ok: AtomicBool,
        requests: Mutex<Vec<RecordedRequest>>,
        clients: Mutex<Vec<Arc<TestClient>>>,
    }

    impl TestPowerFactory {
        fn new() -> Self {
            Self {
                ready: AtomicBool::new(true),
                binding_ok: AtomicBool::new(true),
                requests: Mutex::new(Vec::new()),
                clients: Mutex::new(Vec::new()),
            }
        }

        fn requests(&self) -> Vec<RecordedRequest> {
            lock(&self.requests, "test Power requests").unwrap().clone()
        }

        fn client(&self, index: usize) -> Arc<TestClient> {
            Arc::clone(&lock(&self.clients, "test Power clients").unwrap()[index])
        }
    }

    impl BackupPowerClientFactory for TestPowerFactory {
        fn is_power_ready(&self) -> Result<bool, String> {
            Ok(self.ready.load(Ordering::SeqCst))
        }

        fn assert_system_server_binding(&self) -> Result<(), String> {
            if self.binding_ok.load(Ordering::SeqCst) {
                Ok(())
            } else {
                Err("Power client was not bound as system_server".to_owned())
            }
        }

        fn create_partial_wake_lock_client(
            &self,
            request: BackupPowerWakeLockRequest,
        ) -> Result<Arc<dyn BackupPartialWakeLockClient>, String> {
            lock(&self.requests, "test Power requests")?.push(RecordedRequest {
                token: request.token.binder_token_identity(),
                user_id: request.user_id,
                operation_id: request.operation_id,
                operation: request.operation,
                flags: request.flags,
                tag: request.tag,
                package_name: request.package_name,
                work_source: request.work_source,
                history_tag: request.history_tag,
                display_id: request.display_id,
                reference_counted: request.reference_counted,
            });
            let client = Arc::new(TestClient::default());
            lock(&self.clients, "test Power clients")?.push(Arc::clone(&client));
            Ok(client)
        }
    }

    fn adapter() -> (
        BackupPowerWakeLockAdapter,
        Arc<TestHandler>,
        Arc<TestPowerFactory>,
    ) {
        let handler = Arc::new(TestHandler::new(73));
        let factory = Arc::new(TestPowerFactory::new());
        let adapter = BackupPowerWakeLockAdapter::new(BackupPowerWakeLockAdapterDependencies {
            handler: handler.clone(),
            power_clients: factory.clone(),
            tokens: Arc::new(TestTokenFactory::new()),
        });
        (adapter, handler, factory)
    }

    fn request(
        operation: BackupWakeLockOperation,
        operation_id: u64,
    ) -> BackupWakeLockAcquireRequest {
        BackupWakeLockAcquireRequest {
            user_id: 10,
            operation_id,
            operation,
        }
    }

    #[test]
    fn uses_exact_aosp_request_and_a_distinct_token_per_operation() {
        let (adapter, handler, factory) = adapter();
        let first = adapter
            .acquire_operation(request(BackupWakeLockOperation::UnifiedRestore, 1))
            .unwrap();
        let second = adapter
            .acquire_operation(request(BackupWakeLockOperation::UnifiedRestore, 2))
            .unwrap();
        let requests = factory.requests();
        assert_eq!(requests.len(), 2);
        assert_ne!(requests[0].token, requests[1].token);
        assert_eq!(first.generation(), requests[0].token);
        assert_eq!(second.generation(), requests[1].token);
        for request in &requests {
            assert_eq!(request.flags, PARTIAL_WAKE_LOCK);
            assert_eq!(request.tag, "*backup*-10-73");
            assert_eq!(request.package_name, SYSTEM_CONTEXT_PACKAGE);
            assert_eq!(request.work_source, None);
            assert_eq!(request.history_tag, None);
            assert_eq!(request.display_id, INVALID_DISPLAY);
            assert!(request.reference_counted);
        }
        assert!(handler.asserted.load(Ordering::SeqCst) >= 2);
        drop(first);
        drop(second);
        assert_eq!(
            factory.client(0).events()[..2],
            [Event::ReferenceCounted(true), Event::Acquired]
        );
    }

    #[test]
    fn unified_restore_effect_trait_acquires_and_releases_once() {
        let (adapter, _, factory) = adapter();
        let effects: &dyn BackupRestoreWakeLock = &adapter;
        assert!(effects.is_user_ready(10).unwrap());
        let mut lease = effects.acquire(10, 44).unwrap();
        lease.release().unwrap();
        lease.release().unwrap();
        assert_eq!(
            factory.client(0).events(),
            vec![
                Event::ReferenceCounted(true),
                Event::Acquired,
                Event::Released(0),
            ]
        );
    }

    #[test]
    fn late_generation_and_all_terminal_paths_do_not_double_release() {
        let (adapter, _, factory) = adapter();
        let mut lease = adapter
            .acquire_operation(request(BackupWakeLockOperation::FullTransportBackup, 6))
            .unwrap();
        let generation = lease.generation();
        assert_eq!(
            lease
                .release_if_generation(generation + 1, BackupWakeLockReleaseReason::TransportDied)
                .unwrap(),
            BackupWakeLockReleaseOutcome::IgnoredLateGeneration
        );
        assert_eq!(
            lease.release_for_timeout().unwrap(),
            BackupWakeLockReleaseOutcome::Released
        );
        assert_eq!(
            lease.release_for_cancel().unwrap(),
            BackupWakeLockReleaseOutcome::AlreadyReleased
        );
        assert_eq!(
            lease.release_for_transport_death().unwrap(),
            BackupWakeLockReleaseOutcome::AlreadyReleased
        );
        assert_eq!(
            lease.release_for_user_stop().unwrap(),
            BackupWakeLockReleaseOutcome::AlreadyReleased
        );
        assert_eq!(
            lease.release_for_submission_failure().unwrap(),
            BackupWakeLockReleaseOutcome::AlreadyReleased
        );
        assert_eq!(
            factory.client(0).events(),
            vec![
                Event::ReferenceCounted(true),
                Event::Acquired,
                // Backup timeout is a task timeout, not WakeLock.acquire(timeout).
                Event::Released(0),
            ]
        );
    }

    #[test]
    fn each_aosp_terminal_edge_releases_its_own_operation_once() {
        let (adapter, _, factory) = adapter();
        let terminal_edges: [ReleasePath; 6] = [
            BackupWakeLockLease::release_for_terminal,
            BackupWakeLockLease::release_for_cancel,
            BackupWakeLockLease::release_for_timeout,
            BackupWakeLockLease::release_for_transport_death,
            BackupWakeLockLease::release_for_user_stop,
            BackupWakeLockLease::release_for_submission_failure,
        ];
        for (index, release) in terminal_edges.iter().enumerate() {
            let mut lease = adapter
                .acquire_operation(request(
                    BackupWakeLockOperation::FullTransportBackup,
                    100 + index as u64,
                ))
                .unwrap();
            assert_eq!(
                release(&mut lease).unwrap(),
                BackupWakeLockReleaseOutcome::Released
            );
            assert_eq!(
                factory.client(index).events(),
                vec![
                    Event::ReferenceCounted(true),
                    Event::Acquired,
                    Event::Released(0),
                ]
            );
        }
    }

    #[test]
    fn kv_work_source_is_single_uid_and_cleared_in_finally() {
        let (adapter, _, factory) = adapter();
        let mut lease = adapter
            .acquire_operation(request(BackupWakeLockOperation::KeyValueBackup, 9))
            .unwrap();
        let body_error = lease
            .with_key_value_work_source(10_123, || Err::<(), _>("agent failed".to_owned()))
            .unwrap_err();
        assert_eq!(body_error, "agent failed");
        lease.release_for_terminal().unwrap();
        assert_eq!(
            factory.client(0).events(),
            vec![
                Event::ReferenceCounted(true),
                Event::Acquired,
                Event::WorkSource(Some(BackupKeyValueWorkSource { uid: 10_123 })),
                Event::WorkSource(None),
                Event::Released(0),
            ]
        );
    }

    #[test]
    fn terminal_release_clears_a_kv_source_left_by_a_failing_task() {
        let (adapter, _, factory) = adapter();
        let mut lease = adapter
            .acquire_operation(request(BackupWakeLockOperation::KeyValueBackup, 10))
            .unwrap();
        lease.set_key_value_work_source(10_124).unwrap();
        lease.release_for_submission_failure().unwrap();
        assert_eq!(
            factory.client(0).events(),
            vec![
                Event::ReferenceCounted(true),
                Event::Acquired,
                Event::WorkSource(Some(BackupKeyValueWorkSource { uid: 10_124 })),
                Event::WorkSource(None),
                Event::Released(0),
            ]
        );
    }

    #[test]
    fn non_kv_task_cannot_claim_an_app_work_source() {
        let (adapter, _, _) = adapter();
        let mut lease = adapter
            .acquire_operation(request(BackupWakeLockOperation::UnifiedRestore, 12))
            .unwrap();
        assert!(lease.set_key_value_work_source(10_123).is_err());
        lease.release_for_terminal().unwrap();
    }

    #[test]
    fn handler_or_identity_failure_is_fail_closed_before_handoff() {
        let (adapter, handler, factory) = adapter();
        handler.execute.store(false, Ordering::SeqCst);
        assert!(adapter
            .acquire_operation(request(BackupWakeLockOperation::UnifiedRestore, 14))
            .is_err());
        assert!(factory.requests().is_empty());

        handler.execute.store(true, Ordering::SeqCst);
        factory.binding_ok.store(false, Ordering::SeqCst);
        assert!(adapter
            .acquire_operation(request(BackupWakeLockOperation::UnifiedRestore, 15))
            .is_err());
        assert!(factory.requests().is_empty());
    }

    #[test]
    fn dropped_lease_uses_handler_terminal_path() {
        let (adapter, _, factory) = adapter();
        {
            let _lease = adapter
                .acquire_operation(request(
                    BackupWakeLockOperation::TransportInitialization,
                    17,
                ))
                .unwrap();
        }
        assert_eq!(
            factory.client(0).events(),
            vec![
                Event::ReferenceCounted(true),
                Event::Acquired,
                Event::Released(0),
            ]
        );
    }

    #[test]
    fn dropped_lease_after_handler_loss_uses_power_finalizer_cleanup() {
        let (adapter, handler, factory) = adapter();
        let lease = adapter
            .acquire_operation(request(BackupWakeLockOperation::TransportClear, 18))
            .unwrap();
        handler.execute.store(false, Ordering::SeqCst);
        drop(lease);
        assert_eq!(
            factory.client(0).events(),
            vec![
                Event::ReferenceCounted(true),
                Event::Acquired,
                Event::Released(0),
            ]
        );
    }
}
