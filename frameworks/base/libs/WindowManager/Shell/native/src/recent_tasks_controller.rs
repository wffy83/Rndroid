// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/libs/WindowManager/Shell/src/com/android/wm/shell/recents/RecentTasksController.java
// Copyright (C) 2021 The Android Open Source Project

//! Original RecentTasksController conditional constructor/onInit, observers and query.
use crate::{desktop_mode_status, display_layout::context_resources,
    handler_executor::{BlockingFailure, HandlerExecutor, Runnable},
    shell_command_handler::ShellCommandHandler, shell_controller::{ExternalInterfaceBinder, ShellController},
    shell_init::ShellInit, shell_protolog::ShellProtoLog, shell_task_organizer::RecentTasks,
    single_instance_remote_listener::SingleInstanceRemoteListener,
    task_stack_listener_impl::{TaskStackListenerCallback, TaskStackListenerImpl}};
use native_activity_task_manager_sdk::ActivityTaskManager;
use native_application_abi::{Reference, SharedReference, SourceBinding};
use native_application_client::InwardApplicationContext;
use native_context_sdk::{Context, Error};
use native_handler_runtime::CallbackFailure;
use native_print_writer_output_sdk::PrintWriter;
use native_shell_recent_tasks_wire::{self as wire, GroupedRecentTaskInfo, SplitBounds};
use native_task_organizer_sdk::TaskInfo;
use std::{collections::BTreeMap, sync::{Arc, Mutex, MutexGuard, Weak}};
const TAG: &str = "RecentTasksController";
const KEY: &str = "extra_shell_recent_tasks";
use crate::display_layout::resources;

