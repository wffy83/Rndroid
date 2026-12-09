// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/wm/RecentTasks.java
// Copyright (C) 2014 The Android Open Source Project

//! RecentTasks and its TaskPersister at the original ATMS.initialize slot.
//! The same supervisor PersisterQueue retains the listener before it is started on user unlock.

#[cfg(native_services_image)]
use native_framework::native_integer;
#[cfg(not(native_services_image))]
use native_integer_client as native_integer;
#[cfg(target_os = "android")]
use native_framework::native_core_oj;
#[cfg(target_os = "android")]
use native_framework::native_package_manager_internal_client;

use crate::native_activity_task_manager::system_ready::{ActivityTaskManagerResourcesSource, RecentTasksResourceMode};
use crate::native_activity_task_manager::task_supervisor::ActivityTaskSupervisor;
use crate::native_activity_task_manager::{ActivityTaskGlobal, TaskChangeNotificationController};
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerExecutor};
#[cfg(target_os = "android")]
use native_framework::native_handler_runtime::{CallbackToken, HandlerError, MessageOptions,
    TypedEventDispatcher};
use native_framework::MotionEventView;
use native_framework::native_intent::ComponentName;
use native_framework::native_package_client::NativePackageClient;
use native_framework::native_xml::{self, Event};
use native_framework::native_activity_task_manager_framework::recent_task_info::RecentTaskInfo;
use native_framework::native_binder_death::failure::status_to_callback_failure;
use native_framework::native_bitmap::Bitmap;
use native_file_path_client::FilePath;
use native_thread_client::UncaughtFailure;
use crate::native_wm_persister_queue::{PersisterQueue, PersisterQueueListener, WriteQueueItem};
use native_framework::native_window_manager_policy_constants::PointerEventListener;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

const TAG: &str = "TaskPersister";
const TASKS_DIRNAME: &str = "recent_tasks";
const TASK_FILENAME_SUFFIX: &str = "_task.xml";
const IMAGES_DIRNAME: &str = "recent_images";
const ACTIVITY_ICON_SUFFIX: &str = "_activity_icon_";
const PERSISTED_TASK_IDS_FILENAME: &str = "persisted_taskIds.txt";
const FLAG_ACTIVITY_EXCLUDE_FROM_RECENTS: u32 = 0x0080_0000;
const RECENT_WITH_EXCLUDED: i32 = 1;
const RECENT_IGNORE_UNAVAILABLE: i32 = 2;
const FLAG_AND_UNLOCKED: i32 = 1 << 2;
#[cfg(target_os = "android")]
const FREEZE_TASK_LIST_TIMEOUT_MS: u64 = 5_000;

/// WMS's original `removeObsoleteTaskFiles` method. The WMS implementation enqueues its
/// SnapshotPersistQueue cleanup; this call does not synchronously delete snapshot files.
pub trait WindowManagerTaskSnapshotCleanup: Send + Sync + 'static {
    /// Original in-memory cache removal; caller holds the SAME WMS/ATMS global monitor.
    fn remove_snapshot_cache(&self, task_id:i32)->Result<(),CallbackFailure>;
    /// Enqueues WMS snapshot-file cleanup for the current persisted tasks and loaded users.
    fn remove_obsolete_task_files(
        &self,
        persistent_task_ids: &[i32],
        users_with_recents_loaded: &[i32],
    ) -> Result<(), CallbackFailure>;
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

/// `RecentTasks` keeps its own ordered list and per-user persisted IDs, separate from the
/// Task hierarchy and TaskSupervisor. Later task/user ingress mutates this same owner state.
#[allow(dead_code)]
pub(in crate::native_activity_task_manager) struct RecentTasksState {
    data: Mutex<RecentTasksData>,
    recents_uid: Arc<AtomicI32>,
    callbacks: Mutex<Vec<Weak<ActivityTaskSupervisor>>>,
}

#[allow(dead_code)]
type RecentTaskEntry = Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>;

fn compatible_type_and_mode(first: &RecentTaskProperties, second: &RecentTaskProperties) -> bool {
    (first.activity_type == second.activity_type || first.activity_type == 0 || second.activity_type == 0)
        && (first.windowing_mode == second.windowing_mode || first.windowing_mode == 0
            || second.windowing_mode == 0)
}

fn has_persistable_root(task: &RecentTaskEntry) -> Result<bool, CallbackFailure> {
    let root = Arc::clone(task).root_task()?;
    Ok(!matches!(root.recent_task_properties()?.activity_type, 2 | 3))
}

/// Short read of the original Task fields at RecentTasks' evaluation point. The
/// recent list retains the Task itself; this is not a second mutable Task state.
pub struct RecentTaskProperties {
    /// Original mTaskId.
    pub id: i32,
    /// Original mUserId.
    pub user_id: i32,
    /// Original voiceSession nullness.
    pub has_voice_session: bool,
    /// Original affiliation-chain membership.
    pub is_affiliated: bool,
    /// Original mAffiliatedTaskId, separate from previous/next membership used by add.
    pub affiliated_task_id: i32,
    /// Original previous member of the saved affiliate chain.
    pub prev_affiliate_task_id: i32,
    /// Original next member of the saved affiliate chain.
    pub next_affiliate_task_id: i32,
    /// Original wall-clock ordering restored from task XML.
    pub last_time_moved: i64,
    /// Original Task.inRecents.
    pub in_recents: bool,
    /// Original Task.isPersistable.
    pub is_persistable: bool,
    /// Original Task.affinity.
    pub affinity: Option<String>,
    /// Original Task.intent object, not a cached Intent copy.
    pub intent: Option<Arc<Mutex<native_framework::native_intent::ParcelledIntent>>>,
    /// Original Task.maxRecents for document-task eviction.
    pub max_recents: i32,
    /// Original Task.realActivity, distinct from the base Intent's alias component.
    pub real_activity: Option<ComponentName>,
    /// Original activity type for compatible-task filtering.
    pub activity_type: i32,
    /// Original windowing mode for compatible-task filtering.
    pub windowing_mode: i32,
}

/// Remaining Task-owned gates for a visible recent entry.
pub struct RecentTaskEligibility {
    /// Original Task.effectiveUid against the Binder caller.
    pub effective_uid: i32,
    /// Whether to skip a finished or finishing task.
    pub auto_remove: bool,
    /// Original Task.isAvailable.
    pub available: bool,
    /// Setup state captured when this task was launched.
    pub user_setup_complete: bool,
}

#[allow(dead_code)]
struct RecentTasksData {
    tasks_in_order: Vec<RecentTaskEntry>,
    hidden_tasks: Vec<RecentTaskEntry>,
    tmp_quiet_profile_user_ids: BTreeSet<i32>,
    recents_component: Option<ComponentName>,
    users_with_recents_loaded: BTreeSet<i32>,
    persisted_task_ids: BTreeMap<i32, BTreeSet<i32>>,
    global_max_num_tasks: i32,
    has_visible_recent_tasks: bool,
    min_num_visible_tasks: i32,
    max_num_visible_tasks: i32,
    active_tasks_session_duration_ms: i64,
    freeze_task_list_reordering: bool,
    check_trimmable_tasks_on_idle: bool,
}

#[derive(Clone, Copy)]
struct VisibleRange {
    minimum: i32,
    maximum: i32,
    session_duration_ms: i64,
}

impl VisibleRange {
    fn includes(
        self, task: &dyn crate::native_activity_task_manager::ActivityTaskStarterTask, index: usize,
        visible_count: usize, include_excluded: bool,
    ) -> Result<bool, CallbackFailure> {
        if !include_excluded && task.base_intent_flags_for_recents()?
            & FLAG_ACTIVITY_EXCLUDE_FROM_RECENTS != 0 {
            return Ok(task.is_on_home_display_for_recents()? && index == 0);
        }
        if self.minimum >= 0 && visible_count <= self.minimum as usize {
            return Ok(true);
        }
        if task.has_child_pip_activity_for_recents()? {
            return Ok(true);
        }
        if self.maximum >= 0 {
            return Ok(visible_count <= self.maximum as usize);
        }
        Ok(self.session_duration_ms > 0
            && task.inactive_duration_for_recents()? <= self.session_duration_ms)
    }
}

#[allow(dead_code)]
pub(in crate::native_activity_task_manager) struct RecentTasks {
    state: Arc<RecentTasksState>,
    input_listener: Arc<dyn PointerEventListener>,
    persister: TaskPersister,
    supervisor: Arc<ActivityTaskSupervisor>,
    task_notification_controller: Arc<TaskChangeNotificationController>,
    #[cfg(target_os = "android")]
    task_handler: Handler,
    #[cfg(target_os = "android")]
    freeze_timeout: CallbackToken,
}

#[cfg(target_os = "android")]
struct ResetFreezeOnTimeout(Weak<ActivityTaskSupervisor>);

