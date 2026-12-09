// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AppOps mode-watcher registry and ActivityManager owner callback dispatch.
//!
//! This mirrors the API-34 `AppOpsCheckingServiceImpl`/`ModeCallback` behavior without a generic
//! event bus. Binder backends provide stable watcher IDs, callbacks, package visibility decisions,
//! and death removal; notifications are typed tokens on the existing AppOps ActivityManager Looper.

use super::{
    lock_unpoisoned, AppOpsActivityManagerQueueError, AppOpsActivityManagerQueueHandle,
    AppOpsModeWatcherEventSink,
};
use crate::native_appops_state::{AppOpCatalog, AppOpsStateError, NUM_OPS};
use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, Mutex};

/// `AppOpsManager.OP_NONE` wildcard input.
pub const OP_NONE: i32 = -1;
/// UID wildcard used by internal AppOps mode notifications.
pub const UID_ANY: i32 = -2;
/// Request callbacks when `MODE_FOREGROUND` evaluation may change.
pub const WATCH_FOREGROUND_CHANGES: u32 = 1 << 0;
/// Report a controlling switch operation instead of the originally watched operation.
pub const CALL_BACK_ON_SWITCHED_OP: u32 = 1 << 1;

const ALL_OPS: i32 = -2;

/// PackageManager and permission facts used by mode-watcher dispatch.
pub trait AppOpsModeWatcherEnvironment: Send + Sync {
    /// Returns packages belonging to one full Android UID in PackageManager order.
    fn packages_for_uid(&self, uid: u32) -> Result<Vec<String>, String>;
    /// Whether the registering process may observe a restricted-read operation.
    fn may_read_restricted_op(&self, calling_pid: i32, calling_uid: u32) -> bool;
}

/// Owner-specific callback implemented by the AppOps Binder backend.
pub struct AppOpsModeWatcherCallbackFailure {
    /// The owned callback failure, retaining its original payload and readout.
    pub failure: native_framework::native_handler_runtime::CallbackFailure,
    /// Whether the callback producer declared the checked remote-exception catch.
    pub remote_exception: bool,
}

/// The original mode-watcher callback and its process-local failure-preserving dispatch.
pub trait AppOpsModeWatcherCallback: Send + Sync {
    /// Delivers one `IAppOpsCallback.opChanged` equivalent.
    fn op_changed(&self, op: u32, uid: i32, package_name: Option<&str>) -> binder::Result<()>;

    /// Keeps a process-local callback's original failure, not a String/status replacement.
    /// Existing Binder callbacks retain their original transport/checked-catch projection.
    fn dispatch_op_changed(&self, op: u32, uid: i32, package_name: Option<&str>)
        -> Result<(), AppOpsModeWatcherCallbackFailure> {
        self.op_changed(op, uid, package_name).map_err(|status| {
            let remote_exception = native_framework::native_binder_death::is_remote_aidl_exception_status(&status);
            AppOpsModeWatcherCallbackFailure {
                failure: native_framework::native_binder_death::failure::status_to_callback_failure(status),
                remote_exception,
            }
        })
    }
}

impl<F> AppOpsModeWatcherCallback for F
where
    F: Fn(u32, i32, Option<&str>) -> binder::Result<()> + Send + Sync,
{
    fn op_changed(&self, op: u32, uid: i32, package_name: Option<&str>) -> binder::Result<()> {
        self(op, uid, package_name)
    }
}

/// One `startWatchingModeWithFlags` registration request.
pub struct AppOpsModeWatcherRegistration {
    /// Stable Binder callback identity supplied by the service backend.
    pub watcher_id: u64,
    /// Requested API-34 op code, or `OP_NONE`.
    pub requested_op: i32,
    /// Optional package registration after Package visibility filtering.
    pub package_name: Option<String>,
    /// Whether the caller is allowed to add the package watcher index.
    pub may_watch_package: bool,
    /// AppOps watcher flags.
    pub flags: u32,
    /// Optional UID filter; `None` watches every UID.
    pub watched_uid: Option<u32>,
    /// UID that registered the callback.
    pub calling_uid: u32,
    /// PID that registered the callback.
    pub calling_pid: i32,
    /// Binder callback transport.
    pub callback: Arc<dyn AppOpsModeWatcherCallback>,
}

