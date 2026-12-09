// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Constructor-side state for WMS's SnapshotController and its two distinct persisters.
//! The TaskPersister cleanup consumer uses `task`, which enqueues on `queue`; the worker
//! is not started until SnapshotController.systemReady.

#[cfg(native_services_image)]
use native_framework::native_floating_decimal as native_float_client;

use crate::window_manager::task_snapshot_persister::{SnapshotPersistQueue, TaskSnapshotPersister};
use crate::window_manager::activity_record::ActivityRecord;
use native_framework::native_activity_task_manager_framework::task_snapshot::TaskSnapshot;
use native_framework::native_handler_runtime::CallbackFailure;
#[cfg(target_os = "android")]
use crate::native_activity_task_manager::ActivityTaskTransitionSnapshotController;
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_handler_runtime::Handler;
use std::collections::HashMap;
use std::collections::BTreeMap;
use std::error::Error;
use std::io;
use std::sync::{Arc, Mutex};

mod resources {
    include!(concat!(
        env!("OUT_DIR"),
        "/wm_snapshot_constructor_resource_ids.rs"
    ));
}
use resources::*;
mod task_capture;
pub(in crate::window_manager) mod task_disk;

type AnyError = Box<dyn Error + Send + Sync>;

#[derive(Debug)]
struct SnapshotScaleError(&'static str);
impl std::fmt::Display for SnapshotScaleError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.0)
    }
}
impl Error for SnapshotScaleError {}

#[allow(dead_code)]
pub struct PersistInfoProvider {
    pub directory_name: &'static str,
    pub enable_low_res: bool,
    pub low_res_scale_factor: f32,
    pub use_16_bit_format: bool,
}

// AppSnapshotLoader's constructor retains the same provider as the task persister. Disk
// restoration is a later getSnapshot path and must run without the WMS global lock.
#[allow(dead_code)]
struct AppSnapshotLoader {
    persist_info: Arc<PersistInfoProvider>,
}

#[allow(dead_code)]
struct CacheEntry {
    snapshot: Arc<TaskSnapshot>,
    top_app: Option<Arc<ActivityRecord>>,
}

#[allow(dead_code)]
struct TaskSnapshotCacheState {
    // SnapshotCache.mAppIdMap is deliberately independent of mRunningCache. Java's
    // clearRunningCache leaves its ActivityRecord keys retained until their own removal path.
    app_id_map: HashMap<usize, (Option<Arc<ActivityRecord>>, i32)>,
    running_cache: HashMap<i32, CacheEntry>,
}

#[allow(dead_code)]
struct TaskSnapshotCache {
    name: &'static str,
    loader: AppSnapshotLoader,
    state: Mutex<TaskSnapshotCacheState>,
}

fn activity_key(activity: Option<&Arc<ActivityRecord>>) -> usize {
    activity.map_or(0, |activity| Arc::as_ptr(activity) as usize)
}

impl TaskSnapshotCache {
    fn on_id_removed(&self, id: i32) {
        let removed = {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.running_cache.remove(&id).map(|entry| {
                let top_key = activity_key(entry.top_app.as_ref());
                (entry, state.app_id_map.remove(&top_key))
            })
        };
        drop(removed);
    }
    fn on_app_removed(&self, app: &Arc<ActivityRecord>) {
        let removed = {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let key = Arc::as_ptr(app) as usize;
            match state.app_id_map.get(&key).map(|(_, id)| *id) {
                None => None,
                Some(id) => state.running_cache.remove(&id).map(|entry| {
                    let top_key = activity_key(entry.top_app.as_ref());
                    (entry, state.app_id_map.remove(&top_key))
                }),
            }
        };
        drop(removed);
    }
    fn new(persist_info: Arc<PersistInfoProvider>,name:&'static str) -> Self {
        Self {
            name,
            loader: AppSnapshotLoader { persist_info },
            state: Mutex::new(TaskSnapshotCacheState {
                app_id_map: HashMap::new(),
                running_cache: HashMap::new(),
            }),
        }
    }
    fn put_snapshot(&self, task: &crate::window_manager::task::Task, snapshot: Arc<TaskSnapshot>)
        -> Result<(), CallbackFailure> {
        let id = task.task_id_for_launch();
        let top_app = task.top_most_activity_for_ordering()?;
        let key = activity_key(top_app.as_ref());
        let retired = {
            let mut cache = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let previous = cache.running_cache.insert(id, CacheEntry { snapshot, top_app: top_app.clone() });
            let previous_app = previous.as_ref().and_then(|prior|
                cache.app_id_map.remove(&activity_key(prior.top_app.as_ref())));
            let duplicate = cache.app_id_map.insert(key, (top_app, id));
            (previous, previous_app, duplicate)
        };
        drop(retired);
        Ok(())
    }