#[cfg(target_os = "android")]
impl TypedEventDispatcher<()> for ResetFreezeOnTimeout {
    fn dispatch(&self, event: ()) {
        self.try_dispatch(event).expect("RecentTasks freeze timeout dispatch failed");
    }

    fn try_dispatch(&self, _: ()) -> Result<(), CallbackFailure> {
        let Some(supervisor) = self.0.upgrade() else { return Ok(()); };
        let service = supervisor.service_for_sleep()?;
        let _global = service.global_lock.enter_monitor();
        let root = supervisor.root_window_container()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let top = top_focused_leaf(root.as_ref())?;
        let selected = match top {
            Some(task) if task.has_children_for_recents()? => Some(task),
            _ => None,
        };
        service.recent_tasks.reset_freeze_task_list_reordering(&service, selected)
    }
}

#[cfg(target_os = "android")]
fn top_focused_leaf(root: &dyn crate::native_activity_task_manager::ActivityTaskRootWindowContainer)
    -> Result<Option<RecentTaskEntry>, CallbackFailure> {
    root.focused_root_task_for_top_resumed()?
        .map(|task| task.top_leaf_task())
        .transpose()
}

#[cfg(target_os = "android")]
impl RecentTasks {
    /// Original quick-switch session. Caller holds the shared ATMS monitor.
    pub(in crate::native_activity_task_manager) fn set_freeze_task_list_reordering(&self) -> Result<(), CallbackFailure> {
        if !lock(&self.state.data).freeze_task_list_reordering {
            self.task_notification_controller.notify_task_list_frozen(true)?;
            lock(&self.state.data).freeze_task_list_reordering = true;
        }
        self.task_handler.remove_callbacks(self.freeze_timeout, None);
        let callback = self.task_handler.typed(Arc::new(
            ResetFreezeOnTimeout(Arc::downgrade(&self.supervisor))));
        let options = MessageOptions {
            callback_token: Some(self.freeze_timeout),
            ..MessageOptions::default()
        };
        match callback.send_delayed((), FREEZE_TASK_LIST_TIMEOUT_MS, options) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    fn reset_freeze_task_list_reordering(&self, service: &crate::native_activity_task_manager::ActivityTaskManagerAuthority,
        top: Option<RecentTaskEntry>) -> Result<(), CallbackFailure> {
        {
            let mut data = lock(&self.state.data);
            if !data.freeze_task_list_reordering { return Ok(()); }
            data.freeze_task_list_reordering = false;
        }
        self.task_handler.remove_callbacks(self.freeze_timeout, None);
        if let Some(top) = top {
            let mut data = lock(&self.state.data);
            let tasks = &mut data.tasks_in_order;
            if let Some(index) = tasks.iter().position(|task| Arc::ptr_eq(task, &top)) {
                tasks.remove(index);
            }
            tasks.insert(0, top);
        }
        self.trim_inactive_recent_tasks(service)?;
        self.task_notification_controller.notify_task_stack_changed()?;
        self.task_notification_controller.notify_task_list_frozen(false)
    }
}

impl RecentTasks {
    /// Original ordered read under the caller's same ATMS/WMS global monitor.
    /// The returned snapshots do not retain mutable Task or RecentTasks state.
    pub(in crate::native_activity_task_manager) fn query(&self, service: &crate::native_activity_task_manager::ActivityTaskManagerAuthority,
        max_num: i32, flags: i32, get_tasks_allowed: bool, user: i32, calling_uid: i32)
        -> Result<Vec<Arc<RecentTaskInfo>>, CallbackFailure> {
        let am = service.activity_manager_internal.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !am.is_user_running(user, FLAG_AND_UNLOCKED).map_err(status_to_callback_failure)? {
            native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM,
                "RecentTasks", &format!("user {user} is still locked. Cannot load recents"));
            return Ok(Vec::new());
        }
        self.load_user_recents_locked(user)?;
        let users = service.context().user_manager().map_err(status_to_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut included_users: BTreeSet<_> = users.profile_ids(user, false)
            .map_err(status_to_callback_failure)?.into_iter().collect();
        included_users.insert(user);
        let tasks = lock(&self.state.data).tasks_in_order.clone();
        let mut result = Vec::new();
        let mut visible_count = 0;
        for (index, task) in tasks.iter().enumerate() {
            let props = task.recent_task_properties()?;
            if !self.is_visible_recent_task(service, task, &props)? {
                continue;
            }
            visible_count += 1;
            if !self.visible_range().includes(task.as_ref(), index, visible_count,
                flags & RECENT_WITH_EXCLUDED != 0)? {
                continue;
            }
            if result.len() as i64 >= i64::from(max_num) || !included_users.contains(&props.user_id) {
                continue;
            }
            if let Some(component) = &props.real_activity {
                let package = component.package_name().encode_utf16().collect::<Vec<_>>();
                let pm = native_package_manager_internal_client::PackageManagerInternal::get()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if pm.is_package_suspended(Some(&package), props.user_id)? {
                    continue;
                }
            }
            let entry = task.recent_task_eligibility()?;
            if !get_tasks_allowed && props.activity_type != 2 && entry.effective_uid != calling_uid {
                continue;
            }
            if entry.auto_remove && task.top_non_finishing_activity_including_overlays()?.is_none() {
                continue;
            }
            if flags & RECENT_IGNORE_UNAVAILABLE != 0 && !entry.available {
                continue;
            }
            if !entry.user_setup_complete {
                continue;
            }
            result.push(task.recent_task_info(get_tasks_allowed)?);
        }
        Ok(result)
    }

    fn visible_range(&self) -> VisibleRange {
        let data = lock(&self.state.data);
        VisibleRange {
            minimum: data.min_num_visible_tasks,
            maximum: data.max_num_visible_tasks,
            session_duration_ms: data.active_tasks_session_duration_ms,
        }
    }

    pub(in crate::native_activity_task_manager) fn is_visible_recent_task(&self, service: &crate::native_activity_task_manager::ActivityTaskManagerAuthority,
        task: &RecentTaskEntry, props: &RecentTaskProperties) -> Result<bool, CallbackFailure> {
        match props.activity_type {
            2 | 3 | 5 => return Ok(false), // Home, Recents, Dream
            4 if task.base_intent_flags_for_recents()? & FLAG_ACTIVITY_EXCLUDE_FROM_RECENTS != 0 =>
                return Ok(false), // Excluded Assistant
            _ => {}
        }
        match props.windowing_mode {
            2 => return Ok(false), // Pinned
            6 if task.always_on_top_when_visible_for_recents()? => return Ok(false),
            _ => {}
        }
        let root = {
            let state = service.lock_state().map_err(CallbackFailure::new)?;
            match state.lock_task.root() {
                Some(handle) if handle.task_id == props.id
                    && state.tasks.current_handle(props.id) == Some(handle) =>
                    Some(state.root_window_container.clone()
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?),
                _ => None,
            }
        };
        if let Some(root) = root {
            // A retained recent Task may have been detached. Resolve the active
            // lock-task entry in the live hierarchy and compare the actual object.
            if root.attached_task_for_focus(props.id)?.as_ref()
                .is_some_and(|locked| std::ptr::eq(
                    Arc::as_ptr(locked).cast::<()>(), Arc::as_ptr(task).cast::<()>())) {
                return Ok(false);
            }
        }
        task.can_show_in_host_recents()
    }

    pub(in crate::native_activity_task_manager) fn add(&self, task: Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>)
        -> Result<(), CallbackFailure> {
        let fields = task.recent_task_properties()?;
        if fields.has_voice_session { return Ok(()); }
        let tasks = lock(&self.state.data).tasks_in_order.clone();
        if !fields.is_affiliated && tasks.first().map_or(false, |top| std::ptr::eq(Arc::as_ptr(top).cast::<()>(), Arc::as_ptr(&task).cast::<()>())) {
            return Ok(());
        }
        if fields.is_affiliated {
            return Err(failure("RecentTasks.add affiliation-chain placement is not paired"));
        }
        if fields.in_recents {
            if let Some(index) = tasks.iter().position(|entry| std::ptr::eq(Arc::as_ptr(entry).cast::<()>(), Arc::as_ptr(&task).cast::<()>())) {
                let mut data = lock(&self.state.data);
                if !data.freeze_task_list_reordering {
                    let entry = data.tasks_in_order.remove(index);
                    data.tasks_in_order.insert(0, entry);
                }
                drop(data);
                return self.notify_task_persister_locked(&task);
            }
            // This inconsistent membership needs the original wtf plus affiliation
            // repair; do not silently insert a second copy of this same Task.
            return Err(failure("RecentTasks.add inRecents task missing from mTasks; repair unpaired"));
        }
        drop(tasks);
        drop(fields);
        let removed_index = self.remove_for_add_task(&task)?;
        task.set_in_recents(true)?;
        {
            let mut data = lock(&self.state.data);
            let index = if data.freeze_task_list_reordering {
                removed_index.unwrap_or(0)
            } else { 0 };
            if index > data.tasks_in_order.len() {
                drop(data);
                return Err(native_throwable_sdk::index_out_of_bounds_failure());
            }
            data.tasks_in_order.insert(index, Arc::clone(&task));
        }
        // Original notifyTaskAdded callbacks are forward ordered and may reenter.
        // Retire only the extra Rust field borrow, retaining mGlobalLock from caller.
        let mut index = 0;
        loop {
            let callback = lock(&self.state.callbacks).get(index).cloned();
            let Some(callback) = callback else { break; };
            if let Some(callback) = callback.upgrade() { callback.on_recent_task_added(&task)?; }
            index += 1;
        }
        self.task_notification_controller.notify_task_list_updated()?;
        lock(&self.state.data).check_trimmable_tasks_on_idle = true;
        self.notify_task_persister_locked(&task)
    }

