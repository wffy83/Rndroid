// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

use super::broadcast::BroadcastQueueState;
use super::process::{BackupRecordState, ProcessListState};
use super::services::ActiveServicesState;
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerError,
    MessageOptions, TypedEventDispatcher, TypedHandler};
use parking_lot::{ReentrantMutex, ReentrantMutexGuard};
use std::ops::{Deref, DerefMut};
use std::sync::{Arc, Mutex, MutexGuard};

#[derive(Default)]
pub(crate) struct ActivityManagerState {
    pub(crate) backup_records: BackupRecordState,
    pub(crate) broadcasts: BroadcastQueueState,
    pub(crate) processes: ProcessListState,
    /// API-34 ActivityManagerService.mProcessesReady. ProcessList start gating and BroadcastQueue
    /// delivery/timeout policy must observe this one AMS-owned state under the same global lock.
    pub(crate) processes_ready: bool,
    /// AMS.mForceBackgroundCheck, written under AMS then the original mProcLock.
    pub(crate) force_background_check: bool,
    /// Original AMS.mAlwaysFinishActivities, including its constructor false before systemReady.
    pub(crate) always_finish_activities: bool,
    pub(crate) foreground_services: ForegroundServiceState,
    pub(crate) services: ActiveServicesState,
}

pub(crate) trait ForegroundServiceStateListener: Send + Sync {
    fn on_foreground_service_state_changed(&self, package: &str, uid: i32,
        pid: i32, foreground: bool) -> Result<(), CallbackFailure>;
}

#[derive(Default)]
pub(crate) struct ForegroundServiceState {
    pub(crate) listeners: Vec<Arc<dyn ForegroundServiceStateListener>>,
    // Original AMS.mForegroundPackages holds the same ProcessRecords, not their names
    // or a fresh generation selected from ProcessList after an internal callback.
    pub(crate) packages: std::collections::BTreeMap<(String, u32),
        Arc<Mutex<Vec<super::process::ProcessServiceReference>>>>,
}

/// Lease for the original AMS monitor, shared by the process and service owners.
#[derive(Clone)]
pub struct SharedActivityManagerState {
    inner: Arc<dyn ActivityManagerStateOwner>,
}

// Same-owner safe proof boundary over the original monitor allocation. The
// actual implementation below still has to prove its full Send + Sync fields;
// neither state nor the independent AMS/OOM observer locks are replaced.
trait ActivityManagerStateOwner: Send + Sync {
    fn monitor(&self) -> &ActivityManagerMonitor;
    fn retain(self: Arc<Self>) -> Arc<ActivityManagerMonitor>;
}
impl ActivityManagerStateOwner for ActivityManagerMonitor {
    fn monitor(&self) -> &ActivityManagerMonitor { self }
    fn retain(self: Arc<Self>) -> Arc<ActivityManagerMonitor> { self }
}
impl Default for SharedActivityManagerState {
    fn default() -> Self { Self { inner: Arc::new(ActivityManagerMonitor::default()) } }
}

struct ActivityManagerMonitor {
    // Original AMS final mUseFifoUiScheduling, written by its actual constructor.
    use_fifo_ui_scheduling: std::sync::atomic::AtomicBool,
    // Original AMS mWakefulness AtomicInteger starts WAKEFULNESS_AWAKE.
    wakefulness: std::sync::atomic::AtomicI32,
    owner: ReentrantMutex<()>,
    data: Mutex<ActivityManagerState>,
    // AMS.mOomAdjObserverLock is independent of both AMS and mProcLock.
    oom_adj_observer_lock: ReentrantMutex<()>,
    oom_adj_observer: Mutex<OomAdjObserverFields>,
    ui_handler: Mutex<Option<TypedHandler<OomAdjMessage>>>,
}

impl Default for ActivityManagerMonitor {
    fn default() -> Self {
        Self {
            use_fifo_ui_scheduling: std::sync::atomic::AtomicBool::new(false),
            wakefulness: std::sync::atomic::AtomicI32::new(1),
            owner: ReentrantMutex::new(()),
            data: Mutex::new(ActivityManagerState::default()),
            oom_adj_observer_lock: ReentrantMutex::new(()),
            oom_adj_observer: Mutex::new(OomAdjObserverFields::default()),
            ui_handler: Mutex::new(None),
        }
    }
}

pub(crate) trait OomAdjObserver: Send + Sync {
    fn on_oom_adj_message(&self, message: &str) -> Result<(), CallbackFailure>;
}

