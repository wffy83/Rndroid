// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DPM String/Supplier API values only; no policy/resource state in the APP SDK.
use super::{c_void,CallbackFailure,DevicePolicyManager,Text};
type Receiver=unsafe extern "C" fn(*mut c_void,*const u16,usize,bool)->*mut c_void;
type DefaultString=unsafe extern "C" fn(*mut c_void,*mut c_void,Receiver)->*mut c_void;
impl DevicePolicyManager{
    /// Reads the original policy resource String with this same synchronous default supplier.
    pub fn resource_string(&self,id:Option<&str>,mut default:impl FnMut()->Result<Option<Vec<u16>>,CallbackFailure>)->Result<Option<Vec<u16>>,CallbackFailure>{
        // API: M:android.app.admin.DevicePolicyResourcesManager#getString(String,java.util.function.Supplier<java.lang.String>)
        unsafe extern "C" fn supply<F:FnMut()->Result<Option<Vec<u16>>,CallbackFailure>>(context:*mut c_void,
            output:*mut c_void,receive:Receiver)->*mut c_void{
            match (*context.cast::<F>())(){
                Ok(value)=>receive(output,value.as_ref().map_or(std::ptr::null(),Vec::as_ptr),
                    value.as_ref().map_or(0,Vec::len),value.is_some()),
                Err(original)=>original.into_owned_handle(),
            }
        }
        fn call<F:FnMut()->Result<Option<Vec<u16>>,CallbackFailure>>(manager:&DevicePolicyManager,id:Option<&str>,
            default:&mut F)->Result<Option<Vec<u16>>,CallbackFailure>{
            let mut value=None;
            let failure=unsafe{native_context_sdk_device_policy_resources_string(manager.0.as_ptr(),Text::optional(id),
                supply::<F>,(default as *mut F).cast(),(&mut value as *mut Option<Option<Vec<u16>>>).cast(),capture)};
            checked(failure)?;
            Ok(value.expect("original synchronous DPM String API"))
        }
        call(self,id,&mut default)
    }
    /// Reads the original managed-subscriptions policy type from this same manager.
    pub fn managed_subscriptions_policy_type(&self)->Result<i32,CallbackFailure>{
        let mut value=0;
        checked(unsafe{native_context_sdk_device_policy_managed_subscription_type(self.0.as_ptr(),&mut value)})?;
        Ok(value)
    }
}
// API: M:android.app.admin.DevicePolicyResourcesManager#getString(String,java.util.function.Supplier<java.lang.String>)
unsafe extern "C" fn capture(context:*mut c_void,units:*const u16,length:usize,present:bool)->*mut c_void{
    let output=&mut *context.cast::<Option<Option<Vec<u16>>>>();
    if !present{*output=Some(None);return std::ptr::null_mut();}
    let mut value=Vec::new();
    if value.try_reserve_exact(length).is_err(){return native_throwable_sdk::out_of_memory_failure().into_owned_handle();}
    if length!=0{value.extend_from_slice(std::slice::from_raw_parts(units,length));}
    *output=Some(Some(value));std::ptr::null_mut()
}
fn checked(failure:*mut c_void)->Result<(),CallbackFailure>{
    if failure.is_null(){Ok(())}else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}
}
extern "C"{
    fn native_context_sdk_device_policy_resources_string(manager:*const c_void,id:Text,default:DefaultString,
        default_context:*mut c_void,output:*mut c_void,receive:Receiver)->*mut c_void;
    fn native_context_sdk_device_policy_managed_subscription_type(manager:*const c_void,output:*mut i32)->*mut c_void;
}
