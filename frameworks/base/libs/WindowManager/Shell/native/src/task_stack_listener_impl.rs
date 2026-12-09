// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/libs/WindowManager/Shell/src/com/android/wm/shell/common/TaskStackListenerImpl.java
// Copyright (C) 2020 The Android Open Source Project

//! Original Shell TaskStackListenerImpl: one Frame Stub and one same-Looper Handler.
//! Binder-thread background callbacks precede deduplicated UI messages; this is
//! not a ShellExecutor callback or a second Task authority.
use native_application_abi::{Reference, SharedReference, SourceBinding};
use native_handler_runtime::{CallbackFailure, Handler, HandlerError, MessageOptions, TypedEventDispatcher};
use native_message_client::Message;
use native_monitor_client::Monitor;
use native_task_organizer_sdk::{TaskInfo, TaskInfoLoan};
use native_task_stack_listener_sdk::{ActivityTaskService, Callbacks, RegistrationFailure, TaskStackListener};
use once_cell::sync::OnceCell;
use std::{ffi::c_void, sync::{Arc, Mutex, MutexGuard, Weak}};
const TAG: &str = "TaskStackListenerImpl";
const TRACE_APP: u64 = 1 << 12;

/// Original callback defaults for the events with actual current producers.
pub trait TaskStackListenerCallback: Send + Sync {
    /// Original empty background method, invoked on the Binder delivery thread.
    fn on_task_stack_changed_background(&self) -> Result<(), CallbackFailure> { Ok(()) }
    /// Original empty UI-thread stack notification.
    fn on_task_stack_changed(&self) -> Result<(), CallbackFailure> { Ok(()) }
    /// Original empty UI-thread recent-list notification.
    fn on_recent_task_list_updated(&self) -> Result<(), CallbackFailure> { Ok(()) }
    /// Original callback default is empty.
    fn on_recent_task_list_frozen_changed(&self, _frozen:bool) -> Result<(), CallbackFailure> { Ok(()) }
    /// Original callback default is empty.
    fn on_activity_rotation(&self, _display_id:i32) -> Result<(), CallbackFailure> { Ok(()) }
    /// Original TaskStackListenerCallback default for activity orientation requests.
    fn on_activity_requested_orientation_changed(&self,_task_id:i32,_orientation:i32)->Result<(),CallbackFailure>{Ok(())}
    /// Original empty callback, retaining a nullable same-object ComponentName.
    fn on_task_created(&self, _id: i32, _component: Option<&Reference>) -> Result<(), CallbackFailure> { Ok(()) }
    /// Original empty removed callback.
    fn on_task_removed(&self, _id: i32) -> Result<(), CallbackFailure> { Ok(()) }
    /// Original deprecated empty int overload.
    fn on_task_moved_to_front_id(&self, _id: i32) -> Result<(), CallbackFailure> { Ok(()) }
    /// Original default delegates after dereferencing the actual TaskInfo.
    fn on_task_moved_to_front(&self, info: Option<&TaskInfo>) -> Result<(), CallbackFailure> {
        self.on_task_moved_to_front_id(info.ok_or_else(native_throwable_sdk::null_pointer_failure)?.task_id())
    }
    /// Original empty description callback; null is not dereferenced by its body.
    fn on_task_description_changed(&self, _info: Option<&TaskInfo>) -> Result<(), CallbackFailure> { Ok(()) }
}
enum Event { Stack, Recent, Created(i32, Option<SharedReference>), Removed(i32),
    Front(Option<TaskInfo>), Description(Option<TaskInfo>) }