/// Invalid watcher registration.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AppOpsModeWatcherError {
    /// Requested op is outside `OP_NONE.._NUM_OP`.
    InvalidOp(i32),
    /// API-34 catalog lookup failed.
    Catalog(AppOpsStateError),
    /// Package owner could not supply the current UID package set.
    Environment(String),
}

impl fmt::Display for AppOpsModeWatcherError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidOp(op) => write!(formatter, "invalid watched AppOps code {op}"),
            Self::Catalog(error) => error.fmt(formatter),
            Self::Environment(error) => formatter.write_str(error),
        }
    }
}

impl std::error::Error for AppOpsModeWatcherError {}

/// Retained asynchronous watcher diagnostic.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AppOpsModeWatcherDiagnostic {
    /// The ActivityManager owner queue rejected a typed notification.
    ActivityManagerQueueRejected(AppOpsActivityManagerQueueError),
}

struct Watcher {
    flags: u32,
    watched_op: i32,
    watched_uid: Option<u32>,
    calling_uid: u32,
    calling_pid: i32,
    callback: Arc<dyn AppOpsModeWatcherCallback>,
}

struct PendingNotification {
    watcher: Arc<Watcher>,
    changed_switch_code: u32,
    uid: i32,
    package_name: Option<String>,
}

#[derive(Clone)]
struct NotificationSpec {
    watcher: Arc<Watcher>,
    changed_switch_code: u32,
    uid: i32,
    package_name: Option<String>,
}

#[derive(Default)]
struct WatcherState {
    watchers: BTreeMap<u64, Arc<Watcher>>,
    op_watchers: BTreeMap<u32, Vec<u64>>,
    package_watchers: BTreeMap<String, Vec<u64>>,
    pending: BTreeMap<u64, PendingNotification>,
    next_notification_id: u64,
    diagnostics: Vec<AppOpsModeWatcherDiagnostic>,
}

/// Copy of the original op-indexed ArraySet, retaining each original callback object.
pub struct AppOpsOpModeListeners(Vec<Arc<Watcher>>);

/// AppOps mode-watcher authority attached to the ActivityManager owner queue.
pub struct AppOpsModeWatchers {
    state: Mutex<WatcherState>,
    service_monitor: Mutex<Option<Arc<native_monitor_client::Monitor>>>,
    activity_manager_queue: AppOpsActivityManagerQueueHandle,
    catalog: AppOpCatalog,
    environment: Arc<dyn AppOpsModeWatcherEnvironment>,
}

impl AppOpsModeWatchers {
    /// Binds the registry to the owner-local AppOps ActivityManager queue.
    pub fn attach(
        activity_manager_queue: AppOpsActivityManagerQueueHandle,
        catalog: AppOpCatalog,
        environment: Arc<dyn AppOpsModeWatcherEnvironment>,
    ) -> Result<Arc<Self>, String> {
        let watchers = Arc::new(Self {
            state: Mutex::new(WatcherState::default()),
            service_monitor: Mutex::new(None),
            activity_manager_queue: activity_manager_queue.clone(),
            catalog,
            environment,
        });
        let sink: Arc<dyn AppOpsModeWatcherEventSink> = watchers.clone();
        activity_manager_queue.bind_mode_watcher_sink(Arc::downgrade(&sink))?;
        Ok(watchers)
    }

    pub(crate) fn bind_service_monitor(&self, monitor: Arc<native_monitor_client::Monitor>) {
        *lock_unpoisoned(&self.service_monitor) = Some(monitor);
    }

