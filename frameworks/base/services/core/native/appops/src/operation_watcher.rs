// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AppOps active, started, and noted watcher registries on the ActivityManager owner queue.
//!
//! Android 14 selects callbacks while holding the AppOps owner lock, posts a typed main-thread
//! message, then performs permission filtering and Binder delivery outside the lock. Stable
//! callback IDs are supplied by the Binder backend; explicit stop and Binder death share removal.

use super::{
    lock_unpoisoned, AppOpsActivityManagerQueueError, AppOpsActivityManagerQueueHandle,
    AppOpsOperationWatcherEventSink,
};
use crate::native_appops_state::{AppOpCatalog, AppOpsStateError};
use std::collections::BTreeMap;
use std::fmt;
use native_framework::native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex};

/// Package/permission facts needed at operation-watcher delivery time.
pub trait AppOpsOperationWatcherEnvironment: Send + Sync {
    /// Whether the registering process may observe an API-34 restricted-read operation.
    fn may_read_restricted_op(&self, calling_pid: i32, calling_uid: u32) -> bool;
}

/// Typed active-op callback payload.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppOpsActiveChanged {
    /// Exact requested operation code.
    pub code: u32,
    /// Full Android UID.
    pub uid: u32,
    /// Resolved package name.
    pub package_name: String,
    /// Canonical attribution tag.
    pub attribution_tag: Option<String>,
    /// Whether the operation became active.
    pub active: bool,
    /// Attribution-chain role flags.
    pub attribution_flags: u32,
    /// Attribution-chain identity.
    pub attribution_chain_id: i32,
}

/// Typed started-op callback payload.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppOpsStarted {
    /// Exact requested operation code.
    pub code: u32,
    /// Full Android UID.
    pub uid: u32,
    /// Resolved package name.
    pub package_name: String,
    /// Canonical attribution tag.
    pub attribution_tag: Option<String>,
    /// Exact self/proxy/proxied flags.
    pub flags: u32,
    /// Evaluated mode returned for the start.
    pub result: i32,
    /// Failed, started, or resumed start type.
    pub started_type: i32,
    /// Attribution-chain role flags.
    pub attribution_flags: u32,
    /// Attribution-chain identity.
    pub attribution_chain_id: i32,
}

/// Typed noted-op callback payload.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppOpsNoted {
    /// Exact requested operation code.
    pub code: u32,
    /// Full Android UID.
    pub uid: u32,
    /// Resolved package name.
    pub package_name: String,
    /// Canonical attribution tag.
    pub attribution_tag: Option<String>,
    /// Exact self/proxy/proxied flags.
    pub flags: u32,
    /// Evaluated note result.
    pub result: i32,
}

/// Owner-specific active-op callback implemented by the AppOps Binder backend.
pub trait AppOpsActiveWatcherCallback: Send + Sync {
    /// Delivers one `IAppOpsActiveCallback.opActiveChanged` equivalent.
    fn op_active_changed(&self, event: AppOpsActiveChanged) -> Result<(), String>;
}

impl<F> AppOpsActiveWatcherCallback for F
where
    F: Fn(AppOpsActiveChanged) -> Result<(), String> + Send + Sync,
{
    fn op_active_changed(&self, event: AppOpsActiveChanged) -> Result<(), String> {
        self(event)
    }
}

/// Owner-specific started-op callback implemented by the AppOps Binder backend.
pub trait AppOpsStartedWatcherCallback: Send + Sync {
    /// Delivers one `IAppOpsStartedCallback.opStarted` equivalent.
    fn op_started(&self, event: AppOpsStarted) -> Result<(), CallbackFailure>;
}

impl<F> AppOpsStartedWatcherCallback for F
where
    F: Fn(AppOpsStarted) -> Result<(), CallbackFailure> + Send + Sync,
{
    fn op_started(&self, event: AppOpsStarted) -> Result<(), CallbackFailure> {
        self(event)
    }
}

/// Owner-specific noted-op callback implemented by the AppOps Binder backend.
pub trait AppOpsNotedWatcherCallback: Send + Sync {
    /// Delivers one `IAppOpsNotedCallback.opNoted` equivalent.
    fn op_noted(&self, event: AppOpsNoted) -> Result<(), CallbackFailure>;
}

impl<F> AppOpsNotedWatcherCallback for F
where
    F: Fn(AppOpsNoted) -> Result<(), CallbackFailure> + Send + Sync,
{
    fn op_noted(&self, event: AppOpsNoted) -> Result<(), CallbackFailure> {
        self(event)
    }
}

