// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! WMS TaskSnapshotPersister's crash-recovery cleanup path. TaskPersister calls the WMS
//! instance, which takes ATMS's global monitor, then enqueues this item on the existing
//! SnapshotPersistQueue. The filesystem scan never runs on TaskPersister's writer thread.

#[cfg(native_services_image)]
use native_framework::native_core_oj::native_decimal_parse;

#[cfg(native_services_image)]
use crate::native_user_manager_internal as native_user_manager_internal_client;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::window_manager::snapshot_controller::{PersistInfoProvider, task_disk::TaskSnapshotFiles};
use native_framework::native_activity_task_manager_framework::task_snapshot::TaskSnapshot;
use native_file_path_client::{FilePath, OperationError};
use native_monitor_client::{Monitor, WaitError};
use native_thread_client::{Run, Thread, UncaughtFailure};
use native_user_manager_internal_client::UserManagerInternal;
use native_framework::native_handler_runtime::CallbackFailure;
use std::collections::{HashSet, VecDeque};
use std::ffi::c_void;
use std::fs;
use std::io;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

const DELAY_MS: u64 = 100;
const MAX_STORE_QUEUE_DEPTH: usize = 2;

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

trait QueueItem: Send + Sync {
    fn stores_snapshot(&self) -> bool { false }
    fn is_ready(&self) -> Result<bool, CallbackFailure> { Ok(true) }
    fn write(&self) -> Result<(), CallbackFailure>;
}

struct QueueState {
    monitor: Monitor,
    data: Mutex<QueueData>,
}

struct QueueData {
    items: VecDeque<Arc<dyn QueueItem>>,
    paused: bool,
    idling: bool,
}

/// The one SnapshotPersistQueue created by SnapshotController. The original constructor
/// creates an unstarted `TaskSnapshotPersister` Thread and retains UserManagerInternal.
pub struct SnapshotPersistQueue {
    state: Arc<QueueState>,
    thread: Thread,
    started: Mutex<bool>,
    _user_manager: Option<UserManagerInternal>,
}

impl SnapshotPersistQueue {
    /// Allocates the original unstarted writer thread and empty queue state.
    pub fn new() -> io::Result<Arc<Self>> {
        let state = Arc::new(QueueState {
            monitor: Monitor::new(),
            data: Mutex::new(QueueData {
                items: VecDeque::new(),
                paused: false,
                idling: false,
            }),
        });
        let run = Run {
            context: Box::into_raw(Box::new(Arc::clone(&state))).cast(),
            invoke: run_writer,
            release: release_writer,
        };
        let thread = match unsafe {
            Thread::create_named(
                &"TaskSnapshotPersister".to_utf16_vec(),
                0,
                Some(run),
            )
        } {
            Ok(thread) => thread,
            Err(error) => {
                unsafe {
                    release_writer(run.context);
                }
                return Err(io::Error::new(
                    io::ErrorKind::Other,
                    format!("SnapshotPersistQueue Thread construction: {error:?}"),
                ));
            }
        };
        Ok(Arc::new(Self {
            state,
            thread,
            started: Mutex::new(false),
            _user_manager: UserManagerInternal::get(),
        }))
    }

    /// SnapshotController.systemReady starts the original unstarted worker exactly once.
    pub fn system_ready(&self) -> Result<(), CallbackFailure> {
        let mut started = lock(&self.started);
        if *started {
            return Ok(());
        }
        *started = true; // Java assigns before Thread.start, without failure rollback.
        let result = unsafe { self.thread.start() };
        if result.code == 0 {
            Ok(())
        } else {
            Err(match native_thread_client::start_failure_uncaught(&result) {
                Some(original) => unsafe { CallbackFailure::from_uncaught(original) },
                None => CallbackFailure::new(SnapshotThreadStartFailure(result)),
            })
        }
    }

    /// Sets the queue's paused flag under its original monitor and wakes the writer on resume.
    pub fn set_paused(&self, paused: bool) {
        let guard = self.state.monitor.enter();
        lock(&self.state.data).paused = paused;
        if !paused {
            guard.notify_all();
        }
    }