    fn remove_for_add_task(&self, task: &RecentTaskEntry)
        -> Result<Option<usize>, CallbackFailure> {
        // The new task ceases to be hidden even when the scan finds no eviction.
        let hidden = {
            let mut data = lock(&self.state.data);
            data.hidden_tasks.iter().position(|entry| std::ptr::eq(
                Arc::as_ptr(entry).cast::<()>(), Arc::as_ptr(task).cast::<()>()))
                .map(|index| data.hidden_tasks.remove(index))
        };
        drop(hidden);
        let Some(index) = self.find_remove_index_for_add_task(task)? else { return Ok(None); };
        let removed = {
            let mut data = lock(&self.state.data);
            if index >= data.tasks_in_order.len() {
                drop(data);
                return Err(native_throwable_sdk::index_out_of_bounds_failure());
            }
            data.tasks_in_order.remove(index)
        };
        if !std::ptr::eq(Arc::as_ptr(&removed).cast::<()>(), Arc::as_ptr(task).cast::<()>()) {
            if removed.has_children_for_recents()?
                && removed.recent_task_properties()?.activity_type != 2 {
                // The admitted Home replacement never enters this non-Home path.
                // Its original Task.toString log and later hidden-task removal are
                // not supplied by this startup slice; do not publish partial success.
                return Err(failure("RecentTasks non-Home hidden-task replacement is not paired"));
            }
            self.notify_task_removed(Arc::clone(&removed), false, false)?;
        }
        self.notify_task_persister_locked(&removed)?;
        Ok(Some(index))
    }

    fn find_remove_index_for_add_task(&self, task: &RecentTaskEntry)
        -> Result<Option<usize>, CallbackFailure> {
        const NEW_DOCUMENT: u32 = 0x0008_0000;
        const NEW_TASK: u32 = 0x1000_0000;
        const MULTIPLE_TASK: u32 = 0x0800_0000;
        let count = lock(&self.state.data).tasks_in_order.len();
        let intent = task.recent_task_properties()?.intent;
        let document = intent.as_ref().map_or(false, |intent|
            lock(intent).value.flags & NEW_DOCUMENT != 0);
        let mut max_recents = task.recent_task_properties()?.max_recents.wrapping_sub(1);
        for index in 0..count {
            let existing = {
                let data = lock(&self.state.data);
                data.tasks_in_order.get(index).cloned()
            };
            let existing = existing.ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            if !std::ptr::eq(Arc::as_ptr(task).cast::<()>(), Arc::as_ptr(&existing).cast::<()>()) {
                let fields = task.recent_task_properties()?;
                let other = existing.recent_task_properties()?;
                if !compatible_type_and_mode(&fields, &other) || fields.user_id != other.user_id {
                    continue;
                }
                let other_intent = other.intent;
                let same_affinity = fields.affinity.is_some() && fields.affinity == other.affinity;
                // Use the Intent owner's exact filter key, excluding flags/extras. Each
                // short storage borrow ends before reading the other Intent, including aliases.
                let same_intent = match (intent.as_ref(), other_intent.as_ref()) {
                    (Some(intent), Some(other_intent)) => {
                        let key = lock(intent).value.filter_key();
                        let other_key = lock(other_intent).value.filter_key();
                        key == other_key
                    }
                    _ => false,
                };
                // Original getFlags is unconditional after filterEquals for a compatible row.
                let flags = lock(intent.as_ref().ok_or_else(
                    native_throwable_sdk::null_pointer_failure)?).value.flags;
                let multi_tasks_allowed = flags & (NEW_TASK | NEW_DOCUMENT) != 0
                    && flags & MULTIPLE_TASK != 0;
                let other_document = other_intent.as_ref().map_or(false, |intent|
                    lock(intent).value.flags & NEW_DOCUMENT != 0);
                let both_documents = document && other_document;
                if !same_affinity && !same_intent && !both_documents { continue; }
                if both_documents {
                    let real_activity = task.recent_task_properties()?.real_activity;
                    let same_activity = if let Some(real_activity) = real_activity {
                        existing.recent_task_properties()?.real_activity.as_ref()
                            .map_or(false, |other| &real_activity == other)
                    } else { false };
                    if !same_activity { continue; }
                    if max_recents > 0 {
                        max_recents -= 1;
                        if !same_intent || multi_tasks_allowed { continue; }
                    }
                } else if document || other_document || multi_tasks_allowed {
                    continue;
                }
            }
            return Ok(Some(index));
        }
        Ok(None)
    }

    pub(in crate::native_activity_task_manager) fn remove(&self, task: Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>)
        -> Result<(), CallbackFailure> {
        let removed = {
            let mut data = lock(&self.state.data);
            data.tasks_in_order.iter().position(|entry| std::ptr::eq(Arc::as_ptr(entry).cast::<()>(), Arc::as_ptr(&task).cast::<()>()))
                .map(|index| data.tasks_in_order.remove(index))
        };
        drop(removed);
        // RecentTasks.remove always calls notifyTaskRemoved, even if mTasks.remove was false.
        self.notify_task_removed(task, false, false)
    }

    pub(in crate::native_activity_task_manager) fn task_for_id(&self, task_id: i32) -> Option<RecentTaskEntry> {
        lock(&self.state.data).tasks_in_order.iter().find(|task| task.launch_task_id() == task_id).cloned()
    }

