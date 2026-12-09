// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/packages/SystemUI/shared/src/com/android/systemui/shared/system/TaskStackChangeListeners.java
// Copyright (C) 2017 The Android Open Source Project

//! Original SystemUI shared TaskStackChangeListeners. The APP library owns
//! its Impl/listeners; Framework owns the single TaskStackListener Stub and
//! real IActivityTaskManager registration. The original Impl and list monitor boundaries remain.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::{Reference,SourceBinding};
use crate::listener_list::{ListenerError, ListenerList, Traversal};
use native_handler_runtime::{CallbackFailure,Handler,Looper,LooperError,message_abi::HandlerCallbackReference};
use native_message_client::Message;
use native_monitor_client::Monitor;
use native_task_stack_listener_sdk::{ActivityTaskService,TaskStackListener,Callbacks};
use native_task_snapshot_sdk::{SnapshotLoan, TaskSnapshot};
use native_task_organizer_sdk::{TaskInfo, TaskInfoLoan};
use crate::thumbnail_data::ThumbnailData;
use std::{ffi::c_void,sync::{Arc,Mutex,Weak,atomic::{AtomicBool,Ordering}}};
type Result<T>=std::result::Result<T,CallbackFailure>;
/// Proof that the original Handler is dispatching on this process's main Looper.
pub struct MainDispatch(std::marker::PhantomData<std::rc::Rc<()>>);
impl MainDispatch {
    fn current() -> Result<Self> {
        if !Looper::is_current_main_thread() {
            return Err(CallbackFailure::new(LooperError::WrongThread));
        }
        Ok(Self(std::marker::PhantomData))
    }
}

/// Callbacks of the same registered task stack listener.
pub trait TaskStackChangeListener: Send + Sync {
    /// Activity restart attempt with the same nullable TaskInfo and restart flags.
    fn on_activity_restart_attempt(&self, _main: &MainDispatch, _task: Option<&TaskInfo>,
        _home_visible: bool, _cleared: bool, _was_visible: bool) -> Result<()> { Ok(()) }
    /// The server forced an Activity to be resizable.
    fn on_activity_forced_resizable(&self, _main: &MainDispatch, _package: Option<&[u16]>,
        _task: i32, _reason: i32) -> Result<()> { Ok(()) }
    /// The result indicates whether the listener kept the original thumbnail Bitmap.
    fn on_task_snapshot_changed(&self, _main: &MainDispatch, _task: i32,
        _thumbnail: &Arc<ThumbnailData>) -> Result<bool> { Ok(false) }
    /// Binder-thread callback before the main-thread stack-change message.
    fn on_task_stack_changed_background(&self) -> Result<()> { Ok(()) }
    /// Main-thread stack-change callback.
    fn on_task_stack_changed(&self, _main: &MainDispatch) -> Result<()> { Ok(()) }
    /// The recent-task list was updated.
    fn on_recent_task_list_updated(&self, _main: &MainDispatch) -> Result<()> { Ok(()) }
    /// The recent-task list changed its frozen state.
    fn on_recent_task_list_frozen_changed(&self, _main: &MainDispatch, _frozen: bool) -> Result<()> { Ok(()) }
    /// The Activity rotated on the supplied display.
    fn on_activity_rotation(&self, _main: &MainDispatch, _display_id: i32) -> Result<()> { Ok(()) }
    /// The Activity requested an orientation change.
    fn on_activity_requested_orientation_changed(&self, _main: &MainDispatch, _task_id: i32,
        _orientation: i32) -> Result<()> { Ok(()) }
    /// Task-created notification with the same nullable ComponentName.
    /// # Safety
    /// A present component is a live lease from the original ComponentName owner.
    unsafe fn on_task_created(&self, _id: i32, _component: Option<&Reference>) -> Result<()> { Ok(()) }
    /// The task was removed.
    fn on_task_removed(&self, _main: &MainDispatch, _id: i32) -> Result<()> { Ok(()) }
    /// Deprecated task-ID overload for move-to-front.
    fn on_task_moved_to_front_id(&self, _main: &MainDispatch, _id: i32) -> Result<()> { Ok(()) }
    /// Delegates to the same listener's task-ID overload.
    fn on_task_moved_to_front_info(&self, main: &MainDispatch, info: Option<&TaskInfo>) -> Result<()> {
        let info = info.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.on_task_moved_to_front_id(main, info.task_id())
    }
    /// Task-description notification with the same nullable TaskInfo.
    fn on_task_description_changed(&self, _main: &MainDispatch, _info: Option<&TaskInfo>) -> Result<()> { Ok(()) }
    /// An Activity entered picture-in-picture.
    fn on_activity_pinned(&self, _main: &MainDispatch, _package: Option<&[u16]>, _user: i32,
        _task: i32, _stack: i32) -> Result<()> { Ok(()) }
    /// An Activity left picture-in-picture.
    fn on_activity_unpinned(&self, _main: &MainDispatch) -> Result<()> { Ok(()) }
}

