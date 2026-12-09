// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless TaskStackListener subclass and the actual cached IActivityTaskManager.
//! Framework retains its original Stub/holder; APP retains only owner-issued loans.
#![deny(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_task_stack_listener_sdk;
#[cfg(not(native_framework_libcore))]
extern crate native_task_organizer_sdk;
#[cfg(not(native_framework_libcore))]
extern crate native_task_snapshot_sdk;

use native_application_abi::{Reference, SharedReference, SourceBinding};
use native_handler_runtime::CallbackFailure;
use crate::native_task_organizer_sdk::TaskInfoLoan;
use std::ffi::c_void;

/// Original Shell TaskStackListenerImpl overrides. Other reached methods retain
/// the actual TaskStackListener inherited bodies, not fabricated APP callbacks.
#[repr(C)]
#[derive(Clone)]
pub struct Callbacks {
    /// Same subclass object, inward to its component graph.
    pub object: Reference,
    /// Outward invocation root acquired before executing its original method.
    pub root: unsafe extern "C" fn(*const c_void, *mut Reference) -> *mut c_void,
    /// onTaskStackChanged.
    pub stack_changed: unsafe extern "C" fn(*const c_void) -> *mut c_void,
    /// onRecentTaskListUpdated.
    pub recent_updated: unsafe extern "C" fn(*const c_void) -> *mut c_void,
    /// onTaskCreated, retaining its nullable original ComponentName. The final
    /// scalar is that constructor's issued ObjectToken.as_raw(), zero for null.
    pub created: unsafe extern "C" fn(*const c_void, i32, *const Reference, u64) -> *mut c_void,
    /// onTaskRemoved.
    pub removed: unsafe extern "C" fn(*const c_void, i32) -> *mut c_void,
    /// onTaskMovedToFront, retaining its nullable original TaskInfo.
    pub front: unsafe extern "C" fn(*const c_void, *const TaskInfoLoan) -> *mut c_void,
    /// onTaskDescriptionChanged.
    pub description: unsafe extern "C" fn(*const c_void, *const TaskInfoLoan) -> *mut c_void,
    /// Actual override, or None for TaskStackListener's inherited empty body.
    pub recent_frozen: Option<unsafe extern "C" fn(*const c_void, bool) -> *mut c_void>,
    /// Actual override, or None for TaskStackListener's inherited empty body.
    pub activity_rotation: Option<unsafe extern "C" fn(*const c_void, i32) -> *mut c_void>,
    /// Actual onActivityRequestedOrientationChanged override, or the inherited empty body.
    pub activity_requested_orientation: Option<unsafe extern "C" fn(*const c_void, i32, i32) -> *mut c_void>,
    /// Original TaskStackChangeListeners override. Default listeners release their unused reply.
    pub snapshot_changed: Option<unsafe extern "C" fn(*const c_void, i32,
        *const crate::native_task_snapshot_sdk::SnapshotLoan) -> *mut c_void>,
    /// onActivityRestartAttempt loan and the original visibility/cleared flags.
    pub activity_restart_attempt: Option<unsafe extern "C" fn(*const c_void, *const TaskInfoLoan,
        bool, bool, bool) -> *mut c_void>,
    /// onActivityForcedResizable with the original nullable UTF-16 package name.
    pub activity_forced_resizable: Option<unsafe extern "C" fn(*const c_void, *const u16,
        usize, i32, i32) -> *mut c_void>,
}
// Constructor-issued operations stay protected by the same object/source roots.
unsafe impl Send for Callbacks {}
unsafe impl Sync for Callbacks {}

/// Same final TaskStackListener Stub/holder, not a new Binder per registration.
#[derive(Clone)]
pub struct TaskStackListener { object: SharedReference, acquire_root: AcquireRoot }
/// Constructor-issued source operation. Borrows the same original holder and
/// transfers one resident same-object/Application root, without native Binder publication.
pub type AcquireRoot = unsafe extern "C" fn(*const Reference, *mut Reference) -> *mut c_void;
impl TaskStackListener {
    /// Original TaskStackListener constructor and subclass declaration.
    /// # Safety
    /// Operations are same-version actual overrides; source protects APP code
    /// through every invocation and final foreign release.
    pub unsafe fn new(callbacks: &Callbacks, source: &SourceBinding, declaring_class: &str) -> Result<Self, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        let mut acquire_root = std::mem::MaybeUninit::uninit();
        complete(native_task_stack_listener_sdk_new(callbacks, source,
            declaring_class.as_ptr(), declaring_class.len(), output.as_mut_ptr(), acquire_root.as_mut_ptr()))?;
        Ok(Self { object: SharedReference::from_owned(output.assume_init()), acquire_root: acquire_root.assume_init() })
    }
    /// Same owner reference accepted by IActivityTaskManager registration.
    pub fn as_reference(&self) -> &Reference { self.object.as_reference() }
    /// Keeps the same declared listener and its original Application/code alive
    /// while a Message escapes; no new Binder or listener instance is allocated.
    pub fn rooted_reference(&self) -> Result<Reference, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        complete(unsafe { (self.acquire_root)(self.object.as_reference(), output.as_mut_ptr()) })?;
        Ok(unsafe { output.assume_init() })
    }
}

/// The captured result of ActivityTaskManager.getService(), not a later retry/cache.
#[derive(Clone)]
pub struct ActivityTaskService(SharedReference);
/// Original registration failure and its allocating Binder owner's checked-Remote fact.
pub struct RegistrationFailure {
    /// Same original Throwable/failure, not reconstructed from text.
    pub original: CallbackFailure,
    /// True only at the original producer's checked RemoteException boundary.
    pub remote_exception: bool,
}
impl ActivityTaskService {
    /// Original Singleton lookup; a null result stays null at the caller's field assignment.
    pub fn get() -> Result<Option<Self>, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        let mut present = false;
        complete(unsafe { native_task_stack_listener_sdk_service(output.as_mut_ptr(), &mut present) })?;
        Ok(if present { Some(Self(unsafe { SharedReference::from_owned(output.assume_init()) })) } else { None })
    }
    /// Original synchronous registerTaskStackListener; no rethrow-from-system-server wrapper.
    pub fn register(&self, listener: &TaskStackListener) -> Result<(), RegistrationFailure> {
        let mut remote_exception = false;
        complete(unsafe { native_task_stack_listener_sdk_register(self.0.as_reference(), listener.as_reference(), &mut remote_exception) })
            .map_err(|original| RegistrationFailure { original, remote_exception })
    }
    /// Original unregisterTaskStackListener with the same Stub identity.
    pub fn unregister(&self, listener: &TaskStackListener) -> Result<(), RegistrationFailure> {
        let mut remote_exception = false;
        complete(unsafe { native_task_stack_listener_sdk_unregister(self.0.as_reference(), listener.as_reference(), &mut remote_exception) })
            .map_err(|original| RegistrationFailure { original, remote_exception })
    }
}
fn complete(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
extern "C" {
    fn native_task_stack_listener_sdk_new(callbacks: *const Callbacks, source: *const SourceBinding,
        declaring_class: *const u8, class_length: usize, output: *mut Reference,
        acquire_root: *mut AcquireRoot) -> *mut c_void;
    fn native_task_stack_listener_sdk_service(output: *mut Reference, present: *mut bool) -> *mut c_void;
    fn native_task_stack_listener_sdk_register(service: *const Reference, listener: *const Reference, remote_exception: *mut bool) -> *mut c_void;
    fn native_task_stack_listener_sdk_unregister(service: *const Reference, listener: *const Reference, remote_exception: *mut bool) -> *mut c_void;
}
