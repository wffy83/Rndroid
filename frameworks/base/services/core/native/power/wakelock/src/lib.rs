// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 partial wake-lock authority.
//!
//! This crate is deliberately not a second PowerManagerService.  It owns the
//! partial-wake-lock records, Binder-token lifetime and accounting transitions;
//! the existing Power owner remains responsible for the global display,
//! auto-suspend and Power HAL state.  `PowerStateRecompute` is therefore a
//! required adapter to that owner's `updatePowerStateLocked()` path rather than
//! a local approximation of it.
//!
//! Every mutation is dispatched through the existing PowerManager handler by
//! `PowerHandler::run_sync`, then guarded by this authority's lock.  The
//! production adapter must execute the closure in the API-34 Power handler /
//! PowerManager lock topology; this crate neither creates a thread nor owns a
//! looper.

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

/// `PowerManager.PARTIAL_WAKE_LOCK`.
pub const PARTIAL_WAKE_LOCK: u32 = 0x0000_0001;
/// `PowerManager.WAKE_LOCK_LEVEL_MASK`.
pub const WAKE_LOCK_LEVEL_MASK: u32 = 0x0000_ffff;
/// `PowerManager.RELEASE_FLAG_WAIT_FOR_NO_PROXIMITY`.
pub const RELEASE_FLAG_WAIT_FOR_NO_PROXIMITY: u32 = 1;
/// `PowerManager.RELEASE_FLAG_TIMEOUT` (private client-side accounting flag).
pub const RELEASE_FLAG_TIMEOUT: u32 = 1 << 16;
/// `PowerManager.SYSTEM_WAKELOCK`.
pub const SYSTEM_WAKELOCK: u32 = 0x8000_0000;
/// `Display.INVALID_DISPLAY`.
pub const INVALID_DISPLAY: i32 = -1;
/// `PowerManagerService.DIRTY_WAKE_LOCKS`.
pub const DIRTY_WAKE_LOCKS: u32 = 1;
/// `PowerManagerService.WakeLocks` suspend-blocker identity.
pub const WAKE_LOCK_SUSPEND_BLOCKER: &str = "PowerManagerService.WakeLocks";

/// API-34 `Process.FIRST_APPLICATION_UID`.
pub const FIRST_APPLICATION_UID: u32 = 10_000;
/// API-34 `UserHandle.PER_USER_RANGE`.
pub const PER_USER_RANGE: u32 = 100_000;
/// API-34 `ActivityManager.PROCESS_STATE_BOUND_TOP`.
pub const PROCESS_STATE_BOUND_TOP: i32 = 3;
/// API-34 `ActivityManager.PROCESS_STATE_BOUND_FOREGROUND_SERVICE`.
pub const PROCESS_STATE_BOUND_FOREGROUND_SERVICE: i32 = 5;
/// API-34 `ActivityManager.PROCESS_STATE_RECEIVER`.
pub const PROCESS_STATE_RECEIVER: i32 = 11;
/// API-34 `ActivityManager.PROCESS_STATE_CACHED_EMPTY`.
pub const PROCESS_STATE_CACHED_EMPTY: i32 = 19;
/// API-34 `ActivityManager.PROCESS_STATE_NONEXISTENT`.
pub const PROCESS_STATE_NONEXISTENT: i32 = 20;

pub type Result<T> = std::result::Result<T, PartialWakeLockError>;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PartialWakeLockError {
    NotReady(&'static str),
    PermissionDenied(String),
    IllegalArgument(String),
    IllegalState(String),
    Handler(String),
    HandlerDidNotRun,
    External {
        component: &'static str,
        message: String,
    },
    Faulted(String),
    UnderLocked(String),
    LockPoisoned,
    ClientFaulted,
}

impl fmt::Display for PartialWakeLockError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotReady(name) => write!(formatter, "not ready: {name}"),
            Self::PermissionDenied(permission) => {
                write!(formatter, "permission denied: {permission}")
            }
            Self::IllegalArgument(message) => write!(formatter, "illegal argument: {message}"),
            Self::IllegalState(message) => write!(formatter, "illegal state: {message}"),
            Self::Handler(message) => write!(formatter, "power handler failed: {message}"),
            Self::HandlerDidNotRun => {
                write!(formatter, "power handler returned without running work")
            }
            Self::External { component, message } => {
                write!(formatter, "{component} failed: {message}")
            }
            Self::Faulted(message) => write!(formatter, "wake-lock authority faulted: {message}"),
            Self::UnderLocked(tag) => write!(formatter, "wake lock under-locked: {tag}"),
            Self::LockPoisoned => write!(formatter, "wake-lock authority lock poisoned"),
            Self::ClientFaulted => write!(formatter, "wake-lock client is faulted"),
        }
    }
}

impl std::error::Error for PartialWakeLockError {}

/// Binder caller identity captured by the Binder-facing Power adapter before it
/// clears calling identity, matching `Binder.getCallingUid()/getCallingPid()`.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct CallerIdentity {
    pub uid: u32,
    pub pid: i32,
}

/// Stable identity of an `IBinder` wake-lock token.  The Binder adapter must
/// derive this from the actual binder object, not from a tag or package name.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct BinderTokenId(pub u64);

/// The narrow token contract used by this owner.  Keeping the actual token in
/// the request keeps it alive while a client object exists; the map is keyed by
/// its stable Binder identity.
pub trait BinderToken: Send + Sync {
    fn token_id(&self) -> BinderTokenId;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkSourceEntry {
    pub uid: u32,
    pub package_name: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkChainNode {
    pub uid: u32,
    pub tag: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkChain {
    pub nodes: Vec<WorkChainNode>,
}

/// Rust representation of API-34 `WorkSource`, including work chains.  It is
/// intentionally not normalized or re-sorted: equality follows the serialized
/// source order used by `WorkSource.equals`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkSource {
    pub entries: Vec<WorkSourceEntry>,
    pub chains: Vec<WorkChain>,
}

impl WorkSource {
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty() && self.chains.is_empty()
    }

    fn normalize(self) -> Option<Self> {
        (!self.is_empty()).then_some(self)
    }

    fn with_system_wakelock_owner(mut self, caller: CallerIdentity, package_name: String) -> Self {
        // `new WorkSource(callerUid, packageName).add(ws)` uses WorkSource's
        // canonical uid/name order and deduplicates entries/chains.  Preserve
        // that accounting identity rather than merely prepending an entry.
        self.entries.push(WorkSourceEntry {
            uid: caller.uid,
            package_name: Some(package_name),
        });
        self.entries.sort_by(|left, right| {
            left.uid
                .cmp(&right.uid)
                .then_with(|| left.package_name.cmp(&right.package_name))
        });
        self.entries.dedup();
        let mut unique_chains = Vec::new();
        for chain in self.chains {
            if !unique_chains.contains(&chain) {
                unique_chains.push(chain);
            }
        }
        self.chains = unique_chains;
        self
    }
}

/// The partial subset of `IPowerManager.acquireWakeLock`.
#[derive(Clone)]
pub struct PartialWakeLockRequest {
    pub token: Arc<dyn BinderToken>,
    pub flags: u32,
    pub tag: String,
    pub package_name: String,
    pub work_source: Option<WorkSource>,
    pub history_tag: Option<String>,
    pub display_id: i32,
}

impl fmt::Debug for PartialWakeLockRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PartialWakeLockRequest")
            .field("token", &self.token.token_id())
            .field("flags", &format_args!("{:#x}", self.flags))
            .field("tag", &self.tag)
            .field("package_name", &self.package_name)
            .field("work_source", &self.work_source)
            .field("history_tag", &self.history_tag)
            .field("display_id", &self.display_id)
            .finish()
    }
}

impl PartialWakeLockRequest {
    fn normalized(mut self) -> Self {
        self.work_source = self.work_source.take().and_then(WorkSource::normalize);
        self
    }

    fn token_id(&self) -> BinderTokenId {
        self.token.token_id()
    }
}

/// Stable accounting record passed to Notifier, BatteryStats and AppOps
/// adapters.  It is a value snapshot so adapters cannot mutate authority state.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PartialWakeLockInfo {
    pub token: BinderTokenId,
    pub flags: u32,
    pub tag: String,
    pub package_name: String,
    pub work_source: Option<WorkSource>,
    pub history_tag: Option<String>,
    pub display_id: i32,
    pub owner_uid: u32,
    pub owner_pid: i32,
    pub disabled: bool,
    pub notified_acquired: bool,
}