#[derive(Default)]
struct OomAdjObserverFields {
    // Original field initializers are null and zero; clear writes -1 later.
    observer: Option<Arc<dyn OomAdjObserver>>,
    uid: i32,
}

struct OomAdjMessage {
    owner: Arc<ActivityManagerMonitor>,
    message: String,
}

struct OomAdjDispatcher;
impl TypedEventDispatcher<OomAdjMessage> for OomAdjDispatcher {
    fn dispatch(&self, _message: OomAdjMessage) {
        unreachable!("AMS UiHandler uses fallible observer dispatch")
    }
    fn try_dispatch(&self, message: OomAdjMessage) -> Result<(), CallbackFailure> {
        let observer = {
            let _lock = message.owner.oom_adj_observer_lock.lock();
            message.owner.oom_adj_observer.lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()).observer.clone()
        };
        if let Some(observer) = observer { observer.on_oom_adj_message(&message.message)?; }
        Ok(())
    }
}

// Keep exclusive Rust borrows separate from the reentrant AMS monitor. A caller may
// retain lock_owner() across an original synchronized(mService) interval, but must
// drop this data guard before a callback can reenter AMS. Returning &mut State from
// the recursive guard itself would permit aliased mutable references.
pub(crate) struct ActivityManagerStateGuard<'a> {
    // Fields drop in declaration order: release the data borrow before the monitor.
    data: MutexGuard<'a, ActivityManagerState>,
    _owner: ReentrantMutexGuard<'a, ()>,
}

impl Deref for ActivityManagerStateGuard<'_> {
    type Target = ActivityManagerState;

    fn deref(&self) -> &Self::Target {
        &self.data
    }
}

impl DerefMut for ActivityManagerStateGuard<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.data
    }
}

impl SharedActivityManagerState {
    /// Reads the original AMS field under its same monitor, including before boot-lifecycle attach.
    pub fn always_finish_activities(&self) -> bool { self.lock().always_finish_activities }

    /// Writes the original Settings/AMS field, not a boot-lifecycle-local mirror.
    pub fn set_always_finish_activities(&self, enabled: bool) {
        self.lock().always_finish_activities = enabled;
    }
    /// AMS constructor's sys.use_fifo_ui assignment, called by the same product's owner facade.
    pub fn set_constructor_fifo_ui_scheduling(&self, value: bool) {
        self.inner.monitor().use_fifo_ui_scheduling.store(value, std::sync::atomic::Ordering::SeqCst);
    }
    pub(crate) fn use_fifo_ui_scheduling(&self) -> bool {
        self.inner.monitor().use_fifo_ui_scheduling.load(std::sync::atomic::Ordering::SeqCst)
    }
    pub(crate) fn wakefulness(&self) -> i32 {
        self.inner.monitor().wakefulness.load(std::sync::atomic::Ordering::SeqCst)
    }
    pub(crate) fn with_process_lock(process_lock: Arc<ReentrantMutex<()>>) -> Self {
        Self { inner: Arc::new(ActivityManagerMonitor {
            use_fifo_ui_scheduling: std::sync::atomic::AtomicBool::new(false),
            wakefulness: std::sync::atomic::AtomicI32::new(1),
            owner: ReentrantMutex::new(()),
            oom_adj_observer_lock: ReentrantMutex::new(()),
            oom_adj_observer: Mutex::new(OomAdjObserverFields::default()),
            ui_handler: Mutex::new(None),
            data: Mutex::new(ActivityManagerState {
                backup_records: BackupRecordState::default(),
                broadcasts: BroadcastQueueState::default(),
                processes: ProcessListState::with_process_lock(process_lock),
                processes_ready: false,
                force_background_check: false,
                always_finish_activities: false,
                foreground_services: ForegroundServiceState::default(),
                services: ActiveServicesState::default(),
            }),
        }) }
    }