    /// Adds op/package indexes. Reusing a Binder ID preserves the first callback metadata, as in
    /// AOSP's single `ModeCallback` object registered into multiple `ArraySet`s.
    pub fn start_watching(
        &self,
        registration: AppOpsModeWatcherRegistration,
    ) -> Result<bool, AppOpsModeWatcherError> {
        if registration.requested_op < OP_NONE
            || registration.requested_op >= i32::try_from(NUM_OPS).unwrap_or(i32::MAX)
        {
            return Err(AppOpsModeWatcherError::InvalidOp(registration.requested_op));
        }
        let switch_code = if registration.requested_op == OP_NONE {
            None
        } else {
            Some(
                self.catalog
                    .switch_code(registration.requested_op as u32)
                    .map_err(AppOpsModeWatcherError::Catalog)?,
            )
        };
        let watched_op = if registration.flags & CALL_BACK_ON_SWITCHED_OP != 0 {
            switch_code.map_or(OP_NONE, |code| code as i32)
        } else if registration.requested_op == OP_NONE {
            ALL_OPS
        } else {
            registration.requested_op
        };

        let mut state = lock_unpoisoned(&self.state);
        let is_new = !state.watchers.contains_key(&registration.watcher_id);
        if is_new {
            state.watchers.insert(
                registration.watcher_id,
                Arc::new(Watcher {
                    flags: registration.flags,
                    watched_op,
                    watched_uid: registration.watched_uid,
                    calling_uid: registration.calling_uid,
                    calling_pid: registration.calling_pid,
                    callback: registration.callback,
                }),
            );
        }
        if let Some(switch_code) = switch_code {
            insert_unique(
                state.op_watchers.entry(switch_code).or_default(),
                registration.watcher_id,
            );
        }
        if registration.may_watch_package {
            if let Some(package_name) = registration.package_name {
                insert_unique(
                    state.package_watchers.entry(package_name).or_default(),
                    registration.watcher_id,
                );
            }
        }
        Ok(is_new)
    }

    /// Removes all indexes for one Binder callback ID. Already-enqueued callbacks retain their
    /// callback allocation, matching Handler messages posted before explicit stop or Binder death.
    pub fn stop_watching(&self, watcher_id: u64) -> bool {
        let mut state = lock_unpoisoned(&self.state);
        if state.watchers.remove(&watcher_id).is_none() {
            return false;
        }
        remove_id_from_indexes(&mut state.op_watchers, watcher_id);
        remove_id_from_indexes(&mut state.package_watchers, watcher_id);
        true
    }

    /// Whether the canonical registry still owns one callback identity.
    ///
    /// Owner-local projections use this only to fail closed if their retained callback was
    /// removed outside its lifecycle. It does not create a second watcher registry or expose the
    /// callback allocation.
    pub fn contains_watcher(&self, watcher_id: u64) -> bool {
        lock_unpoisoned(&self.state)
            .watchers
            .contains_key(&watcher_id)
    }

    /// Whether an op has at least one watcher requesting foreground-state callbacks.
    pub fn has_foreground_watcher(&self, code: u32) -> Result<bool, AppOpsModeWatcherError> {
        let switch_code = self
            .catalog
            .switch_code(code)
            .map_err(AppOpsModeWatcherError::Catalog)?;
        let state = lock_unpoisoned(&self.state);
        Ok(state
            .op_watchers
            .get(&switch_code)
            .into_iter()
            .flatten()
            .filter_map(|id| state.watchers.get(id))
            .any(|watcher| watcher.flags & WATCH_FOREGROUND_CHANGES != 0))
    }

    /// Enqueues callbacks interested in one package-level switch-mode change.
    pub fn notify_package_mode_changed(
        &self,
        code: u32,
        uid: u32,
        package_name: &str,
        watcher_to_ignore: Option<u64>,
    ) -> Result<usize, AppOpsModeWatcherError> {
        let switch_code = self
            .catalog
            .switch_code(code)
            .map_err(AppOpsModeWatcherError::Catalog)?;
        let uid = i32::try_from(uid)
            .map_err(|_| AppOpsModeWatcherError::Catalog(AppOpsStateError::InvalidUid(uid)))?;
        let mut state = lock_unpoisoned(&self.state);
        let mut ids = Vec::new();
        append_unique_ids(
            &mut ids,
            state.op_watchers.get(&switch_code).map(Vec::as_slice),
        );
        append_unique_ids(
            &mut ids,
            state.package_watchers.get(package_name).map(Vec::as_slice),
        );
        if let Some(ignored) = watcher_to_ignore {
            ids.retain(|id| *id != ignored);
        }
        let specs = ids
            .into_iter()
            .filter_map(|id| state.watchers.get(&id).cloned())
            .map(|watcher| NotificationSpec {
                watcher,
                changed_switch_code: switch_code,
                uid,
                package_name: Some(package_name.to_owned()),
            })
            .collect::<Vec<_>>();
        Ok(self.enqueue_locked(&mut state, specs))
    }

