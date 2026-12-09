// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Selected original AppWidgetManager/ProviderInfo API projection. Context
//! caching, Binder identity and all provider fields stay on their real owners.
use super::super::{NativeApplicationContext,NativeContextAppWidgetManager,NativeContextPackageManager};
use native_application_abi::{Reference, ReferenceClass};
use native_context_sdk_abi::AppWidgetManagerHandle;
use crate::native_appwidget_manager_client::{provider_info::ProviderList,sdk};
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
type ListReceiver=unsafe extern "C" fn(*mut c_void,*const Reference,usize)->*mut c_void;
type TextReceiver=unsafe extern "C" fn(*mut c_void,*const u16,usize,bool)->*mut c_void;
impl NativeContextAppWidgetManager{
    /// Same CachedServiceFetcher result and canonical SDK lease, also used by
    /// ContextWrapper/Activity's original inherited service getter.
    pub(crate) fn into_sdk(self) -> AppWidgetManagerHandle {
        let reference = unsafe { super::reference_with_class(self, Some(ReferenceClass::CONTEXT_APP_WIDGET_MANAGER)) };
        AppWidgetManagerHandle::from_owner_reference(reference).expect("original AppWidgetManager lease")
    }
}
fn finish(result:Result<(),CallbackFailure>)->*mut c_void{
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
unsafe fn manager<'a>(value:*const Reference)->Result<&'a NativeContextAppWidgetManager,CallbackFailure>{
    let value=value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    Ok(&*value.as_ptr().cast::<NativeContextAppWidgetManager>())
}
unsafe fn receive_list(value:ProviderList,context:*mut c_void,receive:ListReceiver)->Result<(),CallbackFailure>{
    // The original manager converts null service/slice to its own empty list;
    // this facade neither substitutes an empty result nor skips that call.
    let value=value.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let mut refs=Vec::new();refs.try_reserve_exact(value.len()).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
    for info in value{refs.push(sdk::reference(info.ok_or_else(native_throwable_sdk::null_pointer_failure)?));}
    let failure=receive(context,refs.as_ptr(),refs.len());
    if failure.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(failure))}
}
/// # Safety
/// Same ContextImpl payload and writable nullable API output pair.
// API: M:android.content.Context#getSystemService(Class<T>)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_app_widget_manager(context:*const c_void,present:*mut bool,
    output: *mut AppWidgetManagerHandle) -> *mut c_void {
    finish((|| {
        let manager = unsafe { (*context.cast::<NativeApplicationContext>()).app_widget_manager() }
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        unsafe {
            present.write(manager.is_some());
            if let Some(manager) = manager {
                output.write(manager.into_sdk());
            }
        }
        Ok(())
    })())
}
/// # Safety
/// Same cached manager; receive borrows actual same-object items until return.
// API: M:android.appwidget.AppWidgetManager#getInstalledProvidersForProfile(android.os.UserHandle)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_app_widget_installed_for_profile(value:*const Reference,
    profile:i32,profile_present:bool,context:*mut c_void,receive:ListReceiver)->*mut c_void{
    finish((||receive_list(manager(value)?.installed_providers_for_profile(profile_present.then_some(profile))?,context,receive))())
}
/// # Safety
/// Nullable UTF16 package and UserHandle are borrowed in original argument order.
// API: M:android.appwidget.AppWidgetManager#getInstalledProvidersForPackage(String,android.os.UserHandle)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_app_widget_installed_for_package(value:*const Reference,
    package:*const u16,length:usize,package_present:bool,profile:i32,profile_present:bool,
    context:*mut c_void,receive:ListReceiver)->*mut c_void{
    finish((||{
        let package=package_present.then(||if length==0{&[]}else{std::slice::from_raw_parts(package,length)});
        receive_list(manager(value)?.installed_providers_for_package(package,profile_present.then_some(profile))?,context,receive)
    })())
}
unsafe fn receive_text(value:Option<Vec<u16>>,context:*mut c_void,receive:TextReceiver)->Result<(),CallbackFailure>{
    let failure=receive(context,value.as_ref().map_or(std::ptr::null(),|value|value.as_ptr()),
        value.as_ref().map_or(0,Vec::len),value.is_some());
    if failure.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(failure))}
}
fn trim(value:&[u16])->Vec<u16>{
    let start=value.iter().position(|unit|*unit>0x20).unwrap_or(value.len());
    let end=value.iter().rposition(|unit|*unit>0x20).map_or(start,|index|index+1);
    value[start..end].to_vec()
}
/// # Safety
/// Same ProviderInfo and nullable cached PackageManager; no field borrow crosses policy.
// API: M:android.appwidget.AppWidgetProviderInfo#loadLabel(android.content.pm.PackageManager)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_app_widget_info_label(value:*const Reference,package_manager:*const Reference,
    context:*mut c_void,receive:TextReceiver)->*mut c_void{
    finish((||{
        let info=sdk::original(value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let receiver=info.read(|info|info.provider_info.clone()).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let manager=package_manager.as_ref().map(|value|&*value.as_ptr().cast::<NativeContextPackageManager>());
        let label=NativeContextPackageManager::generated_widget_receiver_label(manager,&receiver)?;
        receive_text(label.as_deref().map(|label|trim(label)),context,receive)
    })())
}
/// # Safety
/// Same ProviderInfo and original Context payload. Description policy evaluates
/// getPackageManager and its arguments only on the original valid-resource arm.
// API: M:android.appwidget.AppWidgetProviderInfo#loadDescription(android.content.Context)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_app_widget_info_description(value:*const Reference,context_payload:*const c_void,
    context:*mut c_void,receive:TextReceiver)->*mut c_void{
    finish((||{
        let info=sdk::original(value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let id=info.read(|info|info.description_resource);
        let text=if id!=-1&&id as u32&0xff00_0000!=0&&id&0x00ff_0000!=0{
            let manager=(*context_payload.cast::<NativeApplicationContext>()).package_manager()
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            let receiver=info.read(|info|info.provider_info.clone()).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let id=info.read(|info|info.description_resource);
            manager.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .text_for_resolved_application_utf16(receiver.component.package_utf16(),id as u32,&receiver.application_resources)?
                .as_deref().map(|value|trim(value))
        }else{None};
        receive_text(text,context,receive)
    })())
}
