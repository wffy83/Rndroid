// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AppWidgetProviderInfo API projections. All mutable fields remain
//! on its same Framework allocation; no APP row or provider DTO is produced.
use crate::native_appwidget_manager_client::provider_info::{ProviderInfo,ProviderInfoAllocation};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use crate::native_parceled_list_slice::ParcelableElement;
use std::{ffi::c_void,sync::Arc};

/// Transfer one owned same-Framework ProviderInfo allocation into its SDK reference.
pub fn reference(info:ProviderInfo)->Reference{
    unsafe { Reference::from_class_parts(Arc::into_raw(info).cast(),retain,release, REFERENCE_CLASS.identity()) }
}
/// # Safety
/// Only this same owner-issued API object is admitted, never an APP layout.
pub unsafe fn original(value:&Reference)->Result<&ProviderInfoAllocation,CallbackFailure>{
    if !value.has_class(REFERENCE_CLASS.identity()){
        return Err(CallbackFailure::new(InvalidProviderInfo));
    }
    Ok(&*value.as_ptr().cast::<ProviderInfoAllocation>())
}
/// Same allocating owner retains its canonical object for a Frame-only caller.
/// # Safety
/// Original SDK issuer is checked before the Arc is retained; no APP layout.
pub unsafe fn original_arc(value:&Reference)->Result<ProviderInfo,CallbackFailure>{
    original(value)?;
    retain(value.as_ptr());Ok(Arc::from_raw(value.as_ptr().cast::<ProviderInfoAllocation>()))
}
// API: M:android.appwidget.AppWidgetManager#getInstalledProvidersForProfile(android.os.UserHandle)
unsafe extern "C" fn retain(data:*const c_void){Arc::increment_strong_count(data.cast::<ProviderInfoAllocation>());}
// API: M:android.appwidget.AppWidgetManager#getInstalledProvidersForProfile(android.os.UserHandle)
unsafe extern "C" fn release(data:*const c_void){drop(Arc::from_raw(data.cast::<ProviderInfoAllocation>()));}
fn finish(result:Result<(),CallbackFailure>)->*mut c_void{
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original public field read on this same ProviderInfo allocation.
/// # Safety
/// Canonical live receiver and writable primitive output through return.
// API: F:android.appwidget.AppWidgetProviderInfo#minWidth
#[no_mangle]
pub unsafe extern "C" fn native_appwidget_info_sdk_min_width(value:*const Reference,output:*mut i32)->*mut c_void{
    finish((||{let value=value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        output.write(original(value)?.read(|info|info.min_width));Ok(())})())
}
/// Original public field read on this same ProviderInfo allocation.
/// # Safety
/// Canonical live receiver and writable primitive output through return.
// API: F:android.appwidget.AppWidgetProviderInfo#minHeight
#[no_mangle]
pub unsafe extern "C" fn native_appwidget_info_sdk_min_height(value:*const Reference,output:*mut i32)->*mut c_void{
    finish((||{let value=value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        output.write(original(value)?.read(|info|info.min_height));Ok(())})())
}
/// Original public field read on this same ProviderInfo allocation.
/// # Safety
/// Canonical live receiver and writable primitive output through return.
// API: F:android.appwidget.AppWidgetProviderInfo#minResizeWidth
#[no_mangle]
pub unsafe extern "C" fn native_appwidget_info_sdk_min_resize_width(value:*const Reference,output:*mut i32)->*mut c_void{
    finish((||{let value=value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        output.write(original(value)?.read(|info|info.min_resize_width));Ok(())})())
}
/// Original public field read on this same ProviderInfo allocation.
/// # Safety
/// Canonical live receiver and writable primitive output through return.
// API: F:android.appwidget.AppWidgetProviderInfo#minResizeHeight
#[no_mangle]
pub unsafe extern "C" fn native_appwidget_info_sdk_min_resize_height(value:*const Reference,output:*mut i32)->*mut c_void{
    finish((||{let value=value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        output.write(original(value)?.read(|info|info.min_resize_height));Ok(())})())
}
/// Original public field read on this same ProviderInfo allocation.
/// # Safety
/// Canonical live receiver and writable primitive output through return.
// API: F:android.appwidget.AppWidgetProviderInfo#maxResizeWidth
#[no_mangle]
pub unsafe extern "C" fn native_appwidget_info_sdk_max_resize_width(value:*const Reference,output:*mut i32)->*mut c_void{
    finish((||{let value=value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        output.write(original(value)?.read(|info|info.max_resize_width));Ok(())})())
}
/// Original public field read on this same ProviderInfo allocation.
/// # Safety
/// Canonical live receiver and writable primitive output through return.
// API: F:android.appwidget.AppWidgetProviderInfo#maxResizeHeight
#[no_mangle]
pub unsafe extern "C" fn native_appwidget_info_sdk_max_resize_height(value:*const Reference,output:*mut i32)->*mut c_void{
    finish((||{let value=value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        output.write(original(value)?.read(|info|info.max_resize_height));Ok(())})())
}
/// Original public field read on this same ProviderInfo allocation.
/// # Safety
/// Canonical live receiver and writable primitive output through return.
// API: F:android.appwidget.AppWidgetProviderInfo#targetCellWidth
#[no_mangle]
pub unsafe extern "C" fn native_appwidget_info_sdk_target_cell_width(value:*const Reference,output:*mut i32)->*mut c_void{
    finish((||{let value=value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        output.write(original(value)?.read(|info|info.target_cell_width));Ok(())})())
}
/// Original public field read on this same ProviderInfo allocation.
/// # Safety
/// Canonical live receiver and writable primitive output through return.
// API: F:android.appwidget.AppWidgetProviderInfo#targetCellHeight
#[no_mangle]
pub unsafe extern "C" fn native_appwidget_info_sdk_target_cell_height(value:*const Reference,output:*mut i32)->*mut c_void{
    finish((||{let value=value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        output.write(original(value)?.read(|info|info.target_cell_height));Ok(())})())
}
/// Original public field read on this same ProviderInfo allocation.
/// # Safety
/// Canonical live receiver and writable primitive output through return.
// API: F:android.appwidget.AppWidgetProviderInfo#widgetFeatures
#[no_mangle]
pub unsafe extern "C" fn native_appwidget_info_sdk_widget_features(value:*const Reference,output:*mut i32)->*mut c_void{
    finish((||{let value=value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        output.write(original(value)?.read(|info|info.widget_features));Ok(())})())
}
/// Original public field read on this same ProviderInfo allocation.
/// # Safety
/// Canonical live receiver and writable primitive output through return.
// API: F:android.appwidget.AppWidgetProviderInfo#icon
#[no_mangle]
pub unsafe extern "C" fn native_appwidget_info_sdk_icon(value:*const Reference,output:*mut i32)->*mut c_void{
    finish((||{let value=value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        output.write(original(value)?.read(|info|info.icon));Ok(())})())
}

/// # Safety
/// Canonical receiver and nullable output pair, live through this field read.
// API: F:android.appwidget.AppWidgetProviderInfo#provider
#[no_mangle]
pub unsafe extern "C" fn native_appwidget_info_sdk_provider(value:*const Reference,present:*mut bool,
    output:*mut Reference)->*mut c_void{
    finish((||{
        let info=original(value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let provider=info.read(|info|info.provider.clone());
        present.write(provider.is_some());
        if let Some(provider)=provider{output.write(crate::native_component_name_sdk_owner::reference(
            crate::native_intent::component_reference::ComponentReference::from_utf16_name(&provider)));}
        Ok(())
    })())
}
/// # Safety
/// Same original receiver; getProfile creates a fresh UserHandle on EACH call.
/// Object and identifier outputs describe that one allocation.
// API: M:android.appwidget.AppWidgetProviderInfo#getProfile()
#[no_mangle]
pub unsafe extern "C" fn native_appwidget_info_sdk_profile(value:*const Reference,output:*mut Reference,identifier:*mut i32)->*mut c_void{
    finish((||{
        let info=original(value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let receiver=info.read(|info|info.provider_info.clone()).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let user=crate::native_user_handle_object::new(receiver.application_resources.uid/100_000)?;
        identifier.write(user.identifier());
        output.write(crate::native_user_handle_object::reference(user));Ok(())
    })())
}
/// Original selected superclass writeToParcel→Parcel constructor sequence.
/// Uses the same existing owner codec, not a field snapshot in the APP.
/// # Safety
/// Canonical receiver and writable owned output; no borrowed field escapes.
// API: M:android.appwidget.AppWidgetProviderInfo#writeToParcel(android.os.Parcel,int), C:android.appwidget.AppWidgetProviderInfo#<init>(android.os.Parcel)
#[no_mangle]
pub unsafe extern "C" fn native_appwidget_info_sdk_parcel_copy(value:*const Reference,output:*mut Reference)->*mut c_void{
    finish((||{
        let info=original(value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let mut parcel=binder::binder_impl::Parcel::new();
        info.write_to_parcel(&mut parcel.borrowed(),0)?;
        parcel.borrowed_ref().set_data_position(0).map_err(|code|
            native_binder_failure_sdk::status_to_callback_failure(binder::Status::from(code)))?;
        let copy=ProviderInfoAllocation::read_from_parcel(parcel.borrowed_ref())?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        output.write(reference(Arc::new(copy)));Ok(())
    })())
}
#[derive(Debug)]struct InvalidProviderInfo;
impl std::fmt::Display for InvalidProviderInfo{
    fn fmt(&self,out:&mut std::fmt::Formatter<'_>)->std::fmt::Result{out.write_str("AppWidgetProviderInfo has another original API issuer")}
}
impl std::error::Error for InvalidProviderInfo{}

/// Same canonical provider configuration component field.
/// # Safety
/// Original live ProviderInfo issuer and writable nullable ComponentName output.
// API: F:android.appwidget.AppWidgetProviderInfo#configure
#[no_mangle]
pub unsafe extern "C" fn native_appwidget_info_sdk_configure(value:*const Reference,present:*mut bool,
    output:*mut Reference)->*mut c_void{
    finish((||{
        let info=original(value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let component=info.read(|info|info.configure.clone());
        present.write(component.is_some());
        // Bind the same captured ComponentName fields after the data guard ends.
        if let Some(component)=component{output.write(crate::native_component_name_sdk_owner::reference(
            crate::native_intent::component_reference::ComponentReference::from_utf16_name(&component)));}
        Ok(())
    })())
}
/// Same canonical provider category field, without copying ProviderInfo.
/// # Safety
/// Original live receiver and primitive output.
// API: F:android.appwidget.AppWidgetProviderInfo#widgetCategory
#[no_mangle]
pub unsafe extern "C" fn native_appwidget_info_sdk_widget_category(value:*const Reference,output:*mut i32)->*mut c_void{
    finish((||{
        let info=original(value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        output.write(info.read(|info|info.widget_category));Ok(())
    })())
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