/// A typed declaration of one original TaskStack listener allocation.
#[derive(Clone)]
pub struct Listener {
    body: Arc<dyn TaskStackChangeListener>,
    identity: u64,
}
impl Listener {
    /// Retains the same listener body and its original Android identity.
    pub fn new(body: Arc<dyn TaskStackChangeListener>, original_identity: usize) -> Self {
        Self { body, identity: original_identity as u64 }
    }
}
/// Original class-static singleton slot, initialized under its same recursive monitor.
pub struct ClassStatics{initialization:Monitor,instance:Mutex<Option<Arc<TaskStackChangeListeners>>>}
impl ClassStatics{
    /// Constructs the original uninitialized singleton slot and initialization monitor.
    pub fn new()->Self{Self{initialization:Monitor::new(),instance:Mutex::new(None)}}
    /// Initializes or returns this same class's instance with its actual source.
    pub fn get(&self,source:&SourceBinding)->Result<Arc<TaskStackChangeListeners>>{let _init=self.initialization.enter();
        if let Some(value)=self.instance.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone(){return Ok(value);}
        let value=unsafe{TaskStackChangeListeners::new(source)?};let old=self.instance.lock().unwrap_or_else(std::sync::PoisonError::into_inner).replace(value.clone());drop(old);Ok(value)
    }
}
impl Default for ClassStatics{fn default()->Self{Self::new()}}
/// Original shared Impl, listener lists, Handler and registered Framework Stub.
pub struct TaskStackChangeListeners{
    source: SourceBinding,
    monitor: Monitor,
    listener_monitor: Monitor,
    listeners: ListenerList<dyn TaskStackChangeListener>,
    tmp: ListenerList<dyn TaskStackChangeListener>,
    handler:once_cell::sync::OnceCell<Handler>,stub:once_cell::sync::OnceCell<TaskStackListener>,registered:AtomicBool,
}
struct Binding{owner:Weak<TaskStackChangeListeners>}
impl TaskStackChangeListeners{
    unsafe fn new(source:&SourceBinding)->Result<Arc<Self>>{
        let listeners=ListenerList::default();let tmp=ListenerList::default();let source=source.clone();
        let this=Arc::new(Self{source,monitor:Monitor::new(),listener_monitor:Monitor::new(),listeners,tmp,handler:once_cell::sync::OnceCell::new(),stub:once_cell::sync::OnceCell::new(),registered:AtomicBool::new(false)});
        let binding=Arc::new(Binding{owner:Arc::downgrade(&this)});let object=binding_reference(&binding);
        let callbacks=Callbacks{object,root:root_binding,stack_changed,recent_updated,created,removed,front,description,recent_frozen:Some(recent_frozen),activity_rotation:Some(activity_rotation),activity_requested_orientation:Some(activity_requested_orientation),
            snapshot_changed:Some(snapshot_changed),activity_restart_attempt:Some(activity_restart_attempt),
            activity_forced_resizable:Some(activity_forced_resizable)};
        let stub=TaskStackListener::new(&callbacks,&this.source,"com.android.systemui.shared.system.TaskStackChangeListeners$Impl")?;
        this.stub.set(stub).unwrap_or_else(|_|unreachable!("same original Stub"));
        let callback=HandlerCallbackReference{context:Arc::as_ptr(&binding).cast(),retain:retain_binding,release:release_binding,handle_message};
        let handler=Handler::new_callback_on_queue(Looper::main_queue().as_ref(),Some(&callback),Some(this.source.reference()))?;
        this.handler.set(handler).unwrap_or_else(|_|unreachable!("same original Handler"));Ok(this)
    }
    /// Adds the same nullable listener, then registers the existing Stub if needed.
    pub fn register_listener(&self, value: Option<&Listener>) -> Result<()> {
        let _main = MainDispatch::current()?;
        let _impl = self.monitor.enter();
        {
            let _list = self.listener_monitor.enter();
            self.listeners.add(value.map(|value| (value.identity, value.body.clone())))
                .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        }
        if !self.registered.load(Ordering::Relaxed) {
            let result = (|| {
                let service = ActivityTaskService::get()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                service.register(self.stub.get().expect("original Stub before addListener"))
                    .map_err(|error| error.original)
            })();
            match result {
                Ok(()) => self.registered.store(true, Ordering::Relaxed),
                Err(error) => log_registration(error, "Failed to call registerTaskStackListener")?,
            }
        }
        Ok(())
    }

