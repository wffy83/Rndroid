// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityTaskManager.java
// Copyright (C) 2018 The Android Open Source Project

//! The one ActivityTaskManager Singleton's selected public-platform API projection.
use crate::native_activity_task_manager_framework::recent_task_info::RecentTaskInfo;
use binder::binder_impl::BorrowedParcel;
use native_application_abi::{Reference, ReferenceClass};
use native_handler_runtime::CallbackFailure;
use crate::native_parceled_list_slice::ParcelableElement;
use crate::native_task_organizer_sdk::TaskInfoLoan;
use std::{ffi::c_void, ptr, sync::Arc};

type ReceiveRecentTask = unsafe extern "C" fn(*mut c_void, *const Reference, *const TaskInfoLoan);

// API: F:android.app.ActivityManager.RecentTaskInfo#CREATOR
unsafe extern "C" fn retain_recent_task(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<RecentTaskInfo>());
}

// API: F:android.app.ActivityManager.RecentTaskInfo#CREATOR
unsafe extern "C" fn release_recent_task(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<RecentTaskInfo>()));
}

unsafe fn send_recent_task(task: Arc<RecentTaskInfo>, receive: ReceiveRecentTask, context: *mut c_void) {
    let loan = crate::native_activity_task_manager_framework::task_organizer_owner::task_info_loan(&task.task);
    let value = unsafe { Reference::from_class_parts(
        Arc::into_raw(task).cast(), retain_recent_task, release_recent_task,
        ReferenceClass::RECENT_TASK_INFO,
    ) };
    receive(context, &value, &loan);
}

