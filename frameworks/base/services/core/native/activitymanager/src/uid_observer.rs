// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ActivityManager UID state and `UidObserverController` authority.

#![allow(missing_docs)]

use super::fgs_temp_allowlist::FgsTempAllowList;
use super::process::ProcessRecordReportReference;
use binder::{Interface, SpIBinder, Strong};
use binder::binder_impl::Binder as RawBinder;
use native_activity_manager_compat_aidl::aidl::android::app::IUidObserver::IUidObserver;
use native_framework::native_remote_callback_list::RemoteCallbackList;
use native_monitor_client::Monitor;
use native_framework::native_handler_runtime::{
    elapsed_realtime_millis, uptime_millis, CallbackFailure, Handler, HandlerError, MessageOptions, ObjectToken,
    TypedEventDispatcher, TypedHandler,
};
use std::collections::BTreeMap;
use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

pub const PER_USER_RANGE: i32 = 100_000;
pub const PROCESS_STATE_UNKNOWN: i32 = -1;
pub const PROCESS_STATE_PERSISTENT: i32 = 0;
pub const PROCESS_STATE_TOP: i32 = 2;
pub const PROCESS_STATE_FOREGROUND_SERVICE: i32 = 4;
pub const PROCESS_STATE_CACHED_EMPTY: i32 = 19;
pub const PROCESS_STATE_NONEXISTENT: i32 = 20;
pub const INVALID_ADJ: i32 = -10_000;

pub const UID_OBSERVER_PROCSTATE: u32 = 1 << 0;
pub const UID_OBSERVER_GONE: u32 = 1 << 1;
pub const UID_OBSERVER_IDLE: u32 = 1 << 2;
pub const UID_OBSERVER_ACTIVE: u32 = 1 << 3;
pub const UID_OBSERVER_CACHED: u32 = 1 << 4;
pub const UID_OBSERVER_CAPABILITY: u32 = 1 << 5;
pub const UID_OBSERVER_PROC_OOM_ADJ: u32 = 1 << 6;

pub const CHANGE_GONE: u32 = 1 << 0;
pub const CHANGE_IDLE: u32 = 1 << 1;
pub const CHANGE_ACTIVE: u32 = 1 << 2;
pub const CHANGE_CACHED: u32 = 1 << 3;
pub const CHANGE_UNCACHED: u32 = 1 << 4;
pub const CHANGE_CAPABILITY: u32 = 1 << 5;
pub const CHANGE_PROCADJ: u32 = 1 << 6;
pub const CHANGE_PROCSTATE: u32 = 1 << 31;

const DISPATCH_UIDS_CHANGED: i32 = 0;
const ADD_UID_TO_OBSERVER: i32 = 80;
const REMOVE_UID_FROM_OBSERVER: i32 = 81;
const SLOW_UID_OBSERVER_THRESHOLD_MILLIS: u64 = 20;

static NEXT_PENDING_TOKEN: AtomicU64 = AtomicU64::new(1);

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct PendingUidChangeToken(u64);

impl PendingUidChangeToken {
    /// Stable identity stored in one ActivityManager `UidRecord.pendingChange`.
    pub fn new() -> Self {
        Self(NEXT_PENDING_TOKEN.fetch_add(1, Ordering::Relaxed))
    }
}

impl Default for PendingUidChangeToken {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UidChangeRecord {
    pub uid: i32,
    pub change: u32,
    pub proc_state: i32,
    pub proc_adj: i32,
    pub proc_state_seq: i64,
    pub capability: i32,
    pub ephemeral: bool,
}

impl UidChangeRecord {
    pub fn gone(uid: i32, ephemeral: bool) -> Self {
        Self {
            uid,
            change: CHANGE_GONE,
            proc_state: PROCESS_STATE_NONEXISTENT,
            proc_adj: INVALID_ADJ,
            proc_state_seq: 0,
            capability: 0,
            ephemeral,
        }
    }
}

/// Local owner callback shape. A future Binder facade maps one-way `IUidObserver` calls onto this
/// exact controller; in-process system_server consumers avoid a self-Binder hop.
pub enum UidObserverCallbackFailure {
    // Existing callback contracts already return the caught RemoteException diagnostic.
    Remote(String),
    // A new actual local consumer must retain its original unchecked failure/readout.
    Unchecked(CallbackFailure),
}

impl From<String> for UidObserverCallbackFailure {
    fn from(error: String) -> Self { Self::Remote(error) }
}

pub trait UidObserverCallbacks: Send + Sync + 'static {
    fn on_uid_gone(&self, _uid: i32, _disabled: bool) -> Result<(), String> {
        Ok(())
    }

    fn on_uid_active(&self, _uid: i32) -> Result<(), String> {
        Ok(())
    }

    fn on_uid_idle(&self, _uid: i32, _disabled: bool) -> Result<(), String> {
        Ok(())
    }

    fn on_uid_state_changed(
        &self,
        _uid: i32,
        _proc_state: i32,
        _proc_state_seq: i64,
        _capability: i32,
    ) -> Result<(), UidObserverCallbackFailure> {
        Ok(())
    }

    fn on_uid_proc_adj_changed(&self, _uid: i32, _adj: i32) -> Result<(), String> {
        Ok(())
    }

    fn on_uid_cached_changed(&self, _uid: i32, _cached: bool) -> Result<(), String> {
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UidObserverConfig {
    pub calling_uid: i32,
    pub calling_package: Option<String>,
    pub which: u32,
    pub cutpoint: i32,
    pub can_interact_across_users: bool,
    /// `None` watches all UIDs. A present list retains AOSP's sorted-array semantics.
    pub uids: Option<Vec<i32>>,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct UidObserverHandle(u64);

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct UidObserverStats {
    pub slow_dispatch_count: u64,
    pub max_dispatch_millis: u64,
}

/// The observable fields of `UidObserverController.mValidateUids` after UID publication.
/// This is the controller's separate diagnostic ActiveUids projection, not process authority.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ValidatedUidState {
    pub idle: bool,
    pub proc_state: i32,
    pub capability: i32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum UidObserverDiagnostic {
    CallbackFailed {
        observer: UidObserverHandle,
        error: String,
    },
    ObserverTokenNotFound(UidObserverHandle),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum UidObserverError {
    QueueClosed,
    Registration(String),
    InvalidUid(i32),
    MissingActiveUid(i32),
    AlreadyActiveUid(i32),
    StaleActiveUid(i32),
}

impl fmt::Display for UidObserverError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::QueueClosed => formatter.write_str("android.ui queue has quit"),
            Self::Registration(error) => write!(formatter, "UID observer registration failed: {error}"),
            Self::InvalidUid(uid) => write!(formatter, "invalid Android UID {uid}"),
            Self::MissingActiveUid(uid) => {
                write!(formatter, "no active ActivityManager UID record for {uid}")
            }
            Self::AlreadyActiveUid(uid) => {
                write!(formatter, "ActivityManager UID record already exists for {uid}")
            }
            Self::StaleActiveUid(uid) => {
                write!(formatter, "ActivityManager UID record was replaced for {uid}")
            }
        }
    }
}

impl std::error::Error for UidObserverError {}

struct RegistrationState {
    config: UidObserverConfig,
    last_proc_states: Option<BTreeMap<i32, i32>>,
    stats: UidObserverStats,
}

struct Registration {
    handle: UidObserverHandle,
    binder: SpIBinder,
    token: SpIBinder,
    callback: Arc<dyn UidObserverCallbacks>,
    state: Mutex<RegistrationState>,
}

#[derive(Clone, Copy)]
struct PendingChange {
    token: Option<PendingUidChangeToken>,
    record: UidChangeRecord,
}

#[derive(Default)]
struct ControllerState {
    quitting: bool,
    next_registration: u64,
    // Non-owning handles for LocalService and filtered-token operations. RemoteCallbackList
    // alone owns membership; Binder death drops the cookie and invalidates these weak entries.
    handles: BTreeMap<UidObserverHandle, Weak<Registration>>,
    pending: Vec<PendingChange>,
    dispatch_count: u64,
    validate_uids: BTreeMap<i32, ValidatedUidState>,
    diagnostics: Vec<UidObserverDiagnostic>,
}

struct ControllerShared {
    state: Mutex<ControllerState>,
    callbacks: Arc<RemoteCallbackList>,
}

struct BinderUidObserverCallback(Strong<dyn IUidObserver>);
fn binder_callback_error(error: binder::Status) -> String {
    if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) {
        error.to_string()
    } else {
        // UidObserverController catches RemoteException around a callback, not an arbitrary
        // unchecked exception from an in-process observer. Keep that failure on the UI thread.
        panic!("unchecked IUidObserver callback failure: {error}")
    }
}
impl UidObserverCallbacks for BinderUidObserverCallback {
    fn on_uid_gone(&self, uid: i32, disabled: bool) -> Result<(), String> {
        self.0.r#onUidGone(uid, disabled).map_err(binder_callback_error)
    }
    fn on_uid_active(&self, uid: i32) -> Result<(), String> {
        self.0.r#onUidActive(uid).map_err(binder_callback_error)
    }
    fn on_uid_idle(&self, uid: i32, disabled: bool) -> Result<(), String> {
        self.0.r#onUidIdle(uid, disabled).map_err(binder_callback_error)
    }
    fn on_uid_state_changed(&self, uid: i32, proc_state: i32, seq: i64,
        capability: i32) -> Result<(), UidObserverCallbackFailure> {
        self.0.r#onUidStateChanged(uid, proc_state, seq, capability)
            .map_err(|status| {
                if native_framework::native_binder_death::is_remote_aidl_exception_status(&status) {
                    UidObserverCallbackFailure::Remote(status.to_string())
                } else { UidObserverCallbackFailure::Unchecked(
                    native_framework::native_binder_death::failure::status_to_callback_failure(status)) }
            })
    }
    fn on_uid_proc_adj_changed(&self, uid: i32, adj: i32) -> Result<(), String> {
        self.0.r#onUidProcAdjChanged(uid, adj).map_err(binder_callback_error)
    }
    fn on_uid_cached_changed(&self, uid: i32, cached: bool) -> Result<(), String> {
        self.0.r#onUidCachedChanged(uid, cached).map_err(binder_callback_error)
    }
}