/// The exact partial-lock input to the existing global Power owner.  Its
/// adapter must call the API-34 `updatePowerStateLocked()` path while the Power
/// lock is held.  That path owns the ordering: disable auto-suspend when
/// needed; acquire wake/display blockers; update Power HAL; release blockers;
/// re-enable auto-suspend.  This partial authority must not recreate display or
/// HAL state locally.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WakeLockPowerState {
    pub dirty: u32,
    pub has_enabled_partial_wake_lock: bool,
    pub wait_for_negative_proximity: bool,
    pub wake_lock_suspend_blocker: &'static str,
}

/// The API-34 cached/idle policy inputs that affect PARTIAL_WAKE_LOCK.  They
/// are supplied by the existing Power owner; there is intentionally no default
/// policy that could accidentally permit a wake lock.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PartialWakeLockPolicy {
    pub no_cached_wake_locks: bool,
    pub force_suspend_active: bool,
    pub device_idle: bool,
    pub device_idle_whitelist: BTreeSet<u32>,
    pub device_idle_temp_whitelist: BTreeSet<u32>,
    pub low_power_standby_active: bool,
    pub low_power_standby_allowlist: BTreeSet<u32>,
}

/// Executes closure work synchronously on the existing PowerManager handler.
/// It must run the closure before returning successfully.  It must not create a
/// new looper or worker thread for this authority.
pub trait PowerHandler: Send + Sync {
    fn run_sync(&self, operation: Box<dyn FnOnce() + Send>) -> std::result::Result<(), String>;
}

/// `WAKE_LOCK` and `UPDATE_DEVICE_STATS` permission enforcement.  Both methods
/// are required so there is no permissive/no-op constructor path.
pub trait WakeLockPermissions: Send + Sync {
    fn enforce_wake_lock(&self, caller: CallerIdentity) -> std::result::Result<(), String>;
    fn enforce_update_device_stats(
        &self,
        caller: CallerIdentity,
    ) -> std::result::Result<(), String>;
    fn enforce_device_power(&self, caller: CallerIdentity) -> std::result::Result<(), String>;
}

/// Captures `Process.myUid()/myPid()` for the `SYSTEM_WAKELOCK` branch after
/// the Binder caller is attributed into WorkSource.  It is separate from
/// `CallerIdentity`, so a caller cannot assert system-server ownership.
pub trait SystemServerIdentity: Send + Sync {
    fn identity(&self) -> std::result::Result<CallerIdentity, String>;
}

/// API-34 `DisplayManagerInternal` validation for a non-invalid display id.
pub trait WakeLockDisplayAccess: Send + Sync {
    fn validate_display_access(
        &self,
        caller: CallerIdentity,
        display_id: i32,
    ) -> std::result::Result<(), String>;
}

/// A linked Binder death recipient.  Explicit release must unlink it before
/// deleting the record; a death callback removes the record without unlinking
/// again, exactly as `WakeLock.binderDied()` does.
pub trait BinderDeathLink: Send {
    fn unlink(self: Box<Self>) -> std::result::Result<(), String>;
}

pub trait BinderDeathRegistry: Send + Sync {
    /// Return an error for a token that is already dead.  Implementations must
    /// not synchronously invoke `callback` before returning success.
    fn link_to_death(
        &self,
        token: &dyn BinderToken,
        callback: Box<dyn FnOnce() + Send>,
    ) -> std::result::Result<Box<dyn BinderDeathLink>, String>;
}

/// Notifier-facing state transitions.  BatteryStats/AppOps remain separate
/// required traits below to retain API-34 accounting order in this owner.
pub trait WakeLockNotifier: Send + Sync {
    fn on_wake_lock_acquired(&self, lock: &PartialWakeLockInfo) -> std::result::Result<(), String>;
    fn on_wake_lock_released(&self, lock: &PartialWakeLockInfo) -> std::result::Result<(), String>;
    fn on_wake_lock_changing(
        &self,
        old: &PartialWakeLockInfo,
        new: &PartialWakeLockInfo,
    ) -> std::result::Result<(), String>;
}

/// BatteryStats wake-lock accounting.  `note_change_from_source` is used only
/// for the API-34 source-to-source fast path; all other changes are a stop then
/// start sequence.
pub trait WakeLockBatteryStats: Send + Sync {
    fn note_start_wake_lock(&self, lock: &PartialWakeLockInfo) -> std::result::Result<(), String>;
    fn note_stop_wake_lock(&self, lock: &PartialWakeLockInfo) -> std::result::Result<(), String>;
    fn note_change_wake_lock_from_source(
        &self,
        old: &PartialWakeLockInfo,
        new: &PartialWakeLockInfo,
    ) -> std::result::Result<(), String>;
}

/// AppOps is started/finished only for owner-attributed locks.  WorkSource
/// locks are accounted through BatteryStats' source APIs instead.
pub trait WakeLockAppOps: Send + Sync {
    fn start_wake_lock(
        &self,
        owner_uid: u32,
        package_name: &str,
    ) -> std::result::Result<(), String>;
    fn finish_wake_lock(
        &self,
        owner_uid: u32,
        package_name: &str,
    ) -> std::result::Result<(), String>;
}

/// Required bridge to the real NativeWrapper / suspend-blocker / Power HAL
/// owner.  The adapter receives only the partial summary and must run the real
/// global recomputation, not report success without doing so.
pub trait PowerStateRecompute: Send + Sync {
    fn recompute_wake_lock_power_state(
        &self,
        state: WakeLockPowerState,
    ) -> std::result::Result<(), String>;
}

/// All external dependencies are mandatory.  There is intentionally neither a
/// `Default` implementation nor a success-returning test/product fallback.
pub struct PartialWakeLockDependencies {
    pub power_handler: Arc<dyn PowerHandler>,
    pub permissions: Arc<dyn WakeLockPermissions>,
    pub system_server_identity: Arc<dyn SystemServerIdentity>,
    pub display_access: Arc<dyn WakeLockDisplayAccess>,
    pub death_registry: Arc<dyn BinderDeathRegistry>,
    pub notifier: Arc<dyn WakeLockNotifier>,
    pub battery_stats: Arc<dyn WakeLockBatteryStats>,
    pub app_ops: Arc<dyn WakeLockAppOps>,
    pub power_state: Arc<dyn PowerStateRecompute>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct UidState {
    proc_state: i32,
    active: bool,
    wake_lock_count: u32,
}

impl UidState {
    fn nonexistent() -> Self {
        Self {
            proc_state: PROCESS_STATE_NONEXISTENT,
            active: false,
            wake_lock_count: 0,
        }
    }

    fn cached_empty_active() -> Self {
        Self {
            proc_state: PROCESS_STATE_CACHED_EMPTY,
            active: true,
            wake_lock_count: 0,
        }
    }
}

struct WakeLockRecord {
    request: PartialWakeLockRequest,
    owner: CallerIdentity,
    disabled: bool,
    notified_acquired: bool,
    death_link: Option<Box<dyn BinderDeathLink>>,
}

impl WakeLockRecord {
    fn info(&self) -> PartialWakeLockInfo {
        PartialWakeLockInfo {
            token: self.request.token_id(),
            flags: self.request.flags,
            tag: self.request.tag.clone(),
            package_name: self.request.package_name.clone(),
            work_source: self.request.work_source.clone(),
            history_tag: self.request.history_tag.clone(),
            display_id: self.request.display_id,
            owner_uid: self.owner.uid,
            owner_pid: self.owner.pid,
            disabled: self.disabled,
            notified_acquired: self.notified_acquired,
        }
    }
}

struct AuthorityState {
    system_ready: bool,
    policy: PartialWakeLockPolicy,
    wake_locks: BTreeMap<BinderTokenId, WakeLockRecord>,
    uid_states: BTreeMap<u32, UidState>,
    dirty: u32,
    wait_for_negative_proximity: bool,
    uids_changing: bool,
    uids_changed: bool,
    fault: Option<String>,
}

impl AuthorityState {
    fn power_state(&self) -> WakeLockPowerState {
        WakeLockPowerState {
            dirty: self.dirty,
            has_enabled_partial_wake_lock: self.wake_locks.values().any(|record| !record.disabled),
            wait_for_negative_proximity: self.wait_for_negative_proximity,
            wake_lock_suspend_blocker: WAKE_LOCK_SUSPEND_BLOCKER,
        }
    }
}

/// Read-only test and integration inspection view.  It intentionally exposes
/// no mutable state and preserves Binder-token ordering.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PartialWakeLockSnapshot {
    pub system_ready: bool,
    pub dirty: u32,
    pub wait_for_negative_proximity: bool,
    pub fault: Option<String>,
    pub wake_locks: Vec<PartialWakeLockInfo>,
}