    /// AppOpsCheckingServiceImpl returns an empty, nonnull ArraySet when no op is indexed.
    /// Caller holds the original AppOps monitor while acquiring this copy.
    pub fn get_op_mode_changed_listeners(&self, code: u32) -> AppOpsOpModeListeners {
        let state = lock_unpoisoned(&self.state);
        let mut listeners: Vec<_> = state.op_watchers.get(&code).into_iter().flatten()
            .filter_map(|id| state.watchers.get(id).cloned()).collect();
        // ModeCallback inherits identity hash. Native object identity replaces only the ART
        // header mechanism; retain ArraySet's hash ordering and collision insertion order.
        let identity_hash = |value: &Arc<Watcher>|
            ((Arc::as_ptr(value) as usize >> 3) & 0x7fff_ffff).max(1);
        native_framework::native_arrays::stable_sort_by(&mut listeners, |left, right|
            identity_hash(left).cmp(&identity_hash(right)));
        AppOpsOpModeListeners(listeners)
    }

    /// Original synchronous notifyOpChanged(ArraySet,...), not an extra Handler message.
    pub fn notify_op_mode_listeners(&self, listeners: &AppOpsOpModeListeners,
        code: u32, uid: i32, package: Option<&str>) -> Result<usize, String> {
        for watcher in &listeners.0 {
            self.notify_listener(&PendingNotification { watcher: watcher.clone(),
                changed_switch_code: code, uid, package_name: package.map(str::to_owned) })?;
        }
        Ok(listeners.0.len())
    }

    /// Enqueues op and package watcher callbacks for every package belonging to a UID.
    pub fn notify_uid_mode_changed(
        &self,
        code: u32,
        uid: u32,
        only_foreground: bool,
        watcher_to_ignore: Option<u64>,
    ) -> Result<usize, AppOpsModeWatcherError> {
        let switch_code = self
            .catalog
            .switch_code(code)
            .map_err(AppOpsModeWatcherError::Catalog)?;
        let packages = self
            .environment
            .packages_for_uid(uid)
            .map_err(AppOpsModeWatcherError::Environment)?;
        let callback_uid = i32::try_from(uid)
            .map_err(|_| AppOpsModeWatcherError::Catalog(AppOpsStateError::InvalidUid(uid)))?;
        let mut state = lock_unpoisoned(&self.state);
        let mut callback_packages: Vec<(u64, Vec<String>)> = Vec::new();

        if let Some(ids) = state.op_watchers.get(&switch_code) {
            for id in ids {
                let Some(watcher) = state.watchers.get(id) else {
                    continue;
                };
                if only_foreground && watcher.flags & WATCH_FOREGROUND_CHANGES == 0 {
                    continue;
                }
                callback_packages.push((*id, unique_strings(packages.iter().cloned())));
            }
        }
        for package_name in &packages {
            if let Some(ids) = state.package_watchers.get(package_name) {
                for id in ids {
                    let Some(watcher) = state.watchers.get(id) else {
                        continue;
                    };
                    if only_foreground && watcher.flags & WATCH_FOREGROUND_CHANGES == 0 {
                        continue;
                    }
                    if let Some((_, names)) = callback_packages
                        .iter_mut()
                        .find(|(candidate, _)| candidate == id)
                    {
                        insert_unique_string(names, package_name.clone());
                    } else {
                        callback_packages.push((*id, vec![package_name.clone()]));
                    }
                }
            }
        }
        if let Some(ignored) = watcher_to_ignore {
            callback_packages.retain(|(id, _)| *id != ignored);
        }

        let mut specs = Vec::new();
        for (id, package_names) in callback_packages {
            let Some(watcher) = state.watchers.get(&id).cloned() else {
                continue;
            };
            for package_name in package_names {
                specs.push(NotificationSpec {
                    watcher: watcher.clone(),
                    changed_switch_code: switch_code,
                    uid: callback_uid,
                    package_name: Some(package_name),
                });
            }
        }
        Ok(self.enqueue_locked(&mut state, specs))
    }

