// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityTaskManager.java
// Copyright (C) 2018 The Android Open Source Project

//! API-34 `ActivityTaskManager.getService()` and reached updateConfiguration call.
//! Same-process Stub.asInterface returns the local service, preserving the mutable
//! Configuration argument and Binder thread identity; remote callers use tx73.

#[cfg(native_framework_libcore)]
use crate::native_binder_failure_sdk;
#[cfg(native_framework_libcore)]
use crate::native_framework_service_manager;
#[cfg(not(native_framework_libcore))]
use native_framework_service_manager_client as native_framework_service_manager;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::{Binder, BorrowedParcel, IBinderInternal, TransactionCode,
    FIRST_CALL_TRANSACTION};
use binder::{declare_binder_interface, ExceptionCode, FromIBinder, Interface, SpIBinder,
    Status, StatusCode, Strong};
use crate::native_configuration::Configuration;
use std::ffi::c_void;
use std::sync::{Arc, Mutex};
#[cfg(target_os = "android")]
mod sdk_owner;
#[cfg(target_os = "android")]
mod task_removal;
#[cfg(target_os = "android")]
mod recents_activation;
#[cfg(target_os = "android")]
pub use recents_activation::{LocalStartActivityFromRecents, TRANSACTION_START_ACTIVITY_FROM_RECENTS};
#[cfg(target_os = "android")]
pub mod task_snapshot;
#[cfg(target_os = "android")]
pub mod task_description_icon;
#[cfg(target_os = "android")]
mod task_snapshot_owner;
#[cfg(target_os = "android")]
pub mod multi_window;

#[cfg(target_os = "android")]
pub mod activity_client;
#[cfg(target_os = "android")]
pub mod request_finish_callback;
#[cfg(target_os = "android")]
pub mod window_organizer;
#[cfg(target_os = "android")]
pub mod transition_filter_match;
#[cfg(target_os = "android")]
pub mod transition_info;
#[cfg(target_os = "android")]
mod transition_info_sdk_owner;
#[cfg(target_os = "android")]
pub mod transition_request_info;
#[cfg(target_os = "android")]
mod transition_request_sdk_owner;
#[cfg(target_os = "android")]
pub mod transition_player;
#[cfg(target_os = "android")]
pub mod window_transaction_callback;

#[cfg(target_os = "android")]
pub mod task_organizer;
/// Original StartingWindowInfo Binder value and its type constants.
#[cfg(target_os = "android")]
pub mod starting_window_info;
#[cfg(target_os = "android")]
mod starting_window_sdk_owner;
/// Original ActivityManager.RecentTaskInfo and its receiver-side parcel creator.
#[cfg(target_os = "android")]
pub mod recent_task_info;
#[cfg(target_os = "android")]
pub mod running_tasks;
#[cfg(target_os = "android")]
pub mod display_area_organizer;
#[cfg(target_os = "android")]
mod display_area_organizer_owner;
#[cfg(target_os = "android")]
pub(crate) mod task_info_parcel;
#[cfg(target_os="android")]
pub mod root_task_info;
#[cfg(target_os = "android")]
mod task_organizer_owner;
#[cfg(target_os = "android")]
pub mod task_stack_listener;

const UPDATE_CONFIGURATION: TransactionCode = FIRST_CALL_TRANSACTION + 72;
#[cfg(target_os = "android")]
const SET_LOCK_SCREEN_SHOWN: TransactionCode = FIRST_CALL_TRANSACTION + 57;
#[cfg(target_os = "android")]
const KEYGUARD_GOING_AWAY: TransactionCode = FIRST_CALL_TRANSACTION + 63;

/// Only the reached method of Android 14's original IActivityTaskManager contract.
pub trait ActivityTaskManagerRemote: Interface {
    /// Synchronous transaction; the server owns permission and configuration state.
    fn update_configuration(&self, values: &Configuration) -> binder::Result<bool>;
}