#[derive(Clone, Debug)]
enum ControllerEvent {
    Dispatch,
    AddUid(UidObserverHandle, i32),
    RemoveUid(UidObserverHandle, i32),
    AddUidToken(SpIBinder, i32),
    RemoveUidToken(SpIBinder, i32),
}

/// Native mechanical translation of API-34 `UidObserverController`.
#[derive(Clone)]
pub struct UidObserverController {
    shared: Arc<ControllerShared>,
    handler: TypedHandler<ControllerEvent>,
    owner_token: ObjectToken,
}

impl UidObserverController {
    /// Attaches to AMS's asynchronous UiHandler on the process-shared `android.ui` Looper.
    pub fn attach(ui_handler: Handler) -> Self {
        let shared = Arc::new(ControllerShared {
            state: Mutex::new(ControllerState::default()),
            callbacks: RemoteCallbackList::new(),
        });
        let dispatcher: Arc<dyn TypedEventDispatcher<ControllerEvent>> =
            Arc::new(ControllerDispatcher {
                shared: Arc::downgrade(&shared),
            });
        Self {
            shared,
            handler: ui_handler.typed(dispatcher),
            owner_token: ObjectToken::new(),
        }
    }

    pub fn register(
        &self,
        callback: Arc<dyn UidObserverCallbacks>,
        config: UidObserverConfig,
    ) -> Result<UidObserverHandle, UidObserverError> {
        let binder = RawBinder::new(()).as_binder();
        self.register_with_binder(binder, callback, config).map(|(handle, _)| handle)
    }

    /// Original IUidObserver Binder registration, shared by AMS Binder and LocalService.
    /// The returned opaque token is distinct from the callback Binder identity.
    pub fn register_binder(&self, observer: Strong<dyn IUidObserver>,
        config: UidObserverConfig) -> Result<SpIBinder, UidObserverError> {
        let binder = observer.as_binder();
        let callback: Arc<dyn UidObserverCallbacks> = Arc::new(BinderUidObserverCallback(observer));
        self.register_with_binder(binder, callback, config).map(|(_, token)| token)
    }

    fn register_with_binder(&self, binder: SpIBinder,
        callback: Arc<dyn UidObserverCallbacks>, mut config: UidObserverConfig)
        -> Result<(UidObserverHandle, SpIBinder), UidObserverError> {
        if let Some(uids) = &mut config.uids {
            uids.sort_unstable();
        }
        let mut state = lock_unpoisoned(&self.shared.state);
        if state.quitting {
            return Err(UidObserverError::QueueClosed);
        }
        state.next_registration = state.next_registration.wrapping_add(1);
        let handle = UidObserverHandle(state.next_registration);
        let token = RawBinder::new(()).as_binder();
        let last_proc_states = (config.cutpoint >= PROCESS_STATE_PERSISTENT).then(BTreeMap::new);
        let registration = Arc::new(Registration {
            handle,
            binder: binder.clone(),
            token: token.clone(),
            callback,
            state: Mutex::new(RegistrationState {
                config,
                last_proc_states,
                stats: UidObserverStats::default(),
            }),
        });
        let cookie: Arc<dyn std::any::Any + Send + Sync> = registration.clone();
        let registered = self.shared.callbacks.register_with_cookie(binder, Some(cookie))
            .map_err(|e| UidObserverError::Registration(e.to_string()))?;
        if registered {
            state.handles.insert(handle, Arc::downgrade(&registration));
        }
        Ok((handle, token))
    }

    pub fn unregister(&self, handle: UidObserverHandle) -> bool {
        let mut state = lock_unpoisoned(&self.shared.state);
        let Some(registration) = state.handles.remove(&handle).and_then(|weak| weak.upgrade())
            else { return false; };
        self.shared.callbacks.unregister(&registration.binder).unwrap_or(false)
    }

    /// Original unregisterUidObserver matches the registered callback Binder, not its token.
    pub fn unregister_binder(&self, binder: &SpIBinder) -> Result<bool, UidObserverError> {
        self.shared.callbacks.unregister(binder)
            .map_err(|e| UidObserverError::Registration(e.to_string()))
    }

    /// Posts the mutation to the same UiHandler as UID dispatch, preserving AOSP queue order.
    pub fn add_uid_to_observer(
        &self,
        handle: UidObserverHandle,
        uid: i32,
    ) -> Result<(), UidObserverError> {
        self.post_registration_change(ControllerEvent::AddUid(handle, uid), ADD_UID_TO_OBSERVER)
    }

    /// Posts the mutation to the same UiHandler as UID dispatch, preserving AOSP queue order.
    pub fn remove_uid_from_observer(
        &self,
        handle: UidObserverHandle,
        uid: i32,
    ) -> Result<(), UidObserverError> {
        self.post_registration_change(
            ControllerEvent::RemoveUid(handle, uid),
            REMOVE_UID_FROM_OBSERVER,
        )
    }

    /// Binder filtered-observer updates carry the original opaque token to the UI Handler;
    /// resolution occurs there against the one RemoteCallbackList broadcast snapshot.
    pub fn add_uid_to_observer_token(&self, token: SpIBinder, uid: i32)
        -> Result<(), UidObserverError> {
        self.post_registration_change(ControllerEvent::AddUidToken(token, uid), ADD_UID_TO_OBSERVER)
    }
    pub fn remove_uid_from_observer_token(&self, token: SpIBinder, uid: i32)
        -> Result<(), UidObserverError> {
        self.post_registration_change(
            ControllerEvent::RemoveUidToken(token, uid), REMOVE_UID_FROM_OBSERVER)
    }

    fn post_registration_change(
        &self,
        event: ControllerEvent,
        what: i32,
    ) -> Result<(), UidObserverError> {
        if lock_unpoisoned(&self.shared.state).quitting {
            return Err(UidObserverError::QueueClosed);
        }
        self.handler
            .send(
                event,
                MessageOptions {
                    what,
                    object_token: Some(self.owner_token),
                    ..MessageOptions::default()
                },
            )
            .map_err(map_handler_error)
    }

    /// Enqueues one OomAdjuster-owned UID change. A token corresponds to the stable
    /// `UidRecord.pendingChange`; `None` represents a gone UID with no record and never merges.
    pub fn enqueue_uid_change(
        &self,
        token: Option<PendingUidChangeToken>,
        mut record: UidChangeRecord,
    ) -> Result<u32, UidObserverError> {
        if record.uid < 0 {
            return Err(UidObserverError::InvalidUid(record.uid));
        }
        let mut state = lock_unpoisoned(&self.shared.state);
        if state.quitting {
            return Err(UidObserverError::QueueClosed);
        }
        if state.pending.is_empty() {
            self.handler
                .send(
                    ControllerEvent::Dispatch,
                    MessageOptions {
                        what: DISPATCH_UIDS_CHANGED,
                        object_token: Some(self.owner_token),
                        ..MessageOptions::default()
                    },
                )
                .map_err(map_handler_error)?;
        }

        if let Some(token) = token {
            if let Some(pending) = state
                .pending
                .iter_mut()
                .find(|pending| pending.token == Some(token))
            {
                record.change = merge_with_pending_change(record.change, pending.record.change);
                pending.record = record;
                return Ok(record.change);
            }
        }
        state.pending.push(PendingChange { token, record });
        Ok(record.change)
    }

    pub fn registration_stats(&self, handle: UidObserverHandle) -> Option<UidObserverStats> {
        let registration = lock_unpoisoned(&self.shared.state)
            .handles.get(&handle)?.upgrade()?;
        let stats = lock_unpoisoned(&registration.state).stats;
        Some(stats)
    }

    pub fn dispatch_count(&self) -> u64 {
        lock_unpoisoned(&self.shared.state).dispatch_count
    }

    /// Original getValidateUidRecord's state, updated only after an observer broadcast and
    /// only while the RemoteCallbackList still has at least one registered callback.
    pub fn validated_uid_state(&self, uid: i32) -> Option<ValidatedUidState> {
        lock_unpoisoned(&self.shared.state).validate_uids.get(&uid).copied()
    }

    pub fn drain_diagnostics(&self) -> Vec<UidObserverDiagnostic> {
        std::mem::take(&mut lock_unpoisoned(&self.shared.state).diagnostics)
    }

    pub fn shutdown(&self) {
        let remove = {
            let mut state = lock_unpoisoned(&self.shared.state);
            if state.quitting {
                false
            } else {
                state.quitting = true;
                state.pending.clear();
                state.handles.clear();
                state.validate_uids.clear();
                true
            }
        };
        if remove {
            let _ = self.shared.callbacks.kill();
            let _ = self
                .handler
                .handler()
                .remove_callbacks_and_messages(Some(self.owner_token));
        }
    }
}

fn map_handler_error(_: HandlerError) -> UidObserverError {
    UidObserverError::QueueClosed
}

/// API-34's exact pending-change merge rules.
pub fn merge_with_pending_change(mut current: u32, pending: u32) -> u32 {
    if current & (CHANGE_IDLE | CHANGE_ACTIVE) == 0 {
        current |= pending & (CHANGE_IDLE | CHANGE_ACTIVE);
    }
    if current & (CHANGE_CACHED | CHANGE_UNCACHED) == 0 {
        current |= pending & (CHANGE_CACHED | CHANGE_UNCACHED);
    }
    if current & CHANGE_GONE != 0 {
        current &= !(CHANGE_ACTIVE | CHANGE_CACHED);
    }
    current |= pending & (CHANGE_CAPABILITY | CHANGE_PROCSTATE | CHANGE_PROCADJ);
    current
}

struct ControllerDispatcher {
    shared: Weak<ControllerShared>,
}

impl TypedEventDispatcher<ControllerEvent> for ControllerDispatcher {
    fn dispatch(&self, _event: ControllerEvent) {
        unreachable!("UidObserverController uses fallible Handler dispatch")
    }