    /// Enqueues the deduplicated callback set produced by API-34 `resetAllModes`. The Java owner
    /// coalesces by callback Binder plus `(op, package)` across both UID-op and package-op scans;
    /// notably, UID is not part of that duplicate key.
    pub fn notify_reset_mode_changes(
        &self,
        changes: &[(u32, u32, String)],
    ) -> Result<usize, AppOpsModeWatcherError> {
        let mut resolved = Vec::with_capacity(changes.len());
        for (code, uid, package_name) in changes {
            let switch_code = self
                .catalog
                .switch_code(*code)
                .map_err(AppOpsModeWatcherError::Catalog)?;
            let callback_uid = i32::try_from(*uid)
                .map_err(|_| AppOpsModeWatcherError::Catalog(AppOpsStateError::InvalidUid(*uid)))?;
            resolved.push((*code, switch_code, callback_uid, package_name));
        }

        let mut state = lock_unpoisoned(&self.state);
        let mut delivered = BTreeMap::<u64, Vec<(u32, String)>>::new();
        let mut specs = Vec::new();
        for (code, switch_code, callback_uid, package_name) in resolved {
            let mut ids = Vec::new();
            append_unique_ids(
                &mut ids,
                state.op_watchers.get(&switch_code).map(Vec::as_slice),
            );
            append_unique_ids(
                &mut ids,
                state.package_watchers.get(package_name).map(Vec::as_slice),
            );
            for id in ids {
                let key = (code, package_name.clone());
                let watcher_changes = delivered.entry(id).or_default();
                if watcher_changes.contains(&key) {
                    continue;
                }
                watcher_changes.push(key);
                let Some(watcher) = state.watchers.get(&id).cloned() else {
                    continue;
                };
                specs.push(NotificationSpec {
                    watcher,
                    changed_switch_code: switch_code,
                    uid: callback_uid,
                    package_name: Some(package_name.clone()),
                });
            }
        }
        Ok(self.enqueue_locked(&mut state, specs))
    }

    /// Posts the original notifyWatchersOfChange message, not individual callbacks.
    /// Returns accepted messages, not the number of listeners at send time.
    pub fn notify_watchers_of_change(
        self: &Arc<Self>,
        code: u32,
        uid: i32,
    ) -> Result<usize, AppOpsModeWatcherError> {
        let receiver = self.clone();
        let executor = native_framework::native_handler_runtime::HandlerExecutor::new(
            self.activity_manager_queue.handler.handler());
        match executor.execute_fallible(move || {
            let listeners = {
                let monitor = lock_unpoisoned(&receiver.service_monitor).clone();
                let _guard = monitor.as_ref().map(|value| value.enter());
                receiver.get_op_mode_changed_listeners(code)
            };
            // The copied ArraySet keeps callbacks alive after unregister. No second post:
            // all callbacks precede the next updateStartedOpModeForUser message.
            for watcher in listeners.0 {
                receiver.notify_listener_typed(&PendingNotification {
                    watcher, changed_switch_code: code, uid, package_name: None,
                })?;
            }
            Ok(())
        }) {
            Ok(()) => Ok(1),
            // Original sendMessage's false return is ignored by these callers.
            Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => Ok(0),
            Err(error) => Err(AppOpsModeWatcherError::Environment(error.to_string())),
        }
    }

    /// Enqueues foreground-change callbacks for op watchers of one package mode. Package-only
    /// indexes do not participate, matching `AppOpsService.onUidStateChanged`.
    pub fn notify_foreground_package_mode_changed(
        &self,
        code: u32,
        uid: u32,
        package_name: &str,
    ) -> Result<usize, AppOpsModeWatcherError> {
        let switch_code = self
            .catalog
            .switch_code(code)
            .map_err(AppOpsModeWatcherError::Catalog)?;
        let callback_uid = i32::try_from(uid)
            .map_err(|_| AppOpsModeWatcherError::Catalog(AppOpsStateError::InvalidUid(uid)))?;
        let mut state = lock_unpoisoned(&self.state);
        let specs = state
            .op_watchers
            .get(&switch_code)
            .into_iter()
            .flatten()
            .filter_map(|id| state.watchers.get(id).cloned())
            .filter(|watcher| watcher.flags & WATCH_FOREGROUND_CHANGES != 0)
            .map(|watcher| NotificationSpec {
                watcher,
                changed_switch_code: switch_code,
                uid: callback_uid,
                package_name: Some(package_name.to_owned()),
            })
            .collect::<Vec<_>>();
        Ok(self.enqueue_locked(&mut state, specs))
    }

    /// Returns PackageManager's current package list for one UID.
    pub fn packages_for_uid(&self, uid: u32) -> Result<Vec<String>, AppOpsModeWatcherError> {
        self.environment
            .packages_for_uid(uid)
            .map_err(AppOpsModeWatcherError::Environment)
    }