    // Caller holds WMS.mGlobalLock. Move entries out of the Rust mutability guard so dropping
    // a snapshot cannot reenter that nonrecursive guard; Java also releases entries while the
    // WMS global monitor is held. In particular, leave app_id_map and loader untouched.
    fn clear_running_cache(&self) {
        let old = {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::take(&mut state.running_cache)
        };
        drop(old);
    }
}

#[allow(dead_code)]
pub struct TaskSnapshotController {
    pub handler: Handler,
    pub running_on_tv: bool,
    pub running_on_iot: bool,
    pub high_res_snapshot_scale: f32,
    pub persist_info: Arc<PersistInfoProvider>,
    pub persister: TaskSnapshotPersister,
    cache: TaskSnapshotCache,
    pub snapshot_enabled: bool,
    skip_closing_app_snapshot_tasks: Mutex<Vec<i32>>,
}

#[allow(dead_code)]
pub struct ActivitySnapshotController {
    pub running_on_tv: bool,
    pub running_on_iot: bool,
    pub high_res_snapshot_scale: f32,
    pub persist_info: Arc<PersistInfoProvider>,
    pub persister: TaskSnapshotPersister,
    pub snapshot_enabled: bool,
    cache: TaskSnapshotCache,
    user_saved_files: Mutex<HashMap<i32, HashMap<i32, Arc<UserSavedFile>>>>,
    saved_files_in_order: Mutex<Vec<Arc<UserSavedFile>>>,
}

struct UserSavedFile { file_id: i32, user_id: i32 }

// These are the original bound method consumers, not a second snapshot owner.
// Every registration allocates a distinct method-reference identity, as Java does.
#[allow(dead_code)] // Positive transition dispatch is not yet implemented in the legacy owner.
enum TransitionConsumer {
    TaskClose,
    ActivityOpen,
    ActivityClose,
    ActivityTaskOpen,
    ActivityTaskClose,
}
#[derive(Default)]
struct TransitionConsumers {
    rows: BTreeMap<i32, Vec<Arc<TransitionConsumer>>>,
    activated_type: i32,
}

// Original temporary ArraySets/TransitionState records belong to this controller. An
// exception leaves the already-recorded participants intact until a normal clearRecord.
#[derive(Default)]
struct TransitionAnalysis {
    close_tasks: Vec<Arc<crate::window_manager::task::Task>>,
    open_tasks: Vec<Arc<crate::window_manager::task::Task>>,
    records: BTreeMap<i32, Vec<Arc<crate::window_manager::task::Task>>>,
}

fn insert_task(tasks: &mut Vec<Arc<crate::window_manager::task::Task>>, task: Arc<crate::window_manager::task::Task>) {
    if !tasks.iter().any(|old| Arc::ptr_eq(old, &task)) {
        let hash = Arc::as_ptr(&task) as usize as i32;
        let index = tasks.partition_point(|old| (Arc::as_ptr(old) as usize as i32) <= hash);
        tasks.insert(index, task);
    }
}

/// One WMS-owned controller retaining its shared queue and distinct task/activity subowners.
pub struct SnapshotController {
    /// The single queue shared by both persisters.
    pub queue: Arc<SnapshotPersistQueue>,
    /// Task snapshot controller used by TaskPersister cleanup.
    pub task: TaskSnapshotController,
    /// Activity snapshot controller sharing the same queue.
    pub activity: ActivitySnapshotController,
    transition_consumers: Mutex<TransitionConsumers>,
    transition_analysis: Mutex<TransitionAnalysis>,
}

impl SnapshotController {
    /// Starts the original shared persistence queue, then registers task/activity receivers.
    pub(in crate::window_manager) fn system_ready(&self) -> Result<(), CallbackFailure> {
        self.queue.system_ready()?;
        if !self.task.should_disable_snapshots() {
            self.register_transition_consumer(8, Arc::new(TransitionConsumer::TaskClose));
        }
        if self.activity.should_disable_snapshots() { return Ok(()); }
        self.register_transition_consumer(1, Arc::new(TransitionConsumer::ActivityOpen));
        self.register_transition_consumer(2, Arc::new(TransitionConsumer::ActivityClose));
        self.register_transition_consumer(4, Arc::new(TransitionConsumer::ActivityTaskOpen));
        self.register_transition_consumer(8, Arc::new(TransitionConsumer::ActivityTaskClose));
        Ok(())
    }

