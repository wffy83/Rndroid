// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Resident TaskOrganizer object and its original Framework anonymous Binder Stub.
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
#[cfg(native_framework_libcore)]
use crate::native_binder_failure_sdk;
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_activity_task_manager_framework::task_organizer::{LocalTaskOrganizer, RunningTaskInfo, StartingWindowInfo,
    StartingWindowRemovalInfo, TaskAppearedInfo, TaskOrganizerControllerReference, TaskOrganizerReference};
use binder::{SpIBinder, WpIBinder};
use binder::binder_impl::{BorrowedParcel, FIRST_CALL_TRANSACTION};
use native_application_abi::{Reference, SharedReference, SourceBinding};
use native_binder_constructor_abi::{Bytes, Implementation, Method, Result as ConstructorResult};
use native_framework_binder_client::LocalInterface;
use native_handler_runtime::CallbackFailure;
use crate::native_task_organizer_sdk::{AppearedLoan, Callbacks, CookieLoan, ListLoan, TaskInfoLoan, TextReceiver};
use crate::native_surface_control_client::SurfaceControl;
use std::{ffi::c_void, sync::{Arc, Mutex, MutexGuard}};
const DESCRIPTOR: &str = "android.window.ITaskOrganizer";
const BINDER_CLASS: &str = "android.window.TaskOrganizer$1";

enum Event { Appeared(Option<Arc<RunningTaskInfo>>, Option<Arc<SurfaceControl>>),
    Vanished(Option<Arc<RunningTaskInfo>>), Info(Option<Arc<RunningTaskInfo>>), Back(Option<Arc<RunningTaskInfo>>),
    AddStarting(Option<StartingWindowInfo>), RemoveStarting(Option<StartingWindowRemovalInfo>) }
