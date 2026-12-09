// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/packages/SystemUI/shared/src/com/android/systemui/shared/system/ActivityManagerWrapper.java
// Copyright (C) 2015 The Android Open Source Project

//! ActivityManagerWrapper's snapshot and running-task calls to Framework.
use native_activity_task_manager_sdk::ActivityTaskManager;
use native_task_organizer_sdk::TaskInfo;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_activity_client::ActivityTaskReference;
use native_handler_runtime::CallbackFailure;
/// Original catch(Throwable) warns and returns after an actual Android failure.
/// A Native unpaired failure without Throwable readout is not forged/logged as
/// an Android Throwable; retain that producer failure for the caller.
pub fn invalidate_home_task_snapshot(activity:Option<&ActivityTaskReference>)->Result<(),CallbackFailure>{
    if let Err(error)=native_activity_client::invalidate_home_task_snapshot(activity){
        let Some(readout)=native_throwable_sdk::borrowed_readout(&error)else{return Err(error);};
        unsafe { native_log_output::write_exception_nullable(native_log_output::MAIN,5,
            Some(&"ActivityManagerWrapper".to_utf16_vec()),
            Some(&"Failed to invalidate home snapshot".to_utf16_vec()),readout) }?;
    }Ok(())
}

const INVALID_DISPLAY: i32 = -1;

/// ActivityManagerWrapper.getRunningTask reads the first unfiltered task from ATMS.
pub fn running_task() -> Result<Option<TaskInfo>, CallbackFailure> {
    let manager = ActivityTaskManager::get_instance()?;
    Ok(manager.query_tasks(1, false, false, INVALID_DISPLAY)?.into_iter().next())
}

/// Synchronous task activation with ActivityOptions.toBundle's original nullable result.
/// Android Exception and RemoteException are caught by ActivityManagerWrapper;
/// a non-Android implementation failure retains its original failure handle.
pub fn start_activity_from_recents(task_id: i32, options: Option<&native_bundle_object_client::Bundle>)
    -> Result<bool, CallbackFailure> {
    const FIRST_START_SUCCESS_CODE: i32 = 0;
    const LAST_START_SUCCESS_CODE: i32 = 99;
    match native_activity_task_manager_sdk::start_activity_from_recents(task_id, options) {
        Ok(result) => Ok((FIRST_START_SUCCESS_CODE..=LAST_START_SUCCESS_CODE).contains(&result)),
        Err(error) if error.remote_exception || native_throwable_sdk::is_exception(&error.failure) => Ok(false),
        Err(error) => Err(error.failure),
    }
}
