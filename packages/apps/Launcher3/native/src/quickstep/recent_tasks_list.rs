// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original RecentTasksList caches and the real Shell listener/query paths.
use super::system_ui_proxy::SystemUiProxy;
use crate::util::looper_executor::{LooperExecutor,Runnable};
use native_application_client::InwardApplicationContext;
use native_binder_constructor_sdk::{BinderImplementation, TransactionMetadata};
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use native_shell_recent_tasks_wire as wire;
use native_task_organizer_sdk::TaskInfo;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, Weak, atomic::{AtomicBool, AtomicI32, Ordering}};
type Result<T>=std::result::Result<T,CallbackFailure>;
// The actual typed Shell reply stays intact until Launcher builds the task
// cards. Each callback receives an independent list of the retained snapshots.
pub type Tasks = Vec<LoadedGroup>;
pub type TaskCallback = Arc<dyn Fn(Tasks) -> Result<()> + Send + Sync>;
pub type TaskFilter = Arc<dyn Fn(&wire::GroupedRecentTaskInfo) -> bool + Send + Sync>;

#[derive(Clone)]
pub struct LoadedGroup {
    info: wire::GroupedRecentTaskInfo,
    locked_users: Arc<BTreeMap<i32, bool>>,
}
impl std::ops::Deref for LoadedGroup {
    type Target = wire::GroupedRecentTaskInfo;
    fn deref(&self) -> &Self::Target { &self.info }
}
impl LoadedGroup {
    pub fn task_user_locked(&self, user: i32) -> Result<bool> {
        self.locked_users.get(&user).copied()
            .ok_or_else(|| crate::boundary("RecentTasksList omitted a loaded task's keyguard state"))
    }
}

pub struct TaskLoadResult {
    tasks: Tasks,
    request_id: i32,
    keys_only: bool,
}

impl TaskLoadResult {
    fn invalid() -> Arc<Self> {
        Arc::new(Self { tasks: Vec::new(), request_id: -1, keys_only: false })
    }

    fn valid_for(&self, id: i32, keys_only: bool) -> bool {
        self.request_id == id && (!self.keys_only || keys_only)
    }

    fn copy_matching(&self, filter: &TaskFilter) -> Tasks {
        self.tasks.iter().filter(|task| filter(task)).cloned().collect()
    }
}
pub struct ClassStatics{initialization:Monitor,invalid:Mutex<Option<Arc<TaskLoadResult>>>}
impl ClassStatics{
    pub fn new()->Self{Self{initialization:Monitor::new(),invalid:Mutex::new(None)}}
    fn invalid(&self)->Result<Arc<TaskLoadResult>>{let _init=self.initialization.enter();
        if let Some(value)=self.invalid.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone(){return Ok(value);}
        let value=TaskLoadResult::invalid();let old=self.invalid.lock().unwrap_or_else(std::sync::PoisonError::into_inner).replace(value.clone());drop(old);Ok(value)
    }
}
pub struct RecentTasksList{
    context:InwardApplicationContext,keyguard:Option<native_context_sdk::KeyguardManager>,main:LooperExecutor,
    proxy:Weak<SystemUiProxy>,monitor:Monitor,change_id:AtomicI32,loading:AtomicBool,
    results_bg:Mutex<Arc<TaskLoadResult>>,results_ui:Mutex<Arc<TaskLoadResult>>,
    running_tasks: Mutex<Option<Vec<Option<TaskInfo>>>>,
    running_listener: Mutex<Option<Arc<dyn RunningTasksListener>>>,
}

pub trait RunningTasksListener: Send + Sync {
    fn on_running_tasks_changed(&self) -> Result<()>;
}

/// The actual IRecentTasksListener.Stub with the original enclosing list.
/// Only the escaping Binder owns an outward Application hold.
pub(super) struct RecentListener {
    owner: Arc<RecentTasksList>,
    peer: Mutex<Option<binder::WpIBinder>>,
}