    fn send_to_queue(&self, item: Arc<dyn QueueItem>) {
        let guard = self.state.monitor.enter();
        let mut data = lock(&self.state.data);
        let store = item.stores_snapshot();
        data.items.push_back(item);
        let retired = if store && data.items.iter()
            .filter(|item| item.stores_snapshot()).count() > MAX_STORE_QUEUE_DEPTH {
            let oldest = data.items.iter().position(|item| item.stores_snapshot())
                .expect("store queue exceeds its maximum depth");
            data.items.remove(oldest)
        } else { None };
        let paused = data.paused;
        drop(data);
        drop(retired);
        if !paused {
            guard.notify_all();
        }
    }
}

// Only unavailable original readouts use this Native diagnostic carrier. Retain
// the actual StartResult, including its owned error site, rather than its text.
#[derive(Debug)]
struct SnapshotThreadStartFailure(native_thread_client::StartResult);
impl std::fmt::Display for SnapshotThreadStartFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SnapshotPersistQueue Thread.start failed: code={}, native_error={}",
            self.0.code, self.0.native_error)
    }
}
impl std::error::Error for SnapshotThreadStartFailure {}

unsafe extern "C" fn release_writer(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<Arc<QueueState>>()));
}

unsafe extern "C" fn run_writer(context: *mut c_void, _: *const c_void) -> UncaughtFailure {
    let state = &*context.cast::<Arc<QueueState>>();
    if let Err(error) = native_framework::native_process_priority::set_current_thread_priority(10) {
        return error.into_uncaught();
    }
    loop {
        let next = {
            let _guard = state.monitor.enter();
            let item = {
                let mut data = lock(&state.data);
                if data.paused { None } else { data.items.pop_front() }
            };
            match item {
                None => None,
                Some(item) => {
                    let ready = match item.is_ready() {
                        Ok(ready) => ready,
                        Err(failure) => return queue_failure(failure),
                    };
                    if !ready { lock(&state.data).items.push_back(item.clone()); }
                    Some((item, ready))
                }
            }
        };
        if let Some((item, ready)) = next {
            if ready {
                if let Err(failure) = item.write() { return queue_failure(failure); }
            }
            if let Err(error) = native_framework::native_system_clock_client::sleep(DELAY_MS as i64) {
                native_framework::native_log_output::error(
                    native_framework::native_log_output::SYSTEM,
                    "WindowManager",
                    &format!("SnapshotPersistQueue SystemClock.sleep failed: {error}"),
                );
                std::process::abort();
            }
        }
        let guard = state.monitor.enter();
        let mut data = lock(&state.data);
        if !data.items.is_empty() && !data.paused {
            continue;
        }
        data.idling = data.items.is_empty();
        drop(data);
        match guard.wait(0, 0) {
            Ok(()) | Err(WaitError::Interrupted) => {}
            Err(error) => {
                native_framework::native_log_output::error(
                    native_framework::native_log_output::SYSTEM,
                    "WindowManager",
                    &format!("SnapshotPersistQueue monitor wait failed: {error}"),
                );
                std::process::abort();
            }
        }
        lock(&state.data).idling = false;
    }
}

// The original Thread.run boundary retains even a Native failure with no Android
// readout. It is never converted to a successful write or a invented Throwable.
fn queue_failure(failure: CallbackFailure) -> UncaughtFailure {
    if let Some(original) = failure.uncaught() { return original; }
    // The existing owned completion carrier retains this same failure. Its printer reports
    // UnsupportedReadout for an opaque Native cause; no class or stack is invented.
    failure.into_future_completion().clone_failure()
}

/// The TaskSnapshotPersister subowner. Its set uses the same queue monitor as item insertion,
/// so writes racing with cleanup remain protected by the original `mLock`.
pub struct TaskSnapshotPersister {
    queue: Arc<SnapshotPersistQueue>,
    provider: Arc<PersistInfoProvider>,
    persisted_since_cleanup: Arc<Mutex<HashSet<i32>>>,
}