    /// Original RecentTasks.removeAllVisibleTasks traverses the current user's profiles in reverse list order.
    pub(in crate::native_activity_task_manager) fn remove_all_visible_tasks(&self, service: &crate::native_activity_task_manager::ActivityTaskManagerAuthority,
        user: i32) -> Result<(), CallbackFailure> {
        let users = service.context().user_manager().map_err(status_to_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut profiles: BTreeSet<_> = users.profile_ids(user, false)
            .map_err(status_to_callback_failure)?.into_iter().collect();
        profiles.insert(user);
        let size = lock(&self.state.data).tasks_in_order.len();
        for index in (0..size).rev() {
            let task = lock(&self.state.data).tasks_in_order.get(index).cloned()
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            let props = task.recent_task_properties()?;
            if !profiles.contains(&props.user_id) || !self.is_visible_recent_task(service, &task, &props)? {
                continue;
            }
            let removed = lock(&self.state.data).tasks_in_order.remove(index);
            drop(removed);
            self.notify_task_removed(task, true, true)?;
        }
        Ok(())
    }

    fn notify_task_removed(&self, task: Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>,
        was_trimmed: bool, kill_process: bool) -> Result<(), CallbackFailure> {
        let mut index = 0;
        loop {
            let callback = lock(&self.state.callbacks).get(index).cloned();
            let Some(callback) = callback else { break; };
            if let Some(callback) = callback.upgrade() {
                callback.on_recent_task_removed(Arc::clone(&task), was_trimmed, kill_process)?;
            }
            index += 1;
        }
        self.task_notification_controller.notify_task_list_updated()
    }

    pub(in crate::native_activity_task_manager) fn on_activity_idle(&self, service: &crate::native_activity_task_manager::ActivityTaskManagerAuthority,
        activity: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>) -> Result<(), CallbackFailure> {
        if !lock(&self.state.data).hidden_tasks.is_empty()
            && activity.activity_type() == 2 && activity.is_resumed() {
            return Err(failure("RecentTasks removeUnreachableHiddenTasks actual hidden Task path is not paired"));
        }
        let trim = {
            let mut data = lock(&self.state.data);
            let trim = data.check_trimmable_tasks_on_idle;
            if trim { data.check_trimmable_tasks_on_idle = false; }
            trim
        };
        if trim { self.trim_inactive_recent_tasks(service)?; }
        Ok(())
    }

    fn trim_inactive_recent_tasks(&self, service: &crate::native_activity_task_manager::ActivityTaskManagerAuthority)
        -> Result<(), CallbackFailure> {
        if lock(&self.state.data).freeze_task_list_reordering { return Ok(()); }
        let mut count = lock(&self.state.data).tasks_in_order.len();
        while count as i64 > i64::from(lock(&self.state.data).global_max_num_tasks) {
            let task = {
                let mut data = lock(&self.state.data);
                let index = count - 1;
                if index >= data.tasks_in_order.len() {
                    return Err(native_throwable_sdk::index_out_of_bounds_failure());
                }
                data.tasks_in_order.remove(index)
            };
            self.notify_task_removed(task, true, false)?;
            count -= 1;
        }
        // Both queries are original owner calls. An empty/Home recent list does
        // not skip the current-profile array or each actual nullable UserInfo.
        let am = service.activity_manager_internal.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let profile_ids = am.get_current_profile_ids();
        lock(&self.state.data).tmp_quiet_profile_user_ids.clear();
        for user_id in profile_ids {
            let manager = service.context().user_manager()
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let user = manager.user_info(user_id)
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
            if user.as_ref().map_or(false, |user|
                user.userType == "android.os.usertype.profile.MANAGED" && user.flags & 0x80 != 0) {
                lock(&self.state.data).tmp_quiet_profile_user_ids.insert(user_id);
            }
        }
        let mut index = 0;
        let mut visible_count = 0;
        loop {
            let task = lock(&self.state.data).tasks_in_order.get(index).cloned();
            let Some(task) = task else { break; };
            if self.is_active_recent_task(&task)? {
                if !lock(&self.state.data).has_visible_recent_tasks {
                    index += 1;
                    continue;
                }
                let props = task.recent_task_properties()?;
                if !self.is_visible_recent_task(service, &task, &props)? {
                    index += 1;
                    continue;
                }
                visible_count += 1;
                if self.visible_range().includes(task.as_ref(), index, visible_count, false)?
                    || !Arc::clone(&task).is_trimmable_for_recents()? {
                    index += 1;
                    continue;
                }
            }
            let removed = {
                let mut data = lock(&self.state.data);
                data.tasks_in_order.iter().position(|entry| std::ptr::eq(
                    Arc::as_ptr(entry).cast::<()>(), Arc::as_ptr(&task).cast::<()>()))
                    .map(|position| data.tasks_in_order.remove(position))
            };
            drop(removed);
            self.notify_task_removed(Arc::clone(&task), true, false)?;
            self.notify_task_persister_locked(&task)?;
        }
        Ok(())
    }

    fn is_active_recent_task(&self, task: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>)
        -> Result<bool, CallbackFailure> {
        let fields = task.recent_task_properties()?;
        if lock(&self.state.data).tmp_quiet_profile_user_ids.contains(&fields.user_id) {
            return Ok(false);
        }
        if fields.affiliated_task_id != -1 && fields.affiliated_task_id != fields.id {
            let count = lock(&self.state.data).tasks_in_order.len();
            for index in 0..count {
                let candidate = lock(&self.state.data).tasks_in_order.get(index).cloned()
                    .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
                if candidate.launch_task_id() == fields.affiliated_task_id {
                    if !self.is_active_recent_task(&candidate)? { return Ok(false); }
                    break;
                }
            }
        }
        Ok(true)
    }

    pub(in crate::native_activity_task_manager) fn notify_task_persister_locked(&self, task: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>)
        -> Result<(), CallbackFailure> {
        if !has_persistable_root(task)? { return Ok(()); }
        self.sync_persistent_task_ids_locked()?;
        self.persister.wakeup(task, false)
    }

    pub(in crate::native_activity_task_manager) fn save_task_description_icon(&self, task_id: i32, user_id: i32, create_time: i64,
        bitmap: Arc<Bitmap>) -> Result<Vec<u16>, CallbackFailure> {
        let filename = format!("{task_id}{ACTIVITY_ICON_SUFFIX}{create_time}.png");
        let directory = user_images_dir(user_id)?;
        let file = directory.child(Some(&filename.encode_utf16().collect::<Vec<_>>()))
            .map_err(CallbackFailure::new)?;
        let path = file.as_utf16().to_vec();
        self.persister.save_image(directory, file, bitmap);
        Ok(path)
    }

    fn get_task_description_icon(&self, path: &[u16]) -> Result<Option<Arc<Bitmap>>, CallbackFailure> {
        self.persister.get_task_description_icon(path)
    }

    /// ATMS.notifyTaskPersisterLocked(null, true) flushes current IDs and obsolete-file cleanup.
    pub(in crate::native_activity_task_manager) fn flush_removed_task(&self) -> Result<(), CallbackFailure> {
        self.sync_persistent_task_ids_locked()?;
        self.persister.queue.add_item(Arc::new(EmptyTaskWriteQueueItem), true);
        self.persister.queue.yield_if_queue_too_deep();
        Ok(())
    }

    /// Preserve reservation sets for users whose persisted tasks have not been loaded.
    /// Caller holds the ATMS/WMS monitor; field collection completes before publishing IDs.
    fn sync_persistent_task_ids_locked(&self) -> Result<(), CallbackFailure> {
        let tasks = lock(&self.state.data).tasks_in_order.clone();
        let mut persisted = BTreeMap::<i32, BTreeSet<i32>>::new();
        for task in tasks.iter().rev() {
            let fields = task.recent_task_properties()?;
            if fields.is_persistable && has_persistable_root(task)? {
                persisted.entry(fields.user_id).or_default().insert(fields.id);
            }
        }
        {
            let mut data = lock(&self.state.data);
            let RecentTasksData { persisted_task_ids, users_with_recents_loaded, .. } = &mut *data;
            for (user, ids) in persisted_task_ids {
                if users_with_recents_loaded.contains(user) { ids.clear(); }
            }
        }
        for (user, ids) in persisted {
            if !lock(&self.state.data).persisted_task_ids.contains_key(&user) {
                use native_framework::native_log_wtf::{self as log, SYSTEM};
                log::wtf_message(SYSTEM, "RecentTasks", &format!(
                    "No task ids found for userId {user}. tasks={ids:?}"))
                    .map_err(log::LogPrintFailure::into_callback_failure)?;
            }
            lock(&self.state.data).persisted_task_ids.entry(user).or_default().extend(ids);
        }
        Ok(())
    }
    /// First USER_UNLOCK_MSG load, under ATMS mGlobalLock. The original TaskPersister reads
    /// DE task IDs before listing CE task XML. An absent CE directory is an empty list in
    /// `File.listFiles`; a present task XML must enter Task.restoreFromXml, never be ignored.
    pub(in crate::native_activity_task_manager) fn load_user_recents_locked(&self, user_id: i32)
        -> Result<(), CallbackFailure> {
        if lock(&self.state.data).users_with_recents_loaded.contains(&user_id) {
            return Ok(());
        }
        self.load_persisted_task_ids_locked(user_id);
        let tasks = lock(&self.state.data).tasks_in_order.clone();
        let mut existing = BTreeSet::new();
        let mut preadded = BTreeSet::new();
        for task in &tasks {
            let fields = task.recent_task_properties()?;
            existing.insert(fields.id);
            if fields.user_id == user_id && fields.is_persistable && has_persistable_root(task)? {
                preadded.insert(fields.id);
            }
        }
        native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM,
            "RecentTasks", &format!("Loading recents for user {user_id} into memory."));
        let mut restored = Vec::new();
        let scan = self.persister.restore_task_files(user_id, &existing, &preadded, &mut restored);
        // Keep an already attached prefix if a later read or owner callback failed.
        // The user's loaded marker remains clear, and a retry skips those exact IDs.
        restored.sort_by_key(|(last_time_moved, _)| std::cmp::Reverse(*last_time_moved));
        lock(&self.state.data).tasks_in_order.extend(restored.into_iter().map(|(_, task)| task));
        scan?;
        self.cleanup_loaded_user(user_id)?;
        lock(&self.state.data).users_with_recents_loaded.insert(user_id);
        if !preadded.is_empty() {
            self.sync_persistent_task_ids_locked()?;
        }
        Ok(())
    }

