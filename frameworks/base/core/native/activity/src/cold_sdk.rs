// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Activity.java
// Copyright (C) 2006 The Android Open Source Project

//! Actual inherited ContextWrapper calls on this same Activity's attached mBase.
use super::{receiver,Reference,CallbackFailure};
use native_application_abi::SharedReference;
use std::ffi::c_void;
/// Original same Activity field, not a transaction-record snapshot.
// API: M:android.app.Activity#isChangingConfigurations()
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_is_changing_configurations(activity:*const Reference,output:*mut bool)->*mut c_void{
    receiver(activity).map(|base|output.write(base.is_changing_configurations()))
        .err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original setTitle(getText(id)), including same mTitle store before virtual callback.
/// # Safety
/// Same Activity/Resources/source on the original main owner through RETURN.
// API: M:android.app.Activity#setTitle(int)
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_set_title_resource(activity:*const Reference,id:u32)->*mut c_void{
    let result=(||{let base=receiver(activity)?;let callback=base.paired_callback()?;
        base.set_title_resource(&callback,id)})();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Same actual attach mComponent allocation, also shared by the original
/// Intent component field. Repeated gets never allocate a replacement object.
/// # Safety
/// Actual Activity reference remains retained through owned output publication.
// API: M:android.app.Activity#getComponentName()
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_component_name(activity:*const Reference,present:*mut bool,
    output:*mut Reference)->*mut c_void{
    let result=(||{let base=receiver(activity)?;
        let value=base.component_name();present.write(value.is_some());
        if let Some(value)=value{output.write(crate::native_component_name_sdk_owner::reference(
            crate::native_intent::component_reference::ComponentReference::from_component_name(&value)));}
        Ok::<_,CallbackFailure>(())})();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same live Activity; writable owned same-Executor output.
// API: M:android.content.Context#getMainExecutor()
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_main_executor(activity:*const Reference,out:*mut SharedReference)->*mut c_void{
    let result = (|| {
        let executor = receiver(activity)?.0.context.main_executor()?;
        out.write(crate::native_handler_executor_reference::sdk_reference(executor));
        Ok::<_, CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Permission bytes are a nullable String's synchronous UTF8 lowering.
// API: M:android.content.ContextWrapper#checkSelfPermission(String)
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_check_self_permission(activity:*const Reference,
    permission:*const u8,length:usize,out:*mut i32)->*mut c_void{
    let result=(||{let base=receiver(activity)?;
        let permission=if permission.is_null(){None}else{Some(std::str::from_utf8(std::slice::from_raw_parts(permission,length))
            .map_err(CallbackFailure::new)?)};
        let value=base.0.context.check_self_permission(permission)?;
        out.write(value);Ok::<_,CallbackFailure>(())})();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same Activity/base; success transfers one original AIBinder strong reference.
// API: M:android.content.Context#getIApplicationThread()
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_application_thread(activity:*const Reference,
    out:*mut *mut binder::unstable_api::AIBinder)->*mut c_void{
    use binder::unstable_api::AsNative;
    let result=(||{let base=receiver(activity)?;
        let mut thread=base.0.context.application_thread()?;
        let raw=thread.as_native_mut();extern "C"{fn AIBinder_incStrong(raw:*mut binder::unstable_api::AIBinder);}
        AIBinder_incStrong(raw);out.write(raw);Ok::<_,CallbackFailure>(())})();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
