// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless public/private Context APIs used by original Quickstep cold owners.
use super::{Activity,Reference,CallbackFailure};
use native_handler_runtime::ContextMainExecutor;
use std::{ffi::c_void,mem::MaybeUninit};
unsafe fn checked(failure:*mut c_void)->Result<(),CallbackFailure>{
    if failure.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(failure))}
}
impl Activity{
    /// Read the original Activity changing-configurations field.
    pub fn is_changing_configurations(&self)->Result<bool,CallbackFailure>{
        extern "C"{fn native_activity_sdk_is_changing_configurations(activity:*const Reference,out:*mut bool)->*mut c_void;}
        let mut result=false;unsafe{checked(native_activity_sdk_is_changing_configurations(&self.0,&mut result))?;}Ok(result)
    }
    /// Original setTitle resource overload on this same Activity.
    pub fn set_title_resource(&self,id:u32)->Result<(),CallbackFailure>{
        extern "C"{fn native_activity_sdk_set_title_resource(activity:*const Reference,id:u32)->*mut c_void;}
        unsafe { checked(native_activity_sdk_set_title_resource(&self.0,id)) }
    }
    /// Original same mComponent object, not one rebuilt from Intent/name.
    pub fn component_name(&self)->Result<Option<native_component_name_sdk::ComponentName>,CallbackFailure>{
        extern "C"{fn native_activity_sdk_component_name(activity:*const Reference,present:*mut bool,output:*mut Reference)->*mut c_void;}
        let mut present=false;let mut output=MaybeUninit::uninit();
        unsafe {
            checked(native_activity_sdk_component_name(&self.0,&mut present,output.as_mut_ptr()))?;
            Ok(present.then(|| native_component_name_sdk::ComponentName::from_owned_reference(output.assume_init())))
        }
    }
    /// Read the same base Context's original cached HandlerExecutor reference.
    pub fn main_executor(&self) -> Result<ContextMainExecutor, CallbackFailure> {
        extern "C" {
            fn native_activity_sdk_main_executor(activity: *const Reference, out: *mut ContextMainExecutor) -> *mut c_void;
        }
        let mut out = MaybeUninit::uninit();
        unsafe {
            checked(native_activity_sdk_main_executor(&self.0, out.as_mut_ptr()))?;
            Ok(out.assume_init())
        }
    }
    /// Original same-base checkSelfPermission, including nullable permission and failures.
    pub fn check_self_permission(&self,permission:Option<&str>)->Result<i32,CallbackFailure>{
        extern "C"{fn native_activity_sdk_check_self_permission(activity:*const Reference,permission:*const u8,length:usize,out:*mut i32)->*mut c_void;}
        let mut out=0;unsafe{checked(native_activity_sdk_check_self_permission(&self.0,
            permission.map_or(std::ptr::null(),str::as_ptr),permission.map_or(0,str::len),&mut out))?;}Ok(out)
    }
    /// Retain this Activity's existing ActivityThread application-thread Binder.
    pub fn i_application_thread(&self)->Result<binder::SpIBinder,CallbackFailure>{
        extern "C"{fn native_activity_sdk_application_thread(activity:*const Reference,out:*mut *mut binder::unstable_api::AIBinder)->*mut c_void;}
        let mut out=std::ptr::null_mut();unsafe{checked(native_activity_sdk_application_thread(&self.0,&mut out))?;
            binder::unstable_api::new_spibinder(out).ok_or_else(native_throwable_sdk::null_pointer_failure)}
    }
}