struct RecentListenerBinder(Arc<RecentListener>);

impl RecentTasksList{
    pub(super) fn initialize_class()->Result<()>{drop(crate::image::class_fields()?.recent_tasks_list_fields.invalid()?);Ok(())}
    pub(crate) fn new(context:&InwardApplicationContext,main:LooperExecutor,keyguard:Option<native_context_sdk::KeyguardManager>,proxy:&Arc<SystemUiProxy>)->Result<Arc<Self>>{
        // Both field initializers are exactly the same original static object.
        let invalid=crate::image::class_fields()?.recent_tasks_list_fields.invalid()?;
        let this=Arc::new(Self{context:context.clone(),keyguard,main,proxy:Arc::downgrade(proxy),monitor:Monitor::new(),
            change_id:AtomicI32::new(1),loading:AtomicBool::new(false),results_bg:Mutex::new(invalid.clone()),results_ui:Mutex::new(invalid),
            running_tasks:Mutex::new(None),running_listener:Mutex::new(None)});
        let listener = Arc::new(RecentListener { owner: this.clone(), peer: Mutex::new(None) });
        proxy.register_recent_tasks_listener(Some(&listener))?;
        // A getRunningTasks failure keeps the already-assigned listener.
        let running=proxy.running_tasks(i32::MAX)?;this.init_running_tasks(running);Ok(this)
    }

    fn init_running_tasks(&self, mut tasks: Vec<Option<TaskInfo>>) {
        tasks.reverse();
        let old = self.running_tasks.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .replace(tasks);
        drop(old);
    }
    pub fn is_loading_tasks_in_background(&self)->bool{self.loading.load(Ordering::Relaxed)}
    pub fn is_task_list_valid(&self,id:i32)->bool{let _sync=self.monitor.enter();self.change_id.load(Ordering::Relaxed)==id}
    pub fn on_recent_tasks_changed(self:&Arc<Self>)->Result<()>{let _sync=self.monitor.enter();
        let invalid=crate::image::class_fields()?.recent_tasks_list_fields.invalid()?;
        let executor=crate::image::class_fields()?.executors(&self.context)?.ui_helper.clone();
        let source=self.context.rooted()?.shared_application_reference();let this=self.clone();let queued_invalid=invalid.clone();
        executor.execute(Runnable::new(move||{let old=std::mem::replace(&mut*this.results_bg.lock().unwrap_or_else(std::sync::PoisonError::into_inner),queued_invalid.clone());drop(old);Ok(())}),&source)?;
        let old=std::mem::replace(&mut*self.results_ui.lock().unwrap_or_else(std::sync::PoisonError::into_inner),invalid);drop(old);
        self.change_id.fetch_add(1,Ordering::Relaxed);Ok(())
    }
    /// Supplies the request ID before a MAIN callback can consume the result.
    /// The cached UI path always posts, even for a request already on MAIN.
    pub fn get_tasks(self: &Arc<Self>, keys_only: bool, callback: Option<TaskCallback>,
        filter: TaskFilter) -> Result<i32> {
        let _monitor = self.monitor.enter();
        let request = self.change_id.load(Ordering::Relaxed);
        let cached = self.results_ui.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if cached.valid_for(request, keys_only) {
            if let Some(callback) = callback {
                let tasks = cached.copy_matching(&filter);
                let source = self.context.rooted()?.shared_application_reference();
                self.main.post(Runnable::new(move || callback(tasks.clone())), &source)?;
            }
            return Ok(request);
        }

        let source = self.context.rooted()?.shared_application_reference();
        let executor = crate::image::class_fields()?.executors(&self.context)?.ui_helper.clone();
        let owner = self.clone();
        self.loading.store(true, Ordering::Relaxed);
        let dispatched = executor.execute(Runnable::new(move || {
            owner.load_requested(request, keys_only, callback.clone(), filter.clone())
        }), &source);
        if let Err(error) = dispatched {
            self.loading.store(false, Ordering::Relaxed);
            return Err(error);
        }
        Ok(request)
    }