impl TaskSnapshotPersister {
    pub(in crate::window_manager) fn persist_snapshot(&self, id: i32, user_id: i32, snapshot: Arc<TaskSnapshot>)
        -> Result<(), CallbackFailure> {
        let _guard = self.queue.state.monitor.enter();
        lock(&self.persisted_since_cleanup).insert(id);
        let users = self.queue._user_manager.as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.clone();
        self.queue.send_to_queue(Arc::new(StoreSnapshotQueueItem {
            id, user_id, snapshot, provider: self.provider.clone(), users,
        }));
        Ok(())
    }
    pub(in crate::window_manager) fn on_task_removed_from_recents(&self, id: i32, user_id: i32) {
        let _guard = self.queue.state.monitor.enter();
        lock(&self.persisted_since_cleanup).remove(&id);
        self.remove_snapshot(id, user_id);
    }
    pub(in crate::window_manager) fn clean_up_user_files(&self, user_id: i32) {
        self.queue.send_to_queue(Arc::new(CleanUpUserFilesQueueItem {
            user_id, provider: self.provider.clone(),
        }));
    }

    pub(in crate::window_manager) fn remove_snapshot(&self, id: i32, user_id: i32) {
        self.queue.send_to_queue(Arc::new(DeleteSnapshotQueueItem {
            id, user_id, provider: self.provider.clone(),
        }));
    }
    /// Retains the same queue/provider and creates the empty persisted-task ID set.
    pub fn new(queue: Arc<SnapshotPersistQueue>, provider: Arc<PersistInfoProvider>) -> Self {
        Self {
            queue,
            provider,
            persisted_since_cleanup: Arc::new(Mutex::new(HashSet::new())),
        }
    }

    /// Called by WMS while holding the ATMS/WMS global monitor. Copies both inputs when
    /// constructing the queued item, matching RemoveObsoleteFilesQueueItem's constructor.
    pub fn remove_obsolete_files(&self, task_ids: &[i32], user_ids: &[i32]) {
        let _guard = self.queue.state.monitor.enter();
        lock(&self.persisted_since_cleanup).clear();
        self.queue
            .send_to_queue(Arc::new(RemoveObsoleteFilesQueueItem {
                persistent_task_ids: task_ids.iter().copied().collect(),
                running_user_ids: user_ids.to_vec(),
                queue_state: Arc::downgrade(&self.queue.state),
                persisted_since_cleanup: Arc::clone(&self.persisted_since_cleanup),
                provider: Arc::clone(&self.provider),
            }));
    }
}

struct StoreSnapshotQueueItem {
    id: i32,
    user_id: i32,
    snapshot: Arc<TaskSnapshot>,
    provider: Arc<PersistInfoProvider>,
    users: UserManagerInternal,
}
impl QueueItem for StoreSnapshotQueueItem {
    fn stores_snapshot(&self) -> bool { true }

    fn is_ready(&self) -> Result<bool, CallbackFailure> {
        self.users.is_user_unlocked(self.user_id)
    }

    fn write(&self) -> Result<(), CallbackFailure> {
        TaskSnapshotFiles::new(&self.provider, self.id, self.user_id)?
            .store(&self.provider, &self.snapshot)
    }
}

struct RemoveObsoleteFilesQueueItem {
    persistent_task_ids: HashSet<i32>,
    running_user_ids: Vec<i32>,
    // A queued item must not keep its owning queue alive in an Arc cycle. The worker
    // retains the queue while dispatching this item, as Java's GC does for a live Thread.
    queue_state: Weak<QueueState>,
    persisted_since_cleanup: Arc<Mutex<HashSet<i32>>>,
    provider: Arc<PersistInfoProvider>,
}