struct OutwardRoot { _object: Reference, _source: Reference }
fn combined_root(object: Reference, source: Reference) -> Reference {
    unsafe { Reference::from_raw_parts( Arc::into_raw(Arc::new(OutwardRoot { _object: object, _source: source })).cast(),
        retain_root, release_root ) }
}
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn retain_root(data: *const c_void) { Arc::increment_strong_count(data.cast::<OutwardRoot>()); }
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn release_root(data: *const c_void) { drop(Arc::from_raw(data.cast::<OutwardRoot>())); }
struct OrganizerObject {
    callbacks: Callbacks,
    source: SourceBinding,
    peer: Mutex<Option<WpIBinder>>,
    // Reference.hashCode belongs to the same final Java Stub/holder, not to a
    // transient native BBinder carrier. Once assigned, preserve it across
    // carrier retirement/recreation just as the original mInterface does.
    stub_hash: once_cell::sync::OnceCell<i32>,
    controller: Option<TaskOrganizerControllerReference>,
}
impl OrganizerObject {
    unsafe fn new(callbacks: &Callbacks, source: &SourceBinding) -> Result<Arc<Self>, CallbackFailure> {
        if callbacks.object.as_ptr().is_null() { return Err(boundary("TaskOrganizer subclass declaration is absent")); }
        // The original null-controller production constructor resolves the same
        // WindowOrganizer Singleton; only its original RemoteException becomes null.
        // TaskOrganizer's final anonymous Stub/JavaBBinderHolder field is
        // constructed before its constructor resolves the controller. The
        // original Binder ctor does not yet instantiate a native BBinder.
        let mut object = Arc::new(Self { callbacks: callbacks.clone(), source: source.clone(),
            peer: Mutex::new(None), stub_hash: once_cell::sync::OnceCell::new(), controller: None });
        let controller = crate::native_activity_task_manager_framework::window_organizer::task_controller()?;
        Arc::get_mut(&mut object).expect("unpublished TaskOrganizer holder").controller = controller;
        Ok(object)
    }
    fn root(&self) -> Result<Reference, CallbackFailure> {
        let source = self.source.rooted().ok_or_else(|| boundary("TaskOrganizer source retired"))?;
        let mut output = std::mem::MaybeUninit::uninit();
        complete(unsafe { (self.callbacks.root)(self.callbacks.object.as_ptr(), output.as_mut_ptr()) })?;
        Ok(combined_root(unsafe { output.assume_init() }, source))
    }
    fn as_binder(self: &Arc<Self>) -> Result<SpIBinder, CallbackFailure> {
        let root = self.root()?;
        let mut peer = lock(&self.peer);
        if let Some(binder) = peer.as_ref().and_then(WpIBinder::promote) { return Ok(binder); }
        // All original generated metadata stays on this Framework Stub. Unsupported
        // starting-window methods remain explicit UNKNOWN_TRANSACTION until their
        // actual consumers are paired; they are not successful no-op dispatches.
        let names = ["addStartingWindow", "removeStartingWindow", "copySplashScreenView",
            "onAppSplashScreenViewRemoved", "onTaskAppeared", "onTaskVanished", "onTaskInfoChanged",
            "onBackPressedOnTaskRoot", "onImeDrawnOnTask"];
        let traces: Vec<_> = names.iter().map(|name| format!("AIDL::java::ITaskOrganizer::{name}::server")).collect();
        let methods: Vec<_> = names.iter().zip(&traces).enumerate().map(|(index, (name, trace))|
            Method { code: FIRST_CALL_TRANSACTION + index as u32, name: bytes(name), trace: bytes(trace) }).collect();
        let implementation = Implementation { context: Box::into_raw(Box::new(self.clone())).cast(),
            release: release_peer, on_transact };
        let result = unsafe { native_binder_sdk_new_attached_rooted(implementation, &root,
            bytes(DESCRIPTOR), bytes(BINDER_CLASS), methods.as_ptr(), methods.len(), false,
            std::ptr::null(), std::ptr::null_mut()) };
        complete(result.failure)?;
        let mut binder = unsafe { binder::unstable_api::new_spibinder(result.binder.cast()) }
            .ok_or_else(|| boundary("TaskOrganizer Binder omitted its owned peer"))?;
        self.stub_hash.get_or_init(|| native_binder_death::object_identity_hash_code(&binder));
        let local = Box::new(LocalContext { object: self.clone(), _root: root });
        if !unsafe { native_framework_binder_client::attach_interface(&binder, DESCRIPTOR,
            Box::into_raw(local).cast(), (&LOCAL as *const LocalTable).cast(), release_local) } {
            return Err(boundary("TaskOrganizer attachInterface was rejected"));
        }
        *peer = Some(binder.downgrade());
        Ok(binder)
    }
    fn invoke(&self, event: Event) -> Result<(), CallbackFailure> {
        let _root = self.root()?;
        let data = self.callbacks.object.as_ptr();
        let callback = match &event {
            Event::Vanished(_) => self.callbacks.vanished,
            Event::Info(_) => self.callbacks.info_changed,
            Event::Back(_) => self.callbacks.root_back_pressed,
            _ => self.callbacks.vanished,
        };
        let failure = unsafe { match event {
            Event::AddStarting(info) => {
                let info = info.map(crate::native_activity_task_manager_framework::starting_window_sdk_owner::info_reference);
                (self.callbacks.add_starting_window)(data, nullable(info.as_ref()))
            },
            Event::RemoveStarting(info) => {
                let info = info.map(StartingWindowRemovalInfo::into_reference);
                (self.callbacks.remove_starting_window)(data, nullable(info.as_ref()))
            },
            Event::Appeared(info, leash) => {
                let info = info.as_ref().map(task_info_loan);
                let leash = leash.as_ref().map(SurfaceControl::as_reference);
                (self.callbacks.appeared)(data, nullable(info.as_ref()), nullable(leash.as_ref()))
            },
            Event::Vanished(info) | Event::Info(info) | Event::Back(info) => {
                let info = info.as_ref().map(task_info_loan);
                callback(data, nullable(info.as_ref()))
            },
        }};
        complete(failure)
    }
    fn register(self: &Arc<Self>) -> Result<ListLoan, CallbackFailure> {
        let controller = self.controller.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let organizer = TaskOrganizerReference::from_binder(self.as_binder()?);
        let list = Arc::new(Mutex::new(controller.register(&organizer)?));
        Ok(ListLoan { object: unsafe { Reference::from_raw_parts(Arc::into_raw(list).cast(), retain_list, release_list) },
            length: list_length, element: list_element })
    }
    fn unregister(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let controller = self.controller.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let organizer = TaskOrganizerReference::from_binder(self.as_binder()?);
        controller.unregister(&organizer)
    }
    fn as_reference(self: &Arc<Self>) -> Reference {
        unsafe { Reference::from_class_parts(Arc::into_raw(self.clone()).cast(), retain_object, release_object, native_application_abi::ReferenceClass::TASK_ORGANIZER) }
    }
    unsafe fn from_reference(value: &Reference) -> Result<Arc<Self>, CallbackFailure> {
        check(value, native_application_abi::ReferenceClass::TASK_ORGANIZER)?;
        retain_object(value.as_ptr()); Ok(Arc::from_raw(value.as_ptr().cast()))
    }
}
struct LocalContext { object: Arc<OrganizerObject>, _root: Reference }
#[repr(C)]
struct LocalTable {
    invoke: unsafe fn(*mut c_void, Event) -> Result<(), CallbackFailure>,
    identity_hash: unsafe fn(*mut c_void) -> i32,
}
static LOCAL: LocalTable = LocalTable { invoke: local_invoke, identity_hash: local_identity_hash };
unsafe fn local_invoke(context: *mut c_void, event: Event) -> Result<(), CallbackFailure> {
    (*context.cast::<LocalContext>()).object.invoke(event)
}
unsafe fn local_identity_hash(context: *mut c_void) -> i32 {
    *(&*context.cast::<LocalContext>()).object.stub_hash.get()
        .expect("original holder hash assigned before local attachment")
}
struct LocalOrganizer(LocalInterface);
impl LocalTaskOrganizer for LocalOrganizer {
    fn identity_hash_code(&self) -> i32 {
        unsafe { (self.0.table::<LocalTable>().identity_hash)(self.0.context()) }
    }
    fn on_appeared(&self, info: Option<Arc<RunningTaskInfo>>, leash: Option<Arc<SurfaceControl>>) -> Result<(), CallbackFailure> {
        unsafe { (self.0.table::<LocalTable>().invoke)(self.0.context(), Event::Appeared(info, leash)) }
    }
    fn on_vanished(&self, info: Option<Arc<RunningTaskInfo>>) -> Result<(), CallbackFailure> {
        unsafe { (self.0.table::<LocalTable>().invoke)(self.0.context(), Event::Vanished(info)) }
    }
    fn on_info_changed(&self, info: Option<Arc<RunningTaskInfo>>) -> Result<(), CallbackFailure> {
        unsafe { (self.0.table::<LocalTable>().invoke)(self.0.context(), Event::Info(info)) }
    }
    fn on_root_back_pressed(&self, info: Option<Arc<RunningTaskInfo>>) -> Result<(), CallbackFailure> {
        unsafe { (self.0.table::<LocalTable>().invoke)(self.0.context(), Event::Back(info)) }
    }
    fn add_starting_window(&self, info: StartingWindowInfo) -> Result<(), CallbackFailure> {
        unsafe { (self.0.table::<LocalTable>().invoke)(self.0.context(), Event::AddStarting(Some(info))) }
    }
    fn remove_starting_window(&self, info: StartingWindowRemovalInfo) -> Result<(), CallbackFailure> {
        unsafe { (self.0.table::<LocalTable>().invoke)(self.0.context(), Event::RemoveStarting(Some(info))) }
    }
}
pub(in crate::native_activity_task_manager_framework) fn query_local(binder: &SpIBinder) -> Option<Arc<dyn LocalTaskOrganizer>> {
    LocalInterface::query(binder, DESCRIPTOR).map(|interface| Arc::new(LocalOrganizer(interface)) as Arc<dyn LocalTaskOrganizer>)
}
// API: M:android.os.Binder#attachInterface(android.os.IInterface,String)
unsafe extern "C" fn release_local(context: *mut c_void) { drop(Box::from_raw(context.cast::<LocalContext>())); }
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn release_peer(context: *mut c_void) { drop(Box::from_raw(context.cast::<Arc<OrganizerObject>>())); }
// API: C:android.window.TaskOrganizer#<init>(android.window.ITaskOrganizerController,java.util.concurrent.Executor)
unsafe extern "C" fn retain_object(data: *const c_void) { Arc::increment_strong_count(data.cast::<OrganizerObject>()); }
// API: C:android.window.TaskOrganizer#<init>(android.window.ITaskOrganizerController,java.util.concurrent.Executor)
unsafe extern "C" fn release_object(data: *const c_void) { drop(Arc::from_raw(data.cast::<OrganizerObject>())); }
// API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
unsafe extern "C" fn on_transact(context: *mut c_void, code: u32, data: *const c_void,
    _: *mut c_void, status: *mut i32) -> *mut c_void {
    if !(FIRST_CALL_TRANSACTION..=FIRST_CALL_TRANSACTION + 1).contains(&code)
        && !(FIRST_CALL_TRANSACTION + 4..=FIRST_CALL_TRANSACTION + 7).contains(&code) {
        *status = binder::StatusCode::UNKNOWN_TRANSACTION as i32; return std::ptr::null_mut();
    }
    let Some(parcel) = BorrowedParcel::from_raw(data.cast_mut().cast()) else {
        return boundary("TaskOrganizer request Parcel is absent").into_owned_handle();
    };
    finished((|| {
        if code < FIRST_CALL_TRANSACTION + 4 {
            // Generated readTypedObject(StartingWindowInfo/StartingWindowRemovalInfo.CREATOR).
            let present = native_binder_death::proxy::read_int(&parcel) != 0;
            let event = if code == FIRST_CALL_TRANSACTION {
                Event::AddStarting(present.then(|| StartingWindowInfo::read_from_parcel(&parcel)).transpose()?)
            } else {
                Event::RemoveStarting(present.then(|| StartingWindowRemovalInfo::read_from_parcel(&parcel)
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)).transpose()?)
            };
            native_binder_failure_sdk::enforce_no_data_avail(&parcel)?;
            return (*context.cast::<Arc<OrganizerObject>>()).invoke(event);
        }
        let info = crate::native_activity_task_manager_framework::task_info_parcel::read_typed(&parcel)?;
        let event = match code - FIRST_CALL_TRANSACTION {
            4 => {
                let leash = if native_binder_death::proxy::read_int(&parcel) != 0 {
                    let leash = SurfaceControl::new_uninitialized(); leash.read_from_parcel(Some(&parcel))?; Some(leash)
                } else { None };
                Event::Appeared(info, leash)
            },
            5 => Event::Vanished(info), 6 => Event::Info(info), 7 => Event::Back(info),
            _ => unreachable!("original known method"),
        };
        native_binder_failure_sdk::enforce_no_data_avail(&parcel)?;
        (*context.cast::<Arc<OrganizerObject>>()).invoke(event)
    })())
}