/// The shared partial wake-lock authority.  It is constructed once by the
/// PowerManager owner and can issue many bound in-process client ports without
/// giving those clients access to Power state.
pub struct PartialWakeLockAuthority {
    dependencies: PartialWakeLockDependencies,
    state: Mutex<AuthorityState>,
}

impl PartialWakeLockAuthority {
    pub fn new(
        dependencies: PartialWakeLockDependencies,
        initial_policy: PartialWakeLockPolicy,
    ) -> Arc<Self> {
        Arc::new(Self {
            dependencies,
            state: Mutex::new(AuthorityState {
                system_ready: false,
                policy: initial_policy,
                wake_locks: BTreeMap::new(),
                uid_states: BTreeMap::new(),
                dirty: 0,
                wait_for_negative_proximity: false,
                uids_changing: false,
                uids_changed: false,
                fault: None,
            }),
        })
    }

    /// Creates a port whose caller identity is fixed by the Binder/Power
    /// adapter.  Backup obtains one of these ports and still supplies its own
    /// tag and Binder token; it cannot create or share Power state.
    pub fn bind_client(self: &Arc<Self>, caller: CallerIdentity) -> Arc<BoundPartialWakeLockPort> {
        Arc::new(BoundPartialWakeLockPort {
            authority: Arc::clone(self),
            caller,
        })
    }

    /// Equivalent lifecycle edge to `PowerManagerService.systemReady()`.  It
    /// deliberately does not synthesize a notifier success path before all
    /// mandatory dependencies are installed.
    pub fn system_ready(self: &Arc<Self>) -> Result<()> {
        self.on_power_handler(|authority| authority.system_ready_on_handler())
    }

    pub fn acquire(
        self: &Arc<Self>,
        caller: CallerIdentity,
        request: PartialWakeLockRequest,
    ) -> Result<()> {
        let (owner, request) = self.prepare_acquire_request(caller, request)?;
        self.on_power_handler(move |authority| authority.acquire_on_handler(owner, request))
    }

    pub fn release(
        self: &Arc<Self>,
        caller: CallerIdentity,
        token: BinderTokenId,
        flags: u32,
    ) -> Result<()> {
        self.require_wake_lock_permission(caller)?;
        self.on_power_handler(move |authority| {
            authority.release_on_handler(token, flags, ReleaseOrigin::Explicit)
        })
    }

    pub fn update_work_source(
        self: &Arc<Self>,
        caller: CallerIdentity,
        token: BinderTokenId,
        work_source: Option<WorkSource>,
        history_tag: Option<String>,
    ) -> Result<()> {
        self.require_wake_lock_permission(caller)?;
        let work_source = work_source.and_then(WorkSource::normalize);
        if work_source.is_some() {
            self.require_update_device_stats_permission(caller)?;
        }
        self.on_power_handler(move |authority| {
            authority.update_work_source_on_handler(caller, token, work_source, history_tag)
        })
    }

    /// Mirrors `PowerManagerInternal.startUidChanges()` so AMS can batch its
    /// UID callbacks without creating an extra Power worker.
    pub fn start_uid_changes(self: &Arc<Self>) -> Result<()> {
        self.on_power_handler(|authority| {
            authority.state_lock()?.uids_changing = true;
            Ok(())
        })
    }

    /// Mirrors `PowerManagerInternal.finishUidChanges()`.
    pub fn finish_uid_changes(self: &Arc<Self>) -> Result<()> {
        self.on_power_handler(|authority| {
            let should_update = {
                let mut state = authority.state_lock()?;
                state.uids_changing = false;
                std::mem::take(&mut state.uids_changed)
            };
            if should_update {
                authority.update_disabled_states_on_handler()?;
            }
            Ok(())
        })
    }

    /// `PowerManagerInternal.updateUidProcState` from AMS.
    pub fn update_uid_proc_state(self: &Arc<Self>, uid: u32, proc_state: i32) -> Result<()> {
        self.on_power_handler(move |authority| {
            let should_update = {
                let mut state = authority.state_lock()?;
                let device_idle = state.policy.device_idle;
                let low_power_standby = state.policy.low_power_standby_active;
                let uid_state = state
                    .uid_states
                    .entry(uid)
                    .or_insert_with(UidState::nonexistent);
                let old_should_allow = uid_state.proc_state <= PROCESS_STATE_RECEIVER;
                uid_state.proc_state = proc_state;
                let relevant = uid_state.wake_lock_count > 0
                    && (device_idle
                        || low_power_standby
                        || (!uid_state.active
                            && (old_should_allow != (proc_state <= PROCESS_STATE_RECEIVER))));
                authority.defer_uid_change_if_batched_locked(&mut state, relevant)
            };
            if should_update {
                authority.update_disabled_states_on_handler()?;
            }
            Ok(())
        })
    }

    /// `PowerManagerInternal.uidActive` from AMS.
    pub fn uid_active(self: &Arc<Self>, uid: u32) -> Result<()> {
        self.set_uid_active(uid, true)
    }

    /// `PowerManagerInternal.uidIdle` from AMS.
    pub fn uid_idle(self: &Arc<Self>, uid: u32) -> Result<()> {
        self.set_uid_active(uid, false)
    }

    /// `PowerManagerInternal.uidGone` from AMS.  UID disappearance changes
    /// cached/idle eligibility; actual wake-lock destruction is still driven by
    /// the Binder token death recipient below.
    pub fn uid_gone(self: &Arc<Self>, uid: u32) -> Result<()> {
        self.on_power_handler(move |authority| {
            let should_update = {
                let mut state = authority.state_lock()?;
                let relevant = state
                    .uid_states
                    .remove(&uid)
                    .map(|uid_state| uid_state.wake_lock_count > 0)
                    .unwrap_or(false);
                let policy_requires_update =
                    state.policy.device_idle || state.policy.low_power_standby_active;
                authority.defer_uid_change_if_batched_locked(
                    &mut state,
                    relevant && policy_requires_update,
                )
            };
            if should_update {
                authority.update_disabled_states_on_handler()?;
            }
            Ok(())
        })
    }

    /// Called only by the user-stop lifecycle adapter after it has begun
    /// stopping that user's processes.  It treats their client Binder tokens as
    /// dead, giving the same exact-once release path even if a Binder death
    /// callback is delayed.
    pub fn user_stopped(self: &Arc<Self>, user_id: u32) -> Result<()> {
        self.on_power_handler(move |authority| authority.user_stopped_on_handler(user_id))
    }

    /// Replaces all supplied API-34 partial-lock policy inputs and drives the
    /// same disabled/enabled transition accounting as UID changes.
    pub fn replace_policy(self: &Arc<Self>, policy: PartialWakeLockPolicy) -> Result<()> {
        self.on_power_handler(move |authority| {
            authority.state_lock()?.policy = policy;
            authority.update_disabled_states_on_handler()
        })
    }

    pub fn snapshot(self: &Arc<Self>) -> Result<PartialWakeLockSnapshot> {
        self.on_power_handler(|authority| {
            let state = authority.state_lock()?;
            Ok(PartialWakeLockSnapshot {
                system_ready: state.system_ready,
                dirty: state.dirty,
                wait_for_negative_proximity: state.wait_for_negative_proximity,
                fault: state.fault.clone(),
                wake_locks: state
                    .wake_locks
                    .values()
                    .map(WakeLockRecord::info)
                    .collect(),
            })
        })
    }

    fn system_ready_on_handler(&self) -> Result<()> {
        let mut state = self.state_lock()?;
        if state.system_ready {
            return Ok(());
        }
        state.system_ready = true;
        if !state.wake_locks.is_empty() {
            state.dirty |= DIRTY_WAKE_LOCKS;
        }
        let needs_recompute = state.dirty != 0;
        drop(state);
        if needs_recompute {
            self.recompute_power_state_on_handler()?;
        }
        Ok(())
    }