    fn try_dispatch(&self, event: ControllerEvent) -> Result<(), CallbackFailure> {
        let Some(shared) = self.shared.upgrade() else {
            return Ok(());
        };
        if lock_unpoisoned(&shared.state).quitting {
            return Ok(());
        }
        match event {
            ControllerEvent::Dispatch => return dispatch_uids_changed(&shared),
            ControllerEvent::AddUid(handle, uid) => change_watched_uid(&shared, handle, uid, true),
            ControllerEvent::RemoveUid(handle, uid) => {
                change_watched_uid(&shared, handle, uid, false)
            }
            ControllerEvent::AddUidToken(token, uid) => {
                change_watched_uid_by_token(&shared, &token, uid, true)
            }
            ControllerEvent::RemoveUidToken(token, uid) => {
                change_watched_uid_by_token(&shared, &token, uid, false)
            }
        }
        Ok(())
    }
}

fn change_watched_uid_by_token(shared: &ControllerShared, token: &SpIBinder, uid: i32,
    add: bool) {
    let snapshot = match shared.callbacks.begin_broadcast_explicit() {
        Ok(snapshot) => snapshot,
        Err(error) => { log::error!("UID observer beginBroadcast failed: {error}"); return; }
    };
    let mut found = false;
    for index in (0..snapshot.callbacks().len()).rev() {
        let Some(registration) = snapshot.cookie(index)
            .and_then(|cookie| cookie.downcast_ref::<Arc<Registration>>()) else { continue; };
        if registration.token == *token {
            update_watched_uid(registration, uid, add);
            found = true;
            break;
        }
    }
    if let Err(error) = snapshot.finish() {
        log::error!("UID observer finishBroadcast failed: {error}");
    }
    if !found { log::error!("Unable to find UidObserver by token"); }
}

fn change_watched_uid(shared: &ControllerShared, handle: UidObserverHandle, uid: i32, add: bool) {
    let registration = lock_unpoisoned(&shared.state)
        .handles.get(&handle).and_then(Weak::upgrade);
    let Some(registration) = registration else {
        lock_unpoisoned(&shared.state)
            .diagnostics
            .push(UidObserverDiagnostic::ObserverTokenNotFound(handle));
        return;
    };
    update_watched_uid(&registration, uid, add);
}

fn update_watched_uid(registration: &Registration, uid: i32, add: bool) {
    let mut state = lock_unpoisoned(&registration.state);
    let Some(uids) = &mut state.config.uids else {
        return;
    };
    if add {
        match uids.binary_search(&uid) {
            Ok(_) => {}
            Err(index) => uids.insert(index, uid),
        }
    } else if let Some(index) = uids.iter().position(|candidate| *candidate == uid) {
        uids.remove(index);
    }
}

fn dispatch_uids_changed(shared: &ControllerShared) -> Result<(), CallbackFailure> {
    let changes = {
        let mut state = lock_unpoisoned(&shared.state);
        let changes: Vec<UidChangeRecord> = state
            .pending
            .drain(..)
            .map(|pending| pending.record)
            .collect();
        state.dispatch_count = state.dispatch_count.wrapping_add(changes.len() as u64);
        changes
    };

    let snapshot = match shared.callbacks.begin_broadcast_explicit() {
        Ok(snapshot) => snapshot,
        Err(error) => { log::error!("UID observer beginBroadcast failed: {error}"); return Ok(()); }
    };
    // The one RemoteCallbackList's ArrayMap-sorted snapshot, in original reverse order.
    for index in (0..snapshot.callbacks().len()).rev() {
        let Some(registration) = snapshot.cookie(index)
            .and_then(|cookie| cookie.downcast_ref::<Arc<Registration>>()) else { continue; };
        if let Err(error) = dispatch_for_observer(registration, &changes) {
            match error {
                UidObserverCallbackFailure::Unchecked(failure) => return Err(failure),
                UidObserverCallbackFailure::Remote(error) => {
                    lock_unpoisoned(&shared.state).diagnostics.push(
                        UidObserverDiagnostic::CallbackFailed { observer: registration.handle, error });
                }
            }
        }
    }
    if let Err(error) = snapshot.finish() {
        log::error!("UID observer finishBroadcast failed: {error}");
    }
    // API-34 VALIDATE_UID_STATES is true. It tests current RCL membership after finishing the
    // broadcast, not the just-dispatched snapshot; on zero members the old validation map stays.
    if shared.callbacks.registered_callback_count() > 0 {
        let mut state = lock_unpoisoned(&shared.state);
        for item in &changes {
            if item.change & CHANGE_GONE != 0 {
                state.validate_uids.remove(&item.uid);
            } else {
                let validated = state.validate_uids.entry(item.uid).or_insert(
                    ValidatedUidState {
                        idle: true, proc_state: PROCESS_STATE_NONEXISTENT, capability: 0,
                    });
                if item.change & CHANGE_IDLE != 0 {
                    validated.idle = true;
                } else if item.change & CHANGE_ACTIVE != 0 {
                    validated.idle = false;
                }
                validated.proc_state = item.proc_state;
                validated.capability = item.capability;
            }
        }
    }
    Ok(())
}

fn dispatch_for_observer(
    registration: &Registration,
    changes: &[UidChangeRecord],
) -> Result<(), UidObserverCallbackFailure> {
    for item in changes {
        let start = uptime_millis();
        let (watches, calling_uid, can_cross_users, which, cutpoint, last_proc_state) = {
            let registration_state = lock_unpoisoned(&registration.state);
            let config = &registration_state.config;
            (
                watches_uid(config.uids.as_deref(), item.uid),
                config.calling_uid,
                config.can_interact_across_users,
                config.which,
                config.cutpoint,
                registration_state
                    .last_proc_states
                    .as_ref()
                    .and_then(|last| last.get(&item.uid))
                    .copied(),
            )
        };
        if !watches {
            continue;
        }
        if user_id(item.uid) != user_id(calling_uid) && !can_cross_users {
            continue;
        }
        if item.change == CHANGE_PROCSTATE && which & UID_OBSERVER_PROCSTATE == 0 {
            continue;
        }
        if item.change == CHANGE_PROCADJ && which & UID_OBSERVER_PROC_OOM_ADJ == 0 {
            continue;
        }

        if item.change & CHANGE_IDLE != 0 {
            if which & UID_OBSERVER_IDLE != 0 {
                registration
                    .callback
                    .on_uid_idle(item.uid, item.ephemeral)?;
            }
        } else if item.change & CHANGE_ACTIVE != 0 && which & UID_OBSERVER_ACTIVE != 0 {
            registration.callback.on_uid_active(item.uid)?;
        }

        if which & UID_OBSERVER_CACHED != 0 {
            if item.change & CHANGE_CACHED != 0 {
                registration
                    .callback
                    .on_uid_cached_changed(item.uid, true)?;
            } else if item.change & CHANGE_UNCACHED != 0 {
                registration
                    .callback
                    .on_uid_cached_changed(item.uid, false)?;
            }
        }

        if item.change & CHANGE_GONE != 0 {
            if which & UID_OBSERVER_GONE != 0 {
                registration
                    .callback
                    .on_uid_gone(item.uid, item.ephemeral)?;
            }
            let mut registration_state = lock_unpoisoned(&registration.state);
            if let Some(last) = &mut registration_state.last_proc_states {
                last.remove(&item.uid);
            }
        } else {
            let mut report = false;
            if which & UID_OBSERVER_PROCSTATE != 0 {
                report = true;
                if cutpoint >= PROCESS_STATE_PERSISTENT {
                    report = match last_proc_state {
                        Some(last) => (last <= cutpoint) != (item.proc_state <= cutpoint),
                        None => item.proc_state != PROCESS_STATE_NONEXISTENT,
                    };
                }
            }
            if which & UID_OBSERVER_CAPABILITY != 0 {
                report |= item.change & CHANGE_CAPABILITY != 0;
            }
            if report {
                {
                    let mut registration_state = lock_unpoisoned(&registration.state);
                    if let Some(last) = &mut registration_state.last_proc_states {
                        // AOSP publishes the new cutpoint state before entering the observer
                        // callback, but holds no UidObserverController/registration lock across
                        // that potentially remote call.
                        last.insert(item.uid, item.proc_state);
                    }
                }
                registration.callback.on_uid_state_changed(
                    item.uid,
                    item.proc_state,
                    item.proc_state_seq,
                    item.capability,
                )?;
            }
            if which & UID_OBSERVER_PROC_OOM_ADJ != 0 && item.change & CHANGE_PROCADJ != 0 {
                registration
                    .callback
                    .on_uid_proc_adj_changed(item.uid, item.proc_adj)?;
            }
        }

        let duration = uptime_millis().saturating_sub(start);
        let mut registration_state = lock_unpoisoned(&registration.state);
        registration_state.stats.max_dispatch_millis =
            registration_state.stats.max_dispatch_millis.max(duration);
        if duration >= SLOW_UID_OBSERVER_THRESHOLD_MILLIS {
            registration_state.stats.slow_dispatch_count =
                registration_state.stats.slow_dispatch_count.wrapping_add(1);
        }
    }
    Ok(())
}

fn watches_uid(filter: Option<&[i32]>, uid: i32) -> bool {
    filter
        .map(|uids| uids.binary_search(&uid).is_ok())
        .unwrap_or(true)
}

fn user_id(uid: i32) -> i32 {
    uid / PER_USER_RANGE
}

/// UID facts owned under ActivityManager's `mProcLock`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UidState {
    /// `UidRecord.mCurProcState`, used by current-state queries.
    pub cur_proc_state: i32,
    /// `UidRecord.mSetProcState`, used by observer publication.
    pub set_proc_state: i32,
    /// Minimum set adjustment among this UID's process records.
    pub min_proc_adj: i32,
    /// Current network/process-state sequence.
    pub cur_proc_state_seq: i64,
    /// `UidRecord.mCurCapability`, used by current-capability queries.
    pub cur_capability: i32,
    /// `UidRecord.mSetCapability`, used by observer publication.
    pub set_capability: i32,
    /// Whether PackageManager identifies this as an ephemeral UID.
    pub ephemeral: bool,
    /// Current idle bit used when publishing a final gone transition.
    pub idle: bool,
    /// Last committed idle bit used by `isUidActive`.
    pub set_idle: bool,
    /// `UidRecord.mCurAllowList`, changed by DeviceIdle before OOM recomputation.
    pub cur_allowlisted: bool,
    /// `UidRecord.mSetAllowList`, committed by the last OOM/UID publication pass.
    pub set_allowlisted: bool,
}