    /// RecentTasks.cleanupLocked revalidates the same tasks against Package, then
    /// sets membership and repairs ordering and links for affiliated groups.
    fn cleanup_loaded_user(&self, user_id: i32) -> Result<(), CallbackFailure> {
        const MATCH_DEBUG_TRIAGED_AND_STOCK: i64 = 0x1000_0400;
        const MATCH_UNINSTALLED_PACKAGES: i64 = 0x2000;
        const FLAG_INSTALLED: i32 = 1 << 23;
        let tasks = lock(&self.state.data).tasks_in_order.clone();
        if tasks.is_empty() {
            return Ok(());
        }
        let remote = native_framework::native_binder_death::is_remote_aidl_exception_status;
        let package = NativePackageClient::connect().map_err(status_to_callback_failure)?;
        let mut activity_results = BTreeMap::<ComponentName, Option<bool>>::new();
        let mut installed_results = BTreeMap::<String, bool>::new();
        for task in tasks.into_iter().rev() {
            let props = task.recent_task_properties()?;
            if props.user_id != user_id {
                continue;
            }
            if task.recent_task_eligibility()?.auto_remove
                && task.top_non_finishing_activity_including_overlays()?.is_none() {
                self.remove(task)?;
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                    "RecentTasks", &format!("Removing auto-remove without activity: {}", props.id));
                continue;
            }
            let Some(component) = props.real_activity else { continue; };
            let package = package.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let available = match activity_results.get(&component) {
                Some(value) => *value,
                None => {
                    let result = match package.activity_info(&component, MATCH_DEBUG_TRIAGED_AND_STOCK, user_id) {
                        Ok(info) => info.map(|info| info.enabled && info.applicationEnabled && info.applicationInstalled),
                        Err(error) if remote(&error) => continue,
                        Err(error) => return Err(status_to_callback_failure(error)),
                    };
                    activity_results.insert(component.clone(), result);
                    result
                }
            };
            if let Some(available) = available {
                task.set_available_for_recents(available)?;
                continue;
            }
            let name = component.package_name();
            let installed = match installed_results.get(name) {
                Some(installed) => *installed,
                None => {
                    let installed = match package.application_info_original(name, MATCH_UNINSTALLED_PACKAGES, user_id) {
                        Ok(info) => info.is_some_and(|info| info.flags & FLAG_INSTALLED != 0),
                        Err(error) if remote(&error) => continue,
                        Err(error) => return Err(status_to_callback_failure(error)),
                    };
                    installed_results.insert(name.to_owned(), installed);
                    installed
                }
            };
            if installed {
                task.set_available_for_recents(false)?;
            } else {
                self.remove(task)?;
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                    "RecentTasks", &format!("Removing no longer valid recent: {}", props.id));
            }
        }
        self.repair_affiliation_order()
    }

    fn repair_affiliation_order(&self) -> Result<(), CallbackFailure> {
        let tasks = lock(&self.state.data).tasks_in_order.clone();
        let mut pending = Vec::with_capacity(tasks.len());
        for task in tasks {
            pending.push((task.recent_task_properties()?, task));
        }
        let mut i = 0;
        let mut repaired = Vec::new();
        while i < pending.len() {
            let props = &pending[i].0;
            if props.id == props.affiliated_task_id
                && props.prev_affiliate_task_id == -1 && props.next_affiliate_task_id == -1 {
                pending[i].1.set_in_recents(true)?;
                i += 1;
                continue;
            }
            let affiliate = props.affiliated_task_id;
            let mut group = Vec::new();
            for index in (i..pending.len()).rev() {
                if pending[index].0.affiliated_task_id == affiliate {
                    group.push(pending.remove(index));
                }
            }
            group.sort_by_key(|(props, _)| std::cmp::Reverse(props.id));
            for (index, (props, task)) in group.iter().enumerate() {
                let previous = group.get(index + 1).map(|(_, task)| task.clone());
                let next = index.checked_sub(1).map(|next| group[next].1.clone());
                if props.prev_affiliate_task_id != previous.as_ref().map_or(-1, |task| task.launch_task_id())
                    || props.next_affiliate_task_id != next.as_ref().map_or(-1, |task| task.launch_task_id()) {
                    repaired.push(task.clone());
                }
                task.set_recent_task_affiliates(previous, next)?;
                task.set_in_recents(true)?;
            }
            let count = group.len();
            pending.splice(i..i, group);
            i += count;
        }
        let next = pending.into_iter().map(|(_, task)| task).collect();
        let previous = std::mem::replace(&mut lock(&self.state.data).tasks_in_order, next);
        drop(previous);
        for task in repaired {
            self.notify_task_persister_locked(&task)?;
        }
        Ok(())
    }

    pub(in crate::native_activity_task_manager) fn construct(
        system_dir: &Path,
        resources: &dyn ActivityTaskManagerResourcesSource,
        supervisor: Arc<ActivityTaskSupervisor>,
        global: Arc<ActivityTaskGlobal>,
        task_handler: &Handler,
        task_notification_controller: Arc<TaskChangeNotificationController>,
    ) -> Result<Self, String> {
        // RecentTasks first constructs its TaskPersister. Its legacy cleanup and listener
        // registration precede getMaxRecentTasksStatic and every config_* resource read.
        let state = Arc::new(RecentTasksState {
            data: Mutex::new(RecentTasksData {
                tasks_in_order: Vec::new(),
                hidden_tasks: Vec::new(),
                tmp_quiet_profile_user_ids: BTreeSet::new(),
                recents_component: None,
                users_with_recents_loaded: BTreeSet::new(),
                persisted_task_ids: BTreeMap::new(),
                global_max_num_tasks: 0,
                has_visible_recent_tasks: false,
                min_num_visible_tasks: 0,
                max_num_visible_tasks: 0,
                active_tasks_session_duration_ms: 0,
                freeze_task_list_reordering: false,
                check_trimmable_tasks_on_idle: false,
            }),
            recents_uid: Arc::new(AtomicI32::new(-1)),
            callbacks: Mutex::new(Vec::new()),
        });
        // Java creates the anonymous mListener field before constructor-body TaskPersister.
        let input_listener: Arc<dyn PointerEventListener> = Arc::new(RecentTasksPointerListener {
            state: Arc::clone(&state),
            global: Arc::clone(&global),
            supervisor: Arc::clone(&supervisor),
            handler: HandlerExecutor::new(task_handler),
        });
        let persister = TaskPersister::construct(
            system_dir,
            Arc::clone(&supervisor),
            global,
            Arc::clone(&state),
        );
        let global_max_num_tasks =
            if native_framework::native_activity_manager_framework_client::is_low_ram_device_static()? {
                36
            } else {
                48
            };
        let has_visible_recent_tasks = resources.has_visible_recent_tasks()?;
        let mode = if native_framework::native_activity_manager_framework_client::is_low_ram_device_static()? {
            RecentTasksResourceMode::LowRam
        } else if native_framework::native_system_properties::get_boolean("ro.recents.grid", false)
            .map_err(|error| error.to_string())?
        {
            RecentTasksResourceMode::Grid
        } else {
            RecentTasksResourceMode::Default
        };
        let (min_num_visible_tasks, max_num_visible_tasks) =
            resources.visible_recent_task_limits(mode)?;
        let hours = resources.active_task_duration_hours()?;
        let active_tasks_session_duration_ms = if hours > 0 {
            i64::from(hours).saturating_mul(3_600_000)
        } else {
            -1
        };
        {
            let mut data = lock(&state.data);
            data.global_max_num_tasks = global_max_num_tasks;
            data.has_visible_recent_tasks = has_visible_recent_tasks;
            data.min_num_visible_tasks = min_num_visible_tasks;
            data.max_num_visible_tasks = max_num_visible_tasks;
            data.active_tasks_session_duration_ms = active_tasks_session_duration_ms;
        }
        Ok(Self {
            state,
            input_listener,
            persister,
            supervisor,
            task_notification_controller,
            task_handler: task_handler.clone(),
            freeze_timeout: CallbackToken::new(),
        })
    }

    pub(in crate::native_activity_task_manager) fn state(&self) -> Arc<RecentTasksState> {
        Arc::clone(&self.state)
    }

    pub(in crate::native_activity_task_manager) fn input_listener(&self) -> Arc<dyn PointerEventListener> {
        Arc::clone(&self.input_listener)
    }

    /// ActivityTaskSupervisor.getNextTaskIdForUser asks this owner before Root for each
    /// candidate. The first lookup loads the user's persisted IDs through the same TaskPersister
    /// and caches the resulting set, including an empty or partially parsed file.
    pub(in crate::native_activity_task_manager) fn contains_task_id(&self, task_id: i32, user_id: i32) -> bool {
        self.load_persisted_task_ids_locked(user_id);
        lock(&self.state.data).persisted_task_ids.get(&user_id)
            .is_some_and(|ids| ids.contains(&task_id))
    }

    fn load_persisted_task_ids_locked(&self, user_id: i32) {
        if !lock(&self.state.data).persisted_task_ids.contains_key(&user_id) {
            let ids = self.persister.load_persisted_task_ids_for_user(user_id);
            lock(&self.state.data).persisted_task_ids.entry(user_id).or_insert(ids);
        }
    }
}

struct RecentTasksPointerListener {
    state: Arc<RecentTasksState>,
    global: Arc<ActivityTaskGlobal>,
    supervisor: Arc<ActivityTaskSupervisor>,
    handler: HandlerExecutor,
}

