// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/pm/PackageManager.java
// Copyright (C) 2006 The Android Open Source Project

//! Original AppGlobals IPackageManager and PackageManager.getHomeActivities.
//! This transports the same cached Binder, not a Context PM or another lookup.
#[cfg(native_framework_libcore)]
use crate::native_package_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::Reference;
#[path = "home_api_wire.rs"]
mod wire;
use wire::CandidateOutput;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,sync::Arc};
const FAMILY:&str="android.content.pm.IPackageManager";
#[repr(C)]
struct Manager{declaring:&'static str,client:native_package_client::NativePackageClient}
#[repr(C)]
struct ResolveInfo{declaring:&'static str,activity_info:Arc<crate::native_activity_info_query_owner::PackageQueryInfo>}
// API: M:android.content.pm.IPackageManager#getHomeActivities(java.util.List<android.content.pm.ResolveInfo>)
unsafe extern "C" fn retain_info(data:*const c_void){Arc::increment_strong_count(data.cast::<ResolveInfo>());}
// API: M:android.content.pm.IPackageManager#getHomeActivities(java.util.List<android.content.pm.ResolveInfo>)
unsafe extern "C" fn release_info(data:*const c_void){drop(Arc::from_raw(data.cast::<ResolveInfo>()));}
// API: M:android.app.AppGlobals#getPackageManager()
unsafe extern "C" fn retain(data:*const c_void){Arc::increment_strong_count(data.cast::<Manager>());}
// API: M:android.app.AppGlobals#getPackageManager()
unsafe extern "C" fn release(data:*const c_void){drop(Arc::from_raw(data.cast::<Manager>()));}
unsafe fn original<'a>(input:*const Reference)->Result<&'a Manager,CallbackFailure>{
    let input=input.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !input.has_class(REFERENCE_CLASS.identity()){
        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,"IPackageManager issuer mismatch")));
    }
    if *input.as_ptr().cast::<&'static str>()!=FAMILY{return Err(CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::InvalidData,"IPackageManager declaring class mismatch")));}
    Ok(&*input.as_ptr().cast::<Manager>())
}
// API: M:android.app.AppGlobals#getPackageManager()
#[no_mangle]
pub unsafe extern "C" fn native_app_globals_sdk_package_manager(out:*mut Reference,found:*mut bool)->*mut c_void{
    found.write(false);
    let result=crate::native_package_client::NativePackageClient::connect().map_err(native_binder_death::failure::status_to_callback_failure)
        .map(|value|{if let Some(client)=value{out.write(unsafe { Reference::from_class_parts(Arc::into_raw(Arc::new(Manager{declaring:FAMILY,client})).cast(),retain,release, REFERENCE_CLASS.identity()) });found.write(true);}});
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
// API: M:android.content.pm.IPackageManager#getHomeActivities(java.util.List<android.content.pm.ResolveInfo>)
#[no_mangle]
pub unsafe extern "C" fn native_package_manager_sdk_home_activities(input:*const Reference,list:*const CandidateOutput,
    out:*mut Reference,found:*mut bool,remote:*mut bool)->*mut c_void{
    found.write(false);remote.write(false);
    let result=(||{
        let manager=original(input)?;
        let value=match manager.client.home_activities(){Ok(value)=>value,Err(status)=>{
            remote.write(native_binder_death::is_remote_aidl_exception_status(&status));
            return Err(native_binder_death::failure::status_to_callback_failure(status));
        }};
        let list = list.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // Parcel.readTypedList replaces existing entries, appends new entries,
        // then retires the surplus. Keep those prefixes if an append fails.
        let count = value.candidates.len();
        for (index, candidate) in value.candidates.into_iter().enumerate() {
            let info = Arc::new(ResolveInfo {
                declaring: "android.content.pm.ResolveInfo",
                activity_info: crate::native_activity_info_query_owner::PackageQueryInfo::new(
                    candidate.packageName.to_utf16_vec(), candidate.name.to_utf16_vec(), candidate.configChanges,
                ),
            });
            let reference = unsafe { Reference::from_raw_parts(
                Arc::into_raw(info).cast(), retain_info, release_info,
            ) };
            if !(list.assign)(list.context, index, &reference) {
                return Err(native_throwable_sdk::out_of_memory_failure());
            }
        }
        (list.finish)(list.context, count);
        if let Some(component)=value.homeComponent{
            let component=crate::native_intent::ComponentName::unflatten(&component).ok_or_else(||CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::InvalidData,"Package returned malformed home ComponentName")))?;
            out.write(crate::native_component_name_sdk_owner::reference(
                crate::native_intent::component_reference::ComponentReference::from_component_name(&component)));found.write(true);
        }
        Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