    fn register_transition_consumer(&self, kind: i32, consumer: Arc<TransitionConsumer>) {
        let mut state = self.transition_consumers.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let row = state.rows.entry(kind).or_default();
        if !row.iter().any(|old| Arc::ptr_eq(old, &consumer)) { row.push(consumer); }
        state.activated_type |= kind;
    }

    /// Original non-transition close notification, using this controller's same
    /// participant record, registered consumer row and TaskSnapshot skip IntArray.
    pub(in crate::window_manager) fn notify_app_visibility_changed(&self, activity: &ActivityRecord,
        visible: bool, display: &crate::window_manager::display_content::DisplayContent) -> Result<(), CallbackFailure> {
        if visible || self.transition_consumers.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).activated_type & 8 == 0 {
            return Ok(());
        }
        let Some(task) = activity.task_for_info().map_err(crate::window_manager::display_area::ordering_failure)? else {
            return Ok(());
        };
        use crate::window_manager::display_area::DisplayAreaObject;
        if task.visible_requested().map_err(crate::window_manager::display_area::ordering_failure)? { return Ok(()); }
        insert_task(self.transition_analysis.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).records.entry(8).or_default(), task);
        // ActivitySnapshot.preTransitionStart's disabled branch has no mutation.
        // Its positive capture/commit producer is not substituted by an empty record.
        if !self.activity.should_disable_snapshots() {
            return Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
                "Enabled ActivitySnapshot preTransitionStart is unfinished")));
        }
        let consumers = self.transition_consumers.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).rows[&8].clone();
        for consumer in consumers {
            let tasks = self.transition_analysis.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).records[&8].clone();
            match consumer.as_ref() {
                TransitionConsumer::TaskClose => self.task.handle_task_close(display, tasks)?,
                _ => return Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
                    "Enabled ActivitySnapshot transition receiver is unfinished"))),
            }
        }
        // postTransitionStart and clearRecord are normal-tail operations, not finally.
        if !self.activity.should_disable_snapshots() {
            return Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
                "Enabled ActivitySnapshot postTransitionStart is unfinished")));
        }
        let retired = std::mem::take(&mut self.transition_analysis.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).records);
        drop(retired);
        Ok(())
    }

    pub(in crate::window_manager) fn on_transition_starting(&self, display: &crate::window_manager::display_content::DisplayContent)
        -> Result<(), CallbackFailure> {
        let active = self.transition_consumers.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).activated_type;
        if active == 0 { return Ok(()); }
        // Original getParticipantTasks: reverse Activity ArraySets, nullable same Task,
        // and each Activity's real requested visibility before identity insertion.
        let participants = |opening| -> Result<(), CallbackFailure> {
            for index in (0..display.app_transition_activity_count(opening)?).rev() {
                let activity = display.app_transition_activity_at(opening, index)?;
                let Some(task) = activity.task_for_info()
                    .map_err(crate::window_manager::display_area::ordering_failure)? else { continue; };
                if opening != activity.is_visible_requested() { continue; }
                let mut state = self.transition_analysis.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                insert_task(if opening { &mut state.open_tasks } else { &mut state.close_tasks }, task);
            }
            Ok(())
        };
        participants(false)?;
        participants(true)?;
        let (closed, opened) = {
            let state = self.transition_analysis.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            (state.close_tasks.clone(), state.open_tasks.clone())
        };
        for task in closed.iter().rev() {
            if opened.iter().any(|open| Arc::ptr_eq(task, open)) {
                if active & 3 != 0 {
                    return Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
                        "Enabled ActivitySnapshot activity-order analysis is unfinished")));
                }
            } else if active & 8 != 0 {
                let mut state = self.transition_analysis.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                insert_task(state.records.entry(8).or_default(), Arc::clone(task));
            }
        }
        if active & 4 != 0 {
            for task in opened.iter().rev() {
                if !closed.iter().any(|close| Arc::ptr_eq(task, close)) {
                    let mut state = self.transition_analysis.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    insert_task(state.records.entry(4).or_default(), Arc::clone(task));
                }
            }
        }
        // analysisTransition clears only the two temporary task sets on its normal tail.
        let old = {
            let mut state = self.transition_analysis.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            (std::mem::take(&mut state.close_tasks), std::mem::take(&mut state.open_tasks))
        };
        drop(old);
        // ActivitySnapshot's original pre/post hooks return immediately when disabled.
        // An enabled ActivitySnapshot producer is a separate, still explicit scope.
        if !self.activity.should_disable_snapshots() {
            return Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
                "Enabled ActivitySnapshot transition receivers are unfinished")));
        }
        let kinds: Vec<_> = self.transition_analysis.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).records.keys().copied().collect();
        for kind in kinds {
            let tasks = self.transition_analysis.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).records[&kind].clone();
            let consumers = self.transition_consumers.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).rows[&kind].clone();
            // Invoke the actual registered row: repeated systemReady method references
            // remain distinct consumers, not merely an activated-type bit.
            for consumer in consumers {
                match consumer.as_ref() {
                    TransitionConsumer::TaskClose => self.task.handle_task_close(display, tasks.clone())?,
                    _ => return Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
                        "Enabled ActivitySnapshot transition receiver is unfinished"))),
                }
            }
        }
        let old = std::mem::take(&mut self.transition_analysis.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).records);
        drop(old);
        Ok(())
    }
    pub(in crate::window_manager) fn notify_task_removed_from_recents(&self, task_id: i32, user_id: i32) {
        self.task.cache.on_id_removed(task_id);
        self.task.persister.on_task_removed_from_recents(task_id, user_id);
    }
    /// Original SnapshotController.onAppDied removes only the two running caches, not saved files.
    pub(in crate::window_manager) fn on_app_died(&self, app: &Arc<ActivityRecord>) {
        self.task.cache.on_app_removed(app);
        self.activity.cache.on_app_removed(app);
    }
    pub(in crate::window_manager) fn on_app_removed(&self, app: &Arc<ActivityRecord>) -> Result<(), CallbackFailure> {
        self.task.cache.on_app_removed(app);
        self.activity.cache.on_app_removed(app);
        let user = app.user_id_for_task();
        let code = Arc::as_ptr(app) as usize as i32;
        let first = {
            let mut users = self.activity.user_saved_files.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let std::collections::hash_map::Entry::Vacant(entry) = users.entry(user) {
                entry.insert(HashMap::new());
                true
            } else { false }
        };
        // getUserFiles inserts before enqueueing, even when snapshots are disabled.
        if first { self.activity.persister.clean_up_user_files(user); }
        let file = self.activity.user_saved_files.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&user).and_then(|files| files.get(&code)).cloned();
        if let Some(file) = file {
            // API34 removes the outer map's code key here, not the user's inner key.
            let removed = self.activity.user_saved_files.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .remove(&code);
            drop(removed);
            let removed = {
                let mut order = self.activity.saved_files_in_order.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                order.iter().position(|row| Arc::ptr_eq(row, &file)).map(|index| order.remove(index))
            };
            drop(removed);
            self.activity.persister.remove_snapshot(file.file_id, file.user_id);
        }
        Ok(())
    }
}