    /// Removes the first same listener and unregisters only after the list becomes empty.
    pub fn unregister_listener(&self, value: Option<&Listener>) -> Result<()> {
        let _main = MainDispatch::current()?;
        let _impl = self.monitor.enter();
        let empty = {
            let _list = self.listener_monitor.enter();
            self.listeners.remove(value.map(|value| value.identity));
            self.listeners.is_empty()
        };
        if empty && self.registered.load(Ordering::Relaxed) {
            let result = (|| {
                let service = ActivityTaskService::get()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                service.unregister(self.stub.get().expect("original Stub before removeListener"))
                    .map_err(|error| error.original)
            })();
            match result {
                Ok(()) => self.registered.store(false, Ordering::Relaxed),
                Err(error) => log_registration(error, "Failed to call unregisterTaskStackListener")?,
            }
        }
        Ok(())
    }
    fn handler(&self)->&Handler{self.handler.get().expect("original Handler before notification")}
    fn outward(&self)->Result<Reference>{self.source.rooted().ok_or_else(||boundary("TaskStack class source retired"))}
    unsafe fn stack_changed(&self)->Result<()>{
        {
            let _list = self.listener_monitor.enter();
            self.tmp.add_all(&self.listeners).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        }
        self.tmp.visit(Traversal::Reverse, ListenerError::into_callback_failure, |listener| {
            listener.on_task_stack_changed_background()
        })?;
        self.tmp.clear();
        self.handler().remove_messages(1);
        self.handler().send_empty_message(1,&self.outward()?)?;Ok(())
    }
    unsafe fn post(&self,what:i32,arg1:i32,object:Option<(&Reference,u64)>)->Result<()>{
        let message=Message::obtain();message.set_what(what);message.set_arg1(arg1);
        let object=object.map(|(object,identity)|native_handler_runtime::runnable_abi::Object{instance:object.clone(),identity,to_string:object_string,source:object.clone()});
        message.set_original_object(object.as_ref())?;message.send_to_handler_with_source(self.handler(),&self.outward()?)?;Ok(())
    }
    unsafe fn activity_requested_orientation(&self,task_id:i32,orientation:i32)->Result<()>{
        let message=Message::obtain();message.set_what(15);message.set_arg1(task_id);message.set_arg2(orientation);
        message.send_to_handler_with_source(self.handler(),&self.outward()?)?;Ok(())
    }

    unsafe fn post_restart_attempt(&self, info: Option<&native_task_organizer_sdk::TaskInfoLoan>,
        home_visible: bool, cleared: bool, visible: bool) -> Result<()> {
        const ON_ACTIVITY_RESTART_ATTEMPT: i32 = 4;
        let flags = i32::from(home_visible) | (i32::from(cleared) << 1) | (i32::from(visible) << 2);
        self.handler().remove_messages(ON_ACTIVITY_RESTART_ATTEMPT);
        self.post_task_info(ON_ACTIVITY_RESTART_ATTEMPT, flags, info)
    }

    unsafe fn post_forced_resizable(&self, package: Option<&[u16]>, task_id: i32, reason: i32)
        -> Result<()> {
        let message = Message::obtain();
        message.set_what(6);
        message.set_arg1(task_id);
        message.set_arg2(reason);
        if let Some(package) = package {
            let data = Arc::into_raw(Arc::new(package.to_vec())).cast();
            let reference = unsafe { Reference::from_class_parts(data, retain_package, release_package, PACKAGE_REFERENCE_CLASS.identity()) };
            let object = native_handler_runtime::runnable_abi::Object {
                instance: reference.clone(), identity: data as usize as u64,
                to_string: object_string, source: reference,
            };
            message.set_original_object(Some(&object))?;
        }
        message.send_to_handler_with_source(self.handler(), &self.outward()?)?;
        Ok(())
    }
    /// Posts one original TaskInfo and keeps its owner lease through Handler return.
    unsafe fn post_task_info(&self, what: i32, arg: i32, info: Option<&TaskInfoLoan>) -> Result<()> {
        let Some(info) = info else { return self.post(what, arg, None); };
        let task = unsafe { TaskInfo::from_borrowed_loan(info) };
        let object = unsafe { Reference::from_class_parts(
            Arc::into_raw(Arc::new(task)).cast(), retain_task_info_message, release_task_info_message, TASK_INFO_MESSAGE_REFERENCE_CLASS.identity()) };
        self.post(what, arg, Some((&object, info.object_token)))
    }