/// One `startWatchingActive` registration after Binder permission resolution.
pub struct AppOpsActiveWatcherRegistration {
    /// Stable Binder callback identity.
    pub watcher_id: u64,
    /// Exact API-34 operation codes to watch.
    pub operations: Vec<u32>,
    /// Optional full UID filter; lack of `WATCH_APPOPS` maps to the caller UID.
    pub watched_uid: Option<u32>,
    /// UID that registered the callback.
    pub calling_uid: u32,
    /// PID that registered the callback.
    pub calling_pid: i32,
    /// Binder callback transport.
    pub callback: Arc<dyn AppOpsActiveWatcherCallback>,
}

/// One `startWatchingStarted` registration after Binder permission resolution.
pub struct AppOpsStartedWatcherRegistration {
    /// Stable Binder callback identity.
    pub watcher_id: u64,
    /// Exact API-34 operation codes to watch.
    pub operations: Vec<u32>,
    /// Optional full UID filter; lack of `WATCH_APPOPS` maps to the caller UID.
    pub watched_uid: Option<u32>,
    /// UID that registered the callback.
    pub calling_uid: u32,
    /// PID that registered the callback.
    pub calling_pid: i32,
    /// Binder callback transport.
    pub callback: Arc<dyn AppOpsStartedWatcherCallback>,
}

/// One `startWatchingNoted` registration after Binder permission resolution.
pub struct AppOpsNotedWatcherRegistration {
    /// Stable Binder callback identity.
    pub watcher_id: u64,
    /// Exact API-34 operation codes to watch.
    pub operations: Vec<u32>,
    /// Optional full UID filter; lack of `WATCH_APPOPS` maps to the caller UID.
    pub watched_uid: Option<u32>,
    /// UID that registered the callback.
    pub calling_uid: u32,
    /// PID that registered the callback.
    pub calling_pid: i32,
    /// Binder callback transport.
    pub callback: Arc<dyn AppOpsNotedWatcherCallback>,
}

/// Invalid operation-watcher registration or notification.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AppOpsOperationWatcherError {
    /// A registration omitted its required operation list.
    EmptyOperations,
    /// API-34 catalog validation failed.
    State(AppOpsStateError),
}

impl fmt::Display for AppOpsOperationWatcherError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyOperations => formatter.write_str("AppOps watcher operations are empty"),
            Self::State(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for AppOpsOperationWatcherError {}

/// Retained asynchronous operation-watcher diagnostic.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AppOpsOperationWatcherDiagnostic {
    /// The ActivityManager owner queue rejected a typed callback notification.
    ActivityManagerQueueRejected(AppOpsActivityManagerQueueError),
}

struct CommonWatcher {
    watched_uid: Option<u32>,
    calling_uid: u32,
    calling_pid: i32,
}

struct ActiveWatcher {
    common: CommonWatcher,
    callback: Arc<dyn AppOpsActiveWatcherCallback>,
}

struct StartedWatcher {
    common: CommonWatcher,
    callback: Arc<dyn AppOpsStartedWatcherCallback>,
}

struct NotedWatcher {
    common: CommonWatcher,
    callback: Arc<dyn AppOpsNotedWatcherCallback>,
}

struct Registration<T> {
    id: u64,
    operations: Vec<(u32, Arc<T>)>,
}

struct Registry<T> {
    // Delivery visits Binder identities in their original registration order.
    registrations: Vec<Registration<T>>,
}

impl<T> Default for Registry<T> {
    fn default() -> Self {
        Self { registrations: Vec::new() }
    }
}

impl<T> Registry<T> {
    fn register(&mut self, watcher_id: u64, operations: &[u32], watcher: Arc<T>) -> bool {
        let (index, is_new) = match self.registrations.iter().position(|row| row.id == watcher_id) {
            Some(index) => (index, false),
            None => {
                let index = self.registrations.len();
                self.registrations.push(Registration { id: watcher_id, operations: Vec::new() });
                (index, true)
            }
        };
        let registered_ops = &mut self.registrations[index].operations;
        for &code in operations {
            match registered_ops.binary_search_by_key(&code, |(key, _)| *key) {
                Ok(index) => registered_ops[index].1 = watcher.clone(),
                Err(index) => registered_ops.insert(index, (code, watcher.clone())),
            }
        }
        is_new
    }

    fn remove(&mut self, watcher_id: u64) -> bool {
        let Some(index) = self.registrations.iter().position(|row| row.id == watcher_id) else {
            return false;
        };
        self.registrations.remove(index);
        true
    }

