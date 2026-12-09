// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityTaskManager.java
// Copyright (C) 2018 The Android Open Source Project

//! Original ActivityTaskManager.RootTaskInfo, with TaskInfo's base LAST on wire.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_activity_task_manager_framework::{ActivityTaskManager,task_organizer::RunningTaskInfo};
use binder::binder_impl::{BorrowedParcel,FIRST_CALL_TRANSACTION};
use native_application_abi::Reference;
use native_binder_failure_sdk::{self as failure,BinderTransactionFailure};
use native_binder_death::proxy;
use native_handler_runtime::CallbackFailure;
use crate::native_rect::Rect;
use std::{ffi::c_void,sync::Arc};
/// Original RootTaskInfo value, whose superclass TaskInfo is last on the Parcel wire.
pub struct RootTaskInfo{
    /// Same canonical TaskInfo base supplied by the original root task.
    pub base:Arc<RunningTaskInfo>,
    /// Original root-task bounds.
    pub bounds:Rect,
    /// Original child leaf-task IDs in their producer's order.
    pub child_task_ids:Vec<i32>,
    /// Original nullable child-task names.
    pub child_task_names:Vec<Option<Vec<u16>>>,
    /// Original typed nullable child-task Rect values.
    pub child_task_bounds:Vec<Option<Rect>>,
    /// Original child-task user IDs in the same child order.
    pub child_task_user_ids:Vec<i32>,
    /// Original root-task visibility result.
    pub visible:bool,
    /// Original root-task position on its display.
    pub position:i32,
}
fn integer(parcel:&mut BorrowedParcel<'_>,value:i32)->Result<(),CallbackFailure>{proxy::write_int(parcel,value).map_err(failure::status_to_callback_failure)}
fn rect(parcel:&mut BorrowedParcel<'_>,value:Option<&Rect>)->Result<(),CallbackFailure>{
    integer(parcel,i32::from(value.is_some()))?;if let Some(rect)=value{for v in [rect.left,rect.top,rect.right,rect.bottom]{integer(parcel,v)?;}}Ok(())
}
fn read_rect(parcel:&BorrowedParcel<'_>)->Option<Rect>{if proxy::read_int(parcel)==0{None}else{
    Some(Rect{left:proxy::read_int(parcel),top:proxy::read_int(parcel),right:proxy::read_int(parcel),bottom:proxy::read_int(parcel)})}}
fn read_len(parcel:&BorrowedParcel<'_>)->Result<usize,CallbackFailure>{usize::try_from(proxy::read_int(parcel)).map_err(|error|CallbackFailure::new(
    std::io::Error::new(std::io::ErrorKind::Unsupported,format!("RootTaskInfo null array outside Task producer: {error}"))))}
fn array<T>(count:usize)->Result<Vec<T>,CallbackFailure>{let mut out=Vec::new();out.try_reserve_exact(count).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;Ok(out)}
impl RootTaskInfo{
    /// Writes the original root fields first, then the same TaskInfo base.
    pub fn write_to_parcel(&self,parcel:&mut BorrowedParcel<'_>,flags:i32)->Result<(),CallbackFailure>{
        rect(parcel,Some(&self.bounds))?;
        integer(parcel,self.child_task_ids.len() as i32)?;for v in &self.child_task_ids{integer(parcel,*v)?;}
        integer(parcel,self.child_task_names.len() as i32)?;for v in &self.child_task_names{proxy::write_string16(parcel,v.as_deref()).map_err(failure::status_to_callback_failure)?;}
        integer(parcel,self.child_task_bounds.len() as i32)?;for v in &self.child_task_bounds{rect(parcel,v.as_ref())?;}
        integer(parcel,self.child_task_user_ids.len() as i32)?;for v in &self.child_task_user_ids{integer(parcel,*v)?;}
        integer(parcel,i32::from(self.visible))?;integer(parcel,self.position)?;
        crate::native_activity_task_manager_framework::task_info_parcel::write_base(&self.base,parcel,flags)
    }
    /// Reads that same RootTaskInfo-specific field order and final TaskInfo base.
    pub fn read_from_parcel(parcel:&BorrowedParcel<'_>)->Result<Arc<Self>,CallbackFailure>{
        let bounds=read_rect(parcel).ok_or_else(||CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Unsupported,"RootTaskInfo null bounds outside Task producer")))?;
        let n=read_len(parcel)?;let mut ids=array(n)?;for _ in 0..n{ids.push(proxy::read_int(parcel));}
        let n=read_len(parcel)?;let mut names=array(n)?;for _ in 0..n{names.push(proxy::read_string16(parcel));}
        let n=read_len(parcel)?;let mut bounds_children=array(n)?;for _ in 0..n{bounds_children.push(read_rect(parcel));}
        let n=read_len(parcel)?;let mut users=array(n)?;for _ in 0..n{users.push(proxy::read_int(parcel));}
        let visible=proxy::read_int(parcel)!=0;let position=proxy::read_int(parcel);
        let base=crate::native_activity_task_manager_framework::task_info_parcel::read_base(parcel,0)?;
        Ok(Arc::new(Self{base,bounds,child_task_ids:ids,child_task_names:names,child_task_bounds:bounds_children,
            child_task_user_ids:users,visible,position}))
    }
}
fn transport(failure:CallbackFailure)->BinderTransactionFailure{BinderTransactionFailure{
    remote_exception:native_binder_death::is_remote_callback_failure(&failure),failure}}