pub(in crate::native_activity_task_manager_framework) fn task_info_loan(info: &Arc<RunningTaskInfo>) -> TaskInfoLoan {
    TaskInfoLoan { object: unsafe { SharedReference::from_owned(Reference::from_class_parts(Arc::into_raw(info.clone()).cast(), retain_info, release_info, native_application_abi::ReferenceClass::TASK_INFO)) },
        task_id: info_task_id, display_id: info_display_id, parent_task_id: info_parent_task_id,
        windowing_mode: info_windowing_mode, top_activity_type: info_top_activity_type,
        is_visible: info_visible, is_visible_requested: info_visible_requested,
        supports_multi_window: info_supports_multi_window, is_focused: info_focused,
        is_running: info_running, has_compat_ui: info_has_compat_ui,
        equals_compat_ui: info_equals_compat_ui, locus: info_locus, cookie_count: info_cookie_count,
        cookie: info_cookie, base_intent_string: info_intent_string, base_package: info_base_package,
        bounds_string: info_bounds_string, position_in_parent: info_position_in_parent,
        real_activity_present: info_real_activity_present,
        activity_type: info_activity_type, display_windowing_mode: info_display_windowing_mode,
        top_activity_in_size_compat: info_top_activity_in_size_compat,
        token: info_token, configuration: info_configuration, user_id: info_user_id,
        last_active_time: info_last_active_time,
        background_color: info_background_color, description_label: info_description_label,
        primary_color: info_primary_color, description_icon_filename: info_description_icon_filename,
        description_memory_icon: info_description_memory_icon,
        base_component: info_base_component,
        base_intent_package: info_base_intent_package,
        object_token:info.object_token.as_raw() }
}
// API: F:android.app.TaskInfo#userId
unsafe extern "C" fn info_user_id(data: *const c_void) -> i32 {
    info(data).user_id
}