impl PointerEventListener for RecentTasksPointerListener {
    fn diagnostic_string(&self)->String{
        format!("com.android.server.wm.RecentTasks$1@{:x}",self as *const Self as usize as u32)
    }
    fn on_pointer_event(self: Arc<Self>, motion: &Arc<native_framework::native_motion_event::MotionEvent>) -> Result<(), CallbackFailure> {
        let event=unsafe{MotionEventView::from_borrowed(motion.borrowed_native_for_dispatch())};
        // Java reads mFreezeTaskListReordering before taking mGlobalLock; no callback runs
        // while the Rust data borrow is held.
        let frozen = lock(&self.state.data).freeze_task_list_reordering;
        if !frozen || event.action() != 0 || event.classification() == 4 {
            return Ok(());
        }
        let display_id = event.display_id();
        let x = event.x(0).ok_or_else(|| CallbackFailure::new(io::Error::new(
            io::ErrorKind::InvalidData, "RecentTasks ACTION_DOWN has no pointer X")))? as i32;
        let y = event.y(0).ok_or_else(|| CallbackFailure::new(io::Error::new(
            io::ErrorKind::InvalidData, "RecentTasks ACTION_DOWN has no pointer Y")))? as i32;
        let global = Arc::clone(&self.global);
        let supervisor = Arc::clone(&self.supervisor);
        // mH.post returning false on a stopped Looper is ignored by this original caller.
        // Capture only the primitive coordinates, never the borrowed MotionEvent view.
        let _ = self.handler.execute_fallible(move || {
            let _guard = global.enter_monitor();
            let root = supervisor.root_window_container().ok_or_else(||
                CallbackFailure::new(io::Error::new(io::ErrorKind::Other,
                    "RecentTasks pointer callback reached before Root attachment")))?;
            let Some(kind) = root.touchable_window_type_at_point(display_id, x, y)? else { return Ok(()); };
            if (1..=99).contains(&kind) {
                let service = supervisor.service_for_sleep()?;
                let selected = top_focused_leaf(root.as_ref())?;
                service.recent_tasks.reset_freeze_task_list_reordering(&service, selected)?;
            }
            Ok(())
        });
        Ok(())
    }
}

impl RecentTasksState {
    /// RecentTasks.getTask(id) scans the live mTasks list in order. Root.anyTaskForId calls
    /// this even after Supervisor.containsTaskId has returned false for persisted IDs.
    pub(in crate::native_activity_task_manager) fn has_live_task(&self, task_id: i32) -> bool {
        let tasks = lock(&self.data).tasks_in_order.clone();
        tasks.iter().any(|task| task.launch_task_id() == task_id)
    }

    pub(in crate::native_activity_task_manager) fn register_supervisor_callback(&self, supervisor: &Arc<ActivityTaskSupervisor>) {
        lock(&self.callbacks).push(Arc::downgrade(supervisor));
    }

    pub(in crate::native_activity_task_manager) fn unregister_supervisor_callback(&self, supervisor: &Arc<ActivityTaskSupervisor>) {
        let mut callbacks = lock(&self.callbacks);
        if let Some(index) = callbacks.iter().position(|entry| {
            entry
                .upgrade()
                .map_or(false, |existing| Arc::ptr_eq(&existing, supervisor))
        }) {
            callbacks.remove(index);
        }
    }

    pub(in crate::native_activity_task_manager) fn recents_uid(&self) -> Arc<AtomicI32> {
        Arc::clone(&self.recents_uid)
    }

    /// `RecentTasks.onSystemReadyLocked`: load the component first, then clear only Recents'
    /// own task list. The separate Task hierarchy and persisted IDs are unaffected.
    pub(in crate::native_activity_task_manager) fn on_system_ready(&self, component: Option<ComponentName>, uid: i32) {
        let mut data = lock(&self.data);
        if uid != -1 {
            data.recents_component = component;
            self.recents_uid.store(uid, Ordering::Relaxed);
        }
        data.tasks_in_order.clear();
    }

    pub(in crate::native_activity_task_manager) fn recents_component(&self) -> Option<ComponentName> {
        lock(&self.data).recents_component.clone()
    }
}

#[allow(dead_code)]
struct TaskPersister {
    queue: Arc<PersisterQueue>,
    listener: Arc<TaskPersisterListener>,
    supervisor: Arc<ActivityTaskSupervisor>,
}

impl TaskPersister {
    fn construct(
        system_dir: &Path,
        supervisor: Arc<ActivityTaskSupervisor>,
        global: Arc<ActivityTaskGlobal>,
        recents: Arc<RecentTasksState>,
    ) -> Self {
        let queue = supervisor.persister_queue();
        for name in [IMAGES_DIRNAME, TASKS_DIRNAME] {
            let legacy_dir = system_dir.join(name);
            if legacy_dir.exists()
                && (!delete_contents(&legacy_dir) || delete_java_file(&legacy_dir).is_err())
            {
                native_framework::native_log_output::info(
                    native_framework::native_log_output::SYSTEM,
                    TAG,
                    &format!(
                        "Failure deleting legacy {} directory: {}",
                        if name == IMAGES_DIRNAME {
                            "images"
                        } else {
                            "tasks"
                        },
                        legacy_dir.display()
                    ),
                );
            }
        }
        let task_ids_dir = system_dir
            .parent()
            .unwrap_or(Path::new("/data"))
            .join("system_de");
        let listener = Arc::new(TaskPersisterListener {
            global,
            recents,
            task_ids_dir,
            io_lock: Mutex::new(()),
            task_ids_in_file: Mutex::new(BTreeMap::new()),
        });
        let callback: Arc<dyn PersisterQueueListener> = listener.clone();
        queue.add_listener(callback);
        Self {
            queue: Arc::clone(queue),
            listener,
            supervisor,
        }
    }

    fn load_persisted_task_ids_for_user(&self, user_id: i32) -> BTreeSet<i32> {
        self.listener.load_persisted_task_ids_for_user(user_id)
    }

    fn wakeup(&self, task: &RecentTaskEntry, flush: bool) -> Result<(), CallbackFailure> {
        let properties = task.recent_task_properties()?;
        self.queue.with_monitor(|queue| {
            let queued = queue.contains_item::<TaskWriteQueueItem>(|item| Arc::ptr_eq(task, &item.task));
            if queued && !properties.in_recents {
                let prefix: Vec<u16> = properties.id.to_string().encode_utf16().collect();
                queue.remove_items::<ImageWriteQueueItem>(|item| item.path.name().starts_with(&prefix));
            }
            if properties.is_persistable && !queued {
                queue.add_item(Arc::new(TaskWriteQueueItem {
                    task: Arc::clone(task), monitor: self.listener.global.monitor.clone(),
                }), flush);
            }
        });
        self.queue.yield_if_queue_too_deep();
        Ok(())
    }

    fn save_image(&self, directory: FilePath, path: FilePath, bitmap: Arc<Bitmap>) {
        self.queue.with_monitor(|queue| {
            let replaced = queue.find_last_item(
                |item: &ImageWriteQueueItem| item.path.as_utf16() == path.as_utf16(),
                |item| std::mem::replace(&mut *lock(&item.bitmap), bitmap.clone()),
            );
            if replaced.is_none() {
                queue.add_item(Arc::new(ImageWriteQueueItem {
                    directory, path, bitmap: Mutex::new(bitmap),
                }), false);
            }
            drop(replaced);
        });
    }

    fn get_task_description_icon(&self, path: &[u16]) -> Result<Option<Arc<Bitmap>>, CallbackFailure> {
        if let Some(bitmap) = self.queue.find_last_item(
            |item: &ImageWriteQueueItem| item.path.as_utf16() == path,
            |item| lock(&item.bitmap).clone(),
        ) {
            return Ok(Some(bitmap));
        }
        Bitmap::decode_file(path, None)
    }