#[derive(Clone)]
struct ActiveUidRecord {
    record: UidRecordHandle,
}

impl ActiveUidRecord {
    fn state(&self) -> UidState { lock_unpoisoned(self.record.0.fields()).state }
    fn pending_change(&self) -> PendingUidChangeToken {
        lock_unpoisoned(self.record.0.fields()).pending_change
    }
    fn set_last_reported_change(&self, value: u32) {
        lock_unpoisoned(self.record.0.fields()).last_reported_change = value;
    }
}

/// The original UidRecord object, retained by ProcessRecord even after ActiveUids removes its
/// UID key. A later process with the same UID receives a different allocation and membership.
#[derive(Clone)]
pub struct UidRecordHandle(Arc<dyn UidRecordOwner>);

// A safe same-owner proof boundary for the original allocation, not a second
// UidRecord or an erased process list. The concrete Mutex implementation and both
// Arc coercions below must still satisfy Send + Sync in this owner crate.
trait UidRecordOwner: Send + Sync {
    fn fields(&self) -> &Mutex<UidRecordData>;
    fn binding(self: Arc<Self>) -> UidRecordBinding;
}
impl UidRecordOwner for Mutex<UidRecordData> {
    fn fields(&self) -> &Mutex<UidRecordData> { self }
    fn binding(self: Arc<Self>) -> UidRecordBinding {
        UidRecordBinding(Arc::downgrade(&self))
    }
}

// ProcessRecord's inward member uses the exact UidRecord allocation. ActiveUids and
// the original remove caller retain it until setUidRecord(null); the binding is not
// a numeric-UID lookup and never substitutes a newer ActiveUids entry.
#[derive(Clone)]
pub(crate) struct UidRecordBinding(Weak<Mutex<UidRecordData>>);

impl UidRecordBinding {
    pub(crate) fn retain(&self) -> Option<UidRecordHandle> {
        self.0.upgrade().map(|record| UidRecordHandle(record))
    }
}

struct UidRecordData {
    uid: i32,
    state: UidState,
    foreground_services: bool,
    // Original UidRecord.mFrozen, changed only by CachedAppOptimizer's same record.
    frozen: bool,
    has_internet_permission: bool,
    processes: Vec<ProcessRecordReportReference>,
    // These are original UidRecord members, not ActiveUids-map membership. They remain
    // attached to a retained record when a callback removes or replaces its numeric UID.
    pending_change: PendingUidChangeToken,
    last_reported_change: u32,
    proc_adj_changed: bool,
    last_background_time: u64,
    // Original final networkStateLock and its members belong to this same UidRecord.
    network: Arc<UidNetworkState>,
}

struct UidNetworkState {
    monitor: Monitor,
    // Original UidRecord.lastNetworkUpdatedProcStateSeq; network ACK/dump readers
    // are outside this initial Home OOM window, not a replacement constant.
    #[allow(dead_code)]
    last_updated_sequence: AtomicI64,
    waiting_sequence: AtomicI64,
}
impl Default for UidNetworkState {
    fn default() -> Self {
        Self { monitor: Monitor::new(), last_updated_sequence: AtomicI64::new(0),
            waiting_sequence: AtomicI64::new(0) }
    }
}

impl UidRecordHandle {
    pub(crate) fn is_frozen(&self) -> bool { lock_unpoisoned(self.0.fields()).frozen }
    pub(crate) fn set_frozen(&self, value: bool) { lock_unpoisoned(self.0.fields()).frozen = value; }
    pub fn uid(&self) -> i32 { lock_unpoisoned(self.0.fields()).uid }
    pub(crate) fn binding(&self) -> UidRecordBinding {
        self.0.clone().binding()
    }

    // UidRecord.reset changes only these current calculation fields, not applied
    // state, allowlisting, membership, network sequence, or the pending change.
    pub(crate) fn reset_oom_state(&self) {
        let mut record = lock_unpoisoned(self.0.fields());
        record.state.cur_proc_state = PROCESS_STATE_CACHED_EMPTY;
        record.foreground_services = false;
        record.state.cur_capability = 0;
    }

    pub(crate) fn process_count_for_oom(&self) -> usize {
        lock_unpoisoned(self.0.fields()).processes.len()
    }

    pub(crate) fn process_for_oom_at(&self, index: usize)
        -> Option<ProcessRecordReportReference> {
        // Original forEachProcess reads each valueAt immediately before calling
        // its consumer. Never hold the Rust member borrow across that callback.
        lock_unpoisoned(self.0.fields()).processes.get(index).cloned()
    }

    pub(crate) fn current_oom_state(&self) -> UidState {
        lock_unpoisoned(self.0.fields()).state
    }

    pub(crate) fn set_oom_process_state_sequence(&self, sequence: i64) {
        lock_unpoisoned(self.0.fields()).state.cur_proc_state_seq = sequence;
    }

    pub(crate) fn apply_oom_network_transition(&self, blocking: bool,
        blocked_uids: &mut Vec<i32>) {
        let network = lock_unpoisoned(self.0.fields()).network.clone();
        let monitor = network.monitor.enter();
        if blocking { blocked_uids.push(self.uid()); }
        else if network.waiting_sequence.load(Ordering::Relaxed) != 0 { monitor.notify_all(); }
    }

    pub(crate) fn set_last_reported_oom_change(&self, change: u32) {
        lock_unpoisoned(self.0.fields()).last_reported_change = change;
    }

    pub(crate) fn note_proc_adj_changed(&self) {
        lock_unpoisoned(self.0.fields()).proc_adj_changed = true;
    }

    pub(crate) fn proc_adj_changed(&self) -> bool {
        lock_unpoisoned(self.0.fields()).proc_adj_changed
    }

    pub(crate) fn set_last_background_time(&self, value: u64) {
        lock_unpoisoned(self.0.fields()).last_background_time = value;
    }

    pub(crate) fn last_background_time(&self) -> u64 {
        lock_unpoisoned(self.0.fields()).last_background_time
    }

    pub(crate) fn mark_idle_and_set_idle(&self) {
        let mut fields = lock_unpoisoned(self.0.fields());
        fields.state.idle = true;
        fields.state.set_idle = true;
    }

    pub(crate) fn set_oom_idle(&self, value: bool) {
        lock_unpoisoned(self.0.fields()).state.idle = value;
    }

    pub(crate) fn commit_oom_uid_state(&self) {
        let mut record = lock_unpoisoned(self.0.fields());
        record.state.set_proc_state = record.state.cur_proc_state;
        record.state.set_capability = record.state.cur_capability;
        record.state.set_allowlisted = record.state.cur_allowlisted;
        record.state.set_idle = record.state.idle;
        record.proc_adj_changed = false;
    }

    pub(crate) fn has_foreground_services(&self) -> bool {
        lock_unpoisoned(self.0.fields()).foreground_services
    }

    pub(crate) fn aggregate_oom_state(&self, ephemeral: bool, proc_state: i32,
        foreground_services: bool, capability: i32) {
        let mut record = lock_unpoisoned(self.0.fields());
        record.state.ephemeral = ephemeral;
        record.state.cur_proc_state = record.state.cur_proc_state.min(proc_state);
        record.foreground_services |= foreground_services;
        record.state.cur_capability |= capability;
    }

    /// ArraySet.add's identity semantics for the canonical ProcessRecord.
    pub fn add_process(&self, process: ProcessRecordReportReference) {
        let mut record = lock_unpoisoned(self.0.fields());
        if !record.processes.iter().any(|entry| entry.same_record(&process)) {
            record.processes.push(process);
        }
    }

    /// ArraySet.remove on this exact UidRecord, even if ActiveUids now maps another generation.
    pub fn remove_process(&self, process: &ProcessRecordReportReference) -> usize {
        let mut record = lock_unpoisoned(self.0.fields());
        record.processes.retain(|entry| !entry.same_record(process));
        record.processes.len()
    }

    /// The original UidRecord.mCurProcState at the current process-lock point.
    pub fn current_process_state(&self) -> i32 {
        lock_unpoisoned(self.0.fields()).state.cur_proc_state
    }

    /// The original UidRecord.mCurCapability at ProcessList's notification point.
    pub fn current_capability(&self) -> i32 {
        lock_unpoisoned(self.0.fields()).state.cur_capability
    }

    /// The original UidRecord.hasInternetPermission, updated before ActiveUids.put.
    pub fn has_internet_permission(&self) -> bool {
        lock_unpoisoned(self.0.fields()).has_internet_permission
    }

    /// True only for the same Java UidRecord object, not merely its numeric UID.
    pub fn same_record(&self, other: &Self) -> bool {
        // Compare the same concrete allocation, never trait-object metadata.
        std::ptr::eq(self.0.fields(), other.0.fields())
    }
}

/// Stable identity for one `ActiveInstrumentation` entry under AMS's process lock.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ActiveInstrumentationHandle(u64);

/// The owner-local facts which must be consumed exactly once when instrumentation finishes.
///
/// API-34 clears the AppOps and Permission shell delegates before posting shutdown of the same
/// `IUiAutomationConnection`, all after marking the `ActiveInstrumentation` finished under
/// `mProcLock`.  Returning the retained Binder after releasing this lock preserves that ordering
/// without making a cross-process call while the process lock is held.
#[derive(Clone, Debug)]
pub struct ActiveInstrumentationFinishCleanup {
    /// UID whose `OP_NO_ISOLATED_STORAGE` mode is restored when UiAutomation was present.
    pub target_uid: i32,
    /// Package paired with `target_uid` by the resolved target `ApplicationInfo`.
    pub target_package: String,
    /// Exact connection passed to `startInstrumentation`; `None` requires no delegate cleanup.
    pub ui_automation_connection: Option<SpIBinder>,
}