    fn for_operation(&self, code: u32) -> Vec<Arc<T>> {
        self.registrations
            .iter()
            .filter_map(|entry| {
                let index = entry.operations.binary_search_by_key(&code, |(key, _)| *key).ok()?;
                Some(entry.operations[index].1.clone())
            })
            .collect()
    }
}

struct ActiveNotification {
    watcher: Arc<ActiveWatcher>,
    event: AppOpsActiveChanged,
}

struct StartedNotification {
    watcher: Arc<StartedWatcher>,
    event: AppOpsStarted,
}

struct NotedNotification {
    watcher: Arc<NotedWatcher>,
    event: AppOpsNoted,
}

enum PendingNotification {
    Active(ActiveNotification),
    Started(StartedNotification),
    Noted(NotedNotification),
}

#[derive(Default)]
struct WatcherState {
    active: Registry<ActiveWatcher>,
    started: Registry<StartedWatcher>,
    noted: Registry<NotedWatcher>,
    pending: BTreeMap<u64, PendingNotification>,
    next_notification_id: u64,
    diagnostics: Vec<AppOpsOperationWatcherDiagnostic>,
}

/// AppOps operation-watcher authority attached to the existing ActivityManager owner queue.
pub struct AppOpsOperationWatchers {
    state: Mutex<WatcherState>,
    activity_manager_queue: AppOpsActivityManagerQueueHandle,
    catalog: AppOpCatalog,
    environment: Arc<dyn AppOpsOperationWatcherEnvironment>,
}

impl AppOpsOperationWatchers {
    /// Binds active/started/noted callback delivery to the AppOps ActivityManager owner queue.
    pub fn attach(
        activity_manager_queue: AppOpsActivityManagerQueueHandle,
        catalog: AppOpCatalog,
        environment: Arc<dyn AppOpsOperationWatcherEnvironment>,
    ) -> Result<Arc<Self>, String> {
        let watchers = Arc::new(Self {
            state: Mutex::new(WatcherState::default()),
            activity_manager_queue: activity_manager_queue.clone(),
            catalog,
            environment,
        });
        let sink: Arc<dyn AppOpsOperationWatcherEventSink> = watchers.clone();
        activity_manager_queue.bind_operation_watcher_sink(Arc::downgrade(&sink))?;
        Ok(watchers)
    }

    /// Adds or replaces exact-op active callback indexes for one Binder identity.
    pub fn start_watching_active(
        &self,
        registration: AppOpsActiveWatcherRegistration,
    ) -> Result<bool, AppOpsOperationWatcherError> {
        // API-34 startWatchingActive accepts an empty non-null array and retains an empty Binder
        // registration; started/noted explicitly reject null or empty arrays.
        self.validate_operation_codes(&registration.operations)?;
        let watcher = Arc::new(ActiveWatcher {
            common: CommonWatcher {
                watched_uid: registration.watched_uid,
                calling_uid: registration.calling_uid,
                calling_pid: registration.calling_pid,
            },
            callback: registration.callback,
        });
        Ok(lock_unpoisoned(&self.state).active.register(
            registration.watcher_id,
            &registration.operations,
            watcher,
        ))
    }

    /// Adds or replaces exact-op started callback indexes for one Binder identity.
    pub fn start_watching_started(
        &self,
        registration: AppOpsStartedWatcherRegistration,
    ) -> Result<bool, AppOpsOperationWatcherError> {
        self.validate_operations(&registration.operations)?;
        let watcher = Arc::new(StartedWatcher {
            common: CommonWatcher {
                watched_uid: registration.watched_uid,
                calling_uid: registration.calling_uid,
                calling_pid: registration.calling_pid,
            },
            callback: registration.callback,
        });
        Ok(lock_unpoisoned(&self.state).started.register(
            registration.watcher_id,
            &registration.operations,
            watcher,
        ))
    }

    /// Adds or replaces exact-op noted callback indexes for one Binder identity.
    pub fn start_watching_noted(
        &self,
        registration: AppOpsNotedWatcherRegistration,
    ) -> Result<bool, AppOpsOperationWatcherError> {
        self.validate_operations(&registration.operations)?;
        let watcher = Arc::new(NotedWatcher {
            common: CommonWatcher {
                watched_uid: registration.watched_uid,
                calling_uid: registration.calling_uid,
                calling_pid: registration.calling_pid,
            },
            callback: registration.callback,
        });
        Ok(lock_unpoisoned(&self.state).noted.register(
            registration.watcher_id,
            &registration.operations,
            watcher,
        ))
    }