declare_binder_interface! {
    ActivityTaskManagerRemote["android.app.IActivityTaskManager"] {
        native: BnActivityTaskManagerRemote(on_transact),
        proxy: BpActivityTaskManagerRemote,
    }
}

impl ActivityTaskManagerRemote for Binder<BnActivityTaskManagerRemote> {
    fn update_configuration(&self, values: &Configuration) -> binder::Result<bool> {
        self.0.update_configuration(values)
    }
}

impl ActivityTaskManagerRemote for BpActivityTaskManagerRemote {
    fn update_configuration(&self, values: &Configuration) -> binder::Result<bool> {
        let reply = self.binder.transact(UPDATE_CONFIGURATION, 0, |mut data| {
            data.write(&1i32)?;
            values.write_to_parcel(&mut data)
        })?;
        let status: Status = reply.read()?;
        if !status.is_ok() { return Err(status); }
        Ok(reply.read()?)
    }
}

fn on_transact(service: &dyn ActivityTaskManagerRemote, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    if code != UPDATE_CONFIGURATION { return Err(StatusCode::UNKNOWN_TRANSACTION); }
    if data.read::<i32>()? == 0 { return Err(StatusCode::UNEXPECTED_NULL); }
    let values = match Configuration::read_from_parcel(data) {
        Ok(values) => values,
        Err(original) => return reply.write(
            &native_binder_failure_sdk::callback_failure_to_status(original)),
    };
    if data.get_data_position() != data.get_data_size() { return Err(StatusCode::BAD_VALUE); }
    match service.update_configuration(&values) {
        Ok(changed) => { reply.write(&Status::ok())?; reply.write(&changed) }
        Err(error) => reply.write(&error),
    }
}

/// Synchronous C callback for the Binder-local interface. `values` points to the same
/// borrowed Configuration passed by the caller and may be modified before return.
/// The callback is called exactly once: code zero on success, or the original
/// ExceptionCode and a borrowed UTF-8 message on failure.
pub type LocalUpdateFn = unsafe extern "C" fn(context: *mut c_void, values: *mut c_void,
    changed: *mut bool, report_error: extern "C" fn(*mut c_void, i32, *const u8, usize),
    error_context: *mut c_void);
/// Releases one retained original ATMS owner when no cached local interface holds it.
pub type LocalReleaseFn = unsafe extern "C" fn(context: *mut c_void);
/// Same-process original setLockScreenShown on the retained ATMS owner.
#[cfg(target_os = "android")]
pub type LocalSetLockScreenShownFn = unsafe fn(*mut c_void, bool, bool)
    -> Result<(), native_handler_runtime::CallbackFailure>;
/// Same-process original keyguardGoingAway on the retained ATMS owner.
#[cfg(target_os = "android")]
pub type LocalKeyguardGoingAwayFn = unsafe fn(*mut c_void, i32)
    -> Result<(), native_handler_runtime::CallbackFailure>;
/// Original same-process TaskStackListener registration, retaining caller identity.
#[cfg(target_os = "android")]
pub type LocalTaskStackRegistrationFn = unsafe fn(*mut c_void,
    Option<&task_stack_listener::TaskStackListenerReference>, bool)
    -> Result<(), native_handler_runtime::CallbackFailure>;
/// Original same-process getRootTaskInfo from the retained ATMS allocation.
#[cfg(target_os="android")]
pub type LocalRootTaskInfoFn = unsafe fn(*mut c_void,i32,i32)
    -> Result<Option<Arc<root_task_info::RootTaskInfo>>,native_handler_runtime::CallbackFailure>;
/// Original getRecentTasks on the retained local ATMS owner.
#[cfg(target_os = "android")]
pub type LocalRecentTasksFn = unsafe fn(*mut c_void, i32, i32, i32)
    -> Result<Vec<Arc<recent_task_info::RecentTaskInfo>>, native_handler_runtime::CallbackFailure>;
/// Same-process Task removal and clear-all, through this one ATMS registration.
#[cfg(target_os = "android")]
pub use task_removal::{LocalRemoveAllVisibleRecentTasksFn, LocalRemoveTaskFn,
    TRANSACTION_REMOVE_ALL_VISIBLE_RECENT_TASKS, TRANSACTION_REMOVE_TASK};

