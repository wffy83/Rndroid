// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! TaskStackListener's original resident Framework Stub and ITaskStackListener wire.
//! ATMS owns registration/policy; this owner preserves same-process object arguments.
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
#[cfg(native_framework_libcore)]
use crate::native_binder_failure_sdk;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::{SpIBinder, WpIBinder, StatusCode};
use binder::binder_impl::{BorrowedParcel, FIRST_CALL_TRANSACTION, FLAG_ONEWAY};
use native_application_abi::{Reference, SourceBinding};
use native_binder_constructor_abi::{Bytes, Implementation, Method, Result as ConstructorResult};
use native_framework_binder_client::LocalInterface;
use native_handler_runtime::CallbackFailure;
use crate::native_intent::component_reference::ComponentReference;
use crate::native_task_stack_listener_sdk::Callbacks;
use crate::native_activity_task_manager_framework::task_organizer::RunningTaskInfo;
use std::{ffi::c_void, sync::{Arc, Mutex, MutexGuard, atomic::{AtomicBool, Ordering}}};
const DESCRIPTOR: &str = "android.app.ITaskStackListener";
const NAMES: [&str; 25] = ["onTaskStackChanged", "onActivityPinned", "onActivityUnpinned",
    "onActivityRestartAttempt", "onActivityForcedResizable", "onActivityDismissingDockedTask",
    "onActivityLaunchOnSecondaryDisplayFailed", "onActivityLaunchOnSecondaryDisplayRerouted",
    "onTaskCreated", "onTaskRemoved", "onTaskMovedToFront", "onTaskDescriptionChanged",
    "onActivityRequestedOrientationChanged", "onTaskRemovalStarted", "onTaskProfileLocked",
    "onTaskSnapshotChanged", "onBackPressedOnTaskRoot", "onTaskDisplayChanged",
    "onRecentTaskListUpdated", "onRecentTaskListFrozenChanged", "onTaskFocusChanged",
    "onTaskRequestedOrientationChanged", "onActivityRotation", "onTaskMovedToBack", "onLockTaskModeChanged"];