fn finished(result: Result<(), CallbackFailure>) -> *mut c_void {
    result.err().map_or(ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// The callback can retain each item before the synchronous result is released.
// API: M:android.app.ActivityTaskManager#getRecentTasks(int,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_activity_task_manager_sdk_get_recent_tasks(
    maximum: i32, flags: i32, user: i32, receive: ReceiveRecentTask, context: *mut c_void,
) -> *mut c_void {
    finished((|| {
        let service = crate::native_activity_task_manager_framework::ActivityTaskManager::get_service()
            .map_err(|error| error.into_callback_failure())?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        for task in service.get_recent_tasks(maximum, flags, user)? {
            send_recent_task(task, receive, context);
        }
        Ok(())
    })())
}

/// Synchronous loans from the normal Binder result. The receiver retains
/// each TaskInfo it keeps before the owner's loan is dropped.
// API: M:android.app.ActivityTaskManager#getTasks(int,boolean,boolean,int)
#[no_mangle]
pub unsafe extern "C" fn native_activity_task_manager_sdk_get_tasks(
    maximum: i32,
    filter_only_visible_recents: bool,
    keep_intent_extra: bool,
    display_id: i32,
    receive: unsafe extern "C" fn(*mut c_void, *const TaskInfoLoan),
    context: *mut c_void,
) -> *mut c_void {
    finished((|| {
        let service = crate::native_activity_task_manager_framework::ActivityTaskManager::get_service()
            .map_err(|error| error.into_callback_failure())?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let tasks = service.get_tasks(crate::native_activity_task_manager_framework::running_tasks::RunningTasksQuery {
            maximum, filter_only_visible_recents, keep_intent_extra, display_id,
        })?;
        for task in tasks {
            let loan = crate::native_activity_task_manager_framework::task_organizer_owner::task_info_loan(&task);
            receive(context, &loan);
        }
        Ok(())
    })())
}

// API: F:android.app.ActivityManager.RecentTaskInfo#CREATOR
#[no_mangle]
pub unsafe extern "C" fn native_recent_task_info_sdk_read(
    parcel: *const c_void, receive: ReceiveRecentTask, context: *mut c_void,
) -> *mut c_void {
    finished((|| {
        let parcel = BorrowedParcel::from_raw(parcel.cast_mut().cast())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        send_recent_task(Arc::new(RecentTaskInfo::read(&parcel)?), receive, context);
        Ok(())
    })())
}

// API: M:android.app.ActivityManager.RecentTaskInfo#writeToParcel(android.os.Parcel,int)
#[no_mangle]
pub unsafe extern "C" fn native_recent_task_info_sdk_write(
    value: *const Reference, parcel: *mut c_void, flags: i32,
) -> *mut c_void {
    finished((|| {
        let value = value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !value.has_class(ReferenceClass::RECENT_TASK_INFO) {
            return Err(native_throwable_sdk::class_cast_message(None));
        }
        let mut parcel = BorrowedParcel::from_raw(parcel.cast())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        (*value.as_ptr().cast::<RecentTaskInfo>()).write_to_parcel(&mut parcel, flags)
    })())
}
// sInstance is independent of IActivityTaskManagerSingleton. Its constructor is
// actually empty; no service lookup or task-state authority is created here.
struct ManagerInstance;
static MANAGER_INSTANCE: once_cell::sync::Lazy<std::sync::Arc<ManagerInstance>> =
    once_cell::sync::Lazy::new(|| std::sync::Arc::new(ManagerInstance));
// API: M:android.app.ActivityTaskManager#getInstance()
unsafe extern "C" fn retain_manager(data: *const std::ffi::c_void) {
    std::sync::Arc::increment_strong_count(data.cast::<ManagerInstance>());
}
// API: M:android.app.ActivityTaskManager#getInstance()
unsafe extern "C" fn release_manager(data: *const std::ffi::c_void) {
    drop(std::sync::Arc::from_raw(data.cast::<ManagerInstance>()));
}
// API: M:android.app.ActivityTaskManager#getInstance()
#[no_mangle]
pub unsafe extern "C" fn native_activity_task_manager_sdk_instance(output: *mut native_application_abi::SharedReference)
    -> *mut std::ffi::c_void {
    let reference = native_application_abi::Reference::from_raw_parts(
        std::sync::Arc::into_raw(MANAGER_INSTANCE.clone()).cast(), retain_manager, release_manager);
    // This empty Singleton is retained atomically and has no thread-affine state.
    output.write(native_application_abi::SharedReference::from_owned(reference));
    std::ptr::null_mut()
}

/// Same ActivityTaskManager.getService then IActivityTaskManager.setLockScreenShown. No new
/// APP cache or endpoint is constructed. remote_exception borrows a writable output.
#[cfg(target_os = "android")]
// API: M:android.app.ActivityTaskManager#getService(), M:android.app.IActivityTaskManager#setLockScreenShown(boolean,boolean)
#[no_mangle]
pub unsafe extern "C" fn native_activity_task_manager_set_lock_screen_shown_sdk(
    showing: bool, aod: bool, remote_exception: *mut bool) -> *mut std::ffi::c_void {
    *remote_exception = false;
    let service = match crate::native_activity_task_manager_framework::ActivityTaskManager::get_service() {
        Ok(Some(service)) => service,
        Ok(None) => return native_throwable_sdk::null_pointer_failure().into_owned_handle(),
        Err(error) => return error.into_callback_failure().into_owned_handle(),
    };
    match service.set_lock_screen_shown(showing, aod) {
        Ok(()) => std::ptr::null_mut(),
        Err(original) => {
            *remote_exception = original.remote_exception;
            original.failure.into_owned_handle()
        },
    }
}

/// # Safety
/// `remote_exception` is a synchronous writable output from the original client.
#[cfg(target_os = "android")]
// API: M:android.app.ActivityTaskManager#getService(), M:android.app.IActivityTaskManager#keyguardGoingAway(int)
#[no_mangle]
pub unsafe extern "C" fn native_activity_task_manager_keyguard_going_away_sdk(
    flags: i32, remote_exception: *mut bool) -> *mut std::ffi::c_void {
    remote_exception.write(false);
    let service = match crate::native_activity_task_manager_framework::ActivityTaskManager::get_service() {
        Ok(Some(service)) => service,
        Ok(None) => return native_throwable_sdk::null_pointer_failure().into_owned_handle(),
        Err(error) => return error.into_callback_failure().into_owned_handle(),
    };
    match service.keyguard_going_away(flags) {
        Ok(()) => std::ptr::null_mut(),
        Err(failure) => {
            remote_exception.write(failure.remote_exception);
            failure.failure.into_owned_handle()
        }
    }
}

#[cfg(target_os = "android")]
fn with_task_service<T>(
    action: impl FnOnce(&crate::native_activity_task_manager_framework::ActivityTaskManager) -> Result<T, native_binder_failure_sdk::BinderTransactionFailure>,
) -> Result<T, native_binder_failure_sdk::BinderTransactionFailure> {
    use native_binder_failure_sdk::BinderTransactionFailure;
    let service = crate::native_activity_task_manager_framework::ActivityTaskManager::get_service()
        .map_err(|error| BinderTransactionFailure { remote_exception: false,
            failure: error.into_callback_failure() })?
        .ok_or_else(|| BinderTransactionFailure { remote_exception: false,
            failure: native_throwable_sdk::null_pointer_failure() })?;
    action(&service)
}

/// # Safety
/// Both outputs are writable for the synchronous call and remain disjoint.
#[cfg(target_os = "android")]
// API: M:android.app.IActivityTaskManager#removeTask(int)
#[no_mangle]
pub unsafe extern "C" fn native_activity_task_manager_sdk_remove_task(task_id: i32,
    removed: *mut bool, remote_exception: *mut bool) -> *mut std::ffi::c_void {
    remote_exception.write(false);
    match with_task_service(|service| service.remove_task(task_id)) {
        Ok(value) => { removed.write(value); std::ptr::null_mut() }
        Err(failure) => {
            remote_exception.write(failure.remote_exception);
            failure.failure.into_owned_handle()
        }
    }
}

/// # Safety
/// Options are null or the same Framework-issued Bundle loan. Both outputs remain writable
/// and disjoint throughout the synchronous call.
#[cfg(target_os = "android")]
// API: M:android.app.IActivityTaskManager#startActivityFromRecents(int,android.os.Bundle)
#[no_mangle]
pub unsafe extern "C" fn native_activity_task_manager_sdk_start_activity_from_recents(task_id: i32,
    options: *const c_void, result: *mut i32, remote_exception: *mut bool) -> *mut c_void {
    use native_binder_failure_sdk::BinderTransactionFailure;
    use crate::native_bundle::Bundle;
    use crate::native_bundle_object::BundleReference;

    remote_exception.write(false);
    let launched = with_task_service(|service| {
        let options = (!options.is_null()).then(|| BundleReference::from_owner_reference(options));
        let options = options.as_ref().map(|options| {
            let mut parcel = binder::binder_impl::Parcel::new();
            options.write_to_parcel(&mut parcel.borrowed(), 0)?;
            parcel.set_data_position(0).map_err(|status|
                native_binder_failure_sdk::status_to_callback_failure(status.into()))?;
            Bundle::read_nullable_original(parcel.borrowed_ref())?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)
        }).transpose().map_err(|failure| BinderTransactionFailure {
            remote_exception: false, failure,
        })?;
        service.start_activity_from_recents(task_id, options.as_ref())
    });
    match launched {
        Ok(value) => { result.write(value); std::ptr::null_mut() }
        Err(failure) => {
            remote_exception.write(failure.remote_exception);
            failure.failure.into_owned_handle()
        }
    }
}

