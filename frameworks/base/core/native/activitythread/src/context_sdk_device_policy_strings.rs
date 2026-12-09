// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Same cached DPM/ResourcesManager, for StringCache's original Supplier calls.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{c_void,text,CallbackFailure,Text};
type Receiver=unsafe extern "C" fn(*mut c_void,*const u16,usize,bool)->*mut c_void;
type DefaultString=unsafe extern "C" fn(*mut c_void,*mut c_void,Receiver)->*mut c_void;

/// Folded DPM.getResources().getString, with the original synchronous Supplier.
/// # Safety
/// The manager and callback/sink contexts are live through return.
// API: M:android.app.admin.DevicePolicyManager#getResources(), M:android.app.admin.DevicePolicyResourcesManager#getString(String,java.util.function.Supplier<java.lang.String>)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_device_policy_resources_string(manager:*const c_void,id:Text,
    default:DefaultString,default_context:*mut c_void,
    output:*mut c_void,receive:Receiver)->*mut c_void{
    let result=(||{
        let id=text(id).ok_or_else(||native_throwable_sdk::null_pointer_message(Some(
            &"stringId can't be null".to_utf16_vec())))?;
        let manager=manager.cast::<super::super::NativeContextDevicePolicyManager>().as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let value=manager.resources().get_string(id,
            ||native_device_config_read::get_boolean("device_policy_manager","disable_resources_updatability",false)
                .map_err(native_device_config_read::AppError::into_callback_failure),
            ||{
                // API: M:android.app.admin.DevicePolicyResourcesManager#getString(String,java.util.function.Supplier<java.lang.String>)
                unsafe extern "C" fn capture(context:*mut c_void,units:*const u16,length:usize,present:bool)->*mut c_void{
                    let output=&mut *context.cast::<Option<Option<Vec<u16>>>>();
                    if !present{*output=Some(None);return std::ptr::null_mut();}
                    let mut value=Vec::new();
                    if value.try_reserve_exact(length).is_err(){return native_throwable_sdk::out_of_memory_failure().into_owned_handle();}
                    if length!=0{value.extend_from_slice(std::slice::from_raw_parts(units,length));}
                    *output=Some(Some(value));std::ptr::null_mut()
                }
                let mut value=None;
                let failure=default(default_context,(&mut value as *mut Option<Option<Vec<u16>>>).cast(),capture);
                if !failure.is_null(){return Err(CallbackFailure::from_owned_handle(failure));}
                Ok(value.expect("same original synchronous default String supplier"))
            })?;
        let failure=receive(output,value.as_ref().map_or(std::ptr::null(),Vec::as_ptr),
            value.as_ref().map_or(0,Vec::len),value.is_some());
        if failure.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(failure))}
    })();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original immediate getManagedSubscriptionsPolicy().getPolicyType() read.
/// # Safety
/// Manager is the original retained non-parent DPM; output is exclusive.
// API: M:android.app.admin.DevicePolicyManager#getManagedSubscriptionsPolicy(), M:android.app.admin.ManagedSubscriptionsPolicy#getPolicyType()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_device_policy_managed_subscription_type(manager:*const c_void,
    output:*mut i32)->*mut c_void{
    let result=(||{
        let manager=manager.cast::<super::super::NativeContextDevicePolicyManager>().as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let value=manager.managed_subscriptions_policy().map_err(|original|{
            let original=if native_binder_death::is_remote_aidl_exception_status(&original){
                native_binder_death::remote_exception::rethrow_from_system_server(original)
            }else{original};
            native_binder_failure_sdk::status_to_callback_failure(original)
        })?;
        output.write(value);Ok::<_,CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