#[cfg(target_os = "android")]
impl ActivityTaskTransitionSnapshotController for SnapshotController {}

fn feature_flags(context: &NativeApplicationContext) -> Result<(bool, bool), AnyError> {
    let pm = context.package_manager()?.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "Context.getPackageManager() returned null",
        )
    })?;
    // AbsAppSnapshotController's superclass constructor performs both calls, in order.
    let tv = pm.has_system_feature(Some("android.software.leanback"), 0)?;
    let iot = pm.has_system_feature(Some("android.hardware.type.embedded"), 0)?;
    Ok((tv, iot))
}

fn java_clamp_scale(value: f32) -> f32 {
    if value.is_nan() {
        value
    } else {
        value.min(1.0).max(0.1)
    }
}

impl SnapshotController {
    /// Called at the original WMS constructor slot after WindowSurfacePlacer. `wms_handler`
    /// supplies TaskSnapshotController's `new Handler()` Looper on android.display.
    pub fn new(
        context: &NativeApplicationContext,
        wms_handler: &Handler,
    ) -> Result<Self, AnyError> {
        let queue = SnapshotPersistQueue::new()?;
        let task = TaskSnapshotController::new(context, wms_handler, Arc::clone(&queue))?;
        let activity = ActivitySnapshotController::new(context, Arc::clone(&queue))?;
        Ok(Self {
            queue,
            task,
            activity,
            transition_consumers: Mutex::new(TransitionConsumers::default()),
            transition_analysis: Mutex::new(TransitionAnalysis::default()),
        })
    }