    fn prepare_acquire_request(
        &self,
        caller: CallerIdentity,
        request: PartialWakeLockRequest,
    ) -> Result<(CallerIdentity, PartialWakeLockRequest)> {
        self.require_wake_lock_permission(caller)?;
        if request.flags & WAKE_LOCK_LEVEL_MASK != PARTIAL_WAKE_LOCK {
            return Err(PartialWakeLockError::IllegalArgument(
                "partial wake-lock authority only accepts PARTIAL_WAKE_LOCK".into(),
            ));
        }
        if request
            .work_source
            .as_ref()
            .map_or(false, |source| !source.is_empty())
        {
            self.require_update_device_stats_permission(caller)?;
        }
        let mut request = request.normalized();
        let owner = if request.flags & SYSTEM_WAKELOCK != 0 {
            self.require_device_power_permission(caller)?;
            let work_source = request
                .work_source
                .take()
                .unwrap_or_else(|| WorkSource {
                    entries: Vec::new(),
                    chains: Vec::new(),
                })
                .with_system_wakelock_owner(caller, request.package_name.clone());
            request.work_source = Some(work_source);
            self.dependencies
                .system_server_identity
                .identity()
                .map_err(|message| PartialWakeLockError::External {
                    component: "Process.myUid/myPid",
                    message,
                })?
        } else {
            caller
        };
        if request.display_id != INVALID_DISPLAY {
            self.dependencies
                .display_access
                .validate_display_access(owner, request.display_id)
                .map_err(|message| PartialWakeLockError::External {
                    component: "DisplayManagerInternal",
                    message,
                })?;
        }
        Ok((owner, request))
    }

    fn require_wake_lock_permission(&self, caller: CallerIdentity) -> Result<()> {
        self.dependencies
            .permissions
            .enforce_wake_lock(caller)
            .map_err(PartialWakeLockError::PermissionDenied)
    }

    fn require_update_device_stats_permission(&self, caller: CallerIdentity) -> Result<()> {
        self.dependencies
            .permissions
            .enforce_update_device_stats(caller)
            .map_err(PartialWakeLockError::PermissionDenied)
    }

    fn require_device_power_permission(&self, caller: CallerIdentity) -> Result<()> {
        self.dependencies
            .permissions
            .enforce_device_power(caller)
            .map_err(PartialWakeLockError::PermissionDenied)
    }

    fn acquire_on_handler(
        self: &Arc<Self>,
        caller: CallerIdentity,
        request: PartialWakeLockRequest,
    ) -> Result<()> {
        let token = request.token_id();
        {
            let state = self.state_lock()?;
            self.ensure_accepting_acquires_locked(&state)?;
        }

        let existing = {
            let state = self.state_lock()?;
            state.wake_locks.contains_key(&token)
        };
        if existing {
            return self.update_existing_acquire_on_handler(caller, request);
        }

        let weak: Weak<Self> = Arc::downgrade(self);
        let death = self
            .dependencies
            .death_registry
            .link_to_death(
                request.token.as_ref(),
                Box::new(move || {
                    if let Some(authority) = weak.upgrade() {
                        let _ = authority.binder_died(token);
                    }
                }),
            )
            .map_err(|message| {
                PartialWakeLockError::IllegalState(format!(
                    "wake-lock token is already dead: {message}"
                ))
            })?;

        let (info, should_notify) = {
            let mut state = self.state_lock()?;
            self.ensure_accepting_acquires_locked(&state)?;
            // A death callback cannot race this point because it is dispatched
            // through the same Power handler.  If a bad adapter did invoke it
            // inline, reject rather than installing a stale record.
            if state.wake_locks.contains_key(&token) {
                return Err(PartialWakeLockError::IllegalState(
                    "wake-lock token appeared while linking death recipient".into(),
                ));
            }
            let uid_state = state
                .uid_states
                .entry(caller.uid)
                .or_insert_with(UidState::nonexistent);
            uid_state.wake_lock_count =
                uid_state.wake_lock_count.checked_add(1).ok_or_else(|| {
                    PartialWakeLockError::IllegalState("wake-lock count overflow".into())
                })?;
            let disabled = Self::wake_lock_should_be_disabled(&state, caller.uid);
            let record = WakeLockRecord {
                request,
                owner: caller,
                disabled,
                notified_acquired: false,
                death_link: Some(death),
            };
            let mut info = record.info();
            // The service marks `mNotifiedAcquired` immediately before it
            // invokes Notifier; expose the same event state without claiming
            // accounting success in stored state until the required adapters
            // have completed.
            info.notified_acquired = !disabled;
            state.wake_locks.insert(token, record);
            state.dirty |= DIRTY_WAKE_LOCKS;
            (info, !disabled)
        };

        // API-34 intentionally does this before acquisition accounting so the
        // kernel blocker is already held before BatteryStats/AppOps sees it.
        self.recompute_power_state_on_handler()?;
        if should_notify {
            self.dispatch_acquired(&info)?;
            self.mark_notified_acquired(token, true)?;
        }
        Ok(())
    }

    fn update_existing_acquire_on_handler(
        &self,
        caller: CallerIdentity,
        request: PartialWakeLockRequest,
    ) -> Result<()> {
        let token = request.token_id();
        let change = {
            let mut state = self.state_lock()?;
            self.ensure_accepting_acquires_locked(&state)?;
            let record = state.wake_locks.get_mut(&token).ok_or_else(|| {
                PartialWakeLockError::IllegalState("wake-lock disappeared during acquire".into())
            })?;
            if record.owner != caller || record.request.package_name != request.package_name {
                return Err(PartialWakeLockError::IllegalState(
                    "existing wake-lock owner, pid, or package changed".into(),
                ));
            }

            // API-34 WakeLock.hasSameProperties intentionally ignores
            // historyTag and displayId.  A same-properties duplicate does not
            // update either one; a mismatch updates flags/tag/worksource/history
            // but retains the original display association.
            let same_properties = record.request.flags == request.flags
                && record.request.tag == request.tag
                && record.request.work_source == request.work_source;
            if same_properties {
                None
            } else {
                let old = record.info();
                record.request.flags = request.flags;
                record.request.tag = request.tag;
                record.request.work_source = request.work_source;
                record.request.history_tag = request.history_tag;
                let new = record.info();
                let notified = record.notified_acquired;
                state.dirty |= DIRTY_WAKE_LOCKS;
                Some((old, new, notified))
            }
        };
        let Some((old, new, notified)) = change else {
            return Ok(());
        };
        // `notifyWakeLockChangingLocked` precedes dirty/recompute in API-34.
        if notified {
            self.dispatch_changing(&old, &new)?;
        }
        self.recompute_power_state_on_handler()
    }

    fn update_work_source_on_handler(
        &self,
        caller: CallerIdentity,
        token: BinderTokenId,
        work_source: Option<WorkSource>,
        history_tag: Option<String>,
    ) -> Result<()> {
        let change = {
            let mut state = self.state_lock()?;
            self.ensure_accepting_acquires_locked(&state)?;
            let record = state.wake_locks.get_mut(&token).ok_or_else(|| {
                PartialWakeLockError::IllegalArgument(format!(
                    "wake lock not active: {} from uid {}",
                    token.0, caller.uid
                ))
            })?;
            // API-34 tests only WorkSource equality here.  A history-only
            // update is intentionally ignored.
            if record.request.work_source == work_source {
                None
            } else {
                let old = record.info();
                record.request.work_source = work_source;
                record.request.history_tag = history_tag;
                let new = record.info();
                Some((old, new, record.notified_acquired))
            }
        };
        if let Some((old, new, notified)) = change {
            if notified {
                self.dispatch_changing(&old, &new)?;
            }
        }
        Ok(())
    }

    fn set_uid_active(self: &Arc<Self>, uid: u32, active: bool) -> Result<()> {
        self.on_power_handler(move |authority| {
            let should_update = {
                let mut state = authority.state_lock()?;
                if active {
                    let uid_state = state
                        .uid_states
                        .entry(uid)
                        .or_insert_with(UidState::cached_empty_active);
                    uid_state.active = true;
                    let relevant = uid_state.wake_lock_count > 0;
                    authority.defer_uid_change_if_batched_locked(&mut state, relevant)
                } else if let Some(uid_state) = state.uid_states.get_mut(&uid) {
                    uid_state.active = false;
                    let relevant = uid_state.wake_lock_count > 0;
                    authority.defer_uid_change_if_batched_locked(&mut state, relevant)
                } else {
                    false
                }
            };
            if should_update {
                authority.update_disabled_states_on_handler()?;
            }
            Ok(())
        })
    }

    fn binder_died(self: &Arc<Self>, token: BinderTokenId) -> Result<()> {
        self.on_power_handler(move |authority| {
            authority.release_on_handler(token, 0, ReleaseOrigin::BinderDeath)
        })
    }

