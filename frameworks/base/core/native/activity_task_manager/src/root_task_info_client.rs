// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure IActivityTaskManager nullable canonical RootTaskInfo API lease.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,mem::MaybeUninit};
/// Same canonical Framework RootTaskInfo returned by the original query.
pub struct RootTaskInfo(Reference);
/// Original query failure and its checked RemoteException classification.
pub struct BinderTransactionFailure{
    /// True only for the original checked remote-failure catch family.
    pub remote_exception:bool,
    /// Same owned original failure, not a null-result substitute.
    pub failure:CallbackFailure}
/// Queries the original nullable root task by windowing mode and activity type.
pub fn get_root_task_info(mode:i32,kind:i32)->Result<Option<RootTaskInfo>,BinderTransactionFailure>{unsafe{
    extern "C"{fn native_activity_task_manager_sdk_root_task_info(mode:i32,kind:i32,out:*mut Reference,found:*mut bool,remote:*mut bool)->*mut c_void;}
    let mut out=MaybeUninit::uninit();let mut found=false;let mut remote=false;
    let error=native_activity_task_manager_sdk_root_task_info(mode,kind,out.as_mut_ptr(),&mut found,&mut remote);
    if !error.is_null(){return Err(BinderTransactionFailure{remote_exception:remote,failure:CallbackFailure::from_owned_handle(error)});}
    Ok(if found{Some(RootTaskInfo(out.assume_init()))}else{None})
}}