/// Only events with actual current TaskChangeNotificationController producers.
#[derive(Clone)]
pub enum Event {
    /// onActivityRestartAttempt, with home visibility, cleared task and target visibility.
    ActivityRestartAttempt(Option<Arc<RunningTaskInfo>>, bool, bool, bool),
    /// onActivityForcedResizable with a nullable package name, task ID and reason.
    ActivityForcedResizable(Option<Vec<u16>>, i32, i32),
    /// onTaskStackChanged.
    StackChanged,
    /// onRecentTaskListUpdated.
    RecentUpdated,
    /// onRecentTaskListFrozenChanged.
    RecentFrozen(bool),
    /// onActivityRotation.
    ActivityRotation(i32),
    /// onTaskCreated with its nullable actual ComponentName.
    Created(i32, Option<ComponentReference>),
    /// onTaskRemoved.
    Removed(i32),
    /// onTaskMovedToFront, preserving nullable Parcel inputs until original dereference.
    Front(Option<Arc<RunningTaskInfo>>),
    /// onTaskDescriptionChanged.
    Description(Option<Arc<RunningTaskInfo>>),
    /// onTaskRemovalStarted's inherited deprecated-method delegation.
    RemovalStarted(Option<Arc<RunningTaskInfo>>),
    /// onTaskSnapshotChanged with a same-owner allocation or original Parcelled HardwareBuffer.
    SnapshotChanged(i32, Option<Arc<crate::native_activity_task_manager_framework::task_snapshot::TaskSnapshot>>),
    /// onTaskFocusChanged's inherited default.
    Focus(i32, bool),
    /// onActivityRequestedOrientationChanged with the original task and request integers.
    ActivityRequestedOrientation(i32, i32),
    /// onTaskRequestedOrientationChanged's inherited default.
    RequestedOrientation(i32, i32),
    /// onTaskMovedToBack's inherited default.
    Back(Option<Arc<RunningTaskInfo>>),
}
impl Event {
    fn ordinal(&self) -> u32 {
        match self { Self::StackChanged => 0, Self::ActivityRestartAttempt(..) => 3,
            Self::ActivityForcedResizable(..) => 4,
            Self::Created(..) => 8, Self::Removed(_) => 9,
            Self::Front(_) => 10, Self::Description(_) => 11, Self::ActivityRequestedOrientation(..) => 12, Self::RemovalStarted(_) => 13,
            Self::SnapshotChanged(..) => 15, Self::RecentUpdated => 18, Self::Focus(..) => 20, Self::RequestedOrientation(..) => 21,
            Self::RecentFrozen(_) => 19, Self::ActivityRotation(_) => 22, Self::Back(_) => 23 }
    }
    fn write(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), CallbackFailure> {
        use native_binder_death::proxy;
        let int = |parcel: &mut BorrowedParcel<'_>, value| proxy::write_int(parcel, value)
            .map_err(native_binder_failure_sdk::status_to_callback_failure);
        match self {
            Self::StackChanged | Self::RecentUpdated => Ok(()),
            Self::ActivityRestartAttempt(task, home_visible, cleared, visible) => {
                int(parcel, i32::from(task.is_some()))?;
                if let Some(task) = task { crate::native_activity_task_manager_framework::task_info_parcel::write(task, parcel, 0)?; }
                int(parcel, i32::from(*home_visible))?;
                int(parcel, i32::from(*cleared))?;
                int(parcel, i32::from(*visible))
            }
            Self::ActivityForcedResizable(package, task_id, reason) => {
                proxy::write_string16(parcel, package.as_deref())
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                int(parcel, *task_id)?;
                int(parcel, *reason)
            }
            Self::Removed(id) => int(parcel, *id),
            Self::RecentFrozen(frozen) => int(parcel, i32::from(*frozen)),
            Self::ActivityRotation(display) => int(parcel, *display),
            Self::SnapshotChanged(id, snapshot) => {
                int(parcel, *id)?;
                crate::native_activity_task_manager_framework::task_snapshot::TaskSnapshot::write_nullable(snapshot.as_deref(), parcel)
            },
            Self::Created(id, component) => {
                int(parcel, *id)?; int(parcel, i32::from(component.is_some()))?;
                if let Some(component) = component { component.write_to_parcel(parcel)?; }
                Ok(())
            },
            Self::Front(info) | Self::Description(info) | Self::RemovalStarted(info) | Self::Back(info) => {
                int(parcel, i32::from(info.is_some()))?;
                if let Some(info) = info { crate::native_activity_task_manager_framework::task_info_parcel::write(info, parcel, 0)?; }
                Ok(())
            },
            Self::Focus(id, focused) => { int(parcel, *id)?; int(parcel, i32::from(*focused)) },
            Self::ActivityRequestedOrientation(id, orientation) | Self::RequestedOrientation(id, orientation) => {
                int(parcel, *id)?; int(parcel, *orientation)
            },
        }
    }
    fn read(code: u32, parcel: &BorrowedParcel<'_>) -> Result<Self, CallbackFailure> {
        use native_binder_death::proxy::read_int;
        Ok(match code {
            0 => Self::StackChanged, 18 => Self::RecentUpdated,
            3 => Self::ActivityRestartAttempt(crate::native_activity_task_manager_framework::task_info_parcel::read_typed(parcel)?,
                read_int(parcel) != 0, read_int(parcel) != 0, read_int(parcel) != 0),
            4 => Self::ActivityForcedResizable(native_binder_death::proxy::read_string16(parcel),
                read_int(parcel), read_int(parcel)),
            19 => Self::RecentFrozen(read_int(parcel)!=0),
            22 => Self::ActivityRotation(read_int(parcel)),
            8 => {
                let id = read_int(parcel);
                let component = if read_int(parcel) != 0 { Some(ComponentReference::read_from_parcel(parcel)?) } else { None };
                Self::Created(id, component)
            },
            9 => Self::Removed(read_int(parcel)),
            10 => Self::Front(crate::native_activity_task_manager_framework::task_info_parcel::read_typed(parcel)?),
            11 => Self::Description(crate::native_activity_task_manager_framework::task_info_parcel::read_typed(parcel)?),
            13 => Self::RemovalStarted(crate::native_activity_task_manager_framework::task_info_parcel::read_typed(parcel)?),
            15 => Self::SnapshotChanged(read_int(parcel),
                crate::native_activity_task_manager_framework::task_snapshot::TaskSnapshot::read_nullable(parcel)?.map(Arc::new)),
            20 => Self::Focus(read_int(parcel), read_int(parcel) != 0),
            12 => Self::ActivityRequestedOrientation(read_int(parcel), read_int(parcel)),
            21 => Self::RequestedOrientation(read_int(parcel), read_int(parcel)),
            23 => Self::Back(crate::native_activity_task_manager_framework::task_info_parcel::read_typed(parcel)?),
            _ => return Err(boundary("TaskStackListener event has no current producer")),
        })
    }
}
struct OutwardRoot { _object: Reference, _source: Reference }
fn combined_root(object: Reference, source: Reference) -> Reference {
    unsafe { Reference::from_raw_parts( Arc::into_raw(Arc::new(OutwardRoot { _object: object, _source: source })).cast(),
        retain_root, release_root ) }
}
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn retain_root(data: *const c_void) { Arc::increment_strong_count(data.cast::<OutwardRoot>()); }
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn release_root(data: *const c_void) { drop(Arc::from_raw(data.cast::<OutwardRoot>())); }
struct ListenerObject {
    callbacks: Callbacks, source: SourceBinding, peer: Mutex<Option<WpIBinder>>,
    declaring_class: String,
    is_remote: AtomicBool,
}
impl ListenerObject {
    fn root(&self) -> Result<Reference, CallbackFailure> {
        let source = self.source.rooted().ok_or_else(|| boundary("TaskStackListener source retired"))?;
        let mut output = std::mem::MaybeUninit::uninit();
        complete(unsafe { (self.callbacks.root)(self.callbacks.object.as_ptr(), output.as_mut_ptr()) })?;
        Ok(combined_root(unsafe { output.assume_init() }, source))
    }
    fn as_binder(self: &Arc<Self>) -> Result<SpIBinder, CallbackFailure> {
        let root = self.root()?;
        let mut peer = lock(&self.peer);
        if let Some(binder) = peer.as_ref().and_then(WpIBinder::promote) { return Ok(binder); }
        let traces: Vec<_> = NAMES.iter().map(|name| format!("AIDL::java::ITaskStackListener::{name}::server")).collect();
        let methods: Vec<_> = NAMES.iter().zip(&traces).enumerate().map(|(index, (name, trace))|
            Method { code: FIRST_CALL_TRANSACTION + index as u32, name: bytes(name), trace: bytes(trace) }).collect();
        let implementation = Implementation { context: Box::into_raw(Box::new(self.clone())).cast(),
            release: release_peer, on_transact };
        let result = unsafe { native_binder_sdk_new_attached_rooted(implementation, &root, bytes(DESCRIPTOR),
            bytes(&self.declaring_class), methods.as_ptr(), methods.len(), false,std::ptr::null(),std::ptr::null_mut()) };
        complete(result.failure)?;
        let mut binder = unsafe { binder::unstable_api::new_spibinder(result.binder.cast()) }
            .ok_or_else(|| boundary("TaskStackListener constructor omitted its owned carrier"))?;
        let context = Box::new(LocalContext { object: self.clone(), _root: root });
        if !unsafe { native_framework_binder_client::attach_interface(&binder, DESCRIPTOR,
            Box::into_raw(context).cast(), (&LOCAL as *const LocalTable).cast(), release_local) } {
            return Err(boundary("TaskStackListener attachInterface was rejected"));
        }
        *peer = Some(binder.downgrade());
        Ok(binder)
    }
    fn invoke(&self, event: Event) -> Result<(), CallbackFailure> {
        let _root = self.root()?;
        let data = self.callbacks.object.as_ptr();
        let failure = unsafe { match event {
            Event::StackChanged => (self.callbacks.stack_changed)(data),
            Event::ActivityRestartAttempt(info, home_visible, cleared, visible) =>
                match self.callbacks.activity_restart_attempt {
                    Some(callback) => {
                        let loan = info.as_ref().map(crate::native_activity_task_manager_framework::task_organizer_owner::task_info_loan);
                        callback(data, loan.as_ref().map_or(std::ptr::null(), |loan| loan),
                            home_visible, cleared, visible)
                    }
                    None => std::ptr::null_mut(),
                },
            Event::ActivityForcedResizable(package, task_id, reason) =>
                match self.callbacks.activity_forced_resizable {
                    Some(callback) => {
                        let (data_ptr, len) = package.as_ref()
                            .map_or((std::ptr::null(), 0), |units| (units.as_ptr(), units.len()));
                        callback(data, data_ptr, len, task_id, reason)
                    }
                    None => std::ptr::null_mut(),
                },
            Event::RecentUpdated => (self.callbacks.recent_updated)(data),
            Event::RecentFrozen(frozen) => self.callbacks.recent_frozen.map_or(std::ptr::null_mut(),|callback|callback(data,frozen)),
            Event::ActivityRotation(display) => self.callbacks.activity_rotation.map_or(std::ptr::null_mut(),|callback|callback(data,display)),
            Event::ActivityRequestedOrientation(task, orientation) => self.callbacks.activity_requested_orientation
                .map_or(std::ptr::null_mut(), |callback| callback(data, task, orientation)),
            Event::Created(id, component) => (self.callbacks.created)(data, id,
                component.as_ref().map_or(std::ptr::null(), |value| value.as_reference()),
                component.as_ref().map_or(0,|value|value.object_token().as_raw())),
            Event::Removed(id) => (self.callbacks.removed)(data, id),
            Event::Front(info) => {
                let info = info.as_ref().map(crate::native_activity_task_manager_framework::task_organizer_owner::task_info_loan);
                (self.callbacks.front)(data, info.as_ref().map_or(std::ptr::null(), |value| value))
            },
            Event::Description(info) => {
                let info = info.as_ref().map(crate::native_activity_task_manager_framework::task_organizer_owner::task_info_loan);
                (self.callbacks.description)(data, info.as_ref().map_or(std::ptr::null(), |value| value))
            },
            Event::RemovalStarted(info) => {
                // Original TaskStackListener delegates to onTaskRemovalStarted(taskInfo.taskId).
                let _task_id = info.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.task_id;
                std::ptr::null_mut()
            },
            Event::SnapshotChanged(task_id, snapshot) => match self.callbacks.snapshot_changed {
                None => std::ptr::null_mut(),
                Some(callback) => {
                    let loan = snapshot.as_ref().map(crate::native_activity_task_manager_framework::task_snapshot_owner::loan);
                    callback(data, task_id, loan.as_ref().map_or(std::ptr::null(), |value| value))
                }
            },
            // The original inherited methods have genuinely empty bodies.
            Event::Focus(..) | Event::RequestedOrientation(..) | Event::Back(_) => std::ptr::null_mut(),
        }};
        complete(failure)
    }
    fn as_reference(self: &Arc<Self>) -> Reference {
        unsafe { Reference::from_class_parts(Arc::into_raw(self.clone()).cast(), retain_object, release_object, native_application_abi::ReferenceClass::TASK_STACK_LISTENER) }
    }
    unsafe fn from_reference(reference: &Reference) -> Result<Arc<Self>, CallbackFailure> {
        check(reference, native_application_abi::ReferenceClass::TASK_STACK_LISTENER)?;
        retain_object(reference.as_ptr()); Ok(Arc::from_raw(reference.as_ptr().cast()))
    }
}
struct LocalContext { object: Arc<ListenerObject>, _root: Reference }
#[repr(C)]
struct LocalTable {
    invoke: unsafe fn(*mut c_void, Event) -> Result<(), CallbackFailure>,
    set_is_local: unsafe fn(*mut c_void),
}
static LOCAL: LocalTable = LocalTable { invoke: local_invoke, set_is_local: local_set_is_local };
unsafe fn local_invoke(context: *mut c_void, event: Event) -> Result<(), CallbackFailure> {
    (*context.cast::<LocalContext>()).object.invoke(event)
}
unsafe fn local_set_is_local(context: *mut c_void) {
    (&*context.cast::<LocalContext>()).object.is_remote.store(false, Ordering::Relaxed);
}