    /// Removes every active callback index for explicit stop or Binder death.
    pub fn stop_watching_active(&self, watcher_id: u64) -> bool {
        lock_unpoisoned(&self.state).active.remove(watcher_id)
    }

    /// Removes every started callback index for explicit stop or Binder death.
    pub fn stop_watching_started(&self, watcher_id: u64) -> bool {
        lock_unpoisoned(&self.state).started.remove(watcher_id)
    }

    /// Removes every noted callback index for explicit stop or Binder death.
    pub fn stop_watching_noted(&self, watcher_id: u64) -> bool {
        lock_unpoisoned(&self.state).noted.remove(watcher_id)
    }

    /// Posts active-state callbacks selected in stable Binder-registration order.
    #[allow(clippy::too_many_arguments)]
    pub fn notify_active_changed(
        &self,
        code: u32,
        uid: u32,
        package_name: &str,
        attribution_tag: Option<&str>,
        active: bool,
        attribution_flags: u32,
        attribution_chain_id: i32,
    ) -> Result<usize, AppOpsOperationWatcherError> {
        self.validate_code(code)?;
        let watchers = lock_unpoisoned(&self.state)
            .active
            .for_operation(code)
            .into_iter()
            .filter(|watcher| watches_uid(&watcher.common, uid))
            .collect::<Vec<_>>();
        let notifications = watchers.into_iter().map(|watcher| {
            PendingNotification::Active(ActiveNotification {
                watcher,
                event: AppOpsActiveChanged {
                    code,
                    uid,
                    package_name: package_name.to_owned(),
                    attribution_tag: attribution_tag.map(str::to_owned),
                    active,
                    attribution_flags,
                    attribution_chain_id,
                },
            })
        });
        Ok(self.enqueue_notifications(notifications))
    }

    /// Posts started callbacks for successful, paused, rejected, and resumed starts.
    #[allow(clippy::too_many_arguments)]
    pub fn notify_started(
        &self,
        code: u32,
        uid: u32,
        package_name: &str,
        attribution_tag: Option<&str>,
        flags: u32,
        result: i32,
        started_type: i32,
        attribution_flags: u32,
        attribution_chain_id: i32,
    ) -> Result<usize, AppOpsOperationWatcherError> {
        self.validate_code(code)?;
        let watchers = lock_unpoisoned(&self.state)
            .started
            .for_operation(code)
            .into_iter()
            .filter(|watcher| watches_uid(&watcher.common, uid))
            .collect::<Vec<_>>();
        let notifications = watchers.into_iter().map(|watcher| {
            PendingNotification::Started(StartedNotification {
                watcher,
                event: AppOpsStarted {
                    code,
                    uid,
                    package_name: package_name.to_owned(),
                    attribution_tag: attribution_tag.map(str::to_owned),
                    flags,
                    result,
                    started_type,
                    attribution_flags,
                    attribution_chain_id,
                },
            })
        });
        Ok(self.enqueue_notifications(notifications))
    }

    /// Posts noted callbacks for allowed and rejected notes.
    #[allow(clippy::too_many_arguments)]
    pub fn notify_noted(
        &self,
        code: u32,
        uid: u32,
        package_name: &str,
        attribution_tag: Option<&str>,
        flags: u32,
        result: i32,
    ) -> Result<usize, AppOpsOperationWatcherError> {
        self.validate_code(code)?;
        let watchers = lock_unpoisoned(&self.state)
            .noted
            .for_operation(code)
            .into_iter()
            .filter(|watcher| watches_uid(&watcher.common, uid))
            .collect::<Vec<_>>();
        let notifications = watchers.into_iter().map(|watcher| {
            PendingNotification::Noted(NotedNotification {
                watcher,
                event: AppOpsNoted {
                    code,
                    uid,
                    package_name: package_name.to_owned(),
                    attribution_tag: attribution_tag.map(str::to_owned),
                    flags,
                    result,
                },
            })
        });
        Ok(self.enqueue_notifications(notifications))
    }

    /// Number of active callback Binder identities.
    pub fn active_watcher_count(&self) -> usize {
        lock_unpoisoned(&self.state).active.registrations.len()
    }

    /// Number of started callback Binder identities.
    pub fn started_watcher_count(&self) -> usize {
        lock_unpoisoned(&self.state).started.registrations.len()
    }