// API: F:android.app.TaskInfo#lastActiveTime
unsafe extern "C" fn info_last_active_time(data: *const c_void) -> i64 {
    info(data).last_active_time
}

// API: F:android.app.TaskInfo#taskDescription, M:android.app.ActivityManager.TaskDescription#getBackgroundColor()
unsafe extern "C" fn info_background_color(data: *const c_void) -> i32 {
    info(data).task_description.background_color()
}

// API: F:android.app.TaskInfo#taskDescription, M:android.app.ActivityManager.TaskDescription#getPrimaryColor()
unsafe extern "C" fn info_primary_color(data: *const c_void) -> i32 {
    info(data).task_description.primary_color()
}

// API: F:android.app.TaskInfo#taskDescription, M:android.app.ActivityManager.TaskDescription#getIconFilename()
unsafe extern "C" fn info_description_icon_filename(data: *const c_void, receive: TextReceiver,
    output: *mut c_void) {
    send_text(info(data).task_description.icon_filename().as_deref(), receive, output);
}

// API: F:android.app.TaskInfo#taskDescription, M:android.app.ActivityManager.TaskDescription#getInMemoryIcon()
unsafe extern "C" fn info_description_memory_icon(data: *const c_void, output: *mut Reference,
    present: *mut bool) -> *mut c_void {
    finished((|| {
        let bitmap = info(data).task_description.in_memory_icon()?;
        present.write(bitmap.is_some());
        if let Some(bitmap) = bitmap { output.write(bitmap.as_reference()); }
        Ok(())
    })())
}

// API: F:android.app.TaskInfo#baseIntent, M:android.content.Intent#getComponent()
unsafe extern "C" fn info_base_component(data: *const c_void, output: *mut Reference) -> bool {
    let Some(component) = &info(data).base_intent.value.component else { return false; };
    output.write(crate::native_intent::component_reference::ComponentReference::from_component_name(component)
        .into_reference());
    true
}

// API: F:android.app.TaskInfo#taskDescription, M:android.app.ActivityManager.TaskDescription#getLabel()
unsafe extern "C" fn info_description_label(data: *const c_void, receive: TextReceiver,
    output: *mut c_void) {
    let label = info(data).task_description.label();
    if let Some(label) = &label {
        receive(output, label.as_ptr(), label.len(), true);
    } else {
        receive(output, std::ptr::null(), 0, false);
    }
}

// API: F:android.app.TaskInfo#baseIntent, M:android.content.ComponentName#getPackageName(), M:android.content.Intent#getPackage(), M:android.content.Intent#getComponent()
unsafe extern "C" fn info_base_intent_package(data: *const c_void, receive: TextReceiver,
    output: *mut c_void) {
    let intent = &info(data).base_intent.value;
    let package = intent.component.as_ref().map(|component| component.package_name())
        .or(intent.package_name.as_deref()).map(|value| value.to_utf16_vec());
    send_text(package.as_deref(), receive, output);
}