    fn restore_task_files(
        &self,
        user_id: i32,
        existing: &BTreeSet<i32>,
        preadded: &BTreeSet<i32>,
        restored: &mut Vec<(i64, RecentTaskEntry)>,
    ) -> Result<(), CallbackFailure> {
        let task_dir = user_tasks_dir(user_id)?;
        let entries = match fs::read_dir(&task_dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(CallbackFailure::new(error)),
        };
        let mut accepted = BTreeSet::new();
        for entry in entries {
            let entry = entry.map_err(CallbackFailure::new)?;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let Some(id) = name.strip_suffix(TASK_FILENAME_SUFFIX) else { continue; };
            let id = match native_integer::parse_int(Some(&id.encode_utf16().collect::<Vec<_>>())) {
                Ok(id) => id,
                Err(error) if native_throwable_sdk::has_catch_membership(
                    &error, native_throwable_sdk::CatchMembership::NumberFormat) => {
                    native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                        TAG, &format!("Unexpected task file name: {name}"));
                    continue;
                }
                Err(error) => return Err(error),
            };
            if preadded.contains(&id) {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                    TAG, &format!("Task #{id} has already been created so we don't restore again"));
                continue;
            }
            if id < 0 || id / 100_000 != user_id || existing.contains(&id) || accepted.contains(&id) {
                native_framework::native_log_wtf::wtf_message(native_framework::native_log_wtf::SYSTEM,
                    TAG, &format!("Unexpected task file for user {user_id}: {name}"))
                    .map_err(native_framework::native_log_wtf::LogPrintFailure::into_callback_failure)?;
                continue;
            }
            let path = entry.path();
            let path_text = path.to_str().ok_or_else(|| failure("Invalid Android task-file path"))?;
            let root = self.supervisor.root_window_container()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let result = crate::native_activity_task_manager::launch_params_persister::read_persister_xml(
                &path_text.encode_utf16().collect::<Vec<_>>(), |reader| {
                    loop {
                        let event = reader.next_event().map_err(|error|
                            match native_xml::into_uncaught(error) {
                                Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
                                Err(error) => CallbackFailure::new(error),
                            })?;
                        match event {
                            Event::Start(element) if element.name == "task" => {
                                if let Some(task) = root.restore_recent_task(reader, element, id, user_id)? {
                                    let last_time_moved = task.recent_task_properties()?.last_time_moved;
                                    task.set_in_recents(true)?;
                                    self.supervisor.set_next_task_id_for_user(id, user_id);
                                    accepted.insert(id);
                                    restored.push((last_time_moved, task));
                                }
                                return Ok(());
                            }
                            Event::Start(element) => {
                                native_framework::native_log_wtf::wtf_message(native_framework::native_log_wtf::SYSTEM,
                                    TAG, &format!("restoreTasksForUserLocked: Unknown name={}", element.name))
                                    .map_err(native_framework::native_log_wtf::LogPrintFailure::into_callback_failure)?;
                                return Ok(());
                            }
                            Event::End { .. } | Event::EndDocument => return Ok(()),
                            Event::Text(_) => {}
                        }
                    }
                });
            if let Err(error) = result {
                use native_throwable_sdk::CatchMembership::{IndexOutOfBounds, NumberFormat, XmlPullParser};
                if !matches!(native_throwable_sdk::catch_membership(&error),
                    Some(IndexOutOfBounds | NumberFormat | XmlPullParser)) {
                    return Err(error);
                }
                native_framework::native_log_wtf::wtf_message(native_framework::native_log_wtf::SYSTEM,
                    TAG, &format!("Unable to parse {}: {error}", path.display()))
                    .map_err(native_framework::native_log_wtf::LogPrintFailure::into_callback_failure)?;
                let _ = delete_java_file(&path);
            }
        }
        Ok(())
    }
}

fn user_tasks_dir(user_id: i32) -> Result<PathBuf, CallbackFailure> {
    Ok(native_framework::native_environment_root::data_platform_path()
        .map_err(CallbackFailure::new)?.join("system_ce").join(user_id.to_string())
        .join(TASKS_DIRNAME))
}

fn user_images_dir(user_id: i32) -> Result<FilePath, CallbackFailure> {
    let data = native_framework::native_environment_root::data_path().map_err(CallbackFailure::new)?;
    let data = FilePath::new(Some(data)).map_err(CallbackFailure::new)?;
    let relative: Vec<u16> = format!("system_ce/{user_id}/{IMAGES_DIRNAME}").encode_utf16().collect();
    data.child(Some(&relative)).map_err(CallbackFailure::new)
}

impl crate::native_activity_task_manager::ActivityTaskManagerAuthority {
    /// Original IActivityTaskManager.getTaskDescriptionIcon. Resolve the caller's user
    /// before checking the exact pathname. Reading the queued or saved image does not take WM's lock.
    pub(in crate::native_activity_task_manager) fn get_task_description_icon(&self, path: Option<&[u16]>, user_id: i32)
        -> Result<Option<Arc<Bitmap>>, CallbackFailure> {
        let pid = native_framework::native_binder_process::calling_pid();
        let uid = native_framework::native_binder_process::calling_uid();
        let am = lock(&self.activity_manager_internal).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let user_id = am.handle_incoming_user_non_full(pid, uid as i32, user_id,
            Some("getTaskDescriptionIcon"))?;
        let path = path.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let passed = FilePath::new(Some(path)).map_err(CallbackFailure::new)?;
        let legit = user_images_dir(user_id)?.child(Some(passed.name())).map_err(CallbackFailure::new)?;
        let suffix: Vec<u16> = ACTIVITY_ICON_SUFFIX.encode_utf16().collect();
        if legit.as_utf16() != path || !path.windows(suffix.len()).any(|part| part == suffix) {
            let mut message: Vec<u16> = "Bad file path: ".encode_utf16().collect();
            message.extend_from_slice(path);
            message.extend(format!(" passed for userId {user_id}").encode_utf16());
            return Err(native_throwable_sdk::illegal_argument_message(Some(&message)));
        }
        self.recent_tasks.get_task_description_icon(path)
    }
}

struct ImageWriteQueueItem {
    directory: FilePath,
    path: FilePath,
    // The original write item keeps the actual latest bitmap until it dequeues or is removed.
    bitmap: Mutex<Arc<Bitmap>>,
}

impl WriteQueueItem for ImageWriteQueueItem {
    fn process(&self) -> Result<(), CallbackFailure> {
        let directory = PathBuf::from(String::from_utf16_lossy(self.directory.as_utf16()));
        if !directory.is_dir() {
            if let Err(error) = fs::create_dir_all(directory) {
                self.log_error("Error while creating images directory", &error);
                return Ok(());
            }
        }
        let stream = match native_core_oj::native_file_output_stream::FileOutputStream::open(
            self.path.as_utf16(), false) {
            Ok(stream) => stream,
            Err(error) => {
                self.log_error("saveImage: unable to save", &error);
                return Ok(());
            }
        };
        let bitmap = lock(&self.bitmap).clone();
        let result = bitmap.compress_to_file(1, 100, &stream); // Bitmap.CompressFormat.PNG
        let _ = stream.close(); // IoUtils.closeQuietly(FileOutputStream)
        match result {
            Ok(_) => Ok(()),
            Err(error) if native_throwable_sdk::has_catch_membership(&error,
                native_throwable_sdk::CatchMembership::Exception) => {
                self.log_error("saveImage: unable to save", &error);
                Ok(())
            }
            Err(error) => Err(error),
        }
    }
}

impl ImageWriteQueueItem {
    fn log_error(&self, message: &str, error: &dyn std::fmt::Display) {
        native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, TAG,
            &format!("{message} {}: {error}", String::from_utf16_lossy(self.path.as_utf16())));
    }
}

struct TaskWriteQueueItem {
    // This is the original same Task hold until process completes. The monitor
    // lease has no back-reference to the service or its PersisterQueue.
    task: RecentTaskEntry,
    monitor: crate::native_activity_task_manager::WindowManagerGlobalLock,
}

struct EmptyTaskWriteQueueItem;
impl WriteQueueItem for EmptyTaskWriteQueueItem {
    fn process(&self) -> Result<(), CallbackFailure> { Ok(()) }
}

impl WriteQueueItem for TaskWriteQueueItem {
    fn process(&self) -> Result<(), CallbackFailure> {
        let snapshot = self.monitor.with_lock(|| self.task.serialize_task_for_persister());
        let (id, user_id, bytes) = match snapshot {
            Ok(Some(snapshot)) => snapshot,
            Ok(None) => return Ok(()),
            Err(error) if native_throwable_sdk::is_exception(&error) => return Ok(()),
            Err(error) => return Err(error),
        };

        // The snapshot and its real task/user IDs were read under the WM monitor.
        // All filesystem work remains on LazyTaskWriterThread after releasing it.
        let directory = user_tasks_dir(user_id)?;
        let path = directory.join(format!("{id}{TASK_FILENAME_SUFFIX}"));
        let result = (|| -> io::Result<()> {
            if !directory.is_dir() {
                fs::create_dir_all(&directory)?;
            }
            let mut file = native_framework::native_atomic_file::AtomicFile::from_native_path(&path)?;
            let mut output = file.start_write(0)?;
            let result = output.write_all(&bytes).and_then(|()| file.finish_write(Some(&output)));
            if result.is_err() {
                file.fail_write(Some(&output))?;
            }
            result
        })();
        if let Err(error) = result {
            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM,
                TAG, &format!("Unable to persist {}: {error}", path.display()));
        }
        Ok(())
    }
}

/// FileUtils.deleteContents: recursively visit children; a failed listFiles is treated as an
/// empty listing, and each failed delete is logged while later children are still attempted.
fn delete_contents(dir: &Path) -> bool {
    let Ok(entries) = fs::read_dir(dir) else { return true; };
    let mut success = true;
    for entry in entries {
        let Ok(entry) = entry else { success = false; continue; };
        let path = entry.path();
        let is_dir = path
            .metadata()
            .map(|metadata| metadata.is_dir())
            .unwrap_or(false);
        if is_dir {
            success &= delete_contents(&path);
        }
        let deleted = delete_java_file(&path);
        if deleted.is_err() {
            native_framework::native_log_output::warning(
                native_framework::native_log_output::SYSTEM,
                "FileUtils",
                &format!("Failed to delete {}", path.display()),
            );
            success = false;
        }
    }
    success
}