    fn load_requested(self: &Arc<Self>, request: i32, keys_only: bool,
        callback: Option<TaskCallback>, filter: TaskFilter) -> Result<()> {
        let cached = self.results_bg.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let result = if cached.valid_for(request, keys_only) {
            cached
        } else {
            let result = Arc::new(self.load_tasks(i32::MAX, request, keys_only)?);
            let retired = std::mem::replace(
                &mut *self.results_bg.lock().unwrap_or_else(std::sync::PoisonError::into_inner),
                result.clone());
            drop(retired);
            result
        };

        let source = self.context.rooted()?.shared_application_reference();
        let owner = self.clone();
        self.main.execute(Runnable::new(move || {
            owner.loading.store(false, Ordering::Relaxed);
            let old = std::mem::replace(
                &mut *owner.results_ui.lock().unwrap_or_else(std::sync::PoisonError::into_inner),
                result.clone());
            drop(old);
            if let Some(callback) = &callback {
                callback(result.copy_matching(&filter))?;
            }
            Ok(())
        }), &source)
    }

    /// Independent limited query used by thumbnail-key preloading. It bypasses
    /// both caches and delivers keys that still belong to the current task list.
    pub fn get_task_keys(self: &Arc<Self>, maximum: i32, callback: TaskCallback) -> Result<()> {
        let request = self.change_id.load(Ordering::Relaxed);
        let source = self.context.rooted()?.shared_application_reference();
        let executor = crate::image::class_fields()?.executors(&self.context)?.ui_helper.clone();
        let owner = self.clone();
        executor.execute(Runnable::new(move || {
            let result = owner.load_tasks(maximum, request, true);
            if !owner.is_task_list_valid(request) { return Ok(()); }
            let result = result?;
            let source = owner.context.rooted()?.shared_application_reference();
            let callback = callback.clone();
            let published = owner.clone();
            owner.main.execute(Runnable::new(move || {
                if published.is_task_list_valid(request) {
                    callback(result.tasks.clone())?;
                }
                Ok(())
            }), &source)
        }), &source)
    }

    fn load_tasks(&self, maximum: i32, request_id: i32, keys_only: bool) -> Result<TaskLoadResult> {
        let proxy = self.proxy.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let user = native_process_user_handle_sdk::my_user_handle()?.identifier()?;
        let raw = proxy.get_recent_tasks(maximum, user)?;
        let mut tasks = Vec::with_capacity(raw.len());
        let mut locked_users = BTreeMap::new();
        for entry in raw.into_iter().rev() {
            // Original RecentTasksList dereferences every raw GroupedRecentTaskInfo
            // and its first task. A nullable second task remains a single card.
            let group = entry.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let first = group.tasks.as_ref().and_then(|tasks| tasks.first()).and_then(Option::as_ref);
            if first.is_none() {
                return Err(native_throwable_sdk::null_pointer_failure());
            }
            for task in group.tasks.as_ref().into_iter().flatten().flatten() {
                let user = task.task_info().user_id();
                if let std::collections::btree_map::Entry::Vacant(entry) = locked_users.entry(user) {
                    let locked = if keys_only { false } else {
                        self.keyguard.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                            .is_device_locked(user)?
                    };
                    entry.insert(locked);
                }
            }
            tasks.push(group);
        }
        let locked_users = Arc::new(locked_users);
        let tasks = tasks.into_iter().map(|info| LoadedGroup { info, locked_users: locked_users.clone() }).collect();
        Ok(TaskLoadResult { tasks, request_id, keys_only })
    }