    fn user_stopped_on_handler(&self, user_id: u32) -> Result<()> {
        let tokens = {
            let state = self.state_lock()?;
            state
                .wake_locks
                .iter()
                .filter_map(|(token, record)| {
                    (record.owner.uid / PER_USER_RANGE == user_id).then_some(*token)
                })
                .collect::<Vec<_>>()
        };
        let mut first_error = None;
        for token in tokens {
            if let Err(error) = self.release_on_handler(token, 0, ReleaseOrigin::UserStopped) {
                if first_error.is_none() {
                    first_error = Some(error);
                }
            }
        }
        first_error.map_or(Ok(()), Err)
    }

    fn release_on_handler(
        &self,
        token: BinderTokenId,
        flags: u32,
        origin: ReleaseOrigin,
    ) -> Result<()> {
        // Explicit release and a forced user-stop unlink first, as
        // WakeLock.releaseWakeLockInternal does.  A Binder death callback has
        // already unlinked itself and must never do that twice.
        let death_link = if origin != ReleaseOrigin::BinderDeath {
            let mut state = self.state_lock()?;
            match state.wake_locks.get_mut(&token) {
                Some(record) => record.death_link.take(),
                None => return Ok(()),
            }
        } else {
            None
        };

        let mut first_error = death_link.and_then(|link| {
            link.unlink()
                .err()
                .map(|message| PartialWakeLockError::External {
                    component: "IBinder.unlinkToDeath",
                    message,
                })
        });

        let released = {
            let mut state = self.state_lock()?;
            let owner_uid = match state.wake_locks.get(&token) {
                Some(record) => record.owner.uid,
                None => return first_error.map_or(Ok(()), Err),
            };
            if let Some(uid_state) = state.uid_states.get(&owner_uid) {
                if uid_state.wake_lock_count == 0 {
                    return Err(PartialWakeLockError::IllegalState(
                        "wake-lock uid count underflow".into(),
                    ));
                }
            }
            let Some(record) = state.wake_locks.remove(&token) else {
                return first_error.map_or(Ok(()), Err);
            };
            if flags & RELEASE_FLAG_WAIT_FOR_NO_PROXIMITY != 0 {
                state.wait_for_negative_proximity = true;
            }
            let should_remove_uid = if let Some(uid_state) = state.uid_states.get_mut(&owner_uid) {
                uid_state.wake_lock_count -= 1;
                uid_state.wake_lock_count == 0 && uid_state.proc_state == PROCESS_STATE_NONEXISTENT
            } else {
                false
            };
            if should_remove_uid {
                state.uid_states.remove(&owner_uid);
            }
            state.dirty |= DIRTY_WAKE_LOCKS;
            (record.info(), record.notified_acquired)
        };

        // API-34 accounting release precedes the dirty power-state recompute.
        if released.1 {
            if let Err(error) = self.dispatch_released(&released.0) {
                if first_error.is_none() {
                    first_error = Some(error);
                }
            }
        }
        if let Err(error) = self.recompute_power_state_on_handler() {
            if first_error.is_none() {
                first_error = Some(error);
            }
        }
        first_error.map_or(Ok(()), Err)
    }

    fn update_disabled_states_on_handler(&self) -> Result<()> {
        let transitions = {
            let mut state = self.state_lock()?;
            self.ensure_ready_locked(&state)?;
            let tokens = state.wake_locks.keys().copied().collect::<Vec<_>>();
            let mut transitions = Vec::new();
            for token in tokens {
                let (owner_uid, old_disabled) = match state.wake_locks.get(&token) {
                    Some(record) => (record.owner.uid, record.disabled),
                    None => continue,
                };
                let disabled = Self::wake_lock_should_be_disabled(&state, owner_uid);
                if disabled == old_disabled {
                    continue;
                }
                let record = match state.wake_locks.get_mut(&token) {
                    Some(record) => record,
                    None => continue,
                };
                record.disabled = disabled;
                let was_notified = record.notified_acquired;
                if disabled && was_notified {
                    record.notified_acquired = false;
                    transitions.push((Transition::Released, record.info()));
                } else if !disabled && !was_notified {
                    record.notified_acquired = true;
                    transitions.push((Transition::Acquired, record.info()));
                }
            }
            if !transitions.is_empty() {
                state.dirty |= DIRTY_WAKE_LOCKS;
            }
            transitions
        };

        let mut first_error = None;
        for (transition, info) in transitions {
            let result = match transition {
                Transition::Acquired => self.dispatch_acquired(&info),
                Transition::Released => self.dispatch_released(&info),
            };
            if let Err(error) = result {
                if first_error.is_none() {
                    first_error = Some(error);
                }
            }
        }
        if let Err(error) = self.recompute_power_state_on_handler() {
            if first_error.is_none() {
                first_error = Some(error);
            }
        }
        first_error.map_or(Ok(()), Err)
    }

    fn dispatch_acquired(&self, info: &PartialWakeLockInfo) -> Result<()> {
        self.dependencies
            .notifier
            .on_wake_lock_acquired(info)
            .map_err(|message| self.fail_closed("Notifier.onWakeLockAcquired", message))?;
        self.dependencies
            .battery_stats
            .note_start_wake_lock(info)
            .map_err(|message| self.fail_closed("BatteryStats.noteStartWakelock", message))?;
        if info.work_source.is_none() {
            self.dependencies
                .app_ops
                .start_wake_lock(info.owner_uid, &info.package_name)
                .map_err(|message| self.fail_closed("AppOps.startOpNoThrow(WAKE_LOCK)", message))?;
        }
        Ok(())
    }

    fn dispatch_released(&self, info: &PartialWakeLockInfo) -> Result<()> {
        self.dependencies
            .notifier
            .on_wake_lock_released(info)
            .map_err(|message| self.fail_closed("Notifier.onWakeLockReleased", message))?;
        self.dependencies
            .battery_stats
            .note_stop_wake_lock(info)
            .map_err(|message| self.fail_closed("BatteryStats.noteStopWakelock", message))?;
        if info.work_source.is_none() {
            self.dependencies
                .app_ops
                .finish_wake_lock(info.owner_uid, &info.package_name)
                .map_err(|message| self.fail_closed("AppOps.finishOp(WAKE_LOCK)", message))?;
        }
        Ok(())
    }

    fn dispatch_changing(
        &self,
        old: &PartialWakeLockInfo,
        new: &PartialWakeLockInfo,
    ) -> Result<()> {
        self.dependencies
            .notifier
            .on_wake_lock_changing(old, new)
            .map_err(|message| self.fail_closed("Notifier.onWakeLockChanging", message))?;
        if old.work_source.is_some() && new.work_source.is_some() {
            self.dependencies
                .battery_stats
                .note_change_wake_lock_from_source(old, new)
                .map_err(|message| {
                    self.fail_closed("BatteryStats.noteChangeWakelockFromSource", message)
                })?;
            return Ok(());
        }
        self.dependencies
            .battery_stats
            .note_stop_wake_lock(old)
            .map_err(|message| self.fail_closed("BatteryStats.noteStopWakelock", message))?;
        if old.work_source.is_none() {
            self.dependencies
                .app_ops
                .finish_wake_lock(old.owner_uid, &old.package_name)
                .map_err(|message| self.fail_closed("AppOps.finishOp(WAKE_LOCK)", message))?;
        }
        self.dependencies
            .battery_stats
            .note_start_wake_lock(new)
            .map_err(|message| self.fail_closed("BatteryStats.noteStartWakelock", message))?;
        if new.work_source.is_none() {
            self.dependencies
                .app_ops
                .start_wake_lock(new.owner_uid, &new.package_name)
                .map_err(|message| self.fail_closed("AppOps.startOpNoThrow(WAKE_LOCK)", message))?;
        }
        Ok(())
    }

    fn mark_notified_acquired(&self, token: BinderTokenId, notified: bool) -> Result<()> {
        let mut state = self.state_lock()?;
        if let Some(record) = state.wake_locks.get_mut(&token) {
            record.notified_acquired = notified;
        }
        Ok(())
    }

    fn recompute_power_state_on_handler(&self) -> Result<()> {
        let power_state = {
            let state = self.state_lock()?;
            self.ensure_ready_locked(&state)?;
            if state.dirty == 0 {
                return Ok(());
            }
            state.power_state()
        };
        self.dependencies
            .power_state
            .recompute_wake_lock_power_state(power_state)
            .map_err(|message| self.fail_closed("NativeWrapper/PowerHAL recompute", message))?;
        self.state_lock()?.dirty &= !DIRTY_WAKE_LOCKS;
        Ok(())
    }