/// The reached Binder-local operations on one original retained ATMS owner.
/// These function pointers do not retain the owner or either controller.
#[derive(Clone, Copy)]
pub struct LocalEndpointCallbacks {
    /// Updates the caller's same borrowed Configuration and reports its result.
    pub update: LocalUpdateFn,
    /// Releases the registration's one retained ATMS owner reference.
    pub release: LocalReleaseFn,
    /// Original same-process keyguard/AOD state update.
    #[cfg(target_os = "android")]
    pub set_lock_screen_shown: LocalSetLockScreenShownFn,
    /// Starts original keyguard exit while retaining caller identity.
    #[cfg(target_os = "android")]
    pub keyguard_going_away: LocalKeyguardGoingAwayFn,
    /// Original same-process TaskStackListener registration and removal.
    #[cfg(target_os = "android")]
    pub task_stack_registration: LocalTaskStackRegistrationFn,
    /// Original same-process root-task query on the retained owner.
    #[cfg(target_os = "android")]
    pub root_task_info: LocalRootTaskInfoFn,
    /// Queries the actual ordered RecentTasks list with the caller's identity.
    #[cfg(target_os = "android")]
    pub recent_tasks: LocalRecentTasksFn,
    /// Queries the original live running tasks on the local ATMS Binder.
    #[cfg(target_os = "android")]
    pub running_tasks: running_tasks::LocalRunningTasksFn,
    /// Removes the selected live Task through its owning ATMS.
    #[cfg(target_os = "android")]
    pub remove_task: LocalRemoveTaskFn,
    /// Same-process task activation preserves the calling identity and Bundle.
    #[cfg(target_os = "android")]
    pub start_activity_from_recents: LocalStartActivityFromRecents,
    /// Clears visible recents for the actual current user and profiles.
    #[cfg(target_os = "android")]
    pub remove_all_visible_recent_tasks: LocalRemoveAllVisibleRecentTasksFn,
}

struct LocalEndpoint {
    context: *mut c_void,
    update: LocalUpdateFn,
    release: LocalReleaseFn,
    #[cfg(target_os = "android")]
    set_lock_screen_shown: LocalSetLockScreenShownFn,
    #[cfg(target_os = "android")]
    keyguard_going_away: LocalKeyguardGoingAwayFn,
    #[cfg(target_os = "android")]
    task_stack_registration: LocalTaskStackRegistrationFn,
    #[cfg(target_os="android")]
    root_task_info: LocalRootTaskInfoFn,
    #[cfg(target_os = "android")]
    recent_tasks: LocalRecentTasksFn,
    #[cfg(target_os = "android")]
    running_tasks: running_tasks::LocalRunningTasksFn,
    #[cfg(target_os = "android")]
    remove_task: LocalRemoveTaskFn,
    #[cfg(target_os = "android")]
    start_activity_from_recents: LocalStartActivityFromRecents,
    #[cfg(target_os = "android")]
    remove_all_visible_recent_tasks: LocalRemoveAllVisibleRecentTasksFn,
    #[cfg(target_os = "android")]
    activity_controller: activity_client::ActivityClientControllerReference,
    #[cfg(target_os = "android")]
    window_controller: window_organizer::WindowOrganizerControllerReference,
}
// SAFETY: The registered owner is the original ATMS Arc and its callback synchronizes
// access using the original mGlobalLock. The registration retains it until Drop.
unsafe impl Send for LocalEndpoint {}
unsafe impl Sync for LocalEndpoint {}
impl Drop for LocalEndpoint {
    fn drop(&mut self) { unsafe { (self.release)(self.context) }; }
}
static LOCAL: Mutex<Option<Arc<LocalEndpoint>>> = Mutex::new(None);

