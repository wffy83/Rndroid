// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityTaskManager.java
// Copyright (C) 2018 The Android Open Source Project

//! Stateless ActivityTaskManager public-platform SDK; the Framework owns the one Singleton.
use native_binder_failure_sdk::BinderTransactionFailure;
use native_handler_runtime::CallbackFailure;
use native_application_abi::{Reference, SharedReference};
use binder::{binder_impl::BorrowedParcel, unstable_api::AsNative};
use native_task_organizer_sdk::{TaskInfo, TaskInfoLoan};
use std::ffi::c_void;
/// Original ActivityTaskManager.getInstance result, distinct from IActivityTaskManager.getService.
#[derive(Clone)]
pub struct ActivityTaskManager(SharedReference);
impl ActivityTaskManager {
    /// Same resident Framework sInstance/Singleton and its original empty manager constructor.
    pub fn get_instance() -> Result<Self, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        let failure = unsafe { native_activity_task_manager_sdk_instance(output.as_mut_ptr()) };
        if !failure.is_null() { return Err(unsafe { CallbackFailure::from_owned_handle(failure) }); }
        Ok(Self(unsafe { output.assume_init() }))
    }
    /// Same manager owner reference, not an IActivityTaskManager Binder reference.
    pub fn as_reference(&self) -> &Reference { self.0.as_reference() }

    /// ActivityTaskManager.getTasks(maxNum), for the Shell running-task array.
    pub fn get_tasks(&self, maximum: i32) -> Result<Vec<TaskInfo>, CallbackFailure> {
        self.query_tasks(maximum, false, false, -1)
    }

    /// Framework's fully parameterized running-task query.
    pub fn query_tasks(&self, maximum: i32, filter_only_visible_recents: bool,
        keep_intent_extra: bool, display_id: i32) -> Result<Vec<TaskInfo>, CallbackFailure> {
        let mut tasks = Vec::new();
        result(unsafe {
            native_activity_task_manager_sdk_get_tasks(maximum, filter_only_visible_recents,
                keep_intent_extra, display_id, receive_running_task,
                (&mut tasks as *mut Vec<TaskInfo>).cast())
        })?;
        Ok(tasks)
    }

    /// Ordered results from the same resident IActivityTaskManager Singleton.
    pub fn get_recent_tasks(&self, maximum: i32, flags: i32, user: i32)
        -> Result<Vec<RecentTaskInfo>, CallbackFailure> {
        let mut tasks = Vec::new();
        result(unsafe { native_activity_task_manager_sdk_get_recent_tasks(maximum, flags, user,
            receive_recent_task, (&mut tasks as *mut Vec<RecentTaskInfo>).cast()) })?;
        Ok(tasks)
    }
}

/// Retains the Framework Parcelable and its inherited TaskInfo view.
#[derive(Clone)]
pub struct RecentTaskInfo {
    object: SharedReference,
    task: TaskInfo,
}

impl RecentTaskInfo {
    /// The TaskInfo fields from this same snapshot.
    pub fn task_info(&self) -> &TaskInfo { &self.task }

    /// Original RecentTaskInfo.CREATOR body after the typed-object marker.
    pub fn read(parcel: &BorrowedParcel<'_>) -> Result<Self, CallbackFailure> {
        let mut task: Option<Self> = None;
        result(unsafe { native_recent_task_info_sdk_read(parcel.as_native().cast(),
            receive_one_recent_task, (&mut task as *mut Option<Self>).cast()) })?;
        Ok(task.expect("successful RecentTaskInfo creator emits one object"))
    }