    /// Number of noted callback Binder identities.
    pub fn noted_watcher_count(&self) -> usize {
        lock_unpoisoned(&self.state).noted.registrations.len()
    }

    /// Drains queue-rejection diagnostics.
    pub fn drain_diagnostics(&self) -> Vec<AppOpsOperationWatcherDiagnostic> {
        std::mem::take(&mut lock_unpoisoned(&self.state).diagnostics)
    }

    fn validate_operations(&self, operations: &[u32]) -> Result<(), AppOpsOperationWatcherError> {
        if operations.is_empty() {
            return Err(AppOpsOperationWatcherError::EmptyOperations);
        }
        self.validate_operation_codes(operations)
    }

    fn validate_operation_codes(
        &self,
        operations: &[u32],
    ) -> Result<(), AppOpsOperationWatcherError> {
        for code in operations {
            self.validate_code(*code)?;
        }
        Ok(())
    }

    fn validate_code(&self, code: u32) -> Result<(), AppOpsOperationWatcherError> {
        self.catalog
            .public_name(code)
            .map(|_| ())
            .map_err(AppOpsOperationWatcherError::State)
    }

    fn enqueue_notifications(
        &self,
        notifications: impl IntoIterator<Item = PendingNotification>,
    ) -> usize {
        let mut state = lock_unpoisoned(&self.state);
        let mut accepted = 0;
        for notification in notifications {
            let notification_id = state.next_notification_id;
            state.next_notification_id = state.next_notification_id.wrapping_add(1);
            match self
                .activity_manager_queue
                .enqueue_operation_watcher_notification(notification_id)
            {
                Ok(()) => {
                    state.pending.insert(notification_id, notification);
                    accepted += 1;
                }
                Err(error) => state
                    .diagnostics
                    .push(AppOpsOperationWatcherDiagnostic::ActivityManagerQueueRejected(error)),
            }
        }
        accepted
    }

    fn dispatch_notification(&self, notification_id: u64) -> Result<(), CallbackFailure> {
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        let notification = lock_unpoisoned(&self.state)
            .pending
            .remove(&notification_id)
            .ok_or_else(|| {
                CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                    format!("unknown AppOps operation-watcher notification {notification_id}")))
            })?;
        match notification {
            PendingNotification::Active(notification) => {
                if self.should_ignore(notification.event.code, &notification.watcher.common)? {
                    return Ok(());
                }
                let _ = notification
                    .watcher
                    .callback
                    .op_active_changed(notification.event);
            }
            PendingNotification::Started(notification) => {
                if self.should_ignore(notification.event.code, &notification.watcher.common)? {
                    return Ok(());
                }
                notification.watcher.callback.op_started(notification.event)?;
            }
            PendingNotification::Noted(notification) => {
                if self.should_ignore(notification.event.code, &notification.watcher.common)? {
                    return Ok(());
                }
                notification.watcher.callback.op_noted(notification.event)?;
            }
        }
        Ok(())
    }

    fn should_ignore(&self, code: u32, watcher: &CommonWatcher) -> Result<bool, CallbackFailure> {
        Ok(self
            .catalog
            .restricts_read(code)
            .map_err(CallbackFailure::new)?
            && !self
                .environment
                .may_read_restricted_op(watcher.calling_pid, watcher.calling_uid))
    }
}

impl AppOpsOperationWatcherEventSink for AppOpsOperationWatchers {
    fn dispatch_operation_watcher_notification(&self, notification_id: u64) -> Result<(), CallbackFailure> {
        self.dispatch_notification(notification_id)
    }
}