    /// Number of live Binder callback identities.
    pub fn watcher_count(&self) -> usize {
        lock_unpoisoned(&self.state).watchers.len()
    }

    /// Drains queue-rejection diagnostics.
    pub fn drain_diagnostics(&self) -> Vec<AppOpsModeWatcherDiagnostic> {
        std::mem::take(&mut lock_unpoisoned(&self.state).diagnostics)
    }

    fn enqueue_locked(&self, state: &mut WatcherState, specs: Vec<NotificationSpec>) -> usize {
        let mut accepted = 0;
        for spec in specs {
            let notification_id = state.next_notification_id;
            state.next_notification_id = state.next_notification_id.wrapping_add(1);
            match self
                .activity_manager_queue
                .enqueue_mode_watcher_notification(notification_id)
            {
                Ok(()) => {
                    state.pending.insert(
                        notification_id,
                        PendingNotification {
                            watcher: spec.watcher,
                            changed_switch_code: spec.changed_switch_code,
                            uid: spec.uid,
                            package_name: spec.package_name,
                        },
                    );
                    accepted += 1;
                }
                Err(error) => state.diagnostics.push(
                    AppOpsModeWatcherDiagnostic::ActivityManagerQueueRejected(error),
                ),
            }
        }
        accepted
    }

    fn dispatch_notification(&self, notification_id: u64)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let notification = lock_unpoisoned(&self.state)
            .pending
            .remove(&notification_id)
            .ok_or_else(|| native_framework::native_handler_runtime::CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::NotFound,
                    format!("unknown AppOps mode-watcher notification {notification_id}"))))?;
        self.notify_listener_typed(&notification)
    }

    fn notify_listener(&self, notification: &PendingNotification) -> Result<(), String> {
        self.notify_listener_typed(notification).map_err(|error| error.to_string())
    }

    fn notify_listener_typed(&self, notification: &PendingNotification)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        if notification.uid != UID_ANY {
            if let Some(watched_uid) = notification.watcher.watched_uid {
                if i32::try_from(watched_uid).ok() != Some(notification.uid) {
                    return Ok(());
                }
            }
        }

        let emitted_codes = if notification.watcher.watched_op == ALL_OPS {
            self.catalog
                .switched_codes(notification.changed_switch_code)
                .map_err(native_framework::native_handler_runtime::CallbackFailure::new)?
        } else if notification.watcher.watched_op == OP_NONE {
            vec![notification.changed_switch_code]
        } else {
            vec![notification.watcher.watched_op as u32]
        };
        for code in emitted_codes {
            let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
            if self
                .catalog
                .restricts_read(code).map_err(native_framework::native_handler_runtime::CallbackFailure::new)?
                && !self.environment.may_read_restricted_op(
                    notification.watcher.calling_pid,
                    notification.watcher.calling_uid,
                )
            {
                continue;
            }
            // AOSP ignores RemoteException from dead callbacks; Binder death separately removes
            // live registry indexes. Preserve that observable behavior here.
            if let Err(error) = notification.watcher.callback.dispatch_op_changed(
                code,
                notification.uid,
                notification.package_name.as_deref(),
            ) {
                if !error.remote_exception { return Err(error.failure); }
            }
        }
        Ok(())
    }
}

impl AppOpsModeWatcherEventSink for AppOpsModeWatchers {
    fn dispatch_mode_watcher_notification(&self, notification_id: u64)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.dispatch_notification(notification_id)
    }
}

fn insert_unique(values: &mut Vec<u64>, value: u64) {
    if !values.contains(&value) {
        values.push(value);
    }
}

fn append_unique_ids(target: &mut Vec<u64>, source: Option<&[u64]>) {
    if let Some(source) = source {
        for value in source {
            insert_unique(target, *value);
        }
    }
}

fn unique_strings(values: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut result = Vec::new();
    for value in values {
        insert_unique_string(&mut result, value);
    }
    result
}

fn insert_unique_string(values: &mut Vec<String>, value: String) {
    if !values.contains(&value) {
        values.push(value);
    }
}