    fn ensure_ready_locked(&self, state: &AuthorityState) -> Result<()> {
        if !state.system_ready {
            return Err(PartialWakeLockError::NotReady(
                "PowerManagerService.systemReady",
            ));
        }
        Ok(())
    }

    fn ensure_accepting_acquires_locked(&self, state: &AuthorityState) -> Result<()> {
        self.ensure_ready_locked(state)?;
        if let Some(message) = state.fault.as_ref() {
            return Err(PartialWakeLockError::Faulted(message.clone()));
        }
        Ok(())
    }

    fn defer_uid_change_if_batched_locked(
        &self,
        state: &mut AuthorityState,
        relevant: bool,
    ) -> bool {
        if !relevant {
            return false;
        }
        if state.uids_changing {
            state.uids_changed = true;
            false
        } else {
            true
        }
    }

    fn wake_lock_should_be_disabled(state: &AuthorityState, uid: u32) -> bool {
        let app_id = uid % PER_USER_RANGE;
        if app_id < FIRST_APPLICATION_UID {
            return false;
        }
        let uid_state = state
            .uid_states
            .get(&uid)
            .copied()
            .unwrap_or_else(UidState::nonexistent);
        if state.policy.no_cached_wake_locks
            && (state.policy.force_suspend_active
                || (!uid_state.active
                    && uid_state.proc_state != PROCESS_STATE_NONEXISTENT
                    && uid_state.proc_state > PROCESS_STATE_RECEIVER))
        {
            return true;
        }
        if state.policy.device_idle
            && !state.policy.device_idle_whitelist.contains(&app_id)
            && !state.policy.device_idle_temp_whitelist.contains(&app_id)
            && uid_state.proc_state != PROCESS_STATE_NONEXISTENT
            && uid_state.proc_state > PROCESS_STATE_BOUND_FOREGROUND_SERVICE
        {
            return true;
        }
        state.policy.low_power_standby_active
            && !state.policy.low_power_standby_allowlist.contains(&uid)
            && uid_state.proc_state != PROCESS_STATE_NONEXISTENT
            && uid_state.proc_state > PROCESS_STATE_BOUND_TOP
    }

    fn fail_closed(&self, component: &'static str, message: String) -> PartialWakeLockError {
        let detail = format!("{component}: {message}");
        if let Ok(mut state) = self.state.lock() {
            if state.fault.is_none() {
                state.fault = Some(detail);
            }
        }
        PartialWakeLockError::External { component, message }
    }