fn delete_java_file(path: &Path) -> io::Result<()> {
    if path.is_symlink() {
        fs::remove_file(path)
    } else if path.is_dir() {
        fs::remove_dir(path)
    } else {
        fs::remove_file(path)
    }
}

struct TaskPersisterListener {
    global: Arc<ActivityTaskGlobal>,
    recents: Arc<RecentTasksState>,
    task_ids_dir: PathBuf,
    io_lock: Mutex<()>,
    task_ids_in_file: Mutex<BTreeMap<i32, BTreeSet<i32>>>,
}

impl TaskPersisterListener {
    fn load_persisted_task_ids_for_user(&self, user_id: i32) -> BTreeSet<i32> {
        if let Some(cached) = lock(&self.task_ids_in_file).get(&user_id).cloned() {
            return cached;
        }
        let dir = self.task_ids_dir.join(user_id.to_string());
        if !dir.exists() {
            if let Err(error) = fs::create_dir_all(&dir) {
                native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, TAG,
                    &format!("Error while creating user directory: {}: {error}", dir.display()));
            }
        }
        let path = dir.join(PERSISTED_TASK_IDS_FILENAME);
        let mut ids = BTreeSet::new();
        {
            let _io = lock(&self.io_lock);
            match File::open(&path) {
                Ok(file) => {
                    'lines: for line in BufReader::new(file).lines() {
                        let line = match line {
                            Ok(line) => line,
                            Err(error) => {
                                native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, TAG,
                                    &format!("Error while reading taskIds file for user {user_id}: {error}"));
                                break;
                            }
                        };
                        // Java String.split("\\s+") retains a leading empty token, so a
                        // malformed line keeps prior IDs and stops this file's read.
                        let leading_space = line.as_bytes().first()
                            .map_or(false, u8::is_ascii_whitespace);
                        let tokens = line.split_ascii_whitespace();
                        if line.is_empty() || leading_space {
                            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, TAG,
                                &format!("Error while reading taskIds file for user {user_id}: empty task ID"));
                            break;
                        }
                        for token in tokens {
                            match token.parse::<i32>() {
                                Ok(id) => { ids.insert(id); }
                                Err(error) => {
                                    native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, TAG,
                                        &format!("Error while reading taskIds file for user {user_id}: {error}"));
                                    break 'lines;
                                }
                            }
                        }
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => {
                    native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, TAG,
                        &format!("Error while reading taskIds file for user {user_id}: {error}"));
                }
            }
        }
        lock(&self.task_ids_in_file).insert(user_id, ids.clone());
        ids
    }

    fn run(&self, queue_empty: bool) -> Result<(), CallbackFailure> {
        let global = &self.global;
        let recents = &self.recents;
        if queue_empty {
            let _monitor = global.monitor.enter();
            let (tasks, users) = {
                let data = lock(&recents.data);
                (
                    data.tasks_in_order.clone(),
                    data.users_with_recents_loaded
                        .iter()
                        .copied()
                        .collect::<Vec<_>>(),
                )
            };
            let mut ids = Vec::new();
            let mut seen = BTreeSet::new();
            for task in tasks {
                let fields = task.recent_task_properties()?;
                if (fields.is_persistable || fields.in_recents)
                    && has_persistable_root(&task)?
                    && seen.insert(fields.id) {
                    ids.push(fields.id);
                }
            }
            let wm = global
                .lock()
                .map_err(failure)?
                .window_manager_task_snapshot_cleanup
                .clone()
                .ok_or_else(|| failure("WindowManagerService is null in TaskPersister"))?;
            wm.remove_obsolete_task_files(&ids, &users)?;
            drop(_monitor);
            // TaskPersister.removeObsoleteFiles obtains users a second time after WMS has
            // returned; it must observe any change made during that callback.
            let users_after_wms = {
                let _monitor = global.monitor.enter();
                lock(&recents.data)
                    .users_with_recents_loaded
                    .iter()
                    .copied()
                    .collect::<Vec<_>>()
            };
            self.remove_obsolete_files(&ids, &users_after_wms);
        }
        self.write_task_ids_files(global, recents);
        Ok(())
    }

    fn remove_obsolete_files(&self, ids: &[i32], users: &[i32]) {
        for user in users {
            let system_ce = self
                .task_ids_dir
                .parent()
                .unwrap_or(Path::new("/data"))
                .join("system_ce")
                .join(user.to_string());
            for name in [IMAGES_DIRNAME, TASKS_DIRNAME] {
                let dir = system_ce.join(name);
                let entries = match fs::read_dir(&dir) {
                    Ok(entries) => entries,
                    // The writer creates both directories on demand. Until
                    // then this user has no files for the cleanup to remove.
                    Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                    Err(error) => {
                        native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, TAG,
                            &format!("Cannot list recents directory {}: {error}", dir.display()));
                        continue;
                    }
                };
                for entry in entries.flatten() {
                    let path = entry.path();
                    let filename = entry.file_name();
                    let filename = filename.to_string_lossy();
                    let Some(index) = filename.find('_').filter(|index| *index > 0) else { continue; };
                    match filename[..index].parse::<i32>() {
                        Ok(task_id) if ids.contains(&task_id) => {}
                        Ok(_) => {
                            let _ = delete_java_file(&path);
                        }
                        Err(_) => {
                            native_framework::native_log_wtf::wtf(
                                native_framework::native_log_wtf::SYSTEM,
                                TAG,
                                &format!("removeObsoleteFiles: Can't parse file={filename}"),
                                None,
                            );
                            let _ = delete_java_file(&path);
                        }
                    }
                }
            }
        }
    }

    fn write_task_ids_files(&self, global: &ActivityTaskGlobal, recents: &RecentTasksState) {
        let changed = {
            let _monitor = global.monitor.enter();
            let data = lock(&recents.data);
            let mut cached = lock(&self.task_ids_in_file);
            let mut changed = Vec::new();
            for user in &data.users_with_recents_loaded {
                let ids = data
                    .persisted_task_ids
                    .get(user)
                    .cloned()
                    .unwrap_or_default();
                if cached.get(user) != Some(&ids) {
                    cached.insert(*user, ids.clone());
                    changed.push((*user, ids));
                }
            }
            changed
        };
        for (user, ids) in changed {
            if user < 0 {
                continue;
            }
            let dir = self.task_ids_dir.join(user.to_string());
            if !dir.exists() && fs::create_dir_all(&dir).is_err() {
                native_framework::native_log_output::error(
                    native_framework::native_log_output::SYSTEM,
                    TAG,
                    &format!("Error while creating user directory: {}", dir.display()),
                );
            }
            let _io = lock(&self.io_lock);
            let path = dir.join(PERSISTED_TASK_IDS_FILENAME);
            let result = File::create(&path).and_then(|mut file| {
                for id in ids {
                    writeln!(file, "{id}")?;
                }
                Ok(())
            });
            if let Err(error) = result {
                native_framework::native_log_output::error(
                    native_framework::native_log_output::SYSTEM,
                    TAG,
                    &format!("Error while writing taskIds file for user {user}: {error}"),
                );
            }
        }
    }
}

impl PersisterQueueListener for TaskPersisterListener {
    fn on_pre_process_item(&self, queue_empty: bool) -> Result<(), UncaughtFailure> {
        self.run(queue_empty).map_err(uncaught_failure)
    }
}

fn failure(error: impl std::fmt::Display) -> CallbackFailure {
    CallbackFailure::new(io::Error::new(io::ErrorKind::Other, error.to_string()))
}

fn uncaught_failure(error: CallbackFailure) -> UncaughtFailure {
    if let Some(original) = error.uncaught() { return original; }
    // Reuse the same owned completion carrier as SnapshotPersistQueue's Thread boundary.
    // An opaque Native failure keeps its payload and reports UnsupportedReadout, not a
    // fabricated Throwable or stack; the carrier supplies the required printer lease.
    error.into_future_completion().clone_failure()
}

#[cfg(target_os="android")]
impl RecentTasksState {
    pub(in crate::native_activity_task_manager) fn is_recents_component_home_activity(&self,service:&crate::native_activity_task_manager::ActivityTaskManagerAuthority,user:i32)
        ->Result<bool,native_framework::native_handler_runtime::CallbackFailure>{
        let package=service.package_manager_internal_locked().ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        let home=package.get_default_home_activity(user)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        if let Some(home)=home {
            if let Some(recents)=self.recents_component(){return Ok(home.package_name()==recents.package_name());}
        }
        Ok(false)
    }
}