fn watches_uid(watcher: &CommonWatcher, uid: u32) -> bool {
    watcher.watched_uid.map_or(true, |watched| watched == uid)
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::AppOpsActivityManagerQueue;
    use crate::native_appops_state::MODE_DEFAULT;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[derive(Default)]
    struct Environment {
        may_read_restricted: AtomicBool,
    }

    impl AppOpsOperationWatcherEnvironment for Environment {
        fn may_read_restricted_op(&self, _calling_pid: i32, _calling_uid: u32) -> bool {
            self.may_read_restricted.load(Ordering::SeqCst)
        }
    }

    fn registry() -> (
        AppOpsActivityManagerQueue,
        Arc<AppOpsOperationWatchers>,
        Arc<Environment>,
    ) {
        let queue = AppOpsActivityManagerQueue::attach_current_thread(Arc::new(|| Ok(()))).unwrap();
        let environment = Arc::new(Environment::default());
        let catalog = AppOpCatalog::api34(MODE_DEFAULT).unwrap();
        let watchers =
            AppOpsOperationWatchers::attach(queue.handle(), catalog, environment.clone()).unwrap();
        (queue, watchers, environment)
    }

    #[test]
    fn callbacks_use_stable_registration_order_and_watched_uid() {
        let (queue, watchers, _) = registry();
        let observed = Arc::new(Mutex::new(Vec::new()));
        for (id, watched_uid) in [(2, None), (1, Some(10_001)), (3, Some(10_002))] {
            let sink = observed.clone();
            watchers
                .start_watching_noted(AppOpsNotedWatcherRegistration {
                    watcher_id: id,
                    operations: vec![26],
                    watched_uid,
                    calling_uid: 1_000,
                    calling_pid: 22,
                    callback: Arc::new(move |event: AppOpsNoted| {
                        lock_unpoisoned(&sink).push((id, event.code, event.uid, event.result));
                        Ok(())
                    }),
                })
                .unwrap();
        }

        assert_eq!(
            watchers
                .notify_noted(26, 10_001, "pkg", None, 1, 0)
                .unwrap(),
            2
        );
        assert_eq!(queue.dispatch_ready().unwrap(), 2);
        assert_eq!(
            *lock_unpoisoned(&observed),
            vec![(2, 26, 10_001, 0), (1, 26, 10_001, 0)]
        );
    }

    #[test]
    fn stop_and_death_removal_preserve_already_posted_callback() {
        let (queue, watchers, _) = registry();
        let observed = Arc::new(Mutex::new(Vec::new()));
        let sink = observed.clone();
        watchers
            .start_watching_active(AppOpsActiveWatcherRegistration {
                watcher_id: 7,
                operations: vec![26],
                watched_uid: None,
                calling_uid: 1_000,
                calling_pid: 22,
                callback: Arc::new(move |event: AppOpsActiveChanged| {
                    lock_unpoisoned(&sink).push(event.active);
                    Ok(())
                }),
            })
            .unwrap();
        watchers
            .notify_active_changed(26, 10_001, "pkg", None, true, 0, -1)
            .unwrap();
        assert!(watchers.stop_watching_active(7));
        assert_eq!(queue.dispatch_ready().unwrap(), 1);
        assert_eq!(*lock_unpoisoned(&observed), vec![true]);
    }

    #[test]
    fn restricted_read_permission_is_rechecked_on_main_dispatch() {
        let (queue, watchers, environment) = registry();
        let observed = Arc::new(Mutex::new(Vec::new()));
        let sink = observed.clone();
        watchers
            .start_watching_started(AppOpsStartedWatcherRegistration {
                watcher_id: 8,
                operations: vec![119],
                watched_uid: None,
                calling_uid: 10_001,
                calling_pid: 44,
                callback: Arc::new(move |event: AppOpsStarted| {
                    lock_unpoisoned(&sink).push(event.code);
                    Ok(())
                }),
            })
            .unwrap();
        watchers
            .notify_started(119, 10_001, "pkg", None, 1, 0, 1, 0, -1)
            .unwrap();
        assert_eq!(queue.dispatch_ready().unwrap(), 1);
        assert!(lock_unpoisoned(&observed).is_empty());

        environment
            .may_read_restricted
            .store(true, Ordering::SeqCst);
        watchers
            .notify_started(119, 10_001, "pkg", None, 1, 0, 1, 0, -1)
            .unwrap();
        assert_eq!(queue.dispatch_ready().unwrap(), 1);
        assert_eq!(*lock_unpoisoned(&observed), vec![119]);
    }

    #[test]
    fn post_quit_callback_is_rejected_and_diagnosed() {
        let (queue, watchers, _) = registry();
        watchers
            .start_watching_noted(AppOpsNotedWatcherRegistration {
                watcher_id: 9,
                operations: vec![26],
                watched_uid: None,
                calling_uid: 1_000,
                calling_pid: 22,
                callback: Arc::new(|_event: AppOpsNoted| Ok(())),
            })
            .unwrap();
        queue.quit(false);
        assert_eq!(
            watchers
                .notify_noted(26, 10_001, "pkg", None, 1, 0)
                .unwrap(),
            0
        );
        assert_eq!(
            watchers.drain_diagnostics(),
            vec![
                AppOpsOperationWatcherDiagnostic::ActivityManagerQueueRejected(
                    AppOpsActivityManagerQueueError::QueueClosed
                )
            ]
        );
    }
}
