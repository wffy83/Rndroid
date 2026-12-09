// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/pm/ActivityInfo.java
// Copyright (C) 2007 The Android Open Source Project

//! Stateless ActivityInfo API receiver; the allocation remains in Framework.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
#[derive(Clone)]
/// Original Package query ActivityInfo API lease, allocated by Framework.
pub struct ActivityInfo(Reference);
impl ActivityInfo{
    /// Reads packageName from this SAME already-resolved ActivityInfo, without
    /// re-resolving the Intent or using the explicit Intent's fallback package.
    pub fn package_name(&self)->Result<Vec<u16>,CallbackFailure>{
        // API: F:android.content.pm.PackageItemInfo#packageName
        unsafe extern "C" fn receive(context:*mut c_void,text:*const u16,length:usize)->*mut c_void{
            let output=&mut *context.cast::<Vec<u16>>();
            if output.try_reserve_exact(length).is_err(){return native_throwable_sdk::out_of_memory_failure().into_owned_handle();}
            if length!=0{output.extend_from_slice(std::slice::from_raw_parts(text,length));}
            std::ptr::null_mut()
        }
        extern "C"{fn native_activity_info_sdk_package_query_package_name(input:*const Reference,context:*mut c_void,
            receive:unsafe extern "C" fn(*mut c_void,*const u16,usize)->*mut c_void)->*mut c_void;}
        let mut output=Vec::new();unsafe{failure(native_activity_info_sdk_package_query_package_name(&self.0,
            (&mut output as *mut Vec<u16>).cast(),receive))?;}Ok(output)
    }
    /// Adopts the successful API return without copying or retaining it again.
    /// # Safety
    /// reference is the owned same-version PackageQueryInfo result issued by
    /// this Framework API, not another ActivityInfo issuer or arbitrary handle.
    pub unsafe fn from_owned_reference(reference:Reference)->Self{Self(reference)}
    /// Reads the original inherited PackageItemInfo.name field.
    pub fn name(&self)->Result<Vec<u16>,CallbackFailure>{
        // API: F:android.content.pm.PackageItemInfo#name
        unsafe extern "C" fn receive(context:*mut c_void,text:*const u16,length:usize){
            *context.cast::<Vec<u16>>()=if length==0{Vec::new()}else{std::slice::from_raw_parts(text,length).to_vec()};
        }
        let mut result=Vec::new();unsafe{failure(native_activity_info_sdk_package_query_name(&self.0,(&mut result as *mut Vec<u16>).cast(),receive))?;}Ok(result)
    }
    /// Reads this same query result's original configuration-change bits.
    pub fn config_changes(&self)->Result<i32,CallbackFailure>{let mut value=0;unsafe{failure(native_activity_info_sdk_config_changes(&self.0,&mut value))?;}Ok(value)}
}
unsafe fn failure(error:*mut c_void)->Result<(),CallbackFailure>{if error.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(error))}}
extern "C"{
    fn native_activity_info_sdk_package_query_name(input:*const Reference,context:*mut c_void,receive:unsafe extern "C" fn(*mut c_void,*const u16,usize))->*mut c_void;
    fn native_activity_info_sdk_config_changes(input:*const Reference,output:*mut i32)->*mut c_void;
}