/// Registers the original Binder-local interface before service publication.
/// On success this function consumes `context`; on failure the caller still owns it.
/// Returns zero on success and `-17` for duplicate registration.
///
/// # Safety
/// `context` must be one retained ATMS owner reference accepted by every operation
/// in `callbacks`. The callbacks must remain valid until the registration is removed
/// and all cached local interfaces have released their references. `callbacks.update`
/// must report once per call.
pub unsafe fn register_local_endpoint(context: *mut c_void,
    callbacks: LocalEndpointCallbacks,
    #[cfg(target_os = "android")]
    activity_controller: activity_client::ActivityClientControllerReference,
    #[cfg(target_os = "android")]
    window_controller: window_organizer::WindowOrganizerControllerReference) -> i32 {
    if context.is_null() { return -22; }
    let mut slot = LOCAL.lock().unwrap_or_else(|poison| poison.into_inner());
    if slot.is_some() { return -17; }
    *slot = Some(Arc::new(LocalEndpoint { context,
        update: callbacks.update, release: callbacks.release,
        #[cfg(target_os = "android")]
        set_lock_screen_shown: callbacks.set_lock_screen_shown,
        #[cfg(target_os = "android")]
        keyguard_going_away: callbacks.keyguard_going_away,
        #[cfg(target_os = "android")]
        task_stack_registration: callbacks.task_stack_registration,
        #[cfg(target_os="android")]
        root_task_info: callbacks.root_task_info,
        #[cfg(target_os = "android")]
        recent_tasks: callbacks.recent_tasks,
        #[cfg(target_os = "android")]
        running_tasks: callbacks.running_tasks,
        #[cfg(target_os = "android")]
        remove_task: callbacks.remove_task,
        #[cfg(target_os = "android")]
        start_activity_from_recents: callbacks.start_activity_from_recents,
        #[cfg(target_os = "android")]
        remove_all_visible_recent_tasks: callbacks.remove_all_visible_recent_tasks,
        #[cfg(target_os = "android")]
        activity_controller,
        #[cfg(target_os = "android")]
        window_controller }));
    0
}

/// Rolls back an un-published local interface; cached clients retain their own Arc.
pub extern "C" fn unregister_local_endpoint(context: *mut c_void) -> bool {
    let mut slot = LOCAL.lock().unwrap_or_else(|poison| poison.into_inner());
    if slot.as_ref().map_or(false, |endpoint| endpoint.context == context) {
        let endpoint = slot.take();
        drop(slot);
        drop(endpoint);
        true
    } else { false }
}

/// Failure before `getService()` has produced an original cached interface.
#[derive(Debug)]
pub enum GetServiceError {
    /// The shared ServiceManager reported a non-caught lookup failure.
    ServiceManager(native_framework_service_manager::BinderFailure),
    /// The remote Binder could not be associated with the AIDL interface.
    Proxy(StatusCode),
    /// A local service was published without its original local interface.
    LocalInterfaceUnavailable,
}
impl std::fmt::Display for GetServiceError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ServiceManager(error) => error.fmt(out),
            Self::Proxy(error) => write!(out, "ATMS Binder proxy: {error:?}"),
            Self::LocalInterfaceUnavailable => out.write_str("ATMS Binder local interface unavailable"),
        }
    }
}
impl std::error::Error for GetServiceError {}
impl GetServiceError {
    /// Preserve the original failure object on the reached Keyguard getService boundary.
    pub fn into_callback_failure(self) -> native_handler_runtime::CallbackFailure {
        match self {
            Self::Proxy(status) => native_binder_failure_sdk::status_to_callback_failure(Status::from(status)),
            original => native_handler_runtime::CallbackFailure::new(original),
        }
    }
}

/// Original `android.app.ActivityTaskManager` static cached service.
pub struct ActivityTaskManager {
    _binder: SpIBinder,
    remote: Option<Strong<dyn ActivityTaskManagerRemote>>,
    local: Option<Arc<LocalEndpoint>>,
}
static INSTANCE: Mutex<Option<Arc<ActivityTaskManager>>> = Mutex::new(None);