/// A target admitted by API-34 `startDelegateShellPermissionIdentity`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ActiveInstrumentationShellTarget {
    pub target_uid: i32,
    pub target_package: String,
}

/// Owner-local instrumentation validation failures.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ActiveInstrumentationError {
    InvalidUid(i32),
    EmptyTargetPackage,
    MissingUiAutomationConnection(i32),
}

impl fmt::Display for ActiveInstrumentationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidUid(uid) => write!(formatter, "invalid Android UID {uid}"),
            Self::EmptyTargetPackage => {
                formatter.write_str("instrumentation target package cannot be empty")
            }
            Self::MissingUiAutomationConnection(uid) => write!(
                formatter,
                "Shell can delegate its permissions only to an instrumentation started from the shell (target uid {uid})"
            ),
        }
    }
}

impl std::error::Error for ActiveInstrumentationError {}

#[derive(Debug)]
pub(crate) struct ActiveInstrumentationRecord {
    handle: ActiveInstrumentationHandle,
    source_uid: i32,
    target_uid: i32,
    target_package: String,
    ui_automation_connection: Option<SpIBinder>,
    finished: AtomicBool,
}

#[derive(Default)]
struct ProcessState {
    uids: BTreeMap<i32, ActiveUidRecord>,
    active_instrumentation: Vec<Arc<ActiveInstrumentationRecord>>,
    next_instrumentation: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct PendingTopEntry {
    pid: i32,
    added_elapsed_millis: u64,
}

/// ActivityManager's independently locked `PendingStartActivityUids` owner.
#[derive(Default)]
pub struct PendingStartActivityUids {
    entries: Mutex<BTreeMap<i32, PendingTopEntry>>,
}

impl PendingStartActivityUids {
    /// Adds the first pending activity start for a UID without replacing an existing entry.
    pub fn add(&self, uid: i32, pid: i32) -> Result<bool, UidObserverError> {
        if uid < 0 {
            return Err(UidObserverError::InvalidUid(uid));
        }
        let mut entries = lock_unpoisoned(&self.entries);
        if entries.contains_key(&uid) {
            return Ok(false);
        }
        entries.insert(
            uid,
            PendingTopEntry {
                pid,
                added_elapsed_millis: elapsed_realtime_millis(),
            },
        );
        Ok(true)
    }

    /// Deletes an entry only when the OOM-adjust start time is not older than the add time.
    pub fn delete(&self, uid: i32, now_elapsed_millis: u64) -> Result<bool, UidObserverError> {
        if uid < 0 {
            return Err(UidObserverError::InvalidUid(uid));
        }
        let mut entries = lock_unpoisoned(&self.entries);
        let Some(entry) = entries.get(&uid) else {
            return Ok(false);
        };
        if now_elapsed_millis < entry.added_elapsed_millis {
            return Ok(false);
        }
        entries.remove(&uid);
        Ok(true)
    }

    /// Returns the add timestamp only when both UID and PID match; zero means absent.
    pub fn pending_top_pid_time(&self, uid: i32, pid: i32) -> u64 {
        lock_unpoisoned(&self.entries)
            .get(&uid)
            .filter(|entry| entry.pid == pid)
            .map(|entry| entry.added_elapsed_millis)
            .unwrap_or(0)
    }

    /// Returns whether the UID is between activity start and OOM-adjust completion.
    pub fn contains(&self, uid: i32) -> bool {
        lock_unpoisoned(&self.entries).contains_key(&uid)
    }
}

/// ActivityManager UID authority with the original process and pending-start lock split.
pub struct UidStateAuthority {
    process_lock: Arc<parking_lot::ReentrantMutex<()>>,
    process_state: Mutex<ProcessState>,
    pending_top: PendingStartActivityUids,
    fgs_while_in_use_temp_allowlist: FgsTempAllowList<String>,
    observers: UidObserverController,
    // AMS.mNetworkPolicyUidObserver is the same IUidObserver Binder that Controller registers;
    // it is retained separately for LocalService's immediate pending-top notification.
    network_policy_uid_observer: Mutex<Option<Strong<dyn IUidObserver>>>,
    // Original AMS.mUidNetworkBlockedReasons, with its independent original monitor.
    uid_network_blocked_reasons: Mutex<BTreeMap<i32, i32>>,
}

// One original mProcLock shared with ProcessList; the inner mutex is only a short Rust
// data borrow, not a second Android lock or a read/write replacement for the Java monitor.
struct UidProcessStateGuard<'a> {
    data: MutexGuard<'a, ProcessState>,
    _process: parking_lot::ReentrantMutexGuard<'a, ()>,
}
impl std::ops::Deref for UidProcessStateGuard<'_> {
    type Target = ProcessState;
    fn deref(&self) -> &ProcessState { &self.data }
}
impl std::ops::DerefMut for UidProcessStateGuard<'_> {
    fn deref_mut(&mut self) -> &mut ProcessState { &mut self.data }
}