impl ActivityTaskManager{
    /// Queries the same ATMS owner locally or through its original nullable Binder result.
    pub fn get_root_task_info(&self,mode:i32,activity_type:i32)->Result<Option<Arc<RootTaskInfo>>,BinderTransactionFailure>{
        if let Some(local)=&self.local{return unsafe{(local.root_task_info)(local.context,mode,activity_type)}.map_err(transport);}
        let descriptor:Vec<_>="android.app.IActivityTaskManager".to_utf16_vec();
        let reply=failure::transact_with_descriptor(&self._binder,&descriptor,FIRST_CALL_TRANSACTION+54,0,true,
            |mut parcel|{integer(&mut parcel,mode)?;integer(&mut parcel,activity_type)})?;
        let parcel=reply.parcel.as_ref().ok_or_else(||transport(CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::InvalidData,"getRootTaskInfo missing synchronous reply"))))?;
        let parcel=parcel.borrowed_ref();failure::read_exception(parcel)?;
        if proxy::read_int(parcel)==0{Ok(None)}else{RootTaskInfo::read_from_parcel(parcel).map(Some).map_err(transport)}
    }
}
// API: M:android.app.IActivityTaskManager#getRootTaskInfo(int,int)
unsafe extern "C" fn retain(data:*const c_void){Arc::increment_strong_count(data.cast::<RootTaskInfo>());}
// API: M:android.app.IActivityTaskManager#getRootTaskInfo(int,int)
unsafe extern "C" fn release(data:*const c_void){drop(Arc::from_raw(data.cast::<RootTaskInfo>()));}
// API: M:android.app.IActivityTaskManager#getRootTaskInfo(int,int)
/// Transports the original nullable RootTaskInfo result and RemoteException classification.
/// # Safety
/// Outputs are nonnull aligned writable storage; `out` is uninitialized and is read
/// only after success with `found=true`. The boolean outputs remain valid throughout.
#[no_mangle]
pub unsafe extern "C" fn native_activity_task_manager_sdk_root_task_info(mode:i32,kind:i32,
    out:*mut Reference,found:*mut bool,remote:*mut bool)->*mut c_void{
    found.write(false);remote.write(false);
    let result=(||{
        let manager=ActivityTaskManager::get_service().map_err(|error|transport(error.into_callback_failure()))?
            .ok_or_else(||transport(native_throwable_sdk::null_pointer_failure()))?;
        if let Some(info)=manager.get_root_task_info(mode,kind)?{out.write(unsafe { Reference::from_raw_parts(Arc::into_raw(info).cast(),retain,release) });found.write(true);}
        Ok::<_,BinderTransactionFailure>(())
    })();match result{Ok(())=>std::ptr::null_mut(),Err(error)=>{remote.write(error.remote_exception);error.failure.into_owned_handle()}}
}