    /// Enter the same AMS monitor without retaining a Rust borrow across callbacks.
    pub fn lock_owner(&self) -> ReentrantMutexGuard<'_, ()> {
        self.inner.monitor().owner.lock()
    }

    /// Bind the same asynchronous AMS UiHandler constructed by ActivityManagerRuntime.
    pub fn attach_ui_handler(&self, handler: &Handler) {
        let previous = self.inner.monitor().ui_handler.lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .replace(handler.typed(Arc::new(OomAdjDispatcher)));
        drop(previous);
    }

    // The original shell registration entry is not in this Home cohort. These are
    // the actual AMS writer bodies, not a second observer or a fixed false projection.
    #[allow(dead_code)]
    pub(crate) fn set_oom_adj_observer(&self, uid: i32, observer: Option<Arc<dyn OomAdjObserver>>) {
        let _lock = self.inner.monitor().oom_adj_observer_lock.lock();
        let previous = {
            let mut fields = self.inner.monitor().oom_adj_observer.lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            fields.uid = uid;
            std::mem::replace(&mut fields.observer, observer)
        };
        drop(previous);
    }

    #[allow(dead_code)]
    pub(crate) fn clear_oom_adj_observer(&self) { self.set_oom_adj_observer(-1, None); }

    pub(crate) fn current_oom_debug_uid(&self) -> i32 {
        self.inner.monitor().oom_adj_observer.lock().unwrap_or_else(|error| error.into_inner()).uid
    }

    pub(crate) fn report_oom_adj_message_locked(&self, tag: &str, message: String)
        -> Result<(), CallbackFailure> {
        native_framework::native_log_output::debug_record(3, tag, &message);
        let _lock = self.inner.monitor().oom_adj_observer_lock.lock();
        let selected = self.inner.monitor().oom_adj_observer.lock()
            .unwrap_or_else(|error| error.into_inner()).observer.is_some();
        if selected {
            let handler = self.inner.monitor().ui_handler.lock().unwrap_or_else(|error| error.into_inner())
                .clone().ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
            match handler.send(OomAdjMessage { owner: self.inner.clone().retain(), message },
                MessageOptions { what: 70, ..MessageOptions::default() }) {
                Ok(()) | Err(HandlerError::QueueClosed) => {},
                Err(HandlerError::CallbackFailed(failure)) => return Err(failure),
                Err(error) => return Err(CallbackFailure::new(error)),
            }
        }
        Ok(())
    }

    pub(crate) fn report_uid_info_message_locked(&self, message: String, uid: i32)
        -> Result<(), CallbackFailure> {
        // reportUidInfoMessageLocked ignores its tag parameter and uses AMS.TAG.
        native_framework::native_log_output::info_record(3, "ActivityManager", &message);
        let _lock = self.inner.monitor().oom_adj_observer_lock.lock();
        let selected = {
            let fields = self.inner.monitor().oom_adj_observer.lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            fields.observer.is_some() && fields.uid == uid
        };
        if selected {
            let handler = self.inner.monitor().ui_handler.lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
                .ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Other, "AMS UiHandler is not attached")))?;
            match handler.send(OomAdjMessage { owner: Arc::clone(&self.inner).retain(), message },
                MessageOptions { what: 70, ..MessageOptions::default() }) {
                Ok(()) | Err(HandlerError::QueueClosed) => {},
                Err(HandlerError::CallbackFailed(failure)) => return Err(failure),
                Err(error) => return Err(CallbackFailure::new(error)),
            }
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn owner_is_held_by_current_thread(&self) -> bool {
        self.inner.monitor().owner.is_owned_by_current_thread()
    }

    pub(crate) fn lock(&self) -> ActivityManagerStateGuard<'_> {
        let owner = self.lock_owner();
        let data = self
            .inner
            .monitor()
            .data
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        ActivityManagerStateGuard {
            data,
            _owner: owner,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn owner_interval_allows_reentry_but_excludes_other_threads() {
        let state = SharedActivityManagerState::default();
        let owner = state.lock_owner();
        state.lock().processes_ready = true;
        let reentry = state.clone();
        {
            let _nested = reentry.lock_owner();
            assert!(reentry.lock().processes_ready);
            reentry.lock().processes_ready = false;
        }
        // No data borrow remains, but the original AMS interval is still held.
        let contender = state.clone();
        std::thread::spawn(move || {
            assert!(contender.inner.monitor().owner.try_lock().is_none());
        })
        .join()
        .unwrap();
        drop(owner);
        std::thread::spawn(move || {
            assert!(!state.lock().processes_ready);
            state.lock().processes_ready = true;
        })
        .join()
        .unwrap();
    }

    #[test]
    fn unwind_releases_data_and_owner_before_another_thread_enters() {
        let state = SharedActivityManagerState::default();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _owner = state.lock_owner();
            let mut data = state.lock();
            data.processes_ready = true;
            panic!("AMS callback failure");
        }));
        assert!(result.is_err());
        std::thread::spawn(move || assert!(state.lock().processes_ready))
            .join()
            .unwrap();
    }
}