/// # Safety
/// The remote-exception output remains writable through the synchronous call.
#[cfg(target_os = "android")]
// API: M:android.app.IActivityTaskManager#removeAllVisibleRecentTasks()
#[no_mangle]
pub unsafe extern "C" fn native_activity_task_manager_sdk_remove_all_visible_recent_tasks(
    remote_exception: *mut bool) -> *mut std::ffi::c_void {
    remote_exception.write(false);
    match with_task_service(crate::native_activity_task_manager_framework::ActivityTaskManager::remove_all_visible_recent_tasks) {
        Ok(()) => std::ptr::null_mut(),
        Err(failure) => {
            remote_exception.write(failure.remote_exception);
            failure.failure.into_owned_handle()
        }
    }
}

/// # Safety
/// Outputs are exclusive and belong to the same Framework SDK version.
// API: M:android.app.IActivityTaskManager#getTaskSnapshot(int,boolean,boolean)
#[no_mangle]
pub unsafe extern "C" fn native_activity_task_manager_sdk_get_task_snapshot(task_id: i32,
    low_resolution: bool, take_if_needed: bool, present: *mut bool,
    output: *mut crate::native_task_snapshot_sdk::SnapshotLoan,
    remote_exception: *mut bool) -> *mut std::ffi::c_void {
    remote_exception.write(false);
    match with_task_service(|service| service.get_task_snapshot(task_id, low_resolution, take_if_needed)) {
        Ok(snapshot) => {
            present.write(snapshot.is_some());
            if let Some(snapshot) = snapshot {
                output.write(crate::native_activity_task_manager_framework::task_snapshot_owner::loan(&std::sync::Arc::new(snapshot)));
            }
            std::ptr::null_mut()
        }
        Err(failure) => {
            remote_exception.write(failure.remote_exception);
            failure.failure.into_owned_handle()
        }
    }
}