/// Original optional DesktopModeTaskRepository registration, with no synthetic replay.
pub trait DesktopModeTaskRepository: Send + Sync {
    /// Register this same actual RecentTasksController ActiveTasksListener.
    fn add_active_task_listener(&self, listener: Arc<RecentTasksController>) -> Result<(), CallbackFailure>;
    /// Original repository membership for the optional proto2 group.
    fn is_active_task(&self, task_id: i32) -> bool;
}
struct Fields {
    split_tasks: BTreeMap<i32, i32>,
    split_bounds: BTreeMap<i32, Arc<SplitBounds>>,
    listener: Option<Arc<ForwardingListener>>,
    transition_handler: Option<Weak<crate::recents_transition_handler::RecentsTransitionHandler>>,
}
/// Original final RecentTasksImpl inner interface object, not the controller itself.
/// Its actual WM component owns the enclosing controller; every escaping method
/// must acquire that same controller/source before dispatch to its original executor.
pub struct RecentTasksImpl { enclosing: Weak<RecentTasksController> }
impl RecentTasksImpl {
    /// Same original enclosing component for the real internal interface consumer.
    /// No second controller or fallback task query is created.
    pub fn enclosing(&self) -> Result<Arc<RecentTasksController>, CallbackFailure> {
        self.enclosing.upgrade().ok_or_else(retired)
    }
}
/// Same component registered with ShellInit, TaskStackListener and optional Desktop repository.
pub struct RecentTasksController {
    implementation: Arc<RecentTasksImpl>,
    context: InwardApplicationContext,
    controller: Weak<ShellController>, command: Weak<ShellCommandHandler>,
    activity_task_manager: ActivityTaskManager,
    desktop_mode: Arc<desktop_mode_status::ClassFields>,
    is_desktop_mode: bool,
    task_stack: Weak<TaskStackListenerImpl>,
    desktop: Option<Weak<dyn DesktopModeTaskRepository>>,
    executor: Arc<HandlerExecutor>, logging: Arc<ShellProtoLog>,
    fields: Mutex<Fields>, source: SourceBinding, same: Weak<Self>,
}
impl RecentTasksController {
    /// Original create condition reads actual Context Resources before construction.
    /// All arguments are the actual already-evaluated Dagger provider instances.
    // Eight original arguments plus source/logging native metadata.
    #[allow(clippy::too_many_arguments)]
    pub fn create(context: InwardApplicationContext, init: &Arc<ShellInit>,
        controller: &Arc<ShellController>, command: &Arc<ShellCommandHandler>,
        task_stack: &Arc<TaskStackListenerImpl>, activity_task_manager: ActivityTaskManager,
        desktop: Option<&Arc<dyn DesktopModeTaskRepository>>,
        desktop_mode: Arc<desktop_mode_status::ClassFields>, executor: Arc<HandlerExecutor>,
        logging: Arc<ShellProtoLog>, source: SourceBinding) -> Result<Option<Arc<Self>>, CallbackFailure> {
        let root = context.rooted()?;
        let sdk = Context::from_borrowed(root.as_abi());
        if !context_resources(&sdk)?.boolean(resources::CONFIG_HASRECENTS)
            .map_err(native_resources_read_abi::ResourceReadError::into_callback_failure)? {
            return Ok(None);
        }
        let package_manager = sdk.package_manager().map_err(Error::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let is_desktop_mode = package_manager.has_system_feature(Some("android.hardware.type.pc"), 0)
            .map_err(Error::into_callback_failure)?;
        let owner = Arc::new_cyclic(|same| Self { implementation: Arc::new(RecentTasksImpl { enclosing: same.clone() }),
            context, controller: Arc::downgrade(controller),
            command: Arc::downgrade(command), activity_task_manager, desktop_mode, is_desktop_mode,
            task_stack: Arc::downgrade(task_stack), desktop: desktop.map(Arc::downgrade),
            executor, logging, fields: Mutex::new(Fields { split_tasks: BTreeMap::new(),
                split_bounds: BTreeMap::new(), listener: None, transition_handler: None }),
            source, same: same.clone() });
        let callback = owner.clone();
        init.add_init_callback(Runnable::new(move || callback.on_init()), TAG)?;
        Ok(Some(owner))
    }
    /// Original provideRecentTasks maps this exact final mImpl object, not a
    /// fabricated optional empty or newly allocated interface on each getter.
    pub fn as_recent_tasks(&self) -> Arc<RecentTasksImpl> { self.implementation.clone() }
    /// Original RecentsTransitionHandler ShellInit callback writes this link.
    pub(crate) fn set_transition_handler(&self,
        handler: &Arc<crate::recents_transition_handler::RecentsTransitionHandler>) {
        lock(&self.fields).transition_handler = Some(Arc::downgrade(handler));
    }
    fn on_init(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let controller = self.controller.upgrade().ok_or_else(retired)?;
        let same = self.same.upgrade().ok_or_else(retired)?;
        controller.add_external_interface(KEY, Arc::new(move ||
            Ok(IRecentTasksImpl::new(same.clone()) as Arc<dyn ExternalInterfaceBinder>)), TAG)?;
        let command = self.command.upgrade().ok_or_else(retired)?;
        let same = self.clone();
        command.add_dump_callback(Arc::new(move |writer, prefix| same.dump(writer, prefix)), TAG)?;
        self.task_stack.upgrade().ok_or_else(retired)?.add_listener(
            self.clone() as Arc<dyn TaskStackListenerCallback>)?;
        if let Some(repository) = &self.desktop {
            repository.upgrade().ok_or_else(retired)?.add_active_task_listener(self.clone())?;
        }
        Ok(())
    }
    /// Same original RemoteCallable executor; no replacement Handler/queue is created.
    pub fn remote_call_executor(&self) -> &Arc<HandlerExecutor> { &self.executor }
    /// Same original RemoteCallable Context, not a cloned Context authority.
    pub fn remote_call_context(&self) -> &InwardApplicationContext { &self.context }

    fn enforce_remote_call(&self, operation: &str) -> Result<(), CallbackFailure> {
        let context = self.remote_call_context().rooted()?;
        Context::from_borrowed(context.as_abi()).enforce_calling_permission(
            "android.permission.MANAGE_ACTIVITY_TASKS", Some(operation))
            .map_err(Error::into_callback_failure)
    }

    /// Group the ATMS snapshot in its original newest-first order on the Shell executor.
    fn get_recent_tasks(&self, maximum: i32, flags: i32, user: i32)
        -> Result<Vec<GroupedRecentTaskInfo>, CallbackFailure> {
        let tasks = self.activity_task_manager.get_recent_tasks(maximum, flags, user)?;
        let mut by_id: BTreeMap<_, _> = tasks.iter()
            .map(|task| (task.task_info().task_id(), task)).collect();
        let mut freeform = Vec::new();
        let mut groups = Vec::new();
        for task in &tasks {
            let id = task.task_info().task_id();
            if !by_id.contains_key(&id) {
                continue;
            }
            if self.desktop_mode.is_proto2_enabled()? {
                if let Some(repository) = &self.desktop {
                    if repository.upgrade().ok_or_else(retired)?.is_active_task(id) {
                        freeform.push(task.clone());
                        continue;
                    }
                }
            }
            let fields = lock(&self.fields);
            let pair = fields.split_tasks.get(&id).copied().filter(|id| *id != -1);
            let paired = pair.and_then(|id| by_id.remove(&id).map(|task| (id, task)));
            match paired {
                Some((paired_id, paired_task)) => groups.push(GroupedRecentTaskInfo::split(
                    task.clone(), paired_task.clone(), fields.split_bounds.get(&paired_id).cloned())),
                None => groups.push(GroupedRecentTaskInfo::single(task.clone())),
            }
        }
        if !freeform.is_empty() {
            groups.insert(0, GroupedRecentTaskInfo::freeform(freeform));
        }
        Ok(groups)
    }
    /// Original active-task notification from the real optional repository.
    pub fn on_active_tasks_changed(&self, _display_id: i32) -> Result<(), CallbackFailure> {
        self.notify_changed()
    }
    fn notify_changed(&self) -> Result<(), CallbackFailure> {
        if self.logging.recents_enabled()? {
            self.logging.recents_log(-1066960526, "Notify recent tasks changed", &[])?;
        }
        let listener = lock(&self.fields).listener.clone();
        let Some(listener) = listener else { return Ok(()); };
        listener.notify(wire::ON_RECENT_TASKS_CHANGED, None)
    }
    pub(crate) fn add_split_pair(&self, first: i32, second: i32, bounds: SplitBounds)
        -> Result<(), CallbackFailure> {
        if first == second {
            return Ok(());
        }
        {
            let fields = lock(&self.fields);
            if fields.split_tasks.get(&first) == Some(&second)
                && fields.split_bounds.get(&first).is_some_and(|old| **old == bounds) {
                return Ok(());
            }
        }
        self.remove_split_pair(first)?;
        self.remove_split_pair(second)?;
        let bounds = Arc::new(bounds);
        let retired = {
            let mut fields = lock(&self.fields);
            fields.split_tasks.insert(first, second);
            fields.split_tasks.insert(second, first);
            (fields.split_bounds.insert(first, bounds.clone()),
                fields.split_bounds.insert(second, bounds.clone()))
        };
        drop(retired);
        self.notify_changed()?;
        if self.logging.recents_enabled()? {
            let first = first.to_string().encode_utf16().collect::<Vec<_>>();
            let second = second.to_string().encode_utf16().collect::<Vec<_>>();
            let bounds = bounds.to_string().encode_utf16().collect::<Vec<_>>();
            self.logging.recents_log(1423767195, "Add split pair: %d, %d, %s",
                &[Some(&first), Some(&second), Some(&bounds)])?;
        }
        Ok(())
    }
    fn notify_running(&self, info: &TaskInfo, appeared: bool) -> Result<(), CallbackFailure> {
        let listener = lock(&self.fields).listener.clone();
        let Some(listener) = listener else { return Ok(()); };
        if !self.is_desktop_mode || !info.real_activity_present() { return Ok(()); }
        let code = if appeared { wire::ON_RUNNING_TASK_APPEARED }
            else { wire::ON_RUNNING_TASK_VANISHED };
        listener.notify(code, Some(info))
    }
    fn register_recent_tasks_listener(&self, listener: &Arc<ForwardingListener>) {
        let retired = lock(&self.fields).listener.replace(listener.clone());
        drop(retired);
    }
    fn unregister_recent_tasks_listener(&self, listener: &Arc<ForwardingListener>) {
        let mut fields = lock(&self.fields);
        if fields.listener.as_ref().is_some_and(|installed| Arc::ptr_eq(installed, listener)) {
            fields.listener = None;
        }
    }
    fn dump(&self, writer: &PrintWriter, prefix: &str) -> Result<(), CallbackFailure> {
        writer.println(Some(&format!("{prefix}{TAG}").encode_utf16().collect::<Vec<_>>()))?;
        let listener = lock(&self.fields).listener.clone();
        let mut text = format!("{prefix} mListener=").encode_utf16().collect::<Vec<_>>();
        if let Some(listener) = listener { text.extend(listener.object_to_string().encode_utf16()); }
        else { text.extend("null".encode_utf16()); }
        writer.println(Some(&text))?;
        writer.println(Some(&format!("{prefix}Tasks:").encode_utf16().collect::<Vec<_>>()))?;
        // Required getRecentTasks retains this actual manager receiver. There is
        // no synthetic empty query or old snapshot fallback in the unfinished suffix.
        let _same_manager = self.activity_task_manager.as_reference();
        Err(boundary("RecentTasksController dump getRecentTasks/currentUser/grouping consumer is not paired"))
    }
    fn rooted(&self) -> Result<Reference, CallbackFailure> { self.source.rooted().ok_or_else(retired) }
}
impl TaskStackListenerCallback for RecentTasksController {
    fn on_task_stack_changed(&self) -> Result<(), CallbackFailure> { self.notify_changed() }
    fn on_recent_task_list_updated(&self) -> Result<(), CallbackFailure> { self.notify_changed() }
}
impl RecentTasks for RecentTasksController {
    fn on_added(&self, info: &TaskInfo) -> Result<(), CallbackFailure> { self.notify_running(info, true) }
    fn on_removed(&self, info: &TaskInfo) -> Result<(), CallbackFailure> {
        self.remove_split_pair(info.task_id())?; self.notify_changed()?; self.notify_running(info, false)
    }
    fn on_windowing_mode_changed(&self, _info: &TaskInfo) -> Result<(), CallbackFailure> { self.notify_changed() }
    fn remove_split_pair(&self, task_id: i32) -> Result<(), CallbackFailure> {
        let (paired, retired_first, retired_second) = {
            let mut fields = lock(&self.fields);
            let paired = fields.split_tasks.get(&task_id).copied().unwrap_or(-1);
            if paired == -1 { return Ok(()); }
            fields.split_tasks.remove(&task_id); fields.split_tasks.remove(&paired);
            (paired, fields.split_bounds.remove(&task_id), fields.split_bounds.remove(&paired))
        };
        drop(retired_first); drop(retired_second);
        self.notify_changed()?;
        if self.logging.recents_enabled()? {
            self.logging.recents_log(927833074, "Remove split pair: %d, %d", &[
                Some(&task_id.to_string().encode_utf16().collect::<Vec<_>>()),
                Some(&paired.to_string().encode_utf16().collect::<Vec<_>>())])?;
        }
        Ok(())
    }
}

// The deferred Supplier allocates a separate external holder for each connection.
struct IRecentTasksImpl {
    controller: Mutex<Option<Arc<RecentTasksController>>>,
    callable_controller: Arc<RecentTasksController>,
    listener: Arc<SingleInstanceRemoteListener>,
    forwarder: Arc<ForwardingListener>,
    peer: Mutex<Option<binder::WpIBinder>>, same: Weak<Self>,
}

// Stable Stub installed in the controller. The Binder registration supplies
// the outward hold of its enclosing interface while the listener is linked.
struct ForwardingListener { enclosing: Weak<IRecentTasksImpl> }

impl ForwardingListener {
    fn notify(&self, code: u32, info: Option<&TaskInfo>) -> Result<(), CallbackFailure> {
        let Some(enclosing) = self.enclosing.upgrade() else { return Ok(()); };
        enclosing.listener.call(|listener| wire::notify_listener(listener, code, info))
    }