impl UidStateAuthority {
    fn lock_process_state(&self) -> UidProcessStateGuard<'_> {
        let process = self.process_lock.lock();
        let data = lock_unpoisoned(&self.process_state);
        UidProcessStateGuard { data, _process: process }
    }

    /// Creates the UID authority attached to the one AMS observer controller.
    pub fn new(observers: UidObserverController,
        process_lock: Arc<parking_lot::ReentrantMutex<()>>) -> Self {
        Self {
            process_lock,
            process_state: Mutex::new(ProcessState::default()),
            pending_top: PendingStartActivityUids::default(),
            fgs_while_in_use_temp_allowlist: FgsTempAllowList::new(),
            observers,
            network_policy_uid_observer: Mutex::new(None),
            uid_network_blocked_reasons: Mutex::new(BTreeMap::new()),
        }
    }

    /// Original LocalService assignment occurs before UidObserverController.register.
    pub fn set_network_policy_uid_observer(&self, observer: Strong<dyn IUidObserver>) {
        *lock_unpoisoned(&self.network_policy_uid_observer) = Some(observer);
    }

    /// Live nullable AMS observer read at the original pending-top gate.
    pub fn network_policy_uid_observer(&self) -> Option<Strong<dyn IUidObserver>> {
        lock_unpoisoned(&self.network_policy_uid_observer).clone()
    }

    /// Same AMS LocalService writer called synchronously by NPMS rule updates.
    pub fn on_uid_blocked_reasons_changed(&self, uid: i32, reasons: i32) {
        let mut blocked = lock_unpoisoned(&self.uid_network_blocked_reasons);
        if reasons == 0 { blocked.remove(&uid); } else { blocked.insert(uid, reasons); }
    }

    /// The original single SparseIntArray.get(uid, BLOCKED_REASON_NONE) read.
    pub fn uid_network_blocked_reasons(&self, uid: i32) -> i32 {
        lock_unpoisoned(&self.uid_network_blocked_reasons).get(&uid).copied().unwrap_or(0)
    }

    /// The pre-existing UidRecord object for ProcessList.addProcessNameLocked's lookup.
    pub fn active_uid_record(&self, uid: i32) -> Result<Option<UidRecordHandle>, UidObserverError> {
        if uid < 0 { return Err(UidObserverError::InvalidUid(uid)); }
        Ok(self.lock_process_state().uids.get(&uid).map(|active| active.record.clone()))
    }

    // Original full OOM copies SparseArray's ascending-key UidRecord references into
    // its temporary ActiveUids before any reset/compute/application callback.
    #[cfg(target_os = "android")]
    pub(crate) fn retained_active_uid_records_for_oom(&self) -> Vec<UidRecordHandle> {
        self.lock_process_state().uids.values().map(|active| active.record.clone()).collect()
    }

    // Original ActiveUids.size/valueAt used live by idleUids, not the temporary full-OOM copy.
    pub(crate) fn active_uid_count(&self) -> usize { self.lock_process_state().uids.len() }

    pub(crate) fn active_uid_at(&self, index: usize) -> Option<UidRecordHandle> {
        self.lock_process_state().uids.values().nth(index).map(|active| active.record.clone())
    }

    /// Constructs UidRecord after ProcessList's temp allowlist and INTERNET permission reads.
    /// Its mCurProcState starts CACHED_EMPTY, mSetProcState NONEXISTENT, and mIdle starts true.
    /// ActiveUids.put's ATMS callback follows this insertion in the caller's mProcLock interval.
    pub fn create_process_uid_record(&self, uid: i32, allowlisted: bool,
        has_internet_permission: bool) -> Result<UidRecordHandle, UidObserverError> {
        if uid < 0 { return Err(UidObserverError::InvalidUid(uid)); }
        let mut state = self.lock_process_state();
        if state.uids.contains_key(&uid) { return Err(UidObserverError::AlreadyActiveUid(uid)); }
        let record = UidRecordHandle(Arc::new(Mutex::new(UidRecordData {
            uid,
            state: UidState {
                cur_proc_state: PROCESS_STATE_CACHED_EMPTY,
                set_proc_state: PROCESS_STATE_NONEXISTENT,
                min_proc_adj: 0,
                cur_proc_state_seq: 0,
                cur_capability: 0,
                set_capability: 0,
                ephemeral: false,
                idle: true,
                set_idle: false,
                cur_allowlisted: allowlisted,
                set_allowlisted: allowlisted,
            },
            has_internet_permission,
            foreground_services: false,
            frozen: false,
            processes: Vec::new(),
            pending_change: PendingUidChangeToken::new(),
            last_reported_change: 0,
            proc_adj_changed: false,
            last_background_time: 0,
            network: Arc::new(UidNetworkState::default()),
        })));
        state.uids.insert(uid, ActiveUidRecord {
            record: record.clone(),
        });
        Ok(record)
    }

    /// ProcessList's last-process branch enqueues GONE before EventLog/ActiveUids.remove.
    pub fn enqueue_process_uid_gone(&self, uid: i32, record: &UidRecordHandle)
        -> Result<u32, UidObserverError> {
        if uid < 0 { return Err(UidObserverError::InvalidUid(uid)); }
        let mut process_state = self.lock_process_state();
        let active = process_state.uids.get_mut(&uid)
            .ok_or(UidObserverError::MissingActiveUid(uid))?;
        if !active.record.same_record(record) {
            return Err(UidObserverError::StaleActiveUid(uid));
        }
        let state = active.state();
        let mut change = CHANGE_GONE | CHANGE_PROCSTATE;
        if !state.idle { change |= CHANGE_IDLE; }
        let result = self.observers.enqueue_uid_change(Some(active.pending_change()), UidChangeRecord {
            uid, change, proc_state: state.set_proc_state, proc_adj: state.min_proc_adj,
            proc_state_seq: state.cur_proc_state_seq, capability: state.set_capability,
            ephemeral: state.ephemeral,
        })?;
        active.set_last_reported_change(result);
        Ok(result)
    }

    /// ActiveUids.remove after EventLog, before the final Battery/AppOps state notification.
    pub fn remove_process_uid_record(&self, uid: i32, record: &UidRecordHandle)
        -> Result<(), UidObserverError> {
        if uid < 0 { return Err(UidObserverError::InvalidUid(uid)); }
        let mut process_state = self.lock_process_state();
        let active = process_state.uids.get(&uid)
            .ok_or(UidObserverError::MissingActiveUid(uid))?;
        if !active.record.same_record(record) {
            return Err(UidObserverError::StaleActiveUid(uid));
        }
        process_state.uids.remove(&uid);
        Ok(())
    }


    /// Implements `ActivityManagerInternal.getUidProcessState` from active UID records only.
    pub fn uid_process_state_internal(&self, uid: i32) -> i32 {
        self.lock_process_state()
            .uids
            .get(&uid)
            .map(|record| record.state().cur_proc_state)
            .unwrap_or(PROCESS_STATE_NONEXISTENT)
    }

    /// Original LocalService acknowledgement: release mProcLock after selecting the
    /// same live record, then enter its original networkStateLock.
    pub fn notify_network_policy_rules_updated(&self, uid: i32, sequence: i64) {
        let record = self.lock_process_state().uids.get(&uid)
            .map(|active| active.record.clone());
        let Some(record) = record else { return; };
        let network = lock_unpoisoned(record.0.fields()).network.clone();
        let monitor = network.monitor.enter();
        if network.last_updated_sequence.load(Ordering::Relaxed) >= sequence { return; }
        network.last_updated_sequence.store(sequence, Ordering::Relaxed);
        let waiting = network.waiting_sequence.load(Ordering::Relaxed);
        if waiting != 0 && sequence >= waiting { monitor.notify_all(); }
    }

    /// ActivityManagerInternal.isUidActive uses isUidActiveLOSP under mProcLock;
    /// unlike the Binder API it does not consult pending-top handoffs.
    pub fn is_uid_active_internal(&self, uid: i32) -> bool {
        self.lock_process_state().uids.get(&uid)
            .map(|record| !record.state().set_idle).unwrap_or(false)
    }

    /// Returns the current OomAdjuster-owned UID record without pending-top projection.
    pub fn state(&self, uid: i32) -> Result<Option<UidState>, UidObserverError> {
        if uid < 0 {
            return Err(UidObserverError::InvalidUid(uid));
        }
        Ok(self.lock_process_state()
            .uids
            .get(&uid)
            .map(ActiveUidRecord::state))
    }

    /// Implements Binder `getUidProcessState`, including the pending-top override.
    pub fn uid_process_state(&self, uid: i32) -> Result<i32, UidObserverError> {
        let process_state = self.lock_process_state();
        if self.pending_top.contains(uid) {
            return Ok(PROCESS_STATE_TOP);
        }
        Ok(process_state
            .uids
            .get(&uid)
            .map(|record| record.state().cur_proc_state)
            .unwrap_or(PROCESS_STATE_NONEXISTENT))
    }

    /// Returns `UidRecord.mCurCapability`, or no capabilities for a missing UID record.
    pub fn uid_process_capability(&self, uid: i32) -> Result<i32, UidObserverError> {
        if uid < 0 {
            return Err(UidObserverError::InvalidUid(uid));
        }
        Ok(self.lock_process_state()
            .uids
            .get(&uid)
            .map(|record| record.state().cur_capability)
            .unwrap_or(0))
    }

    /// Implements `isUidActive`: committed active state first, then pending-top state.
    pub fn is_uid_active(&self, uid: i32) -> Result<bool, UidObserverError> {
        if self.lock_process_state()
            .uids
            .get(&uid)
            .map(|record| !record.state().set_idle)
            .unwrap_or(false)
        {
            return Ok(true);
        }
        Ok(self.pending_top.contains(uid))
    }

    /// Adds ActivityTaskManager's pending-top handoff record.
    pub fn add_pending_top(&self, uid: i32, pid: i32) -> Result<bool, UidObserverError> {
        self.pending_top.add(uid, pid)
    }

    /// Removes a pending-top handoff only for a non-stale OOM-adjust start time.
    pub fn delete_pending_top(
        &self,
        uid: i32,
        now_elapsed_millis: u64,
    ) -> Result<bool, UidObserverError> {
        self.pending_top.delete(uid, now_elapsed_millis)
    }

    /// Returns the pending-top add timestamp for the matching process, or zero.
    pub fn pending_top_pid_time(&self, uid: i32, pid: i32) -> u64 {
        self.pending_top.pending_top_pid_time(uid, pid)
    }

    /// Implements `ActivityManagerInternal.isPendingTopUid` without taking the AMS lock.
    pub fn is_pending_top_uid(&self, uid: i32) -> bool {
        self.pending_top.contains(uid)
    }

    /// Implements `ActivityManagerInternal.tempAllowWhileInUsePermissionInFgs`.
    pub fn temp_allow_while_in_use_permission_in_fgs(&self, uid: i32, duration_millis: i64) {
        self.fgs_while_in_use_temp_allowlist
            .add(uid, duration_millis, String::new());
    }

    /// Implements `ActivityManagerInternal.isTempAllowlistedForFgsWhileInUse`.
    pub fn is_temp_allowlisted_for_fgs_while_in_use(&self, uid: i32) -> bool {
        self.fgs_while_in_use_temp_allowlist.is_allowed(uid)
    }

    /// Adds one active instrumentation after its target application has been resolved.
    pub fn start_instrumentation(
        &self,
        source_uid: i32,
        target_uid: i32,
        target_package: String,
        ui_automation_connection: Option<SpIBinder>,
    ) -> Result<ActiveInstrumentationHandle, ActiveInstrumentationError> {
        if source_uid < 0 {
            return Err(ActiveInstrumentationError::InvalidUid(source_uid));
        }
        if target_uid < 0 {
            return Err(ActiveInstrumentationError::InvalidUid(target_uid));
        }
        if target_package.is_empty() {
            return Err(ActiveInstrumentationError::EmptyTargetPackage);
        }
        let mut process_state = self.lock_process_state();
        process_state.next_instrumentation = process_state.next_instrumentation.wrapping_add(1);
        let handle = ActiveInstrumentationHandle(process_state.next_instrumentation);
        process_state
            .active_instrumentation
            .push(Arc::new(ActiveInstrumentationRecord {
                handle,
                source_uid,
                target_uid,
                target_package,
                ui_automation_connection,
                finished: AtomicBool::new(false),
            }));
        Ok(handle)
    }

    /// Marks the entry finished and returns its cleanup facts exactly once.
    ///
    /// The caller must have all real AppOps, PermissionManager and main-Handler cleanup edges
    /// attached before entering this boundary.  A repeated finish returns `None` and therefore
    /// cannot shut down UiAutomation or clear a newer delegate a second time.
    pub fn finish_instrumentation(
        &self,
        handle: ActiveInstrumentationHandle,
    ) -> Option<ActiveInstrumentationFinishCleanup> {
        let mut process_state = self.lock_process_state();
        let Some(record) = process_state
            .active_instrumentation
            .iter_mut()
            .find(|record| record.handle == handle)
        else {
            return None;
        };
        if record.finished.load(Ordering::Acquire) {
            return None;
        }
        record.finished.store(true, Ordering::Release);
        Some(ActiveInstrumentationFinishCleanup {
            target_uid: record.target_uid,
            target_package: record.target_package.clone(),
            ui_automation_connection: record.ui_automation_connection.clone(),
        })
    }

    /// Removes a finished instrumentation once its final running process is gone.
    ///
    /// Rejecting removal of a live entry prevents callers from bypassing the one-shot finish
    /// cleanup and then admitting a different shell delegate against reordered shadow state.
    pub fn remove_instrumentation(&self, handle: ActiveInstrumentationHandle) -> bool {
        let mut process_state = self.lock_process_state();
        let Some(record) = process_state
            .active_instrumentation
            .iter()
            .find(|record| record.handle == handle)
        else {
            return false;
        };
        if !record.finished.load(Ordering::Acquire) {
            return false;
        }
        let previous = process_state.active_instrumentation.len();
        process_state
            .active_instrumentation
            .retain(|record| record.handle != handle);
        process_state.active_instrumentation.len() != previous
    }

    /// Implements `ActivityManagerInternal.getInstrumentationSourceUid` under `mProcLock`.
    pub fn instrumentation_source_uid(&self, target_uid: i32) -> Option<i32> {
        self.lock_process_state()
            .active_instrumentation
            .iter()
            .rev()
            .find(|record| !record.finished.load(Ordering::Acquire) && record.target_uid == target_uid)
            .map(|record| record.source_uid)
    }

    /// Resolves API-34 shell-delegation admission in original `mActiveInstrumentation` order.
    ///
    /// `ActivityManagerService.startDelegateShellPermissionIdentity` scans its retained list from
    /// index zero and stops at the first target-UID match.  Unlike
    /// `getInstrumentationSourceUid`, that API-34 loop does not skip a record whose `mFinished`
    /// bit is already set while another running process still retains it.  A matching record
    /// without UiAutomation is a security failure even if a later matching instrumentation has a
    /// connection.  No match is represented by `Ok(None)` because the Java method returns without
    /// installing a delegate.
    pub fn shell_delegation_target(
        &self,
        target_uid: i32,
    ) -> Result<Option<ActiveInstrumentationShellTarget>, ActiveInstrumentationError> {
        if target_uid < 0 {
            return Err(ActiveInstrumentationError::InvalidUid(target_uid));
        }
        let process_state = self.lock_process_state();
        let Some(record) = process_state
            .active_instrumentation
            .iter()
            .find(|record| record.target_uid == target_uid)
        else {
            return Ok(None);
        };
        if record.ui_automation_connection.is_none() {
            return Err(ActiveInstrumentationError::MissingUiAutomationConnection(
                target_uid,
            ));
        }
        Ok(Some(ActiveInstrumentationShellTarget {
            target_uid,
            target_package: record.target_package.clone(),
        }))
    }

    /// Publishes one updated active UID record and its observer change under `mProcLock` order.
    pub fn publish(&self, uid: i32, state: UidState, change: u32) -> Result<u32, UidObserverError> {
        if uid < 0 {
            return Err(UidObserverError::InvalidUid(uid));
        }
        let mut process_state = self.lock_process_state();
        // ProcessList.addProcessNameLocked creates the UidRecord and notifies ATMS before
        // OomAdjuster can publish a state transition. OOM must never synthesize a new record.
        let active = process_state.uids.get_mut(&uid)
            .ok_or(UidObserverError::MissingActiveUid(uid))?;
        lock_unpoisoned(active.record.0.fields()).state = state;
        let enqueued = self.observers.enqueue_uid_change(
            Some(active.pending_change()),
            UidChangeRecord {
                uid,
                change,
                proc_state: state.set_proc_state,
                proc_adj: state.min_proc_adj,
                proc_state_seq: state.cur_proc_state_seq,
                capability: state.set_capability,
                ephemeral: state.ephemeral,
            },
        )?;
        active.set_last_reported_change(enqueued);
        Ok(enqueued)
    }

    /// AMS evaluated the observer arguments before its cached-idle kill prefix. Keep that
    /// value point, while GONE's idle test is evaluated after the kill as in enqueueUidChange.
    pub(crate) fn enqueue_oom_uid_change_captured(&self, record: &UidRecordHandle,
        state: UidState, mut change: u32) -> Result<u32, UidObserverError> {
        let (uid, pending, idle) = {
            let fields = lock_unpoisoned(record.0.fields());
            (fields.uid, fields.pending_change, fields.state.idle)
        };
        if !idle && change & CHANGE_GONE != 0 { change |= CHANGE_IDLE; }
        let enqueued = self.observers.enqueue_uid_change(Some(pending), UidChangeRecord {
            uid, change, proc_state: state.set_proc_state, proc_adj: state.min_proc_adj,
            proc_state_seq: state.cur_proc_state_seq, capability: state.set_capability,
            ephemeral: state.ephemeral,
        })?;
        record.set_last_reported_oom_change(enqueued);
        Ok(enqueued)
    }

    /// Original OomAdjuster.setUidTempAllowlistStateLSP only commits curAllowlisted.
    /// The subsequent OOM pass owns setAllowlisted/idle and observer publication.
    pub fn set_uid_cur_allowlisted(&self, uid: i32, allowlisted: bool) -> bool {
        let state = self.lock_process_state();
        let Some(active) = state.uids.get(&uid) else { return false; };
        let mut record = lock_unpoisoned(active.record.0.fields());
        if record.state.cur_allowlisted == allowlisted { return false; }
        record.state.cur_allowlisted = allowlisted;
        true
    }

    /// Publishes the final change through the UID record's stable token, then removes it.
    pub fn remove(&self, uid: i32) -> Result<u32, UidObserverError> {
        if uid < 0 {
            return Err(UidObserverError::InvalidUid(uid));
        }
        let mut process_state = self.lock_process_state();
        let Some(active) = process_state.uids.get(&uid).cloned() else {
            // ProcessList only enters the last-process removal path with the process's
            // UidRecord.  The separate no-record stop path must obtain ephemeral state
            // from PackageManager before calling `enqueue_gone_without_record`.
            return Err(UidObserverError::MissingActiveUid(uid));
        };
        let mut change = CHANGE_GONE | CHANGE_PROCSTATE;
        let state = active.state();
        if !state.idle {
            change |= CHANGE_IDLE;
        }
        let result = self.observers.enqueue_uid_change(
            Some(active.pending_change()),
            UidChangeRecord {
                uid,
                change,
                proc_state: state.set_proc_state,
                proc_adj: state.min_proc_adj,
                proc_state_seq: state.cur_proc_state_seq,
                capability: state.set_capability,
                ephemeral: state.ephemeral,
            },
        );
        process_state.uids.remove(&uid);
        result
    }

    /// Publishes a gone UID for the rare AMS path that has no `UidRecord`.
    pub fn enqueue_gone_without_record(
        &self,
        uid: i32,
        ephemeral: bool,
    ) -> Result<u32, UidObserverError> {
        if uid < 0 {
            return Err(UidObserverError::InvalidUid(uid));
        }
        self.observers
            .enqueue_uid_change(None, UidChangeRecord::gone(uid, ephemeral))
    }

    /// Returns the observer controller owned by this ActivityManager authority.
    pub fn observers(&self) -> UidObserverController {
        self.observers.clone()
    }
}