/// Same ITaskStackListener Binder and its actual local interface when present.
#[derive(Clone)]
pub struct TaskStackListenerReference { binder: SpIBinder, local: Option<Arc<LocalInterface>> }
impl TaskStackListenerReference {
    /// Original Stub.asInterface, without forcing a same-process Parcel copy.
    pub fn from_binder(binder: SpIBinder) -> Self {
        let local = LocalInterface::query(&binder, DESCRIPTOR).map(Arc::new);
        Self { binder, local }
    }
    /// Same Binder key in the original local/remote registration lists.
    pub fn binder(&self) -> &SpIBinder { &self.binder }
    /// Original listener instanceof Binder, not a surrogate process/UID test.
    pub fn is_local_binder(&self) -> bool { self.local.is_some() }
    /// Original TaskStackListener.setIsLocal for actual native subclass instances.
    pub fn set_is_local(&self) {
        if let Some(local) = &self.local { unsafe { (local.table::<LocalTable>().set_is_local)(local.context()); } }
    }
    /// Synchronous local invocation or generated one-way Binder delivery.
    pub fn invoke(&self, event: Event) -> Result<(), CallbackFailure> {
        if let Some(local) = &self.local {
            return unsafe { (local.table::<LocalTable>().invoke)(local.context(), event) };
        }
        let descriptor = DESCRIPTOR.to_utf16_vec();
        native_binder_failure_sdk::transact_with_descriptor(&self.binder, &descriptor,
            FIRST_CALL_TRANSACTION + event.ordinal(), FLAG_ONEWAY, true, |mut parcel| event.write(&mut parcel))
            .map(|_| ()).map_err(|original| original.failure)
    }
}
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn release_peer(context: *mut c_void) { drop(Box::from_raw(context.cast::<Arc<ListenerObject>>())); }
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn release_local(context: *mut c_void) { drop(Box::from_raw(context.cast::<LocalContext>())); }
// API: C:android.app.TaskStackListener#<init>()
unsafe extern "C" fn retain_object(data: *const c_void) { Arc::increment_strong_count(data.cast::<ListenerObject>()); }
// API: C:android.app.TaskStackListener#<init>()
unsafe extern "C" fn release_object(data: *const c_void) { drop(Arc::from_raw(data.cast::<ListenerObject>())); }
// API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
unsafe extern "C" fn on_transact(context: *mut c_void, code: u32, input: *const c_void,
    _: *mut c_void, status: *mut i32) -> *mut c_void {
    let ordinal = code.wrapping_sub(FIRST_CALL_TRANSACTION);
    if ![0, 3, 8, 9, 10, 11, 12, 13, 15, 18, 20, 21, 23].contains(&ordinal) {
        *status = StatusCode::UNKNOWN_TRANSACTION as i32; return std::ptr::null_mut();
    }
    finished((|| {
        let parcel = BorrowedParcel::from_raw(input.cast_mut().cast()).ok_or_else(|| boundary("TaskStackListener request Parcel is absent"))?;
        let event = Event::read(ordinal, &parcel)?;
        // This tree's generated no-argument AIDL methods do not perform EOF enforcement.
        if ordinal != 0 && ordinal != 18 { native_binder_failure_sdk::enforce_no_data_avail(&parcel)?; }
        (*context.cast::<Arc<ListenerObject>>()).invoke(event)
    })())
}
/// Constructs the original Stub/holder and subclass callback state before Shell's getService/Handler.
///
/// # Safety
/// Callback/source pointers borrow valid same-version declarations for this call; all immutable
/// operations retain/release the original subclass object and source through every foreign return.
/// Nonempty declaring-class bytes are readable UTF-8. Output is writable and transfers one owner
/// reference only on success; the caller adopts it once. A nonnull result transfers one owned failure.
// API: C:android.app.TaskStackListener#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_task_stack_listener_sdk_new(callbacks: *const Callbacks,
    source: *const SourceBinding, declaring_class: *const u8, class_length: usize,
    output: *mut Reference, acquire_root: *mut crate::native_task_stack_listener_sdk::AcquireRoot) -> *mut c_void {
    finished((|| {
        let callbacks = callbacks.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let source = source.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if callbacks.object.as_ptr().is_null() { return Err(boundary("TaskStackListener subclass declaration is absent")); }
        let class = if class_length == 0 { &[] } else {
            if declaring_class.is_null() { return Err(boundary("TaskStackListener declaring class bytes are absent")); }
            std::slice::from_raw_parts(declaring_class, class_length)
        };
        let declaring_class = std::str::from_utf8(class).map_err(CallbackFailure::new)?.to_owned();
        // Stub/holder construction precedes Shell subclass getService/Handler construction.
        let owner = Arc::new(ListenerObject { callbacks: callbacks.clone(), source: source.clone(),
            peer: Mutex::new(None), is_remote: AtomicBool::new(true), declaring_class });
        output.write(owner.as_reference()); acquire_root.write(root_reference); Ok(())
    })())
}
// API: C:android.app.TaskStackListener#<init>()
unsafe extern "C" fn root_reference(reference: *const Reference, output: *mut Reference) -> *mut c_void {
    finished((|| {
        let owner = ListenerObject::from_reference(reference.as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        output.write(owner.root()?); Ok(())
    })())
}
// API: M:android.app.ActivityTaskManager#getService()
unsafe extern "C" fn retain_service(data: *const c_void) { Arc::increment_strong_count(data.cast::<crate::native_activity_task_manager_framework::ActivityTaskManager>()); }
// API: M:android.app.ActivityTaskManager#getService()
unsafe extern "C" fn release_service(data: *const c_void) { drop(Arc::from_raw(data.cast::<crate::native_activity_task_manager_framework::ActivityTaskManager>())); }
/// Reads the original nullable IActivityTaskManager Singleton without constructing another authority.
///
/// # Safety
/// Both output slots are writable for this call. Present=true transfers exactly one original service
/// reference, adopted once by the caller; absent/error transfers no output reference. A nonnull
/// result is one owned CallbackFailure, consumed once through the existing shared Runtime.
// API: M:android.app.ActivityTaskManager#getService()
#[no_mangle]
pub unsafe extern "C" fn native_task_stack_listener_sdk_service(output: *mut Reference, present: *mut bool) -> *mut c_void {
    finished((|| {
        let service = crate::native_activity_task_manager_framework::ActivityTaskManager::get_service().map_err(crate::native_activity_task_manager_framework::GetServiceError::into_callback_failure)?;
        present.write(service.is_some());
        if let Some(service) = service {
            output.write(unsafe { Reference::from_class_parts(Arc::into_raw(service).cast(), retain_service, release_service, native_application_abi::ReferenceClass::TASK_STACK_SERVICE) });
        }
        Ok(())
    })())
}
unsafe fn registration(service: *const Reference, listener: *const Reference, register: bool) -> Result<(), CallbackFailure> {
    let service = service.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    check(service, native_application_abi::ReferenceClass::TASK_STACK_SERVICE)?;
    let listener = ListenerObject::from_reference(listener.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
    let listener = TaskStackListenerReference::from_binder(listener.as_binder()?);
    (*service.as_ptr().cast::<crate::native_activity_task_manager_framework::ActivityTaskManager>()).task_stack_listener_registration(Some(&listener), register)
}
/// Registers the same original listener on the captured service and reports checked-Remote membership.
///
/// # Safety
/// Service/listener pointers borrow live same-version owner-issued references through this return;
/// this call does not consume them. Remote-exception is writable. Success retains only the original
/// registration roots; failure returns exactly one owned CallbackFailure for the caller to adopt.
// API: M:android.app.IActivityTaskManager#registerTaskStackListener(android.app.ITaskStackListener)
#[no_mangle]
pub unsafe extern "C" fn native_task_stack_listener_sdk_register(service: *const Reference, listener: *const Reference,
    remote_exception: *mut bool) -> *mut c_void {
    remote_exception.write(false);
    match registration(service, listener, true) {
        Ok(()) => std::ptr::null_mut(),
        Err(original) => { remote_exception.write(native_binder_death::is_remote_callback_failure(&original)); original.into_owned_handle() },
    }
}
/// Unregisters that same Binder identity with the original removal/error/death lifetime.
///
/// # Safety
/// Service/listener pointers borrow live same-version owner-issued references through this return;
/// neither input is consumed. Remote-exception is writable. A nonnull result transfers exactly one
/// owned CallbackFailure, and the caller must consume it once through the existing shared Runtime.
// API: M:android.app.IActivityTaskManager#unregisterTaskStackListener(android.app.ITaskStackListener)
#[no_mangle]
pub unsafe extern "C" fn native_task_stack_listener_sdk_unregister(service: *const Reference, listener: *const Reference,
    remote_exception: *mut bool) -> *mut c_void {
    remote_exception.write(false);
    match registration(service, listener, false) {
        Ok(()) => std::ptr::null_mut(),
        Err(original) => { remote_exception.write(native_binder_death::is_remote_callback_failure(&original)); original.into_owned_handle() },
    }
}
fn check(value: &Reference, class: native_application_abi::ReferenceClass) -> Result<(), CallbackFailure> {
    if !value.has_class(class) {
        Err(boundary("TaskStackListener reference has another allocating issuer"))
    } else { Ok(()) }
}
fn complete(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
fn finished(result: Result<(), CallbackFailure>) -> *mut c_void {
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
fn bytes(value: &str) -> Bytes { Bytes { data: value.as_ptr(), length: value.len() } }
fn boundary(message: &'static str) -> CallbackFailure { CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message)) }
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> { value.lock().unwrap_or_else(std::sync::PoisonError::into_inner) }
extern "C" {
    fn native_binder_sdk_new_attached_rooted(implementation: Implementation, source: *const Reference,
        descriptor: Bytes, class: Bytes, methods: *const Method, count: usize, requesting_sid: bool,declaration:*const native_binder_constructor_abi::Declaration,logical_out:*mut Reference) -> ConstructorResult;
}