    fn object_to_string(&self) -> String {
        let identity = self as *const Self as usize as u32;
        format!("com.android.wm.shell.recents.RecentTasksController$IRecentTasksImpl$1@{identity:x}")
    }
}

enum ListenerUpdate { Register(Option<binder::SpIBinder>), Unregister }

struct ListenerRegistration {
    _interface: Arc<IRecentTasksImpl>,
    _application: SharedReference,
}

impl IRecentTasksImpl {
    fn new(controller: Arc<RecentTasksController>) -> Arc<Self> {
        Arc::new_cyclic(|same: &Weak<Self>| {
            let enclosing = same.clone();
            let listener = SingleInstanceRemoteListener::new(
                controller.remote_call_executor().clone(), move || {
                    if let Some(owner) = enclosing.upgrade() {
                        owner.callable_controller.unregister_recent_tasks_listener(&owner.forwarder);
                    }
                    Ok(())
                });
            Self {
                controller: Mutex::new(Some(controller.clone())),
                callable_controller: controller,
                listener,
                forwarder: Arc::new(ForwardingListener { enclosing: same.clone() }),
                peer: Mutex::new(None),
                same: same.clone(),
            }
        })
    }

    fn post_listener_update(self: &Arc<Self>, update: ListenerUpdate) -> Result<(), CallbackFailure> {
        let Some(controller) = lock(&self.controller).clone() else { return Ok(()); };
        let operation = match &update {
            ListenerUpdate::Register(_) => "registerRecentTasksListener",
            ListenerUpdate::Unregister => "unregisterRecentTasksListener",
        };
        controller.enforce_remote_call(operation)?;
        let interface = self.clone();
        controller.remote_call_executor().execute(Runnable::new(move || {
            // This queued call can outlive the connection on which it was accepted.
            if lock(&interface.controller).is_none() { return Ok(()); }
            match &update {
                ListenerUpdate::Register(listener) => interface.register_listener(listener.as_ref()),
                ListenerUpdate::Unregister => interface.unregister_listener(),
            }
        }))
    }