    fn state_lock(&self) -> Result<MutexGuard<'_, AuthorityState>> {
        self.state
            .lock()
            .map_err(|_| PartialWakeLockError::LockPoisoned)
    }

    fn on_power_handler<T, F>(self: &Arc<Self>, operation: F) -> Result<T>
    where
        T: Send + 'static,
        F: FnOnce(&Arc<Self>) -> Result<T> + Send + 'static,
    {
        let outcome = Arc::new(Mutex::new(None));
        let outcome_for_handler = Arc::clone(&outcome);
        let authority = Arc::clone(self);
        self.dependencies
            .power_handler
            .run_sync(Box::new(move || {
                let value = operation(&authority);
                if let Ok(mut stored) = outcome_for_handler.lock() {
                    *stored = Some(value);
                }
            }))
            .map_err(PartialWakeLockError::Handler)?;
        let mut stored = outcome
            .lock()
            .map_err(|_| PartialWakeLockError::LockPoisoned)?;
        let result = stored
            .take()
            .ok_or(PartialWakeLockError::HandlerDidNotRun)?;
        drop(stored);
        result
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum ReleaseOrigin {
    Explicit,
    BinderDeath,
    UserStopped,
}

#[derive(Clone, Copy)]
enum Transition {
    Acquired,
    Released,
}

/// Narrow pre-bound in-process contract used by Native clients.  The concrete
/// port is created by the Power Binder adapter after it captures identity.
pub trait PartialWakeLockPort: Send + Sync {
    fn acquire_partial_wake_lock(&self, request: PartialWakeLockRequest) -> Result<()>;
    fn release_partial_wake_lock(&self, token: BinderTokenId, flags: u32) -> Result<()>;
    fn update_partial_wake_lock_work_source(
        &self,
        token: BinderTokenId,
        work_source: Option<WorkSource>,
        history_tag: Option<String>,
    ) -> Result<()>;
}

pub struct BoundPartialWakeLockPort {
    authority: Arc<PartialWakeLockAuthority>,
    caller: CallerIdentity,
}

impl PartialWakeLockPort for BoundPartialWakeLockPort {
    fn acquire_partial_wake_lock(&self, request: PartialWakeLockRequest) -> Result<()> {
        self.authority.acquire(self.caller, request)
    }

    fn release_partial_wake_lock(&self, token: BinderTokenId, flags: u32) -> Result<()> {
        self.authority.release(self.caller, token, flags)
    }

    fn update_partial_wake_lock_work_source(
        &self,
        token: BinderTokenId,
        work_source: Option<WorkSource>,
        history_tag: Option<String>,
    ) -> Result<()> {
        self.authority
            .update_work_source(self.caller, token, work_source, history_tag)
    }
}

struct ClientState {
    request: PartialWakeLockRequest,
    reference_counted: bool,
    internal_count: u32,
    external_count: i64,
    held: bool,
    faulted: bool,
}

/// Native counterpart of `PowerManager.WakeLock`'s reference-counted client
/// behavior.  It is intentionally a client-only object: every Power state
/// transition is sent to its bound port, so Backup can retain a unique
/// tag/token without copying the authority state.
pub struct PartialWakeLockClient {
    port: Arc<dyn PartialWakeLockPort>,
    state: Mutex<ClientState>,
}

impl PartialWakeLockClient {
    pub fn new(port: Arc<dyn PartialWakeLockPort>, request: PartialWakeLockRequest) -> Self {
        Self {
            port,
            state: Mutex::new(ClientState {
                request,
                reference_counted: true,
                internal_count: 0,
                external_count: 0,
                held: false,
                faulted: false,
            }),
        }
    }

    pub fn set_reference_counted(&self, value: bool) -> Result<()> {
        self.client_state_lock()?.reference_counted = value;
        Ok(())
    }

    pub fn acquire(&self) -> Result<()> {
        let mut state = self.client_state_lock()?;
        if state.faulted {
            return Err(PartialWakeLockError::ClientFaulted);
        }
        state.internal_count = state.internal_count.checked_add(1).ok_or_else(|| {
            PartialWakeLockError::IllegalState("wake-lock internal count overflow".into())
        })?;
        state.external_count = state.external_count.checked_add(1).ok_or_else(|| {
            PartialWakeLockError::IllegalState("wake-lock external count overflow".into())
        })?;
        if !state.reference_counted || state.internal_count == 1 {
            if let Err(error) = self.port.acquire_partial_wake_lock(state.request.clone()) {
                state.faulted = true;
                return Err(error);
            }
            state.held = true;
        }
        Ok(())
    }

    pub fn release(&self) -> Result<()> {
        self.release_with_flags(0)
    }

    /// `RELEASE_FLAG_TIMEOUT` has the same accounting meaning as API-34's
    /// handler-delivered timeout release.  Scheduling itself remains with the
    /// existing Power handler; this client never creates a timer thread.
    pub fn release_with_flags(&self, flags: u32) -> Result<()> {
        let mut state = self.client_state_lock()?;
        if state.internal_count > 0 {
            state.internal_count -= 1;
        }
        if flags & RELEASE_FLAG_TIMEOUT == 0 {
            state.external_count = state.external_count.checked_sub(1).ok_or_else(|| {
                PartialWakeLockError::IllegalState("wake-lock external count underflow".into())
            })?;
        }
        if (!state.reference_counted || state.internal_count == 0) && state.held {
            let token = state.request.token_id();
            self.port.release_partial_wake_lock(token, flags)?;
            state.held = false;
        }
        if state.reference_counted && state.external_count < 0 {
            return Err(PartialWakeLockError::UnderLocked(state.request.tag.clone()));
        }
        Ok(())
    }

    pub fn is_held(&self) -> Result<bool> {
        Ok(self.client_state_lock()?.held)
    }

    pub fn set_work_source(&self, work_source: Option<WorkSource>) -> Result<()> {
        let mut state = self.client_state_lock()?;
        let work_source = work_source.and_then(WorkSource::normalize);
        if state.request.work_source == work_source {
            return Ok(());
        }
        state.request.work_source = work_source.clone();
        if state.held {
            self.port.update_partial_wake_lock_work_source(
                state.request.token_id(),
                work_source,
                state.request.history_tag.clone(),
            )?;
        }
        Ok(())
    }

    /// Matches the public WakeLock object's local `setHistoryTag`: it affects a
    /// future acquire or a WorkSource replacement, not a history-only live
    /// `updateWakeLockWorkSource` transaction.
    pub fn set_history_tag(&self, history_tag: Option<String>) -> Result<()> {
        self.client_state_lock()?.request.history_tag = history_tag;
        Ok(())
    }

    fn client_state_lock(&self) -> Result<MutexGuard<'_, ClientState>> {
        self.state
            .lock()
            .map_err(|_| PartialWakeLockError::LockPoisoned)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone)]
    struct EventLog {
        events: Arc<Mutex<Vec<String>>>,
    }

    impl EventLog {
        fn new() -> Self {
            Self {
                events: Arc::new(Mutex::new(Vec::new())),
            }
        }

        fn push(&self, event: impl Into<String>) {
            self.events.lock().unwrap().push(event.into());
        }

        fn take(&self) -> Vec<String> {
            std::mem::take(&mut *self.events.lock().unwrap())
        }
    }

    struct TestToken(BinderTokenId);

    impl BinderToken for TestToken {
        fn token_id(&self) -> BinderTokenId {
            self.0
        }
    }

    struct InlinePowerHandler;

    impl PowerHandler for InlinePowerHandler {
        fn run_sync(&self, operation: Box<dyn FnOnce() + Send>) -> std::result::Result<(), String> {
            operation();
            Ok(())
        }
    }

    struct TestPermissions {
        allow_wake_lock: bool,
        allow_update_device_stats: bool,
        allow_device_power: bool,
    }

    impl WakeLockPermissions for TestPermissions {
        fn enforce_wake_lock(&self, _: CallerIdentity) -> std::result::Result<(), String> {
            self.allow_wake_lock
                .then_some(())
                .ok_or_else(|| "WAKE_LOCK".into())
        }

        fn enforce_update_device_stats(
            &self,
            _: CallerIdentity,
        ) -> std::result::Result<(), String> {
            self.allow_update_device_stats
                .then_some(())
                .ok_or_else(|| "UPDATE_DEVICE_STATS".into())
        }

        fn enforce_device_power(&self, _: CallerIdentity) -> std::result::Result<(), String> {
            self.allow_device_power
                .then_some(())
                .ok_or_else(|| "DEVICE_POWER".into())
        }
    }

    struct TestSystemIdentity;

    impl SystemServerIdentity for TestSystemIdentity {
        fn identity(&self) -> std::result::Result<CallerIdentity, String> {
            Ok(CallerIdentity { uid: 1000, pid: 1 })
        }
    }

    struct TestDisplayAccess {
        events: EventLog,
    }

    impl WakeLockDisplayAccess for TestDisplayAccess {
        fn validate_display_access(
            &self,
            caller: CallerIdentity,
            display_id: i32,
        ) -> std::result::Result<(), String> {
            self.events
                .push(format!("display:{}:{}", caller.uid, display_id));
            Ok(())
        }
    }

    type DeathCallback = Box<dyn FnOnce() + Send>;

    struct TestDeathRegistry {
        callbacks: Arc<Mutex<BTreeMap<BinderTokenId, DeathCallback>>>,
        events: EventLog,
    }

    impl TestDeathRegistry {
        fn new(events: EventLog) -> Self {
            Self {
                callbacks: Arc::new(Mutex::new(BTreeMap::new())),
                events,
            }
        }

        fn die(&self, token: BinderTokenId) {
            let callback = self.callbacks.lock().unwrap().remove(&token);
            if let Some(callback) = callback {
                self.events.push(format!("death:fired:{}", token.0));
                callback();
            }
        }
    }

    struct TestDeathLink {
        token: BinderTokenId,
        callbacks: Arc<Mutex<BTreeMap<BinderTokenId, DeathCallback>>>,
        events: EventLog,
    }

    impl BinderDeathLink for TestDeathLink {
        fn unlink(self: Box<Self>) -> std::result::Result<(), String> {
            self.callbacks.lock().unwrap().remove(&self.token);
            self.events.push(format!("death:unlink:{}", self.token.0));
            Ok(())
        }
    }

    impl BinderDeathRegistry for TestDeathRegistry {
        fn link_to_death(
            &self,
            token: &dyn BinderToken,
            callback: DeathCallback,
        ) -> std::result::Result<Box<dyn BinderDeathLink>, String> {
            let token = token.token_id();
            self.callbacks.lock().unwrap().insert(token, callback);
            self.events.push(format!("death:link:{}", token.0));
            Ok(Box::new(TestDeathLink {
                token,
                callbacks: Arc::clone(&self.callbacks),
                events: self.events.clone(),
            }))
        }
    }

    struct TestEffects {
        events: EventLog,
    }

    impl WakeLockNotifier for TestEffects {
        fn on_wake_lock_acquired(
            &self,
            lock: &PartialWakeLockInfo,
        ) -> std::result::Result<(), String> {
            self.events.push(format!("notifier:acquire:{}", lock.tag));
            Ok(())
        }

        fn on_wake_lock_released(
            &self,
            lock: &PartialWakeLockInfo,
        ) -> std::result::Result<(), String> {
            self.events.push(format!("notifier:release:{}", lock.tag));
            Ok(())
        }

        fn on_wake_lock_changing(
            &self,
            old: &PartialWakeLockInfo,
            new: &PartialWakeLockInfo,
        ) -> std::result::Result<(), String> {
            self.events
                .push(format!("notifier:change:{}:{}", old.tag, new.tag));
            Ok(())
        }
    }

    impl WakeLockBatteryStats for TestEffects {
        fn note_start_wake_lock(
            &self,
            lock: &PartialWakeLockInfo,
        ) -> std::result::Result<(), String> {
            self.events.push(format!("battery:start:{}", lock.tag));
            Ok(())
        }

        fn note_stop_wake_lock(
            &self,
            lock: &PartialWakeLockInfo,
        ) -> std::result::Result<(), String> {
            self.events.push(format!("battery:stop:{}", lock.tag));
            Ok(())
        }

        fn note_change_wake_lock_from_source(
            &self,
            old: &PartialWakeLockInfo,
            new: &PartialWakeLockInfo,
        ) -> std::result::Result<(), String> {
            self.events
                .push(format!("battery:change:{}:{}", old.tag, new.tag));
            Ok(())
        }
    }

    impl WakeLockAppOps for TestEffects {
        fn start_wake_lock(
            &self,
            owner_uid: u32,
            package_name: &str,
        ) -> std::result::Result<(), String> {
            self.events
                .push(format!("appops:start:{owner_uid}:{package_name}"));
            Ok(())
        }

        fn finish_wake_lock(
            &self,
            owner_uid: u32,
            package_name: &str,
        ) -> std::result::Result<(), String> {
            self.events
                .push(format!("appops:finish:{owner_uid}:{package_name}"));
            Ok(())
        }
    }

    impl PowerStateRecompute for TestEffects {
        fn recompute_wake_lock_power_state(
            &self,
            state: WakeLockPowerState,
        ) -> std::result::Result<(), String> {
            self.events.push(format!(
                "power:enabled={}:dirty={}:wait={}",
                state.has_enabled_partial_wake_lock, state.dirty, state.wait_for_negative_proximity
            ));
            Ok(())
        }
    }

    struct Fixture {
        authority: Arc<PartialWakeLockAuthority>,
        caller: CallerIdentity,
        death: Arc<TestDeathRegistry>,
        events: EventLog,
    }

    fn policy() -> PartialWakeLockPolicy {
        PartialWakeLockPolicy {
            no_cached_wake_locks: true,
            force_suspend_active: false,
            device_idle: false,
            device_idle_whitelist: BTreeSet::new(),
            device_idle_temp_whitelist: BTreeSet::new(),
            low_power_standby_active: false,
            low_power_standby_allowlist: BTreeSet::new(),
        }
    }

    fn fixture(allow_update_device_stats: bool, allow_device_power: bool) -> Fixture {
        let events = EventLog::new();
        let death = Arc::new(TestDeathRegistry::new(events.clone()));
        let effects = Arc::new(TestEffects {
            events: events.clone(),
        });
        let dependencies = PartialWakeLockDependencies {
            power_handler: Arc::new(InlinePowerHandler),
            permissions: Arc::new(TestPermissions {
                allow_wake_lock: true,
                allow_update_device_stats,
                allow_device_power,
            }),
            system_server_identity: Arc::new(TestSystemIdentity),
            display_access: Arc::new(TestDisplayAccess {
                events: events.clone(),
            }),
            death_registry: death.clone(),
            notifier: effects.clone(),
            battery_stats: effects.clone(),
            app_ops: effects.clone(),
            power_state: effects,
        };
        let authority = PartialWakeLockAuthority::new(dependencies, policy());
        authority.system_ready().unwrap();
        Fixture {
            authority,
            caller: CallerIdentity {
                uid: 10_042,
                pid: 4_242,
            },
            death,
            events,
        }
    }

    fn request(token: u64, flags: u32, tag: &str) -> PartialWakeLockRequest {
        PartialWakeLockRequest {
            token: Arc::new(TestToken(BinderTokenId(token))),
            flags,
            tag: tag.into(),
            package_name: "pkg.test".into(),
            work_source: None,
            history_tag: Some("history".into()),
            display_id: INVALID_DISPLAY,
        }
    }

    #[test]
    fn acquire_recomputes_before_accounting_and_release_is_exactly_once() {
        let fixture = fixture(true, true);
        fixture.events.take();

        fixture
            .authority
            .acquire(
                fixture.caller,
                request(1, PARTIAL_WAKE_LOCK, "backup-transport"),
            )
            .unwrap();
        assert_eq!(
            fixture.events.take(),
            vec![
                "death:link:1",
                "power:enabled=true:dirty=1:wait=false",
                "notifier:acquire:backup-transport",
                "battery:start:backup-transport",
                "appops:start:10042:pkg.test",
            ]
        );

        fixture
            .authority
            .release(fixture.caller, BinderTokenId(1), 0)
            .unwrap();
        assert_eq!(
            fixture.events.take(),
            vec![
                "death:unlink:1",
                "notifier:release:backup-transport",
                "battery:stop:backup-transport",
                "appops:finish:10042:pkg.test",
                "power:enabled=false:dirty=1:wait=false",
            ]
        );
        fixture.death.die(BinderTokenId(1));
        assert!(fixture.events.take().is_empty());
        assert!(fixture.authority.snapshot().unwrap().wake_locks.is_empty());
    }

    #[test]
    fn duplicate_flag_mismatch_changes_once_without_second_death_or_uid_record() {
        let fixture = fixture(true, true);
        fixture.events.take();
        fixture
            .authority
            .acquire(fixture.caller, request(2, PARTIAL_WAKE_LOCK, "old"))
            .unwrap();
        fixture.events.take();

        fixture
            .authority
            .acquire(
                fixture.caller,
                request(2, PARTIAL_WAKE_LOCK | 0x4000_0000, "new"),
            )
            .unwrap();
        assert_eq!(
            fixture.events.take(),
            vec![
                "notifier:change:old:new",
                "battery:stop:old",
                "appops:finish:10042:pkg.test",
                "battery:start:new",
                "appops:start:10042:pkg.test",
                "power:enabled=true:dirty=1:wait=false",
            ]
        );
        let snapshot = fixture.authority.snapshot().unwrap();
        assert_eq!(snapshot.wake_locks.len(), 1);
        assert_eq!(snapshot.wake_locks[0].tag, "new");
        assert_eq!(
            snapshot.wake_locks[0].flags,
            PARTIAL_WAKE_LOCK | 0x4000_0000
        );
    }

    #[test]
    fn cached_idle_disables_and_active_reenables_partial_lock() {
        let fixture = fixture(true, true);
        fixture.events.take();
        fixture.authority.uid_active(fixture.caller.uid).unwrap();
        fixture
            .authority
            .acquire(fixture.caller, request(3, PARTIAL_WAKE_LOCK, "cached"))
            .unwrap();
        fixture.events.take();

        fixture.authority.uid_idle(fixture.caller.uid).unwrap();
        assert_eq!(
            fixture.events.take(),
            vec![
                "notifier:release:cached",
                "battery:stop:cached",
                "appops:finish:10042:pkg.test",
                "power:enabled=false:dirty=1:wait=false",
            ]
        );
        assert!(fixture.authority.snapshot().unwrap().wake_locks[0].disabled);

        fixture.authority.uid_active(fixture.caller.uid).unwrap();
        assert_eq!(
            fixture.events.take(),
            vec![
                "notifier:acquire:cached",
                "battery:start:cached",
                "appops:start:10042:pkg.test",
                "power:enabled=true:dirty=1:wait=false",
            ]
        );
        assert!(!fixture.authority.snapshot().unwrap().wake_locks[0].disabled);
    }

    #[test]
    fn binder_death_and_user_stop_release_once() {
        let fixture = fixture(true, true);
        fixture.events.take();
        fixture
            .authority
            .acquire(fixture.caller, request(4, PARTIAL_WAKE_LOCK, "death"))
            .unwrap();
        fixture.events.take();
        fixture.death.die(BinderTokenId(4));
        assert_eq!(
            fixture.events.take(),
            vec![
                "death:fired:4",
                "notifier:release:death",
                "battery:stop:death",
                "appops:finish:10042:pkg.test",
                "power:enabled=false:dirty=1:wait=false",
            ]
        );
        fixture
            .authority
            .release(fixture.caller, BinderTokenId(4), 0)
            .unwrap();
        assert!(fixture.events.take().is_empty());

        fixture
            .authority
            .acquire(fixture.caller, request(5, PARTIAL_WAKE_LOCK, "user-stop"))
            .unwrap();
        fixture.events.take();
        fixture.authority.user_stopped(0).unwrap();
        assert_eq!(
            fixture.events.take(),
            vec![
                "death:unlink:5",
                "notifier:release:user-stop",
                "battery:stop:user-stop",
                "appops:finish:10042:pkg.test",
                "power:enabled=false:dirty=1:wait=false",
            ]
        );
        fixture.death.die(BinderTokenId(5));
        assert!(fixture.events.take().is_empty());
    }

    #[test]
    fn worksource_and_system_wakelock_permissions_fail_closed() {
        let fixture = fixture(false, false);
        fixture.events.take();
        let mut source_request = request(6, PARTIAL_WAKE_LOCK, "source");
        source_request.work_source = Some(WorkSource {
            entries: vec![WorkSourceEntry {
                uid: 10_043,
                package_name: Some("other.pkg".into()),
            }],
            chains: Vec::new(),
        });
        assert!(matches!(
            fixture.authority.acquire(fixture.caller, source_request),
            Err(PartialWakeLockError::PermissionDenied(_))
        ));
        assert!(fixture.authority.snapshot().unwrap().wake_locks.is_empty());

        assert!(matches!(
            fixture.authority.acquire(
                fixture.caller,
                request(7, PARTIAL_WAKE_LOCK | SYSTEM_WAKELOCK, "system")
            ),
            Err(PartialWakeLockError::PermissionDenied(_))
        ));
        assert!(fixture.authority.snapshot().unwrap().wake_locks.is_empty());
        assert!(fixture.events.take().is_empty());
    }

    struct RecordingPort {
        events: EventLog,
    }

    impl PartialWakeLockPort for RecordingPort {
        fn acquire_partial_wake_lock(&self, request: PartialWakeLockRequest) -> Result<()> {
            self.events
                .push(format!("port:acquire:{}", request.token_id().0));
            Ok(())
        }

        fn release_partial_wake_lock(&self, token: BinderTokenId, _: u32) -> Result<()> {
            self.events.push(format!("port:release:{}", token.0));
            Ok(())
        }

        fn update_partial_wake_lock_work_source(
            &self,
            token: BinderTokenId,
            _: Option<WorkSource>,
            _: Option<String>,
        ) -> Result<()> {
            self.events.push(format!("port:update:{}", token.0));
            Ok(())
        }
    }

    #[test]
    fn client_preserves_reference_counted_and_non_reference_counted_semantics() {
        let events = EventLog::new();
        let port: Arc<dyn PartialWakeLockPort> = Arc::new(RecordingPort {
            events: events.clone(),
        });
        let client = PartialWakeLockClient::new(port, request(8, PARTIAL_WAKE_LOCK, "client"));
        client.acquire().unwrap();
        client.acquire().unwrap();
        client.release().unwrap();
        client.release().unwrap();
        assert_eq!(events.take(), vec!["port:acquire:8", "port:release:8"]);

        client.set_reference_counted(false).unwrap();
        client.acquire().unwrap();
        client.acquire().unwrap();
        client.release().unwrap();
        assert_eq!(
            events.take(),
            vec!["port:acquire:8", "port:acquire:8", "port:release:8",]
        );
        assert!(!client.is_held().unwrap());
    }
}
