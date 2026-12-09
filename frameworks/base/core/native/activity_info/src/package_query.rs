// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/pm/ActivityInfo.java
// Copyright (C) 2007 The Android Open Source Project

//! The original Package query's ActivityInfo result, not a second PM query.
//! Only fields read by the selected consumer are projected by its API SDK.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,sync::Arc};
const FAMILY:&str="android.content.pm.ActivityInfo";
/// The ActivityInfo fields selected by the original package query.
#[repr(C)]
pub struct PackageQueryInfo{
    declaring:&'static str,
    /// Original inherited packageName, in UTF-16.
    pub package_name:Vec<u16>,
    /// Original component name, in UTF-16.
    pub name:Vec<u16>,
    /// Original ActivityInfo configuration-change flags.
    pub config_changes:i32,
}
impl PackageQueryInfo{
    /// Stores the selected fields without issuing another package query.
    pub fn new(package_name:Vec<u16>,name:Vec<u16>,config_changes:i32)->Arc<Self>{
        Arc::new(Self{declaring:FAMILY,package_name,name,config_changes})
    }
}
// API: M:android.content.pm.PackageManager#resolveActivity(android.content.Intent,int), M:android.content.pm.PackageManager#getActivityInfo(android.content.ComponentName,int)
unsafe extern "C" fn retain(data:*const c_void){Arc::increment_strong_count(data.cast::<PackageQueryInfo>());}
// API: M:android.content.pm.PackageManager#resolveActivity(android.content.Intent,int), M:android.content.pm.PackageManager#getActivityInfo(android.content.ComponentName,int)
unsafe extern "C" fn release(data:*const c_void){drop(Arc::from_raw(data.cast::<PackageQueryInfo>()));}
/// Transfers one strong query-result root into its original ABI reference.
pub fn reference(info:Arc<PackageQueryInfo>)->Reference{unsafe { Reference::from_class_parts(Arc::into_raw(info).cast(),retain,release, REFERENCE_CLASS.identity()) }}
unsafe fn original<'a>(reference:*const Reference)->Result<&'a PackageQueryInfo,CallbackFailure>{
    let reference=reference.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !reference.has_class(REFERENCE_CLASS.identity())||reference.as_ptr().is_null(){
        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,"ActivityInfo issuer mismatch")));
    }
    // The canonical family prefix, not generic retain/release code addresses,
    // proves the allocation's immutable declaring fact before the full read.
    if *reference.as_ptr().cast::<&'static str>()!=FAMILY{
        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,"ActivityInfo class mismatch")));
    }
    Ok(&*reference.as_ptr().cast::<PackageQueryInfo>())
}
/// Borrows this query result's original UTF-16 name for the synchronous receiver.
/// # Safety
/// A nonnull `input` must point to a live canonical query-result reference. The receiver
/// and its context must be valid for this call and must not retain the borrowed
/// text pointer; the enclosing source/code must cover the receiver's return.
// API: F:android.content.pm.PackageItemInfo#name
#[no_mangle]
pub unsafe extern "C" fn native_activity_info_sdk_package_query_name(input:*const Reference,context:*mut c_void,
    receive:unsafe extern "C" fn(*mut c_void,*const u16,usize))->*mut c_void{
    match original(input){Ok(info)=>{receive(context,info.name.as_ptr(),info.name.len());std::ptr::null_mut()},
        Err(error)=>error.into_owned_handle()}
}
/// Reads the original inherited packageName on this same resolved ActivityInfo.
/// # Safety
/// Canonical retained query-result receiver and synchronous callback/context;
/// the callback copies borrowed UTF16 and returns null or an owned failure.
// API: F:android.content.pm.PackageItemInfo#packageName
#[no_mangle]
pub unsafe extern "C" fn native_activity_info_sdk_package_query_package_name(input:*const Reference,context:*mut c_void,
    receive:unsafe extern "C" fn(*mut c_void,*const u16,usize)->*mut c_void)->*mut c_void{
    let result=(||{
        let info=original(input)?;
        let failure=receive(context,info.package_name.as_ptr(),info.package_name.len());
        if failure.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(failure))}
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Reads the original query result's configuration-change flags.
/// # Safety
/// A nonnull `input` must point to a live canonical query-result reference.
/// On success, `output` must be writable for one `i32`; retain source/code to return.
// API: F:android.content.pm.ActivityInfo#configChanges
#[no_mangle]
pub unsafe extern "C" fn native_activity_info_sdk_config_changes(input:*const Reference,output:*mut i32)->*mut c_void{
    match original(input){Ok(info)=>{output.write(info.config_changes);std::ptr::null_mut()},Err(error)=>error.into_owned_handle()}
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