    fn post_recents_transition(self: &Arc<Self>, request: &binder::binder_impl::BorrowedParcel<'_>)
        -> Result<(), CallbackFailure> {
        let Some(controller) = lock(&self.controller).clone() else { return Ok(()); };
        let handler = lock(&controller.fields).transition_handler.as_ref().and_then(Weak::upgrade);
        controller.enforce_remote_call("startRecentsTransition")?;
        let transaction = native_display_change_sdk::WindowContainerTransaction::new()?;
        transaction.send_pending_intent_from_parcel(request)?;
        let app_thread = wire::read_listener_binder(request);
        let runner = wire::read_listener_binder(request);
        native_binder_failure_sdk::enforce_no_data_avail(request)?;
        let runner = runner.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let interface = self.clone();
        controller.remote_call_executor().execute(Runnable::new(move || {
            if lock(&interface.controller).is_none() {
                return crate::recents_transition_handler::cancel_pending_recents(&runner);
            }
            let Some(handler) = handler.as_ref() else {
                let _ = native_log_output::error(native_log_output::SYSTEM, TAG,
                    "Used shell-transitions startRecentsTransition without a handler");
                return crate::recents_transition_handler::cancel_pending_recents(&runner);
            };
            handler.start(&transaction, app_thread.as_ref(), runner.clone())
        }))
    }

    fn register_listener(self: &Arc<Self>, listener: Option<&binder::SpIBinder>)
        -> Result<(), CallbackFailure> {
        if self.listener.register(listener, || {
            Ok(Arc::new(ListenerRegistration {
                _interface: self.clone(), _application: unsafe { SharedReference::from_owned(self.callable_controller.rooted()?) },
            }))
        })? {
            self.callable_controller.register_recent_tasks_listener(&self.forwarder);
        }
        Ok(())
    }

    fn unregister_listener(&self) -> Result<(), CallbackFailure> {
        self.listener.unregister()?;
        self.callable_controller.unregister_recent_tasks_listener(&self.forwarder);
        Ok(())
    }

    fn get_recent_tasks(&self, maximum: i32, flags: i32, user: i32)
        -> Result<Option<Vec<Option<GroupedRecentTaskInfo>>>, CallbackFailure> {
        if lock(&self.controller).is_none() {
            // Original early return for an already invalidated Binder.
            return Ok(Some(Vec::new()));
        }
        self.query("getRecentTasks", move |controller| {
            controller.get_recent_tasks(maximum, flags, user)
        })
    }

    fn get_running_tasks(&self, maximum: i32) -> Result<Option<Vec<Option<TaskInfo>>>, CallbackFailure> {
        self.query("getRunningTasks", move |controller| {
            controller.activity_task_manager.get_tasks(maximum)
        })
    }

    fn query<T: Send + 'static>(&self, operation: &str,
        read: impl Fn(&RecentTasksController) -> Result<Vec<T>, CallbackFailure> + Send + Sync + 'static)
        -> Result<Option<Vec<Option<T>>>, CallbackFailure> {
        let Some(controller) = lock(&self.controller).clone() else {
            return Ok(None);
        };
        controller.enforce_remote_call(operation)?;
        let result = Arc::new(Mutex::new(None));
        let capture = Arc::clone(&result);
        let query = Arc::clone(&controller);
        let command = Runnable::new(move || {
            let tasks = read(&query)?;
            *lock(&capture) = Some(tasks.into_iter().map(Some).collect());
            Ok(())
        });
        match controller.remote_call_executor().execute_blocking(command) {
            Ok(()) => {}
            Err(BlockingFailure::Interrupted(original)) => {
                let error = native_throwable_sdk::borrowed_readout(&original)
                    .ok_or_else(|| original.clone())?;
                unsafe { native_log_output::write_exception_utf16(native_log_output::SYSTEM, 6,
                    &"ExecutorUtils".encode_utf16().collect::<Vec<_>>(),
                    &"Remote call failed".encode_utf16().collect::<Vec<_>>(), error) }?;
            }
            Err(BlockingFailure::Original(original)) => return Err(original),
        }
        let tasks = lock(&result).take();
        Ok(tasks)
    }
}
impl ExternalInterfaceBinder for IRecentTasksImpl {
    fn invalidate(&self) -> Result<(), CallbackFailure> {
        let retired = lock(&self.controller).take(); drop(retired);
        self.unregister_listener()
    }
    fn as_binder(&self) -> Result<binder::SpIBinder, CallbackFailure> {
        let root = self.callable_controller.rooted()?;
        let mut peer = lock(&self.peer);
        if let Some(binder) = peer.as_ref().and_then(binder::WpIBinder::promote) { return Ok(binder); }
        let owner = self.same.upgrade().ok_or_else(retired)?;
        let names = ["registerRecentTasksListener", "unregisterRecentTasksListener", "getRecentTasks", "getRunningTasks", "startRecentsTransition"];
        let traces = ["AIDL::java::IRecentTasks::registerRecentTasksListener::server",
            "AIDL::java::IRecentTasks::unregisterRecentTasksListener::server",
            "AIDL::java::IRecentTasks::getRecentTasks::server", "AIDL::java::IRecentTasks::getRunningTasks::server",
            "AIDL::java::IRecentTasks::startRecentsTransition::server"];
        // Original explicitly numbered AIDL methods start at +1, not implicit +0.
        let methods = names.iter().zip(traces).enumerate().map(|(index, (name, trace))|
            native_binder_constructor_sdk::TransactionMetadata { code: binder::binder_impl::FIRST_CALL_TRANSACTION + index as u32 + 1,
                method_name: name, trace_name: trace }).collect::<Vec<_>>();
        let mut binder = native_binder_constructor_sdk::new_attached_rooted(RecentBinderBody(owner),
            binder::BinderFeatures::default(), &root, wire::DESCRIPTOR,
            "com.android.wm.shell.recents.RecentTasksController$IRecentTasksImpl", &methods)?;
        *peer = Some(binder.downgrade()); Ok(binder)
    }
}
struct RecentBinderBody(Arc<IRecentTasksImpl>);
impl native_binder_constructor_sdk::BinderImplementation for RecentBinderBody {
    fn on_transact(&self, code: u32, input: &binder::binder_impl::BorrowedParcel<'_>,
        output: &mut binder::binder_impl::BorrowedParcel<'_>) -> Result<Result<(), binder::StatusCode>, CallbackFailure> {
        if matches!(code, wire::REGISTER_LISTENER | wire::UNREGISTER_LISTENER) {
            let listener = wire::read_listener_binder(input);
            native_binder_failure_sdk::enforce_no_data_avail(input)?;
            let update = if code == wire::REGISTER_LISTENER {
                ListenerUpdate::Register(listener)
            } else {
                ListenerUpdate::Unregister
            };
            self.0.post_listener_update(update)?;
            return Ok(Ok(()));
        }
        if code == wire::GET_RECENT_TASKS {
            let maximum = wire::read_int(input);
            let flags = wire::read_int(input);
            let user = wire::read_int(input);
            native_binder_failure_sdk::enforce_no_data_avail(input)?;
            let tasks = self.0.get_recent_tasks(maximum, flags, user)?;
            wire::write_recent_task_reply(output, tasks.as_deref())?;
            return Ok(Ok(()));
        }
        if code == wire::GET_RUNNING_TASKS {
            let maximum = input.read::<i32>()
                .map_err(|status| native_binder_failure_sdk::status_to_callback_failure(status.into()))?;
            native_binder_failure_sdk::enforce_no_data_avail(input)?;
            let tasks = self.0.get_running_tasks(maximum)?;
            wire::write_running_task_reply(output, tasks.as_deref())?;
            return Ok(Ok(()));
        }
        if code == wire::START_RECENTS_TRANSITION {
            self.0.post_recents_transition(input)?;
            return Ok(Ok(()));
        }
        Ok(Err(binder::StatusCode::UNKNOWN_TRANSACTION))
    }
}
fn retired() -> CallbackFailure { boundary("RecentTasks original component/Application graph retired") }
fn boundary(message: &'static str) -> CallbackFailure { CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message)) }
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> { value.lock().unwrap_or_else(std::sync::PoisonError::into_inner) }