impl ActivityTaskManager {
    /// Original IActivityTaskManager transactions 46/47. The declaring caller catches
    /// checked RemoteException or Exception; this layer must not rethrow/wrap it.
    #[cfg(target_os = "android")]
    pub fn task_stack_listener_registration(&self,
        listener: Option<&task_stack_listener::TaskStackListenerReference>, register: bool)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        if let Some(local) = &self.local {
            return unsafe { (local.task_stack_registration)(local.context, listener, register) };
        }
        let descriptor = "android.app.IActivityTaskManager".to_utf16_vec();
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self._binder,
            &descriptor, FIRST_CALL_TRANSACTION + if register { 45 } else { 46 }, 0, true,
            |mut parcel| native_binder_failure_sdk::write_strong_binder(&mut parcel,
                listener.map(|listener| listener.binder()))).map_err(|original| original.failure)?;
        let parcel = reply.parcel.as_ref().ok_or_else(|| native_handler_runtime::CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::InvalidData,
                "IActivityTaskManager task-stack registration has no synchronous reply")))?;
        native_binder_failure_sdk::read_exception(parcel.borrowed_ref()).map_err(|original| original.failure)
    }
    /// Android 14 tx58. Local calls use the original owner directly; remote calls retain the
    /// generated descriptor/wire and original reply Throwable, without checked-Remote rethrow.
    #[cfg(target_os = "android")]
    pub fn set_lock_screen_shown(&self, showing_keyguard: bool, showing_aod: bool)
        -> Result<(), native_binder_failure_sdk::BinderTransactionFailure> {
        if let Some(local) = &self.local {
            return unsafe { (local.set_lock_screen_shown)(local.context, showing_keyguard, showing_aod) }
                .map_err(|failure| native_binder_failure_sdk::BinderTransactionFailure {
                    remote_exception: native_binder_death::is_remote_callback_failure(&failure),
                    failure,
                });
        }
        let descriptor: Vec<u16> = "android.app.IActivityTaskManager".to_utf16_vec();
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self._binder,
            &descriptor, SET_LOCK_SCREEN_SHOWN, 0, true, |mut data| {
                native_binder_death::proxy::write_int(&mut data, i32::from(showing_keyguard))
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                native_binder_death::proxy::write_int(&mut data, i32::from(showing_aod))
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)
            })?;
        let parcel = reply.parcel.as_ref().ok_or_else(|| native_binder_failure_sdk::BinderTransactionFailure {
            remote_exception: false,
            failure: native_handler_runtime::CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::InvalidData,
                "IActivityTaskManager.setLockScreenShown has no synchronous reply")),
        })?;
        native_binder_failure_sdk::read_exception(parcel.borrowed_ref())
    }

    /// Original synchronous IActivityTaskManager.keyguardGoingAway.
    #[cfg(target_os = "android")]
    pub fn keyguard_going_away(&self, flags: i32)
        -> Result<(), native_binder_failure_sdk::BinderTransactionFailure> {
        use native_binder_failure_sdk::{self as wire, BinderTransactionFailure};
        if let Some(local) = &self.local {
            return unsafe { (local.keyguard_going_away)(local.context, flags) }.map_err(|failure|
                BinderTransactionFailure {
                    remote_exception: native_binder_death::is_remote_callback_failure(&failure),
                    failure,
                });
        }
        let reply = wire::transact_with_descriptor(&self._binder,
            &"android.app.IActivityTaskManager".to_utf16_vec(), KEYGUARD_GOING_AWAY, 0, true,
            |mut data| wire::write_int(&mut data, flags))?;
        let parcel = reply.parcel.as_ref().ok_or_else(|| BinderTransactionFailure {
            remote_exception: false,
            failure: native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData, "IActivityTaskManager.keyguardGoingAway has no reply")),
        })?;
        wire::read_exception(parcel.borrowed_ref())
    }
    /// Original IActivityTaskManager.getWindowOrganizerController (transaction 66).
    #[cfg(target_os = "android")]
    pub fn get_window_organizer_controller(&self)
        -> Result<Option<window_organizer::WindowOrganizerControllerReference>,
            native_binder_failure_sdk::BinderTransactionFailure> {
        if let Some(local) = &self.local { return Ok(Some(local.window_controller.clone())); }
        window_organizer::get_remote_window_controller(&self._binder)
    }
    /// Original tx18, or the same constructor-created controller on a Binder-local service.
    #[cfg(target_os = "android")]
    pub fn get_activity_client_controller(&self)
        -> Result<Option<activity_client::ActivityClientControllerReference>,
            native_handler_runtime::CallbackFailure> {
        if let Some(local) = &self.local {
            return Ok(Some(local.activity_controller.clone()));
        }
        activity_client::get_remote_activity_client_controller(&self._binder)
    }
    /// Like Java Singleton.get, a null lookup is not cached; a resolved interface is.
    pub fn get_service() -> Result<Option<Arc<Self>>, GetServiceError> {
        let mut slot = INSTANCE.lock().unwrap_or_else(|poison| poison.into_inner());
        if let Some(service) = slot.as_ref() { return Ok(Some(Arc::clone(service))); }
        let Some(binder) = native_framework_service_manager::get_service("activity_task")
            .map_err(GetServiceError::ServiceManager)? else { return Ok(None); };
        let (remote, local) = if binder.is_remote() {
            (Some(<dyn ActivityTaskManagerRemote>::try_from(binder.clone())
                .map_err(GetServiceError::Proxy)?), None)
        } else {
            let local = LOCAL.lock().unwrap_or_else(|poison| poison.into_inner()).clone()
                .ok_or(GetServiceError::LocalInterfaceUnavailable)?;
            (None, Some(local))
        };
        let service = Arc::new(Self { _binder: binder, remote, local });
        *slot = Some(Arc::clone(&service));
        Ok(Some(service))
    }

    /// Original synchronous `IActivityTaskManager.updateConfiguration` call.
    pub fn update_configuration(&self, values: &mut Configuration) -> binder::Result<bool> {
        if let Some(remote) = &self.remote { return remote.update_configuration(values); }
        let Some(local) = &self.local else {
            return Err(Status::new_exception_str(ExceptionCode::ILLEGAL_STATE,
                Some("ATMS local interface missing")));
        };
        let mut changed = false;
        struct LocalResult { report: Option<(i32, String)>, duplicate: bool }
        let mut result = LocalResult { report: None, duplicate: false };
        extern "C" fn receive(context: *mut c_void, code: i32, message: *const u8, length: usize) {
            let target = unsafe { &mut *context.cast::<LocalResult>() };
            if target.report.is_some() { target.duplicate = true; return; }
            let text = if message.is_null() || length == 0 { String::new() } else {
                String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(message, length) }).into_owned()
            };
            target.report = Some((code, text));
        }
        unsafe {
            (local.update)(local.context, (values as *mut Configuration).cast(), &mut changed,
                receive, (&mut result as *mut LocalResult).cast())
        };
        if result.duplicate {
            return Err(Status::new_exception_str(ExceptionCode::ILLEGAL_STATE,
                Some("ATMS local interface returned more than one result")));
        }
        match result.report {
            None => Err(Status::new_exception_str(ExceptionCode::ILLEGAL_STATE,
                Some("ATMS local interface returned no result"))),
            Some((0, _)) => Ok(changed),
            Some((code, message)) => {
                let exception = match code {
                    x if x == ExceptionCode::SECURITY as i32 => ExceptionCode::SECURITY,
                    x if x == ExceptionCode::ILLEGAL_ARGUMENT as i32 => ExceptionCode::ILLEGAL_ARGUMENT,
                    x if x == ExceptionCode::NULL_POINTER as i32 => ExceptionCode::NULL_POINTER,
                    x if x == ExceptionCode::UNSUPPORTED_OPERATION as i32 => ExceptionCode::UNSUPPORTED_OPERATION,
                    _ => ExceptionCode::ILLEGAL_STATE,
                };
                Err(Status::new_exception_str(exception, Some(&message)))
            }
        }
    }
}