impl Event {
    fn what(&self) -> i32 { match self { Self::Stack => 1, Self::Recent => 17, Self::Created(..) => 10,
        Self::Removed(_) => 11, Self::Front(_) => 12, Self::Description(_) => 19 } }
}
/// Original listener lists, captured nullable IActivityTaskManager and distinct Handler.
pub struct TaskStackListenerImpl {
    list_monitor: Monitor,
    listeners: Mutex<Vec<Arc<dyn TaskStackListenerCallback>>>,
    temporary: Mutex<Vec<Arc<dyn TaskStackListenerCallback>>>,
    base: OnceCell<TaskStackListener>,
    service: OnceCell<Option<ActivityTaskService>>,
    handler: OnceCell<Handler>,
    source: SourceBinding,
    same: Weak<Self>,
}
struct Overrides { owner: Weak<TaskStackListenerImpl> }
impl TaskStackListenerImpl {
    /// Original production constructor: super Stub/holder, getService, then
    /// new Handler(mainHandler.getLooper(), this), without a registration/replay.
    pub fn new(main_handler: &Handler, source: SourceBinding) -> Result<Arc<Self>, CallbackFailure> {
        let owner = Arc::new_cyclic(|same| Self {
            list_monitor: Monitor::new(), listeners: Mutex::new(Vec::new()), temporary: Mutex::new(Vec::new()),
            base: OnceCell::new(), service: OnceCell::new(), handler: OnceCell::new(), source, same: same.clone(),
        });
        let overrides = Arc::new(Overrides { owner: owner.same.clone() });
        let callbacks = Callbacks {
            object: unsafe { Reference::from_raw_parts(Arc::into_raw(overrides).cast(), retain_overrides, release_overrides) },
            root: root_overrides, stack_changed, recent_updated, created, removed, front, description,
            recent_frozen:Some(recent_frozen),activity_rotation:Some(activity_rotation),
            activity_requested_orientation:Some(activity_requested_orientation),
            snapshot_changed: None,
            activity_restart_attempt: None,
            activity_forced_resizable: None,
        };
        let base = unsafe { TaskStackListener::new(&callbacks, &owner.source,
            "com.android.wm.shell.common.TaskStackListenerImpl") }?;
        assert!(owner.base.set(base).is_ok(), "constructor's one final TaskStackListener");
        let service = ActivityTaskService::get()?;
        assert!(owner.service.set(service).is_ok(), "constructor's one captured service");
        let callback=native_handler_runtime::message_abi::HandlerCallbackReference{
            context:callbacks.object.as_ptr(),retain:retain_overrides,release:release_overrides,handle_message:handle_original_message,
        };
        let handler=unsafe{Handler::new_callback_on_queue(Some(&main_handler.queue()),Some(&callback),Some(owner.source.reference()))}?;
        assert!(owner.handler.set(handler).is_ok(), "constructor's one same-Looper Handler");
        Ok(owner)
    }
    /// Original append under list monitor, then register outside it only if previously empty.
    /// A caught Exception leaves the append in place. Duplicate listeners remain allowed.
    pub fn add_listener(&self, listener: Arc<dyn TaskStackListenerCallback>) -> Result<(), CallbackFailure> {
        let was_empty = {
            let _monitor = self.list_monitor.enter();
            let mut list = lock(&self.listeners);
            let was_empty = list.is_empty(); list.push(listener); was_empty
        };
        if was_empty { self.register(true)?; }
        Ok(())
    }
    /// Original remove-first identity under the same monitor, then unregister
    /// outside it only on nonempty-to-empty transition; failure does not restore.
    pub fn remove_listener(&self, listener: &Arc<dyn TaskStackListenerCallback>) -> Result<(), CallbackFailure> {
        let (was_empty, is_empty, removed) = {
            let _monitor = self.list_monitor.enter();
            let mut list = lock(&self.listeners);
            let was_empty = list.is_empty();
            let identity = Arc::as_ptr(listener) as *const ();
            let removed = list.iter().position(|entry| std::ptr::eq(Arc::as_ptr(entry) as *const (), identity))
                .map(|index| list.remove(index));
            (was_empty, list.is_empty(), removed)
        };
        drop(removed);
        if !was_empty && is_empty { self.register(false)?; }
        Ok(())
    }
    fn register(&self, register: bool) -> Result<(), CallbackFailure> {
        let result = (|| {
            let service = self.service.get().expect("completed constructor's service field").as_ref()
                .ok_or_else(|| RegistrationFailure { original: native_throwable_sdk::null_pointer_failure(),
                    remote_exception: false })?;
            let base = self.base.get().expect("constructor's final Stub/holder");
            if register { service.register(base) } else { service.unregister(base) }
        })();
        if let Err(failure) = result {
            let original = failure.original;
            // The actual reached interface declares only checked RemoteException;
            // RuntimeException (including null service) also belongs to catch(Exception).
            // Error and an unclassified native boundary never enter that catch.
            let readout = native_throwable_sdk::borrowed_readout(&original);
            let is_exception = readout.as_ref().map_or(false, |readout|
                readout.operations.runtime_exception && !readout.operations.java_error)
                || failure.remote_exception;
            if !is_exception { return Err(original); }
            let readout = readout.ok_or_else(|| boundary("caught TaskStackListener Exception has no original readout"))?;
            let message = if register { "Failed to call registerTaskStackListener" }
                else { "Failed to call unregisterTaskStackListener" }.encode_utf16().collect::<Vec<_>>();
            unsafe { native_log_output::write_exception_utf16(native_log_output::MAIN, 5,
                &TAG.encode_utf16().collect::<Vec<_>>(), &message, readout) }?;
        }
        Ok(())
    }
    fn stack_changed(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        {
            let _monitor = self.list_monitor.enter();
            let listeners = lock(&self.listeners);
            lock(&self.temporary).extend(listeners.iter().cloned());
        }
        // This is the original shared temporary list, not a snapshot taken
        // before the copy or held under mTaskStackListeners while callbacks run.
        let count = lock(&self.temporary).len();
        for index in (0..count).rev() {
            let listener = lock(&self.temporary).get(index).cloned()
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            listener.on_task_stack_changed_background()?;
        }
        let retired = std::mem::take(&mut *lock(&self.temporary)); drop(retired);
        self.handler.get().expect("completed constructor's Handler").remove_messages(1);
        self.post(Event::Stack)
    }
    fn post(self: &Arc<Self>, event: Event) -> Result<(), CallbackFailure> {
        let source = self.rooted()?;
        let what = event.what();
        let handler = self.handler.get().expect("completed constructor's Handler");
        // The same message object and subclass graph survive acceptance,
        // cancellation, dispatch and Message.recycle, under this actual APP root.
        match handler.typed(Arc::new(Dispatcher(self.clone()))).send_message_with_source(
            Arc::new(event), MessageOptions { what, ..MessageOptions::default() }, &source) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(original)) => Err(original),
            Err(original) => Err(CallbackFailure::new(original)),
        }
    }
    fn post_scalar(&self,what:i32,arg1:i32,arg2:i32)->Result<(),CallbackFailure>{
        let handler=self.handler.get().expect("completed constructor's Handler");
        let message=Message::obtain();message.set_target(Some(handler));
        message.set_what(what);message.set_arg1(arg1);message.set_arg2(arg2);
        // The resident Frame root combines root_overrides' SAME Shell allocation
        // with its original Application. It drops the foreign component before
        // the independent code/root, after callback/recycle/release RETURN.
        let source=self.base.get().expect("completed constructor's Stub/holder").rooted_reference()?;
        message.send_to_handler_with_source(handler,&source).map(|_|())
    }
    fn handle(&self, event: &Event) -> Result<(), CallbackFailure> {
        let _monitor = self.list_monitor.enter();
        let trace = matches!(event, Event::Stack);
        // Original short constant beginSection name has no length/null failure;
        // Trace's stateless projection reuses the same libcutils tracing owner.
        if trace { native_trace_client::trace_begin(TRACE_APP, Some("onTaskStackChanged")); }
        let count = lock(&self.listeners).len();
        for index in (0..count).rev() {
            let listener = lock(&self.listeners).get(index).cloned()
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            match event {
                Event::Stack => listener.on_task_stack_changed()?,
                Event::Recent => listener.on_recent_task_list_updated()?,
                Event::Created(id, component) => listener.on_task_created(*id, component.as_ref().map(SharedReference::as_reference))?,
                Event::Removed(id) => listener.on_task_removed(*id)?,
                Event::Front(info) => listener.on_task_moved_to_front(info.as_ref())?,
                Event::Description(info) => listener.on_task_description_changed(info.as_ref())?,
            }
        }
        if trace { native_trace_client::trace_end(TRACE_APP); }
        Ok(())
    }
    fn handle_scalar(&self,what:i32,arg1:i32,arg2:i32)->Result<(),CallbackFailure>{
        let _monitor=self.list_monitor.enter();let count=lock(&self.listeners).len();
        for index in (0..count).rev(){
            let listener=lock(&self.listeners).get(index).cloned().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            match what{13=>listener.on_activity_requested_orientation_changed(arg1,arg2)?,
                18=>listener.on_recent_task_list_frozen_changed(arg1!=0)?,20=>listener.on_activity_rotation(arg1)?,
                _=>return Err(boundary("other Shell Message events keep their existing selected typed binding"))}
        }Ok(())
    }
    fn rooted(&self) -> Result<Reference, CallbackFailure> {
        self.source.rooted().ok_or_else(|| boundary("TaskStackListener original Application source retired"))
    }
}
struct Dispatcher(Arc<TaskStackListenerImpl>);
impl TypedEventDispatcher<Arc<Event>> for Dispatcher {
    fn dispatch(&self, event: Arc<Event>) {
        if let Err(original) = self.try_dispatch(event) { std::panic::panic_any(original); }
    }
    fn try_dispatch(&self, event: Arc<Event>) -> Result<(), CallbackFailure> { self.0.handle(&event) }
}
unsafe fn owner(data: *const c_void) -> Result<Arc<TaskStackListenerImpl>, CallbackFailure> {
    (*data.cast::<Overrides>()).owner.upgrade().ok_or_else(|| boundary("TaskStackListener subclass graph retired"))
}
// API: C:android.app.TaskStackListener#<init>()
unsafe extern "C" fn retain_overrides(data: *const c_void) { Arc::increment_strong_count(data.cast::<Overrides>()); }
// API: C:android.app.TaskStackListener#<init>()
unsafe extern "C" fn release_overrides(data: *const c_void) { drop(Arc::from_raw(data.cast::<Overrides>())); }
// API: C:android.app.TaskStackListener#<init>()
unsafe extern "C" fn root_overrides(data: *const c_void, output: *mut Reference) -> *mut c_void {
    finished((|| { output.write(component_reference(owner(data)?)); Ok(()) })())
}
fn component_reference(owner: Arc<TaskStackListenerImpl>) -> Reference {
    unsafe { Reference::from_raw_parts(Arc::into_raw(owner).cast(), retain_component, release_component) }
}
// API: C:android.app.TaskStackListener#<init>()
unsafe extern "C" fn retain_component(data: *const c_void) { Arc::increment_strong_count(data.cast::<TaskStackListenerImpl>()); }
// API: C:android.app.TaskStackListener#<init>()
unsafe extern "C" fn release_component(data: *const c_void) { drop(Arc::from_raw(data.cast::<TaskStackListenerImpl>())); }
// API: M:android.app.TaskStackListener#onTaskStackChanged()
unsafe extern "C" fn stack_changed(data: *const c_void) -> *mut c_void { finished(owner(data).and_then(|owner| owner.stack_changed())) }
// API: M:android.app.TaskStackListener#onRecentTaskListUpdated()
unsafe extern "C" fn recent_updated(data: *const c_void) -> *mut c_void { finished(owner(data).and_then(|owner| owner.post(Event::Recent))) }
// API: M:android.app.TaskStackListener#onRecentTaskListFrozenChanged(boolean)
unsafe extern "C" fn recent_frozen(data:*const c_void,frozen:bool)->*mut c_void{finished(owner(data).and_then(|owner|owner.post_scalar(18,i32::from(frozen),0)))}
// API: M:android.app.TaskStackListener#onActivityRotation(int)
unsafe extern "C" fn activity_rotation(data:*const c_void,display:i32)->*mut c_void{finished(owner(data).and_then(|owner|owner.post_scalar(20,display,0)))}
// API: M:android.app.TaskStackListener#onActivityRequestedOrientationChanged(int,int)
unsafe extern "C" fn activity_requested_orientation(data:*const c_void,task_id:i32,orientation:i32)->*mut c_void{
    finished(owner(data).and_then(|owner|owner.post_scalar(13,task_id,orientation)))
}
// API: M:android.os.Handler.Callback#handleMessage(android.os.Message)
unsafe extern "C" fn handle_original_message(data:*const c_void,raw:*const c_void,handled:*mut bool)->*mut c_void{
    finished((||{let owner=owner(data)?;let message=Message::from_borrowed(raw);let fields=message.scalars();
        if fields.what!=13&&fields.what!=18&&fields.what!=20{return Err(boundary("other Shell Message events keep their existing selected typed binding"));}
        owner.handle_scalar(fields.what,fields.arg1,fields.arg2)?;handled.write(true);Ok(())})())
}
// API: M:android.app.TaskStackListener#onTaskCreated(int,android.content.ComponentName)
unsafe extern "C" fn created(data: *const c_void, id: i32, component: *const Reference, _object_token:u64) -> *mut c_void {
    finished(owner(data).and_then(|owner| owner.post(Event::Created(id, component.as_ref().map(|object| SharedReference::from_owned(object.clone()))))))
}
// API: M:android.app.TaskStackListener#onTaskRemoved(int)
unsafe extern "C" fn removed(data: *const c_void, id: i32) -> *mut c_void {
    finished(owner(data).and_then(|owner| owner.post(Event::Removed(id))))
}
// API: M:android.app.TaskStackListener#onTaskMovedToFront(android.app.ActivityManager.RunningTaskInfo)
unsafe extern "C" fn front(data: *const c_void, info: *const TaskInfoLoan) -> *mut c_void {
    finished(owner(data).and_then(|owner| owner.post(Event::Front(
        info.as_ref().map(|info| TaskInfo::from_borrowed_loan(info))))))
}
// API: M:android.app.TaskStackListener#onTaskDescriptionChanged(android.app.ActivityManager.RunningTaskInfo)
unsafe extern "C" fn description(data: *const c_void, info: *const TaskInfoLoan) -> *mut c_void {
    finished(owner(data).and_then(|owner| owner.post(Event::Description(
        info.as_ref().map(|info| TaskInfo::from_borrowed_loan(info))))))
}
fn finished(result: Result<(), CallbackFailure>) -> *mut c_void {
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
fn boundary(message: &'static str) -> CallbackFailure { CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message)) }
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> { value.lock().unwrap_or_else(std::sync::PoisonError::into_inner) }