impl QueueItem for RemoveObsoleteFilesQueueItem {
    fn write(&self) -> Result<(), CallbackFailure> {
        let newly_persisted = {
            let queue_state = self
                .queue_state
                .upgrade()
                .expect("SnapshotPersistQueue dropped while dispatching queued work");
            let _guard = queue_state.monitor.enter();
            lock(&self.persisted_since_cleanup).clone()
        };
        for &user_id in &self.running_user_ids {
            let root = native_framework::native_environment_root::data_platform_path()
                .expect("Environment.getDataDirectory failed on snapshot persister Thread");
            let directory = root
                .join("system_ce")
                .join(user_id.to_string())
                .join(self.provider.directory_name);
            let Ok(files) = fs::read_dir(directory) else { continue; }; // File.list() == null.
            for entry in files.flatten() {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                let task_id = task_id_from_filename(&name);
                if !self.persistent_task_ids.contains(&task_id)
                    && !newly_persisted.contains(&task_id)
                {
                    let path = entry.path();
                    // File.delete() also removes an empty directory; all failures are ignored.
                    if entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false) {
                        let _ = fs::remove_dir(path);
                    } else {
                        let _ = fs::remove_file(path);
                    }
                }
            }
        }
        Ok(())
    }
}

fn snapshot_directory(provider: &PersistInfoProvider, user_id: i32)
    -> Result<FilePath, CallbackFailure> {
    let root = native_framework::native_environment_root::data_path()
        .map_err(CallbackFailure::new)?;
    let root = FilePath::new(Some(root)).map_err(file_failure)?;
    let system_ce = root.child(Some(&"system_ce".to_utf16_vec()))
        .map_err(file_failure)?;
    let user = system_ce.child(Some(&user_id.to_string().to_utf16_vec()))
        .map_err(file_failure)?;
    user.child(Some(&provider.directory_name.to_utf16_vec()))
        .map_err(file_failure)
}

// Each original provider getter resolves its directory independently. File owns
// path normalization, filesystem policy, null lists and delete's ignored bool.
fn snapshot_file(provider: &PersistInfoProvider, user_id: i32, name: &str)
    -> Result<FilePath, CallbackFailure> {
    snapshot_directory(provider, user_id)?
        .child(Some(&name.to_utf16_vec())).map_err(file_failure)
}

fn file_failure(error: impl Into<OperationError>) -> CallbackFailure {
    match error.into().into_uncaught() {
        // File's original producer owns this payload/readout and stays loaded
        // through the shared CoreOj/Handler leases until the once-only release.
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(native) => CallbackFailure::new(native),
    }
}

struct CleanUpUserFilesQueueItem { user_id: i32, provider: Arc<PersistInfoProvider> }
impl QueueItem for CleanUpUserFilesQueueItem {
    fn is_ready(&self) -> Result<bool, CallbackFailure> {
        let users = UserManagerInternal::get().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        users.is_user_unlocked(self.user_id)
    }
    fn write(&self) -> Result<(), CallbackFailure> {
        let directory = snapshot_directory(&self.provider, self.user_id)?;
        if directory.exists().map_err(file_failure)? {
            if let Some(contents) = directory.list_files().map_err(file_failure)? {
                for file in contents.into_iter().rev() {
                    let _ = file.delete().map_err(file_failure)?;
                }
            }
        }
        Ok(())
    }
}

struct DeleteSnapshotQueueItem { id: i32, user_id: i32, provider: Arc<PersistInfoProvider> }
impl QueueItem for DeleteSnapshotQueueItem {
    fn write(&self) -> Result<(), CallbackFailure> {
        let proto = snapshot_file(&self.provider, self.user_id, &format!("{}.proto", self.id))?;
        let low = snapshot_file(&self.provider, self.user_id, &format!("{}_reduced.jpg", self.id))?;
        let _ = proto.delete().map_err(file_failure)?;
        if low.exists().map_err(file_failure)? {
            let _ = low.delete().map_err(file_failure)?;
        }
        let high = snapshot_file(&self.provider, self.user_id, &format!("{}.jpg", self.id))?;
        if high.exists().map_err(file_failure)? {
            let _ = high.delete().map_err(file_failure)?;
        }
        Ok(())
    }
}

fn task_id_from_filename(filename: &str) -> i32 {
    if !filename.ends_with(".proto") && !filename.ends_with(".jpg") {
        return -1;
    }
    let Some(dot) = filename.rfind('.') else { return -1; };
    let stem = filename[..dot]
        .strip_suffix("_reduced")
        .unwrap_or(&filename[..dot]);
    native_decimal_parse::i32_from_utf16(&stem.to_utf16_vec()).unwrap_or(-1)
}