    /// Original Parcelable body. The enclosing Parcel owns typed-object markers.
    pub fn write(&self, parcel: &mut BorrowedParcel<'_>, flags: i32)
        -> Result<(), CallbackFailure> {
        result(unsafe { native_recent_task_info_sdk_write(self.object.as_reference(),
            parcel.as_native_mut().cast(), flags) })
    }
}

type ReceiveRecentTask = unsafe extern "C" fn(*mut c_void, *const Reference, *const TaskInfoLoan);

// API: M:android.app.ActivityTaskManager#getRecentTasks(int,int,int)
unsafe extern "C" fn receive_recent_task(context: *mut c_void, object: *const Reference,
    task: *const TaskInfoLoan) {
    (*context.cast::<Vec<RecentTaskInfo>>()).push(RecentTaskInfo {
        object: SharedReference::from_owned((*object).clone()), task: TaskInfo::from_borrowed_loan(&*task),
    });
}

// API: F:android.app.ActivityManager.RecentTaskInfo#CREATOR
unsafe extern "C" fn receive_one_recent_task(context: *mut c_void, object: *const Reference,
    task: *const TaskInfoLoan) {
    *context.cast::<Option<RecentTaskInfo>>() = Some(RecentTaskInfo {
        object: SharedReference::from_owned((*object).clone()), task: TaskInfo::from_borrowed_loan(&*task),
    });
}

// API: M:android.app.ActivityTaskManager#getTasks(int,boolean,boolean,int)
unsafe extern "C" fn receive_running_task(context: *mut c_void, task: *const TaskInfoLoan) {
    (*context.cast::<Vec<TaskInfo>>()).push(TaskInfo::from_borrowed_loan(&*task));
}

fn result(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
/// Original static split-screen support predicate on the supplied visual Context.
/// Reads its same Display's real metrics before the original watch/low-RAM and
/// System Resources short circuits. It does not resolve ATMS or infer a display.
pub fn supports_split_screen_multi_window(context: &native_application_abi::Context)
    -> Result<bool, CallbackFailure> {
    let mut value = false;
    let failure = unsafe { native_activity_task_manager_sdk_supports_split_screen_multi_window(
        context.object.as_ptr(), &mut value) };
    if failure.is_null() { Ok(value) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
extern "C" {
    fn native_activity_task_manager_sdk_get_tasks(
        maximum: i32, filter_only_visible_recents: bool, keep_intent_extra: bool, display_id: i32,
        receive: unsafe extern "C" fn(*mut c_void, *const TaskInfoLoan), context: *mut c_void,
    ) -> *mut c_void;
    fn native_activity_task_manager_sdk_get_recent_tasks(maximum: i32, flags: i32, user: i32,
        receive: ReceiveRecentTask, context: *mut c_void) -> *mut c_void;
    fn native_recent_task_info_sdk_read(parcel: *const c_void, receive: ReceiveRecentTask,
        context: *mut c_void) -> *mut c_void;
    fn native_recent_task_info_sdk_write(value: *const Reference, parcel: *mut c_void,
        flags: i32) -> *mut c_void;
    fn native_activity_task_manager_sdk_supports_split_screen_multi_window(
        context: *const std::ffi::c_void, value: *mut bool) -> *mut std::ffi::c_void;
    fn native_activity_task_manager_sdk_instance(output: *mut SharedReference) -> *mut std::ffi::c_void;
    fn native_activity_task_manager_set_lock_screen_shown_sdk(showing: bool, aod: bool,
        remote_exception: *mut bool) -> *mut std::ffi::c_void;
    fn native_activity_task_manager_keyguard_going_away_sdk(flags: i32,
        remote_exception: *mut bool) -> *mut std::ffi::c_void;
    fn native_activity_task_manager_sdk_remove_task(task_id: i32, removed: *mut bool,
        remote_exception: *mut bool) -> *mut std::ffi::c_void;
    fn native_activity_task_manager_sdk_start_activity_from_recents(task_id: i32,
        options: *const c_void, result: *mut i32, remote_exception: *mut bool) -> *mut c_void;
    fn native_activity_task_manager_sdk_remove_all_visible_recent_tasks(remote_exception: *mut bool)
        -> *mut std::ffi::c_void;
}
/// Original getService and setLockScreenShown, preserving checked Remote catch membership.
/// A consumer such as KeyguardViewMediator catches only remote_exception, not all failures.
pub fn set_lock_screen_shown(showing: bool, aod: bool) -> Result<(), BinderTransactionFailure> {
    let mut remote_exception = false;
    let original = unsafe { native_activity_task_manager_set_lock_screen_shown_sdk(
        showing, aod, &mut remote_exception) };
    if original.is_null() { Ok(()) } else {
        Err(BinderTransactionFailure { remote_exception,
            failure: unsafe { CallbackFailure::from_owned_handle(original) } })
    }
}

/// Original Framework Singleton followed by ATMS's keyguard exit command.
pub fn keyguard_going_away(flags: i32) -> Result<(), BinderTransactionFailure> {
    let mut remote_exception = false;
    let failure = unsafe { native_activity_task_manager_keyguard_going_away_sdk(flags, &mut remote_exception) };
    if failure.is_null() { Ok(()) } else {
        Err(BinderTransactionFailure { remote_exception,
            failure: unsafe { CallbackFailure::from_owned_handle(failure) } })
    }
}

/// Original ActivityTaskManager.getService().removeTask on the same process Singleton.
pub fn remove_task(task_id: i32) -> Result<bool, BinderTransactionFailure> {
    let mut removed = false;
    let mut remote_exception = false;
    let failure = unsafe { native_activity_task_manager_sdk_remove_task(task_id, &mut removed, &mut remote_exception) };
    if failure.is_null() { Ok(removed) } else {
        Err(BinderTransactionFailure { remote_exception,
            failure: unsafe { CallbackFailure::from_owned_handle(failure) } })
    }
}

/// Original startActivityFromRecents using the same Singleton and nullable launch Bundle.
pub fn start_activity_from_recents(task_id: i32, options: Option<&native_bundle_object_client::Bundle>)
    -> Result<i32, BinderTransactionFailure> {
    let mut result = std::mem::MaybeUninit::uninit();
    let mut remote_exception = false;
    let options = options.map_or(std::ptr::null(), native_bundle_object_client::Bundle::as_owner_reference);
    let failure = unsafe { native_activity_task_manager_sdk_start_activity_from_recents(
        task_id, options, result.as_mut_ptr(), &mut remote_exception) };
    if failure.is_null() {
        Ok(unsafe { result.assume_init() })
    } else {
        Err(BinderTransactionFailure { remote_exception,
            failure: unsafe { CallbackFailure::from_owned_handle(failure) } })
    }
}

/// Original removeAllVisibleRecentTasks on that same service, preserving checked RemoteException.
pub fn remove_all_visible_recent_tasks() -> Result<(), BinderTransactionFailure> {
    let mut remote_exception = false;
    let failure = unsafe { native_activity_task_manager_sdk_remove_all_visible_recent_tasks(&mut remote_exception) };
    if failure.is_null() { Ok(()) } else {
        Err(BinderTransactionFailure { remote_exception,
            failure: unsafe { CallbackFailure::from_owned_handle(failure) } })
    }
}