// API: F:android.app.TaskInfo#token
unsafe extern "C" fn info_token(data: *const c_void, output: *mut Reference) {
    output.write(info(data).token.as_reference());
}
// API: F:android.app.TaskInfo#configuration
unsafe extern "C" fn info_configuration(data: *const c_void,
    output: *mut crate::native_configuration::ConfigurationSdkReference) {
    output.write(info(data).configuration.sdk_reference());
}
// API: F:android.app.TaskInfo#realActivity
unsafe extern "C" fn info_real_activity_present(data: *const c_void) -> bool { info(data).real_activity.is_some() }
// API: F:android.app.TaskInfo#positionInParent
unsafe extern "C" fn info_position_in_parent(data: *const c_void, output: *mut crate::native_graphics_point_sdk::PointLoan) {
    output.write(crate::native_graphics_point_client::object_loan::loan(&info(data).position_in_parent));
}
unsafe fn info<'a>(data: *const c_void) -> &'a RunningTaskInfo { &*data.cast::<RunningTaskInfo>() }
pub(in crate::native_activity_task_manager_framework) unsafe fn task_info_from_reference(value: &Reference) -> Result<Arc<RunningTaskInfo>, CallbackFailure> {
    check(value, native_application_abi::ReferenceClass::TASK_INFO)?;
    retain_info(value.as_ptr()); Ok(Arc::from_raw(value.as_ptr().cast()))
}
/// # Safety
/// The canonical TaskInfo reference from this same allocating owner remains
/// live through this original field read; no TaskInfo is copied or re-parsed.
// API: F:android.app.TaskInfo#taskId
#[no_mangle]
pub unsafe extern "C" fn native_task_info_sdk_task_id(value:*const Reference,out:*mut i32)->*mut c_void {
    finished((||{let value=value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        out.write(task_info_from_reference(value)?.task_id);Ok(())})())
}

/// # Safety
/// The calling SDK supplies the live Parcel containing a typed RunningTaskInfo.
// API: F:android.app.ActivityManager.RunningTaskInfo#CREATOR
#[no_mangle]
pub unsafe extern "C" fn native_running_task_info_sdk_read_typed(parcel: *const c_void,
    output: *mut TaskInfoLoan, present: *mut bool) -> *mut c_void {
    finished((|| {
        let parcel = BorrowedParcel::from_raw(parcel.cast_mut().cast())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let value = crate::native_activity_task_manager_framework::task_info_parcel::read_typed(&parcel)?;
        *present = value.is_some();
        if let Some(value) = value { output.write(task_info_loan(&value)); }
        Ok(())
    })())
}