    /// Original getSnapshot(taskId,userId,false,false), under the caller's same
    /// WMS global monitor. No disk restoration or replacement snapshot is permitted.
    pub(in crate::window_manager) fn get_snapshot_for_starting_window(&self, task_id: i32, user_id: i32)
        -> Option<Arc<TaskSnapshot>> {
        self.task.get_snapshot_for_starting_window(task_id, user_id)
    }

    /// Enqueues TaskPersister's obsolete-file cleanup on the task snapshot persister.
    pub fn remove_obsolete_task_files(&self, task_ids: &[i32], user_ids: &[i32]) {
        self.task
            .persister
            .remove_obsolete_files(task_ids, user_ids);
    }

    /// TaskSnapshotController.removeSnapshotCache: the original same-cache onIdRemoved.
    pub(in crate::window_manager) fn remove_snapshot_cache(&self,task_id:i32){self.task.cache.on_id_removed(task_id);}
    /// TaskSnapshotController.clearSnapshotCache, reached through WMS LocalService under
    /// mGlobalLock. Capture, onAppRemoved/onAppDied and disk load remain separate gates.
    pub fn clear_snapshot_cache(&self) {
        self.task.cache.clear_running_cache();
    }
}

impl TaskSnapshotController {
    /// Original screenTurningOff on the snapshot controller's existing Handler.
    pub(in crate::window_manager) fn screen_turning_off(&self, service: Arc<crate::window_manager::wms_instance::WindowManagerService>,
        display_id: i32, listener: Arc<dyn crate::native_phone_window_manager::ScreenOffListener>)
        -> Result<(), CallbackFailure> {
        if self.should_disable_snapshots() { return listener.on_screen_off(); }
        use native_framework::native_handler_runtime::{HandlerError, HandlerExecutor};
        match HandlerExecutor::new(&self.handler).execute_fallible(move || {
            let result = (|| {
                let lock = service.global_lock_for_animator()?;
                lock.with_lock(|| service.snapshot_controller_for_activity()?.task
                    .snapshot_for_sleeping(&service, display_id))
            })();
            // Original finally, even when the snapshot's authority encounters an error.
            listener.on_screen_off()?;
            result
        }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(original)) => Err(original),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
    /// Original snapshotTasks(ArraySet<Task>) -> recordSnapshot(task, false), in reverse
    /// valueAt order. The caller retains the original set/Tasks and WMS global monitor.
    pub(in crate::window_manager) fn snapshot_tasks(&self, tasks: &[Arc<crate::window_manager::task::Task>])
        -> Result<(), CallbackFailure> {
        for task in tasks.iter().rev() { self.record_snapshot(task, false)?; }
        Ok(())
    }

    /// Original addSkipClosingAppSnapshotTasks has its own disable predicate. This is
    /// the same TaskSnapshotController IntArray consumed/cleared by handle_task_close,
    /// not a local finish flag or a replacement for taking a permitted snapshot.
    pub(in crate::window_manager) fn add_skip_closing_app_snapshot_tasks(&self, tasks: &[Arc<crate::window_manager::task::Task>]) {
        if self.should_disable_snapshots() { return; }
        for task in tasks {
            let id = task.task_id_for_launch();
            let mut skip = self.skip_closing_app_snapshot_tasks.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            // IntArray.add appends, including an already present ID.
            skip.push(id);
        }
    }

    /// Original recording path. Home under a secure keyguard updates only the in-memory cache.
    pub(in crate::window_manager) fn record_snapshot(&self, task: &crate::window_manager::task::Task, allow_home: bool)
        -> Result<Option<Arc<TaskSnapshot>>, CallbackFailure> {
        if self.should_disable_snapshots() { return Ok(None); }
        let Some(snapshot) = self.capture_snapshot(task, allow_home)? else { return Ok(None); };
        let buffer = snapshot.buffer.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if buffer.width()? == 0 || buffer.height()? == 0 { return Ok(None); }
        self.cache.put_snapshot(task, snapshot.clone())?;
        if !(allow_home && task.activity_type_for_launch() == 2) {
            self.persister.persist_snapshot(task.task_id_for_launch(), task.user_for_snapshot()?, snapshot.clone())?;
            task.on_task_snapshot_changed(snapshot.clone())?;
        }
        Ok(Some(snapshot))
    }

    /// Time of the last in-memory task capture in the same elapsed-realtime clock as Transition.
    pub(super) fn snapshot_capture_time(&self, task_id: i32) -> i64 {
        self.cache.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .running_cache.get(&task_id).map_or(-1, |entry| entry.snapshot.capture_time)
    }

    /// TaskSnapshotController.getSnapshot -> SnapshotCache.getSnapshot.
    /// The caller retains the original WMS global monitor; the extra storage
    /// loan ends before interpreting the returned object or any disk fallback.
    pub(in crate::window_manager) fn get_snapshot(&self, task_id: i32, user_id: i32,
        restore_from_disk: bool, is_low_resolution: bool)
        -> Result<Option<Arc<TaskSnapshot>>, CallbackFailure> {
        let snapshot = self.cache.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .running_cache.get(&task_id).map(|entry| entry.snapshot.clone());
        if snapshot.is_some() || !restore_from_disk { return Ok(snapshot); }
        let provider = &self.cache.loader.persist_info;
        let low_resolution = is_low_resolution && provider.enable_low_res;
        task_disk::TaskSnapshotFiles::new(provider, task_id, user_id)?.load(provider, low_resolution)
    }
    fn handle_task_close(&self, display: &crate::window_manager::display_content::DisplayContent,
        tasks: Vec<Arc<crate::window_manager::task::Task>>) -> Result<(), CallbackFailure> {
        if self.should_disable_snapshots() { return Ok(()); }
        // The original mTmpTasks only supplies this capture. Release its Task
        // references on return, even if a later capture never runs.
        let mut selected_tasks = Vec::new();
        let shell = display.transition_controller_for_activity_start()?.is_shell_transitions_enabled();
        for task in tasks {
            let selected = if shell {
                true
            } else {
                if task.is_animating_by_recents_for_finish()? {
                    let mut skip = self.skip_closing_app_snapshot_tasks.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    let id = task.task_id_for_launch();
                    skip.push(id);
                }
                // isVisible is evaluated even for a task already skipped by Recents.
                !task.is_visible_for_system_bars()? && !self.skip_closing_app_snapshot_tasks.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .contains(&task.task_id_for_launch())
            };
            if selected {
                insert_task(&mut selected_tasks, task);
            }
        }
        self.snapshot_tasks(&selected_tasks)?;
        self.skip_closing_app_snapshot_tasks.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clear();
        Ok(())
    }

    /// Original snapshotForSleeping gates, selection and home-security read.
    /// Called in the same WMS global monitor, not on a new screenshot worker.
    pub(in crate::window_manager) fn snapshot_for_sleeping(&self,
        service: &crate::window_manager::wms_instance::WindowManagerService, display_id: i32)
        -> Result<(), CallbackFailure> {
        if self.should_disable_snapshots() || !service.display_enabled_for_rotation() {
            return Ok(());
        }
        let display = service.root_for_animator()
            .map_err(crate::window_manager::display_area::ordering_failure)?
            .display_content_for_base_size(display_id)
            .map_err(crate::window_manager::display_area::ordering_failure)?;
        let Some(display) = display else { return Ok(()); };
        let mut selected_tasks = Vec::new();
        display.visit_tasks_for_snapshot(&mut |task| {
            if task.is_visible_for_system_bars()? && !task.is_animating_by_recents_for_finish()? {
                insert_task(&mut selected_tasks, Arc::clone(task));
            }
            Ok(())
        })?;
        let allow_home = display_id == 0 && service.policy_for_display_content()
            .map_err(CallbackFailure::new)?
            .is_keyguard_secure(service.current_user_id_for_snapshot())?;
        for task in selected_tasks.iter().rev() { self.record_snapshot(task, allow_home)?; }
        Ok(())
    }

    fn should_disable_snapshots(&self) -> bool {
        self.running_on_tv || self.running_on_iot || !self.snapshot_enabled
    }
    /// The false restore/low-resolution branch of the original cache lookup.
    /// userId only enters the skipped disk-restoration branch. Same mGlobalLock
    /// is held by the ActivityRecord/Task caller before this short native field guard.
    pub(in crate::window_manager) fn get_snapshot_for_starting_window(&self, task_id: i32, _user_id: i32)
        -> Option<Arc<TaskSnapshot>> {
        self.cache.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .running_cache.get(&task_id).map(|entry| Arc::clone(&entry.snapshot))
    }

    #[allow(clippy::manual_range_contains)] // Java comparisons intentionally accept NaN.
    fn new(
        context: &NativeApplicationContext,
        wms_handler: &Handler,
        queue: Arc<SnapshotPersistQueue>,
    ) -> Result<Self, AnyError> {
        // Java field initializer `new Handler()` runs on the WMS DisplayThread before super.
        let handler = wms_handler.queue().create_handler(false, false);
        let (running_on_tv, running_on_iot) = feature_flags(context)?;
        let high_res_snapshot_scale =
            java_clamp_scale(context.context_float(CONFIG_HIGHRESTASKSNAPSHOTSCALE)?);
        // TaskSnapshotController.createPersistInfoProvider reads the raw configured scales,
        // separately from AbsAppSnapshotController's clamped field above.
        let high = context.context_float(CONFIG_HIGHRESTASKSNAPSHOTSCALE)?;
        let low = context.context_float(CONFIG_LOWRESTASKSNAPSHOTSCALE)?;
        if low < 0.0 || 1.0 <= low {
            return Err(SnapshotScaleError("Low-res scale must be between 0 and 1").into());
        }
        if high <= 0.0 || 1.0 < high {
            return Err(SnapshotScaleError("High-res scale must be between 0 and 1").into());
        }
        if high <= low {
            return Err(
                SnapshotScaleError("High-res scale must be greater than low-res scale").into(),
            );
        }
        let enable_low_res = low > 0.0;
        let persist_info = Arc::new(PersistInfoProvider {
            directory_name: "snapshots",
            enable_low_res,
            low_res_scale_factor: if enable_low_res { low / high } else { 0.0 },
            use_16_bit_format: context
                .context_boolean_classified(CONFIG_USE16BITTASKSNAPSHOTPIXELFORMAT)?,
        });
        let persister = TaskSnapshotPersister::new(queue, Arc::clone(&persist_info));
        // Java initialize(new TaskSnapshotCache(service, new AppSnapshotLoader(provider)))
        // precedes the snapshot-enabled resource read.
        let cache = TaskSnapshotCache::new(Arc::clone(&persist_info),"Task");
        let snapshot_enabled = !context.context_boolean_classified(CONFIG_DISABLETASKSNAPSHOTS)?;
        Ok(Self {
            handler,
            running_on_tv,
            running_on_iot,
            high_res_snapshot_scale,
            persist_info,
            persister,
            cache,
            snapshot_enabled,
            skip_closing_app_snapshot_tasks: Mutex::new(Vec::new()),
        })
    }
}

impl ActivitySnapshotController {
    fn should_disable_snapshots(&self) -> bool {
        self.running_on_tv || self.running_on_iot || !self.snapshot_enabled
    }
    fn new(
        context: &NativeApplicationContext,
        queue: Arc<SnapshotPersistQueue>,
    ) -> Result<Self, AnyError> {
        let (running_on_tv, running_on_iot) = feature_flags(context)?;
        let high_res_snapshot_scale =
            java_clamp_scale(context.context_float(CONFIG_RESACTIVITYSNAPSHOTSCALE)?);
        let persist_info = Arc::new(PersistInfoProvider {
            directory_name: "activity_snapshots",
            enable_low_res: false,
            low_res_scale_factor: 0.0,
            use_16_bit_format: context
                .context_boolean_classified(CONFIG_USE16BITTASKSNAPSHOTPIXELFORMAT)?,
        });
        let persister = TaskSnapshotPersister::new(queue, Arc::clone(&persist_info));
        let cache = TaskSnapshotCache::new(persist_info.clone(),"Activity");
        let disabled = context.context_boolean_classified(CONFIG_DISABLETASKSNAPSHOTS)?;
        // Java short-circuits the property and low-RAM reads after the resource check.
        let snapshot_enabled = if disabled {
            false
        } else {
            let property_enabled =
                native_framework::native_system_properties::get_int("persist.wm.debug.activity_screenshot", 0)? != 0;
            if !property_enabled {
                false
            } else {
                !native_framework::native_activity_manager_framework_client::is_low_ram_device_static()
                    .map_err(|error| io::Error::new(io::ErrorKind::Other, error))?
            }
        };
        Ok(Self {
            running_on_tv,
            running_on_iot,
            high_res_snapshot_scale,
            persist_info,
            persister,
            snapshot_enabled,
            cache,
            user_saved_files: Mutex::new(HashMap::new()),
            saved_files_in_order: Mutex::new(Vec::new()),
        })
    }
}

impl TaskSnapshotCache {
    fn dump_anr(
        &self,
        writer: &native_framework::native_fast_print_writer::FastPrintWriter<'_>,
        prefix: &[u16],
    ) -> Result<(), CallbackFailure> {
        use crate::window_manager::wms_instance::anr_diagnostics::{line_prefix, line_prefix_str};
        line_prefix_str(writer, prefix, &format!("SnapshotCache {}", self.name))?;
        let mut entries: Vec<_> = {
            let cache = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            cache.running_cache.iter()
                .map(|(&token, entry)| (token, entry.top_app.clone(), entry.snapshot.clone()))
                .collect()
        };
        // AOSP walks the Integer-keyed ArrayMap in reverse index order.
        entries.sort_unstable_by_key(|(token, _, _)| std::cmp::Reverse(*token));
        let mut entry_prefix = prefix.to_vec();
        entry_prefix.extend([32, 32]);
        let mut fields_prefix = entry_prefix.clone();
        fields_prefix.extend([32, 32]);
        for (token, app, snapshot) in entries {
            line_prefix_str(writer, &entry_prefix, &format!("Entry token={token}"))?;
            let app = app.map(|app| app.diagnostic_string()).transpose()?;
            line_prefix_str(writer, &fields_prefix, &format!("topApp={}", app.as_deref().unwrap_or("null")))?;
            line_prefix(writer, &fields_prefix, &snapshot_diagnostic(&snapshot)?)?;
        }
        Ok(())
    }
}

fn snapshot_diagnostic(snapshot: &TaskSnapshot) -> Result<Vec<u16>, CallbackFailure> {
    let mut line: Vec<u16> = format!("snapshot=TaskSnapshot{{ mId={} mCaptureTime={} mTopActivityComponent=",
        snapshot.id, snapshot.capture_time).encode_utf16().collect();
    if let Some(component) = &snapshot.top_activity {
        line.extend(component.flatten_short_utf16()?);
    } else {
        line.extend("null".encode_utf16());
    }
    let buffer = match snapshot.buffer.as_ref() {
        Some(buffer) if buffer.is_closed() => String::from("HardwareBuffer (closed)"),
        Some(buffer) => format!("HardwareBuffer ({}x{})", buffer.width()?, buffer.height()?),
        None => String::from("null (0x0)"),
    };
    let size = snapshot.task_size.map_or_else(|| String::from("null"),
        |[width, height]| format!("Point({width}, {height})"));
    let content = snapshot.content_insets.map_or_else(|| String::from("null"), |rect| rect.to_short_string_native());
    let letterbox = snapshot.letterbox_insets.map_or_else(|| String::from("null"), |rect| rect.to_short_string_native());
    line.extend(format!(
        " mSnapshot={buffer} mColorSpaceId={} mOrientation={} mRotation={} mTaskSize={size} \
         mContentInsets={content} mLetterboxInsets={letterbox} mIsLowResolution={} \
         mIsRealSnapshot={} mWindowingMode={} mAppearance={} mIsTranslucent={} mHasImeSurface={}",
        snapshot.color_space_id, snapshot.orientation, snapshot.rotation, snapshot.low_resolution,
        snapshot.real_snapshot, snapshot.windowing_mode, snapshot.appearance, snapshot.translucent,
        snapshot.has_ime_surface).encode_utf16());
    Ok(line)
}

impl SnapshotController{
    pub(in crate::window_manager) fn dump_anr(&self,writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>,prefix:&[u16])->Result<(),CallbackFailure>{
        use crate::window_manager::wms_instance::anr_diagnostics::line_prefix_str;
        line_prefix_str(writer,prefix,&format!("mHighResSnapshotScale={}",native_float_client::to_string(self.task.high_res_snapshot_scale)))?;
        line_prefix_str(writer,prefix,&format!("mSnapshotEnabled={}",self.task.snapshot_enabled))?;
        self.task.cache.dump_anr(writer,prefix)?;
        line_prefix_str(writer,prefix,&format!("mHighResSnapshotScale={}",native_float_client::to_string(self.activity.high_res_snapshot_scale)))?;
        line_prefix_str(writer,prefix,&format!("mSnapshotEnabled={}",self.activity.snapshot_enabled))?;
        self.activity.cache.dump_anr(writer,prefix)
    }
}