impl super::services::ServiceUidStateSource for UidStateAuthority {
    fn uid_process_state(&self, uid: u32) -> Result<i32, String> {
        let uid = i32::try_from(uid)
            .map_err(|_| format!("Android UID {uid} exceeds the signed range"))?;
        UidStateAuthority::uid_process_state(self, uid).map_err(|error| error.to_string())
    }

    fn uid_process_capability(&self, uid: u32) -> Result<i32, String> {
        let uid = i32::try_from(uid)
            .map_err(|_| format!("Android UID {uid} exceeds the signed range"))?;
        UidStateAuthority::uid_process_capability(self, uid).map_err(|error| error.to_string())
    }

    fn is_temp_allowlisted_for_fgs_while_in_use(&self, uid: u32) -> Result<bool, String> {
        let uid = i32::try_from(uid)
            .map_err(|_| format!("Android UID {uid} exceeds the signed range"))?;
        Ok(UidStateAuthority::is_temp_allowlisted_for_fgs_while_in_use(
            self, uid,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native_ui_thread::UiThread;
    use std::sync::mpsc;
    use std::time::Duration;

    struct RecordingObserver {
        sender: Mutex<mpsc::Sender<String>>,
        fail_after: Option<&'static str>,
    }

    impl RecordingObserver {
        fn record(&self, value: String) -> Result<(), String> {
            lock_unpoisoned(&self.sender).send(value.clone()).unwrap();
            if self.fail_after == Some(value.as_str()) {
                Err("remote observer failed".into())
            } else {
                Ok(())
            }
        }
    }

    impl UidObserverCallbacks for RecordingObserver {
        fn on_uid_gone(&self, uid: i32, disabled: bool) -> Result<(), String> {
            self.record(format!("gone:{uid}:{disabled}"))
        }

        fn on_uid_active(&self, uid: i32) -> Result<(), String> {
            self.record(format!("active:{uid}"))
        }

        fn on_uid_idle(&self, uid: i32, disabled: bool) -> Result<(), String> {
            self.record(format!("idle:{uid}:{disabled}"))
        }

        fn on_uid_state_changed(
            &self,
            uid: i32,
            proc_state: i32,
            sequence: i64,
            capability: i32,
        ) -> Result<(), UidObserverCallbackFailure> {
            self.record(format!("state:{uid}:{proc_state}:{sequence}:{capability}")).map_err(Into::into)
        }

        fn on_uid_proc_adj_changed(&self, uid: i32, adj: i32) -> Result<(), String> {
            self.record(format!("adj:{uid}:{adj}"))
        }

        fn on_uid_cached_changed(&self, uid: i32, cached: bool) -> Result<(), String> {
            self.record(format!("cached:{uid}:{cached}"))
        }
    }

    fn observer(
        sender: mpsc::Sender<String>,
        fail_after: Option<&'static str>,
    ) -> Arc<dyn UidObserverCallbacks> {
        Arc::new(RecordingObserver {
            sender: Mutex::new(sender),
            fail_after,
        })
    }

    fn config(which: u32, cutpoint: i32, uids: Option<Vec<i32>>) -> UidObserverConfig {
        UidObserverConfig {
            calling_uid: 1_000,
            calling_package: Some("android".into()),
            which,
            cutpoint,
            can_interact_across_users: true,
            uids,
        }
    }

    fn block_ui(ui: &UiThread) -> mpsc::Sender<()> {
        let (entered_sender, entered_receiver) = mpsc::channel();
        let entered_sender = Arc::new(Mutex::new(entered_sender));
        let (release_sender, release_receiver) = mpsc::channel();
        let release_receiver = Arc::new(Mutex::new(release_receiver));
        let blocker = ui
            .create_handler(true, false)
            .typed(Arc::new(move |(): ()| {
                lock_unpoisoned(&entered_sender).send(()).unwrap();
                lock_unpoisoned(&release_receiver).recv().unwrap();
            }));
        blocker.send((), MessageOptions::default()).unwrap();
        entered_receiver
            .recv_timeout(Duration::from_secs(1))
            .unwrap();
        release_sender
    }

    #[test]
    fn pending_merge_matches_gone_active_cached_and_sticky_change_bits() {
        assert_eq!(
            merge_with_pending_change(
                CHANGE_GONE,
                CHANGE_ACTIVE | CHANGE_CACHED | CHANGE_CAPABILITY | CHANGE_PROCADJ
            ),
            CHANGE_GONE | CHANGE_CAPABILITY | CHANGE_PROCADJ
        );
        assert_eq!(
            merge_with_pending_change(CHANGE_UNCACHED, CHANGE_IDLE | CHANGE_PROCSTATE),
            CHANGE_UNCACHED | CHANGE_IDLE | CHANGE_PROCSTATE
        );
    }

    #[test]
    fn ui_dispatch_merges_stable_uid_record_and_preserves_callback_order() {
        let ui = UiThread::start_isolated().unwrap();
        let controller = UidObserverController::attach(ui.create_handler(true, false));
        let (sender, receiver) = mpsc::channel();
        controller
            .register(
                observer(sender, None),
                config(
                    UID_OBSERVER_ACTIVE
                        | UID_OBSERVER_CACHED
                        | UID_OBSERVER_PROCSTATE
                        | UID_OBSERVER_PROC_OOM_ADJ,
                    PROCESS_STATE_FOREGROUND_SERVICE,
                    None,
                ),
            )
            .unwrap();
        let release_ui = block_ui(&ui);
        let token = PendingUidChangeToken::new();
        controller
            .enqueue_uid_change(
                Some(token),
                UidChangeRecord {
                    uid: 10_123,
                    change: CHANGE_ACTIVE | CHANGE_CACHED | CHANGE_PROCSTATE,
                    proc_state: PROCESS_STATE_TOP,
                    proc_adj: 100,
                    proc_state_seq: 1,
                    capability: 0,
                    ephemeral: false,
                },
            )
            .unwrap();
        controller
            .enqueue_uid_change(
                Some(token),
                UidChangeRecord {
                    uid: 10_123,
                    change: CHANGE_PROCADJ,
                    proc_state: PROCESS_STATE_TOP,
                    proc_adj: 50,
                    proc_state_seq: 1,
                    capability: 0,
                    ephemeral: false,
                },
            )
            .unwrap();
        release_ui.send(()).unwrap();

        assert_eq!(
            receiver.recv_timeout(Duration::from_secs(1)).unwrap(),
            "active:10123"
        );
        assert_eq!(
            receiver.recv_timeout(Duration::from_secs(1)).unwrap(),
            "cached:10123:true"
        );
        assert_eq!(
            receiver.recv_timeout(Duration::from_secs(1)).unwrap(),
            "state:10123:2:1:0"
        );
        assert_eq!(
            receiver.recv_timeout(Duration::from_secs(1)).unwrap(),
            "adj:10123:50"
        );
        assert!(receiver.recv_timeout(Duration::from_millis(20)).is_err());
        assert_eq!(controller.dispatch_count(), 1);
        controller.shutdown();
        ui.shutdown_isolated(true).unwrap();
    }

    #[test]
    fn filters_cutpoint_and_posted_uid_mutations_match_aosp() {
        let ui = UiThread::start_isolated().unwrap();
        let controller = UidObserverController::attach(ui.create_handler(true, false));
        let (sender, receiver) = mpsc::channel();
        let handle = controller
            .register(
                observer(sender, None),
                config(
                    UID_OBSERVER_PROCSTATE | UID_OBSERVER_GONE,
                    PROCESS_STATE_FOREGROUND_SERVICE,
                    Some(vec![10_123]),
                ),
            )
            .unwrap();
        controller.add_uid_to_observer(handle, 10_124).unwrap();
        controller
            .enqueue_uid_change(
                None,
                UidChangeRecord {
                    uid: 10_124,
                    change: CHANGE_PROCSTATE,
                    proc_state: PROCESS_STATE_TOP,
                    proc_adj: 0,
                    proc_state_seq: 1,
                    capability: 0,
                    ephemeral: false,
                },
            )
            .unwrap();
        assert_eq!(
            receiver.recv_timeout(Duration::from_secs(1)).unwrap(),
            "state:10124:2:1:0"
        );

        // Same side of the cutpoint is suppressed, crossing it is delivered.
        for (state, sequence) in [(PROCESS_STATE_PERSISTENT, 2), (10, 3)] {
            controller
                .enqueue_uid_change(
                    None,
                    UidChangeRecord {
                        uid: 10_124,
                        change: CHANGE_PROCSTATE,
                        proc_state: state,
                        proc_adj: 0,
                        proc_state_seq: sequence,
                        capability: 0,
                        ephemeral: false,
                    },
                )
                .unwrap();
        }
        assert_eq!(
            receiver.recv_timeout(Duration::from_secs(1)).unwrap(),
            "state:10124:10:3:0"
        );
        assert!(receiver.recv_timeout(Duration::from_millis(20)).is_err());

        controller.remove_uid_from_observer(handle, 10_124).unwrap();
        controller
            .enqueue_uid_change(None, UidChangeRecord::gone(10_124, false))
            .unwrap();
        assert!(receiver.recv_timeout(Duration::from_millis(20)).is_err());
        controller.shutdown();
        ui.shutdown_isolated(true).unwrap();
    }

    #[test]
    fn observer_callback_can_reenter_registration_state_without_owner_lock_deadlock() {
        struct ReentrantObserver {
            controller: UidObserverController,
            handle: Mutex<Option<UidObserverHandle>>,
            sender: Mutex<mpsc::Sender<UidObserverStats>>,
        }

        impl UidObserverCallbacks for ReentrantObserver {
            fn on_uid_active(&self, _uid: i32) -> Result<(), String> {
                let handle = lock_unpoisoned(&self.handle)
                    .as_ref()
                    .copied()
                    .ok_or_else(|| "observer handle was not published".to_owned())?;
                let stats = self
                    .controller
                    .registration_stats(handle)
                    .ok_or_else(|| "observer registration disappeared".to_owned())?;
                lock_unpoisoned(&self.sender)
                    .send(stats)
                    .map_err(|error| error.to_string())
            }
        }

        let ui = UiThread::start_isolated().unwrap();
        let controller = UidObserverController::attach(ui.create_handler(true, false));
        let (sender, receiver) = mpsc::channel();
        let observer = Arc::new(ReentrantObserver {
            controller: controller.clone(),
            handle: Mutex::new(None),
            sender: Mutex::new(sender),
        });
        let handle = controller
            .register(observer.clone(), config(UID_OBSERVER_ACTIVE, -1, None))
            .unwrap();
        *lock_unpoisoned(&observer.handle) = Some(handle);

        controller
            .enqueue_uid_change(
                None,
                UidChangeRecord {
                    uid: 10_123,
                    change: CHANGE_ACTIVE,
                    proc_state: PROCESS_STATE_TOP,
                    proc_adj: 0,
                    proc_state_seq: 1,
                    capability: 0,
                    ephemeral: false,
                },
            )
            .unwrap();
        assert_eq!(
            receiver.recv_timeout(Duration::from_secs(1)).unwrap(),
            UidObserverStats::default()
        );

        controller.shutdown();
        ui.shutdown_isolated(true).unwrap();
    }

    #[test]
    fn process_state_query_prioritizes_pending_top_and_gone_adds_idle() {
        let ui = UiThread::start_isolated().unwrap();
        let controller = UidObserverController::attach(ui.create_handler(true, false));
        let authority = UidStateAuthority::new(controller.clone(), Arc::new(parking_lot::ReentrantMutex::new(())));
        let (sender, receiver) = mpsc::channel();
        controller
            .register(
                observer(sender, None),
                config(UID_OBSERVER_GONE | UID_OBSERVER_IDLE, -1, None),
            )
            .unwrap();
        authority.create_process_uid_record(10_123, false, false).unwrap();
        authority
            .publish(
                10_123,
                UidState {
                    cur_proc_state: 10,
                    set_proc_state: 10,
                    min_proc_adj: 500,
                    cur_proc_state_seq: 1,
                    cur_capability: 0,
                    set_capability: 0,
                    ephemeral: false,
                    idle: false,
                    set_idle: false,
                    cur_allowlisted: false,
                    set_allowlisted: false,
                },
                CHANGE_ACTIVE | CHANGE_PROCSTATE,
            )
            .unwrap();
        assert_eq!(authority.uid_process_state_internal(10_123), 10);
        assert!(authority.add_pending_top(10_123, 4321).unwrap());
        assert_eq!(
            authority.uid_process_state(10_123).unwrap(),
            PROCESS_STATE_TOP
        );
        authority.remove(10_123).unwrap();
        assert_eq!(
            receiver.recv_timeout(Duration::from_secs(1)).unwrap(),
            "idle:10123:false"
        );
        assert_eq!(
            receiver.recv_timeout(Duration::from_secs(1)).unwrap(),
            "gone:10123:false"
        );
        assert_eq!(
            authority.uid_process_state(10_123).unwrap(),
            PROCESS_STATE_TOP
        );
        let added = authority.pending_top_pid_time(10_123, 4321);
        assert_ne!(added, 0);
        assert!(!authority.delete_pending_top(10_123, added - 1).unwrap());
        assert!(authority.delete_pending_top(10_123, added).unwrap());
        assert_eq!(
            authority.uid_process_state(10_123).unwrap(),
            PROCESS_STATE_NONEXISTENT
        );
        controller.shutdown();
        ui.shutdown_isolated(true).unwrap();
    }

    #[test]
    fn instrumentation_source_uses_reverse_active_order_under_process_lock() {
        let ui = UiThread::start_isolated().unwrap();
        let controller = UidObserverController::attach(ui.create_handler(true, false));
        let authority = UidStateAuthority::new(controller.clone(), Arc::new(parking_lot::ReentrantMutex::new(())));

        let older = authority
            .start_instrumentation(20_001, 10_042, "target.older".to_owned(), None)
            .unwrap();
        assert_eq!(authority.instrumentation_source_uid(10_042), Some(20_001));
        let other_target = authority
            .start_instrumentation(20_002, 10_043, "target.other".to_owned(), None)
            .unwrap();
        let newer = authority
            .start_instrumentation(20_003, 10_042, "target.newer".to_owned(), None)
            .unwrap();
        assert_eq!(authority.instrumentation_source_uid(10_042), Some(20_003));

        assert!(authority.finish_instrumentation(newer).is_some());
        assert_eq!(authority.instrumentation_source_uid(10_042), Some(20_001));
        assert!(authority.finish_instrumentation(older).is_some());
        assert!(authority.remove_instrumentation(older));
        assert_eq!(authority.instrumentation_source_uid(10_042), None);
        assert!(authority.finish_instrumentation(other_target).is_some());
        assert!(authority.remove_instrumentation(other_target));
        assert!(authority.remove_instrumentation(newer));
        assert!(!authority.remove_instrumentation(newer));

        controller.shutdown();
        ui.shutdown_isolated(true).unwrap();
    }
}