/// # Safety
/// The SDK retains its Framework task snapshot and the output Parcel through this call.
// API: M:android.app.ActivityManager.RunningTaskInfo#writeToParcel(android.os.Parcel,int)
#[no_mangle]
pub unsafe extern "C" fn native_running_task_info_sdk_write(value: *const Reference,
    parcel: *mut c_void, flags: i32) -> *mut c_void {
    finished((|| {
        let value = value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let value = task_info_from_reference(value)?;
        let mut parcel = BorrowedParcel::from_raw(parcel.cast())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        crate::native_activity_task_manager_framework::task_info_parcel::write(&value, &mut parcel, flags)
    })())
}
// API: F:android.app.TaskInfo#taskId
unsafe extern "C" fn retain_info(data: *const c_void) { Arc::increment_strong_count(data.cast::<RunningTaskInfo>()); }
// API: F:android.app.TaskInfo#taskId
unsafe extern "C" fn release_info(data: *const c_void) { drop(Arc::from_raw(data.cast::<RunningTaskInfo>())); }
// API: F:android.app.TaskInfo#taskId
unsafe extern "C" fn info_task_id(data: *const c_void) -> i32 { info(data).task_id }
// API: F:android.app.TaskInfo#displayId
unsafe extern "C" fn info_display_id(data: *const c_void) -> i32 { info(data).display_id }
// API: F:android.app.TaskInfo#parentTaskId
unsafe extern "C" fn info_parent_task_id(data: *const c_void) -> i32 { info(data).parent_task_id }
// API: M:android.app.TaskInfo#getWindowingMode()
unsafe extern "C" fn info_windowing_mode(data: *const c_void) -> i32 {
    info(data).configuration.with_fields_mut(|configuration| configuration.window.windowing_mode)
}
// API: F:android.app.TaskInfo#topActivityType
unsafe extern "C" fn info_top_activity_type(data: *const c_void) -> i32 { info(data).top_activity_type }
// API: M:android.app.TaskInfo#getActivityType()
unsafe extern "C" fn info_activity_type(data: *const c_void) -> i32 {
    info(data).configuration.with_fields_mut(|configuration| configuration.window.activity_type)
}
// API: M:android.app.WindowConfiguration#getDisplayWindowingMode()
unsafe extern "C" fn info_display_windowing_mode(data: *const c_void) -> i32 {
    info(data).configuration.with_fields_mut(|configuration| configuration.window.display_windowing_mode)
}
// API: F:android.app.TaskInfo#isVisible
unsafe extern "C" fn info_visible(data: *const c_void) -> bool { info(data).is_visible }
// API: F:android.app.TaskInfo#isVisibleRequested
unsafe extern "C" fn info_visible_requested(data: *const c_void) -> bool {
    info(data).is_visible_requested
}
// API: F:android.app.TaskInfo#supportsMultiWindow
unsafe extern "C" fn info_supports_multi_window(data: *const c_void) -> bool {
    info(data).supports_multi_window
}
// API: F:android.app.TaskInfo#isFocused
unsafe extern "C" fn info_focused(data: *const c_void) -> bool { info(data).is_focused }
// API: F:android.app.TaskInfo#isRunning
unsafe extern "C" fn info_running(data: *const c_void) -> bool { info(data).is_running }
// API: M:android.app.TaskInfo#hasCompatUI()
unsafe extern "C" fn info_has_compat_ui(data: *const c_void) -> bool { info(data).has_compat_ui() }
// API: F:android.app.TaskInfo#topActivityInSizeCompat
unsafe extern "C" fn info_top_activity_in_size_compat(data: *const c_void) -> bool {
    info(data).top_activity_in_size_compat
}
// API: M:android.app.TaskInfo#equalsForCompatUi(android.app.TaskInfo)
unsafe extern "C" fn info_equals_compat_ui(data: *const c_void, other: *const Reference, output: *mut bool) -> *mut c_void {
    finished((|| { let other = other.as_ref().map(|other| task_info_from_reference(other)).transpose()?;
        output.write(other.as_ref().map_or(false, |other| info(data).equals_for_compat_ui(other))); Ok(()) })())
}
// API: F:android.app.TaskInfo#mTopActivityLocusId
unsafe extern "C" fn info_locus(data: *const c_void, receive: TextReceiver, output: *mut c_void) {
    send_text(info(data).top_activity_locus_id.as_deref(), receive, output)
}
// API: F:android.app.TaskInfo#launchCookies
unsafe extern "C" fn info_cookie_count(data: *const c_void) -> usize { info(data).launch_cookies.len() }
// API: F:android.app.TaskInfo#launchCookies
unsafe extern "C" fn info_cookie(data: *const c_void, index: usize, output: *mut CookieLoan) -> *mut c_void {
    finished((|| {
        let cookie = info(data).launch_cookies.get(index).ok_or_else(|| boundary("TaskInfo launchCookies index outside actual list"))?;
        output.write(cookie_loan(cookie.clone())); Ok(())
    })())
}
fn cookie_loan(cookie: SpIBinder) -> CookieLoan {
    CookieLoan { object: unsafe { SharedReference::from_owned(Reference::from_class_parts( Arc::into_raw(Arc::new(cookie)).cast(), retain_cookie,
        release_cookie, native_application_abi::ReferenceClass::TASK_COOKIE)) }, equals: cookie_equals, hash_code: cookie_hash, object_string: cookie_string }
}
/// Original new Binder() evaluated before ShellTaskOrganizer's pending-cookie map put.
/// # Safety
/// Output is writable and adopts the same resident Framework Binder loan once.
// API: C:android.os.Binder#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_task_organizer_sdk_launch_cookie_new(output: *mut CookieLoan) -> *mut c_void {
    finished((|| {
        let binder = binder::unstable_api::new_spibinder(crate::native_framework_binder::new_plain_token_handle().cast())
            .ok_or_else(|| native_binder_failure_sdk::status_to_callback_failure(binder::StatusCode::NO_MEMORY.into()))?;
        output.write(cookie_loan(binder)); Ok(())
    })())
}
/// Original TaskOrganizer.createRootTask's final controller and actual nullable cookie.
/// # Safety
/// Organizer and cookie are issued by this allocating owner and remain live until return.
// API: M:android.window.TaskOrganizer#createRootTask(int,int,android.os.IBinder,boolean)
#[no_mangle]
pub unsafe extern "C" fn native_task_organizer_sdk_create_root_task(value: *const Reference,
    display_id: i32, mode: i32, cookie: *const Reference, remove: bool) -> *mut c_void {
    finished((|| {
        let object = OrganizerObject::from_reference(value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let cookie = cookie.as_ref().map(|cookie| {
            check(cookie, native_application_abi::ReferenceClass::TASK_COOKIE)?;
            Ok::<_, CallbackFailure>(cookie.as_ptr().cast::<SpIBinder>().as_ref().expect("checked cookie reference"))
        }).transpose()?;
        let controller = object.controller.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        controller.create_root_task(display_id, mode, cookie, remove)
    })())
}
// API: F:android.app.TaskInfo#launchCookies
unsafe extern "C" fn retain_cookie(data: *const c_void) { Arc::increment_strong_count(data.cast::<SpIBinder>()); }
// API: F:android.app.TaskInfo#launchCookies
unsafe extern "C" fn release_cookie(data: *const c_void) { drop(Arc::from_raw(data.cast::<SpIBinder>())); }
// API: M:java.lang.Object#equals(Object)
unsafe extern "C" fn cookie_equals(data: *const c_void, other: *const Reference, output: *mut bool) -> *mut c_void {
    finished((|| { let other = other.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        check(other, native_application_abi::ReferenceClass::TASK_COOKIE)?;
        output.write(*data.cast::<SpIBinder>() == *other.as_ptr().cast::<SpIBinder>()); Ok(()) })())
}
// API: M:java.lang.Object#hashCode()
unsafe extern "C" fn cookie_hash(data: *const c_void) -> i32 {
    native_binder_death::object_identity_hash_code(&*data.cast::<SpIBinder>())
}
// API: M:java.lang.Object#toString()
unsafe extern "C" fn cookie_string(data: *const c_void, receive: TextReceiver, output: *mut c_void) -> *mut c_void {
    finished((|| {
        let binder = &*data.cast::<SpIBinder>();
        // The Task's cookies may come from a remote producer or an arbitrary local
        // Binder subclass. Only the original remote proxy's inherited virtual is
        // established here; do not invent a local class from the descriptor.
        let text = cookie_virtual_string(binder)?;
        send_text(Some(&text), receive, output); Ok(())
    })())
}
fn cookie_virtual_string(binder: &SpIBinder) -> Result<Vec<u16>, CallbackFailure> {
    if crate::native_framework_binder::is_original_plain_binder(binder) {
        // The allocating Framework Binder owner proved this exact plain-Binder
        // representation above; the borrowed Binder remains live for this call.
        Ok(unsafe { native_binder_death::plain_binder_object_to_string_utf16(binder) })
    } else {
        native_binder_death::binder_proxy_object_to_string_utf16(binder)
            .ok_or_else(|| boundary("TaskInfo local launch-cookie Reference.toString producer is not paired"))
    }
}
/// Original TaskInfo.toString on this same retained Framework snapshot.
/// # Safety
/// value is the same TaskInfo issuer; receive/output are borrowed synchronously.
// API: M:java.lang.Object#toString()
#[no_mangle]
pub unsafe extern "C" fn native_task_info_sdk_to_string(value: *const Reference,
    receive: TextReceiver, output: *mut c_void) -> *mut c_void {
    finished((|| {
        let value = value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        check(value, native_application_abi::ReferenceClass::TASK_INFO)?;
        let text = format_task_info(info(value.as_ptr()))?;
        send_text(Some(&text), receive, output); Ok(())
    })())
}

pub(in crate::native_activity_task_manager_framework) fn format_task_info(task: &RunningTaskInfo) -> Result<Vec<u16>, CallbackFailure> {
    task.java_to_string(|activity| {
        let hash = ((Arc::as_ptr(activity) as usize >> 3) & 0x7fff_ffff) as u32;
        let name = lock(activity).class_name.clone();
        Ok(format!("ActivityInfo{{{hash:x} {name}}}").to_utf16_vec())
    }, cookie_virtual_string, |state| {
        let message = format!("Unexpected camera compat control state: {state}").to_utf16_vec();
        // The original String units are live through construction. Adopt
        // the constructor's returned failure exactly once.
        unsafe {
            native_core_oj::native_throwable_sdk::constructor_failure(
                native_core_oj::native_throwable_sdk_owner::assertion_error_string(&message))
        }
    })
}
// API: M:java.lang.Object#toString()
unsafe extern "C" fn info_intent_string(data: *const c_void, receive: TextReceiver, output: *mut c_void) {
    send_text(Some(&info(data).base_intent.value.to_string().to_utf16_vec()), receive, output)
}
// API: M:android.content.ComponentName#getPackageName()
unsafe extern "C" fn info_base_package(data: *const c_void, receive: TextReceiver, output: *mut c_void) {
    let text = info(data).base_activity.as_ref().map(|value| value.package_name().to_utf16_vec());
    send_text(text.as_deref(), receive, output)
}
// API: M:java.lang.Object#toString()
unsafe extern "C" fn info_bounds_string(data: *const c_void, receive: TextReceiver, output: *mut c_void) {
    let configuration = &info(data).configuration;
    let left = configuration.with_fields_mut(|value| value.window.bounds.left);
    let top = configuration.with_fields_mut(|value| value.window.bounds.top);
    let right = configuration.with_fields_mut(|value| value.window.bounds.right);
    let bottom = configuration.with_fields_mut(|value| value.window.bounds.bottom);
    send_text(Some(&format!("Rect({left}, {top} - {right}, {bottom})").to_utf16_vec()), receive, output)
}
unsafe fn send_text(value: Option<&[u16]>, receive: TextReceiver, output: *mut c_void) {
    receive(output, value.map_or(std::ptr::null(), <[u16]>::as_ptr), value.map_or(0, <[u16]>::len), value.is_some());
}
fn appeared_loan(value: &Arc<TaskAppearedInfo>) -> AppearedLoan {
    AppearedLoan { object: unsafe { SharedReference::from_owned(Reference::from_raw_parts(Arc::into_raw(value.clone()).cast(), retain_appeared, release_appeared)) },
        info: appeared_info, leash: appeared_leash }
}
// API: M:android.window.TaskAppearedInfo#getTaskInfo()
unsafe extern "C" fn retain_appeared(data: *const c_void) { Arc::increment_strong_count(data.cast::<TaskAppearedInfo>()); }
// API: M:android.window.TaskAppearedInfo#getTaskInfo()
unsafe extern "C" fn release_appeared(data: *const c_void) { drop(Arc::from_raw(data.cast::<TaskAppearedInfo>())); }
// API: M:android.window.TaskAppearedInfo#getTaskInfo()
unsafe extern "C" fn appeared_info(data: *const c_void, output: *mut TaskInfoLoan, present: *mut bool) {
    let value = &*data.cast::<TaskAppearedInfo>(); present.write(value.info.is_some());
    if let Some(value) = &value.info { output.write(task_info_loan(value)); }
}
// API: M:android.window.TaskAppearedInfo#getLeash()
unsafe extern "C" fn appeared_leash(data: *const c_void, output: *mut Reference, present: *mut bool) {
    let value = &*data.cast::<TaskAppearedInfo>(); present.write(value.leash.is_some());
    if let Some(value) = &value.leash { output.write(value.as_reference()); }
}
type TaskList = Mutex<Vec<Arc<TaskAppearedInfo>>>;
// API: M:android.window.TaskOrganizer#registerOrganizer()
unsafe extern "C" fn retain_list(data: *const c_void) { Arc::increment_strong_count(data.cast::<TaskList>()); }
// API: M:android.window.TaskOrganizer#registerOrganizer()
unsafe extern "C" fn release_list(data: *const c_void) { drop(Arc::from_raw(data.cast::<TaskList>())); }
// API: M:android.window.TaskOrganizer#registerOrganizer()
unsafe extern "C" fn list_length(data: *const c_void) -> usize { lock(&*data.cast::<TaskList>()).len() }
// API: M:android.window.TaskOrganizer#registerOrganizer()
unsafe extern "C" fn list_element(data: *const c_void, index: usize, output: *mut AppearedLoan) -> *mut c_void {
    finished((|| { let value = lock(&*data.cast::<TaskList>()).get(index).cloned()
        .ok_or_else(|| boundary("TaskOrganizer actual returned list index out of bounds"))?;
        output.write(appeared_loan(&value)); Ok(()) })())
}
// API: C:android.window.TaskOrganizer#<init>(android.window.ITaskOrganizerController,java.util.concurrent.Executor)
#[no_mangle]
pub unsafe extern "C" fn native_task_organizer_sdk_new(callbacks: *const Callbacks, source: *const SourceBinding,
    output: *mut SharedReference) -> *mut c_void {
    finished((|| { let callbacks = callbacks.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let source = source.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let reference = OrganizerObject::new(callbacks, source)?.as_reference();
        // The same synchronized Binder owner and callback lease can retire on a Binder thread.
        output.write(SharedReference::from_owned(reference));
        Ok(()) })())
}
// API: M:android.window.TaskOrganizer#registerOrganizer()
#[no_mangle]
pub unsafe extern "C" fn native_task_organizer_sdk_register(value: *const Reference, output: *mut ListLoan) -> *mut c_void {
    finished((|| { let owner = OrganizerObject::from_reference(value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        output.write(owner.register()?); Ok(()) })())
}
// API: M:android.window.TaskOrganizer#unregisterOrganizer()
#[no_mangle]
pub unsafe extern "C" fn native_task_organizer_sdk_unregister(value: *const Reference) -> *mut c_void {
    finished((|| { OrganizerObject::from_reference(value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?.unregister() })())
}
// API: C:android.window.TaskAppearedInfo#<init>(android.app.ActivityManager.RunningTaskInfo,android.view.SurfaceControl)
#[no_mangle]
pub unsafe extern "C" fn native_task_organizer_sdk_appeared_new(info: *const Reference, leash: *const Reference,
    output: *mut AppearedLoan) -> *mut c_void {
    finished((|| { let info = info.as_ref().map(|value| task_info_from_reference(value)).transpose()?;
        let leash = leash.as_ref().map(|value| SurfaceControl::from_borrowed_reference(value)).transpose()?;
        output.write(appeared_loan(&Arc::new(TaskAppearedInfo { info, leash }))); Ok(()) })())
}
fn nullable<T>(value: Option<&T>) -> *const T { value.map_or(std::ptr::null(), |value| value as *const T) }
fn bytes(value: &str) -> Bytes { Bytes { data: value.as_ptr(), length: value.len() } }
fn check(value: &Reference, class: native_application_abi::ReferenceClass) -> Result<(), CallbackFailure> {
    if !value.has_class(class) {
        Err(boundary("TaskOrganizer API Reference has another allocating issuer"))
    } else { Ok(()) }
}
/// Original WCT.hashCode on the unchanged Frame wrapper/Binder allocation.
/// # Safety
/// value borrows this same owner's live WCT reference and output is writable.
// API: M:android.window.WindowContainerToken#hashCode()
#[no_mangle]
pub unsafe extern "C" fn native_window_container_token_sdk_hash_code(value: *const Reference,
    output: *mut i32) -> *mut c_void {
    finished((|| {
        let value = value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let token = crate::native_window_container_token_client::WindowContainerToken::from_borrowed_reference(value)?;
        output.write(token.hash_code_original()?);
        Ok(())
    })())
}
fn complete(value: *mut c_void) -> Result<(), CallbackFailure> {
    if value.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(value) }) }
}
fn finished(value: Result<(), CallbackFailure>) -> *mut c_void { value.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle) }
fn boundary(message: &'static str) -> CallbackFailure { CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message)) }
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> { value.lock().unwrap_or_else(std::sync::PoisonError::into_inner) }
extern "C" {
    fn native_binder_sdk_new_attached_rooted(implementation: Implementation, source: *const Reference,
        descriptor: Bytes, class: Bytes, methods: *const Method, count: usize, requesting_sid: bool,
        declaration:*const native_binder_constructor_abi::Declaration,
        logical_out:*mut Reference) -> ConstructorResult;
}