    unsafe fn dispatch_snapshot(&self, main: &MainDispatch, task: i32, message: &Message) -> Result<()> {
        native_trace_client::trace_begin(1 << 12, Some("onTaskSnapshotChanged"));
        let snapshot = message.original_object()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let snapshot = snapshot_message(&snapshot.instance)?;
        let thumbnail = Arc::new(ThumbnailData::from_snapshot(snapshot)?);
        let mut consumed = false;
        self.visit_listeners(|listener| {
            consumed |= listener.on_task_snapshot_changed(main, task, &thumbnail)?;
            Ok(())
        })?;
        if !consumed { thumbnail.recycle_bitmap()?; }
        native_trace_client::trace_end(1 << 12);
        Ok(())
    }

    fn visit_listeners(&self, mut callback: impl FnMut(&dyn TaskStackChangeListener) -> Result<()>) -> Result<()> {
        self.listeners.visit(Traversal::Reverse, ListenerError::into_callback_failure, |listener| {
            callback(listener)
        })
    }

    unsafe fn handle(&self, message: &Message) -> Result<()> {
        let main = MainDispatch::current()?;
        let _list = self.listener_monitor.enter();
        let fields = message.scalars();
        match fields.what {
            1 => {
                native_trace_client::trace_begin(1 << 12, Some("onTaskStackChanged"));
                self.visit_listeners(|listener| listener.on_task_stack_changed(&main))?;
                native_trace_client::trace_end(1 << 12);
            }
            2 => self.dispatch_snapshot(&main, fields.arg1, message)?,
            4 => {
                let object = message.original_object()?;
                let task = object.as_ref().map(|object| task_info_message(&object.instance)).transpose()?;
                let flags = fields.arg1;
                self.visit_listeners(|listener| listener.on_activity_restart_attempt(
                    &main, task, flags & 1 != 0, flags & 2 != 0, flags & 4 != 0))?;
            }
            6 => {
                let object = message.original_object()?;
                let package = object.as_ref().map(|object| package_name(&object.instance)).transpose()?;
                self.visit_listeners(|listener| listener.on_activity_forced_resizable(
                    &main, package, fields.arg1, fields.arg2))?;
            }
            12 => {
                let object = message.original_object()?;
                let reference = object.as_ref().map(|object| &object.instance);
                self.visit_listeners(|listener| listener.on_task_created(fields.arg1, reference))?;
            }
            13 => self.visit_listeners(|listener| listener.on_task_removed(&main, fields.arg1))?,
            14 | 21 => {
                let object = message.original_object()?;
                let task = object.as_ref().map(|object| task_info_message(&object.instance)).transpose()?;
                self.visit_listeners(|listener| {
                    if fields.what == 14 {
                        listener.on_task_moved_to_front_info(&main, task)
                    } else {
                        listener.on_task_description_changed(&main, task)
                    }
                })?;
            }
            15 => self.visit_listeners(|listener| listener.on_activity_requested_orientation_changed(
                &main, fields.arg1, fields.arg2))?,
            19 => self.visit_listeners(|listener| listener.on_recent_task_list_updated(&main))?,
            20 => self.visit_listeners(|listener| listener.on_recent_task_list_frozen_changed(&main, fields.arg1 != 0))?,
            22 => self.visit_listeners(|listener| listener.on_activity_rotation(&main, fields.arg1))?,
            _ => return Err(boundary("TaskStack message has no selected actual producer")),
        }
        Ok(())
    }
}
fn log_registration(original: CallbackFailure, message: &str) -> Result<()> {
    if !native_throwable_sdk::is_exception(&original) { return Err(original); }
    let readout = native_throwable_sdk::borrowed_readout(&original).ok_or_else(|| original.clone())?;
    // `original` holds this exception and its readout through the logging call.
    unsafe { native_log_output::warning_with_exception_utf16(
        &"TaskStackChangeListeners".to_utf16_vec(), &message.to_utf16_vec(), readout) }.map(|_| ())
}
// API: C:android.os.Handler#<init>(android.os.Looper,android.os.Handler.Callback)
unsafe extern "C" fn retain_binding(data:*const c_void){Arc::increment_strong_count(data.cast::<Binding>());}
// API: C:android.os.Handler#<init>(android.os.Looper,android.os.Handler.Callback)
unsafe extern "C" fn release_binding(data:*const c_void){drop(Arc::from_raw(data.cast::<Binding>()));}
fn binding_reference(value:&Arc<Binding>)->Reference{unsafe { Reference::from_raw_parts(Arc::into_raw(value.clone()).cast(),retain_binding,release_binding) }}
unsafe fn binding(data:*const c_void)->Result<Arc<TaskStackChangeListeners>>{(*data.cast::<Binding>()).owner.upgrade().ok_or_else(||boundary("same TaskStack Impl source retired"))}
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn root_binding(data:*const c_void,out:*mut Reference)->*mut c_void{
    finish((||{let this=binding(data)?;out.write(this.outward()?);Ok(())})())
}
fn finish(result:Result<()>)->*mut c_void{result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)}
// API: M:android.app.TaskStackListener#onTaskSnapshotChanged(int,android.window.TaskSnapshot)
unsafe extern "C" fn retain_snapshot_message(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<TaskSnapshot>());
}
// API: M:android.app.TaskStackListener#onTaskSnapshotChanged(int,android.window.TaskSnapshot)
unsafe extern "C" fn release_snapshot_message(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<TaskSnapshot>()));
}
unsafe fn snapshot_message(reference: &Reference) -> Result<TaskSnapshot> {
    if !reference.has_class(SNAPSHOT_MESSAGE_REFERENCE_CLASS.identity()) {
        return Err(boundary("TaskStack snapshot message has a different receiver"));
    }
    Ok((*reference.as_ptr().cast::<TaskSnapshot>()).clone())
}
// API: M:android.app.TaskStackListener#onTaskSnapshotChanged(int,android.window.TaskSnapshot)
unsafe extern "C" fn snapshot_changed(data: *const c_void, task_id: i32,
    loan: *const SnapshotLoan) -> *mut c_void {
    finish((|| {
        let this = binding(data)?;
        let Some(loan) = loan.as_ref() else { return this.post(2, task_id, None); };
        let snapshot = TaskSnapshot::retained(loan);
        let identity = snapshot.identity();
        let object = unsafe { Reference::from_class_parts( Arc::into_raw(Arc::new(snapshot)).cast(),
            retain_snapshot_message, release_snapshot_message, SNAPSHOT_MESSAGE_REFERENCE_CLASS.identity()) };
        this.post(2, task_id, Some((&object, identity)))
    })())
}
// API: M:android.app.TaskStackListener#onTaskStackChanged()
unsafe extern "C" fn stack_changed(data:*const c_void)->*mut c_void{finish(binding(data).and_then(|this|this.stack_changed()))}
// API: M:android.app.TaskStackListener#onActivityRestartAttempt(android.app.ActivityManager.RunningTaskInfo,boolean,boolean,boolean)
unsafe extern "C" fn activity_restart_attempt(data: *const c_void,
    info: *const native_task_organizer_sdk::TaskInfoLoan, home_visible: bool, cleared: bool,
    visible: bool) -> *mut c_void {
    finish(binding(data).and_then(|this| this.post_restart_attempt(
        info.as_ref(), home_visible, cleared, visible)))
}
// API: M:android.app.TaskStackListener#onActivityForcedResizable(java.lang.String,int,int)
unsafe extern "C" fn retain_package(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<Vec<u16>>());
}
// API: M:android.app.TaskStackListener#onActivityForcedResizable(java.lang.String,int,int)
unsafe extern "C" fn release_package(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<Vec<u16>>()));
}
unsafe fn package_name(reference: &Reference) -> Result<&[u16]> {
    if !reference.has_class(PACKAGE_REFERENCE_CLASS.identity()) {
        return Err(boundary("forced-resize message has a different package name issuer"));
    }
    Ok((&*reference.as_ptr().cast::<Vec<u16>>()).as_slice())
}
// API: M:android.app.TaskStackListener#onActivityForcedResizable(java.lang.String,int,int)
unsafe extern "C" fn activity_forced_resizable(data: *const c_void, package: *const u16, length: usize,
    task_id: i32, reason: i32) -> *mut c_void {
    finish(binding(data).and_then(|this| {
        let package = (!package.is_null()).then(|| std::slice::from_raw_parts(package, length));
        this.post_forced_resizable(package, task_id, reason)
    }))
}
// API: M:android.app.TaskStackListener#onRecentTaskListUpdated()
unsafe extern "C" fn recent_updated(data:*const c_void)->*mut c_void{finish(binding(data).and_then(|this|this.post(19,0,None)))}
// API: M:android.app.TaskStackListener#onRecentTaskListFrozenChanged(boolean)
unsafe extern "C" fn recent_frozen(data:*const c_void,frozen:bool)->*mut c_void{finish(binding(data).and_then(|this|this.post(20,i32::from(frozen),None)))}
// API: M:android.app.TaskStackListener#onActivityRotation(int)
unsafe extern "C" fn activity_rotation(data:*const c_void,display_id:i32)->*mut c_void{finish(binding(data).and_then(|this|this.post(22,display_id,None)))}
// API: M:android.app.TaskStackListener#onActivityRequestedOrientationChanged(int,int)
unsafe extern "C" fn activity_requested_orientation(data:*const c_void,task_id:i32,orientation:i32)->*mut c_void{
    finish(binding(data).and_then(|this|this.activity_requested_orientation(task_id,orientation)))
}
// API: M:android.app.TaskStackListener#onTaskCreated(int,android.content.ComponentName)
unsafe extern "C" fn created(data:*const c_void,id:i32,component:*const Reference,object_token:u64)->*mut c_void{finish(binding(data).and_then(|this|this.post(12,id,component.as_ref().map(|component|(component,object_token)))))}
// API: M:android.app.TaskStackListener#onTaskRemoved(int)
unsafe extern "C" fn removed(data:*const c_void,id:i32)->*mut c_void{finish(binding(data).and_then(|this|this.post(13,id,None)))}
// API: M:android.app.TaskStackListener#onTaskMovedToFront(android.app.ActivityManager.RunningTaskInfo)
unsafe extern "C" fn front(data: *const c_void, info: *const TaskInfoLoan) -> *mut c_void {
    finish(binding(data).and_then(|this| this.post_task_info(14, 0, info.as_ref())))
}
// API: M:android.app.TaskStackListener#onTaskMovedToFront(android.app.ActivityManager.RunningTaskInfo)
unsafe extern "C" fn retain_task_info_message(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<TaskInfo>());
}
// API: M:android.app.TaskStackListener#onTaskMovedToFront(android.app.ActivityManager.RunningTaskInfo)
unsafe extern "C" fn release_task_info_message(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<TaskInfo>()));
}
unsafe fn task_info_message(reference: &Reference) -> Result<&TaskInfo> {
    if !reference.has_class(TASK_INFO_MESSAGE_REFERENCE_CLASS.identity()) {
        return Err(boundary("TaskStack front message has a different receiver"));
    }
    Ok(&*reference.as_ptr().cast::<TaskInfo>())
}
// API: M:android.app.TaskStackListener#onTaskDescriptionChanged(android.app.ActivityManager.RunningTaskInfo)
unsafe extern "C" fn description(data:*const c_void,info:*const native_task_organizer_sdk::TaskInfoLoan)->*mut c_void{finish(binding(data).and_then(|this|this.post_task_info(21, 0, info.as_ref())))}
// API: M:android.os.Handler.Callback#handleMessage(android.os.Message)
unsafe extern "C" fn handle_message(data:*const c_void,raw:*const c_void,handled:*mut bool)->*mut c_void{
    finish((||{let this=binding(data)?;let message=Message::from_borrowed(raw);this.handle(&message)?;handled.write(true);Ok(())})())
}
// API: M:java.lang.Object#toString()
unsafe extern "C" fn object_string(_data:*const c_void,_out:*mut c_void,_emit:unsafe extern "C" fn(*mut c_void,*const u16,usize))->*mut c_void{
    boundary("original TaskInfo/ComponentName diagnostic formatter is not selected").into_owned_handle()
}

fn boundary(message:&str)->CallbackFailure{CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,format!("NativeBoundary: {message}")))}

static PACKAGE_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

static SNAPSHOT_MESSAGE_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

static TASK_INFO_MESSAGE_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