fn remove_id_from_indexes<K: Ord>(indexes: &mut BTreeMap<K, Vec<u64>>, watcher_id: u64) {
    indexes.retain(|_, ids| {
        ids.retain(|id| *id != watcher_id);
        !ids.is_empty()
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::AppOpsActivityManagerQueue;
    use crate::native_appops_state::MODE_DEFAULT;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[derive(Default)]
    struct Environment {
        packages: Mutex<BTreeMap<u32, Vec<String>>>,
        restricted_read: AtomicBool,
    }

    impl AppOpsModeWatcherEnvironment for Environment {
        fn packages_for_uid(&self, uid: u32) -> Result<Vec<String>, String> {
            Ok(lock_unpoisoned(&self.packages)
                .get(&uid)
                .cloned()
                .unwrap_or_default())
        }

        fn may_read_restricted_op(&self, _calling_pid: i32, _calling_uid: u32) -> bool {
            self.restricted_read.load(Ordering::SeqCst)
        }
    }

    type Observed = Arc<Mutex<Vec<(u32, i32, Option<String>)>>>;

    fn callback(observed: &Observed) -> Arc<dyn AppOpsModeWatcherCallback> {
        let observed = observed.clone();
        Arc::new(move |op, uid, package_name: Option<&str>| {
            lock_unpoisoned(&observed).push((op, uid, package_name.map(str::to_owned)));
            Ok(())
        })
    }

    fn registry() -> (
        AppOpsActivityManagerQueue,
        Arc<AppOpsModeWatchers>,
        Arc<Environment>,
    ) {
        let queue = AppOpsActivityManagerQueue::attach_current_thread(Arc::new(|| Ok(()))).unwrap();
        let environment = Arc::new(Environment::default());
        let catalog = AppOpCatalog::api34(MODE_DEFAULT).unwrap();
        let registry =
            AppOpsModeWatchers::attach(queue.handle(), catalog, environment.clone()).unwrap();
        (queue, registry, environment)
    }

    fn registration(
        watcher_id: u64,
        requested_op: i32,
        package_name: Option<&str>,
        flags: u32,
        callback: Arc<dyn AppOpsModeWatcherCallback>,
    ) -> AppOpsModeWatcherRegistration {
        AppOpsModeWatcherRegistration {
            watcher_id,
            requested_op,
            package_name: package_name.map(str::to_owned),
            may_watch_package: package_name.is_some(),
            flags,
            watched_uid: None,
            calling_uid: 10_000,
            calling_pid: 20,
            callback,
        }
    }

    #[test]
    fn switched_registration_reports_original_or_legacy_switch_code() {
        let (queue, registry, _) = registry();
        let modern = Arc::new(Mutex::new(Vec::new()));
        let legacy = Arc::new(Mutex::new(Vec::new()));
        registry
            .start_watching(registration(1, 2, None, 0, callback(&modern)))
            .unwrap();
        registry
            .start_watching(registration(
                2,
                2,
                None,
                CALL_BACK_ON_SWITCHED_OP,
                callback(&legacy),
            ))
            .unwrap();

        assert_eq!(registry.notify_watchers_of_change(0, UID_ANY).unwrap(), 1);
        queue.dispatch_ready().unwrap();
        assert_eq!(lock_unpoisoned(&modern)[0].0, 2);
        assert_eq!(lock_unpoisoned(&legacy)[0].0, 0);
        // The suspension path retains one copy across every package, even if registration
        // disappears after lookup. Delivery is synchronous and preserves null/signed values.
        let listeners = registry.get_op_mode_changed_listeners(0);
        assert!(registry.stop_watching(1));
        assert!(registry.stop_watching(2));
        assert_eq!(registry.notify_op_mode_listeners(&listeners, 0, -1, None).unwrap(), 2);
        assert_eq!(lock_unpoisoned(&modern)[1], (2, -1, None));
        assert_eq!(lock_unpoisoned(&legacy)[1], (0, -1, None));
        assert_eq!(queue.dispatch_ready().unwrap(), 0);
    }

    #[test]
    fn op_none_package_watcher_expands_every_operation_on_the_switch() {
        let (queue, registry, _) = registry();
        let observed = Arc::new(Mutex::new(Vec::new()));
        registry
            .start_watching(registration(
                1,
                OP_NONE,
                Some("com.example"),
                0,
                callback(&observed),
            ))
            .unwrap();
        assert_eq!(
            registry
                .notify_package_mode_changed(0, 10_001, "com.example", None)
                .unwrap(),
            1
        );
        queue.dispatch_ready().unwrap();
        assert_eq!(
            lock_unpoisoned(&observed)
                .iter()
                .map(|entry| entry.0)
                .collect::<Vec<_>>(),
            vec![0, 2, 10, 12, 41, 42, 109]
        );
    }

    #[test]
    fn uid_and_package_indexes_are_deduplicated_in_stable_order() {
        let (queue, registry, environment) = registry();
        lock_unpoisoned(&environment.packages)
            .insert(10_001, vec!["com.one".to_owned(), "com.two".to_owned()]);
        let observed = Arc::new(Mutex::new(Vec::new()));
        registry
            .start_watching(registration(
                7,
                26,
                Some("com.one"),
                WATCH_FOREGROUND_CHANGES,
                callback(&observed),
            ))
            .unwrap();
        assert_eq!(
            registry
                .notify_uid_mode_changed(26, 10_001, true, None)
                .unwrap(),
            2
        );
        queue.dispatch_ready().unwrap();
        assert_eq!(
            lock_unpoisoned(&observed)
                .iter()
                .map(|entry| entry.2.clone().unwrap())
                .collect::<Vec<_>>(),
            vec!["com.one", "com.two"]
        );
    }

    #[test]
    fn first_mode_callback_metadata_survives_additional_indexes() {
        let (queue, registry, _) = registry();
        let observed = Arc::new(Mutex::new(Vec::new()));
        registry
            .start_watching(registration(9, 2, None, 0, callback(&observed)))
            .unwrap();
        assert!(!registry
            .start_watching(registration(
                9,
                26,
                Some("com.example"),
                CALL_BACK_ON_SWITCHED_OP,
                callback(&Arc::new(Mutex::new(Vec::new()))),
            ))
            .unwrap());
        registry
            .notify_package_mode_changed(26, 10_001, "com.example", None)
            .unwrap();
        queue.dispatch_ready().unwrap();
        assert_eq!(lock_unpoisoned(&observed)[0].0, 2);
    }

    #[test]
    fn restricted_read_callback_requires_manage_appops_authority() {
        let (queue, registry, environment) = registry();
        let observed = Arc::new(Mutex::new(Vec::new()));
        registry
            .start_watching(registration(1, 119, None, 0, callback(&observed)))
            .unwrap();
        registry.notify_watchers_of_change(119, UID_ANY).unwrap();
        queue.dispatch_ready().unwrap();
        assert!(lock_unpoisoned(&observed).is_empty());

        environment.restricted_read.store(true, Ordering::SeqCst);
        registry.notify_watchers_of_change(119, UID_ANY).unwrap();
        queue.dispatch_ready().unwrap();
        assert_eq!(lock_unpoisoned(&observed).len(), 1);
    }

    #[test]
    fn explicit_stop_distinguishes_posted_snapshot_from_deferred_listener_lookup() {
        let (queue, registry, _) = registry();
        let observed = Arc::new(Mutex::new(Vec::new()));
        registry
            .start_watching(registration(1, 26, None, 0, callback(&observed)))
            .unwrap();
        registry.notify_package_mode_changed(26, 10_001, "com.example", None).unwrap();
        registry.notify_watchers_of_change(26, 10_001).unwrap();
        assert!(registry.stop_watching(1));
        assert_eq!(registry.watcher_count(), 0);
        queue.dispatch_ready().unwrap();
        assert_eq!(lock_unpoisoned(&observed).len(), 1);
        assert_eq!(registry.notify_watchers_of_change(26, 10_001).unwrap(), 1);
        registry.start_watching(registration(2, 26, None, 0, callback(&observed))).unwrap();
        queue.dispatch_ready().unwrap();
        assert_eq!(lock_unpoisoned(&observed).len(), 2);
    }

    #[test]
    fn post_quit_notify_watchers_ignores_original_send_message_false() {
        let (queue, registry, _) = registry();
        registry
            .start_watching(registration(
                1,
                26,
                None,
                0,
                callback(&Arc::new(Mutex::new(Vec::new()))),
            ))
            .unwrap();
        queue.quit(false);
        assert_eq!(registry.notify_watchers_of_change(26, 10_001).unwrap(), 0);
        assert!(registry.drain_diagnostics().is_empty());
    }
}