    pub fn register_running_tasks_listener(&self, value: Option<Arc<dyn RunningTasksListener>>) {
        let old = std::mem::replace(&mut *self.running_listener.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), value);
        drop(old);
    }
    pub fn unregister_running_tasks_listener(&self){self.register_running_tasks_listener(None)}

    fn on_running_task_changed(&self, task: Option<TaskInfo>, appeared: bool) -> Result<()> {
        let mut running = self.running_tasks.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let entries = running.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut position = None;
        for (index, entry) in entries.iter().enumerate() {
            let task = task.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let entry = entry.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if task.task_id() == entry.task_id() {
                position = Some(index);
                break;
            }
        }
        let retired = match (appeared, position) {
            (true, None) => {
                entries.push(task);
                None
            }
            (false, Some(index)) => entries.remove(index),
            _ => return Ok(()),
        };
        drop(running);
        drop(retired);
        let listener = self.running_listener.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        if let Some(listener) = listener { listener.on_running_tasks_changed()?; }
        Ok(())
    }
}
impl RecentListener{
    pub(super) fn as_binder(self: &Arc<Self>) -> Result<binder::SpIBinder> {
        let mut cached = self.peer.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(peer) = cached.as_ref().and_then(binder::WpIBinder::promote) {
            return Ok(peer);
        }
        const METHODS: &[TransactionMetadata] = &[
            TransactionMetadata { code: wire::ON_RECENT_TASKS_CHANGED,
                method_name: "onRecentTasksChanged",
                trace_name: "AIDL::java::IRecentTasksListener::onRecentTasksChanged::server" },
            TransactionMetadata { code: wire::ON_RUNNING_TASK_APPEARED,
                method_name: "onRunningTaskAppeared",
                trace_name: "AIDL::java::IRecentTasksListener::onRunningTaskAppeared::server" },
            TransactionMetadata { code: wire::ON_RUNNING_TASK_VANISHED,
                method_name: "onRunningTaskVanished",
                trace_name: "AIDL::java::IRecentTasksListener::onRunningTaskVanished::server" },
        ];
        let source = self.owner.context.rooted()?.shared_application_reference();
        let mut peer = native_binder_constructor_sdk::new_attached_rooted(
            RecentListenerBinder(self.clone()), binder::BinderFeatures::default(), source.as_reference(),
            wire::LISTENER_DESCRIPTOR, "com.android.quickstep.RecentTasksList$1", METHODS)?;
        *cached = Some(peer.downgrade());
        Ok(peer)
    }

    pub(super) fn on_recent_tasks_changed(&self)->Result<()>{let source=self.owner.context.rooted()?.shared_application_reference();let owner=self.owner.clone();
        self.owner.main.execute(Runnable::new(move||owner.on_recent_tasks_changed()),&source)
    }
    fn on_running_task_changed(&self, info: Option<TaskInfo>, appeared: bool) -> Result<()> {
        let source = self.owner.context.rooted()?.shared_application_reference();
        let owner = self.owner.clone();
        self.owner.main.execute(Runnable::new(move || owner.on_running_task_changed(info.clone(), appeared)),
            &source)
    }
}

impl BinderImplementation for RecentListenerBinder {
    fn on_transact(&self, code: u32, input: &binder::binder_impl::BorrowedParcel<'_>,
        _output: &mut binder::binder_impl::BorrowedParcel<'_>)
        -> Result<std::result::Result<(), binder::StatusCode>> {
        match code {
            wire::ON_RECENT_TASKS_CHANGED => self.0.on_recent_tasks_changed()?,
            wire::ON_RUNNING_TASK_APPEARED | wire::ON_RUNNING_TASK_VANISHED => {
                let info = TaskInfo::read_typed_running_task(input)?;
                native_binder_failure_sdk::enforce_no_data_avail(input)?;
                self.0.on_running_task_changed(info, code == wire::ON_RUNNING_TASK_APPEARED)?;
            }
            _ => return Ok(Err(binder::StatusCode::UNKNOWN_TRANSACTION)),
        }
        Ok(Ok(()))
    }
}
