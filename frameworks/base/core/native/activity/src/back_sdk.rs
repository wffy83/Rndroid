// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Activity.java
// Copyright (C) 2006 The Android Open Source Project

//! Actual Activity.getOnBackInvokedDispatcher and that same PhoneWindow
//! proxy's application registration. This is not a replacement dispatcher.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_activity::{ActivityBaseReference,ActivityCallbackBinding,ActivityCallbackReference};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use crate::native_handler_runtime_owner::MainQueueLocalLease;
use std::{ffi::c_void,sync::Arc};
use super::back_abi::Callback;
struct Dispatcher{window:MainQueueLocalLease<crate::native_phone_window::PhoneWindow>,_activity:ActivityCallbackReference}
// API: M:android.app.Activity#getOnBackInvokedDispatcher()
unsafe extern "C" fn retain(data:*const c_void){Arc::increment_strong_count(data.cast::<Dispatcher>());}
// API: M:android.app.Activity#getOnBackInvokedDispatcher()
unsafe extern "C" fn release(data:*const c_void){drop(Arc::from_raw(data.cast::<Dispatcher>()));}
fn finish(result:Result<(),CallbackFailure>)->*mut c_void{result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)}
/// Same original nonvisual check before returning the existing Window proxy.
/// # Safety
/// Actual Activity MAIN owner; output is uninitialized on entry.
// API: M:android.app.Activity#getOnBackInvokedDispatcher()
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_get_on_back_dispatcher(input:*const Reference,output:*mut Reference)->*mut c_void{
    finish((||{let input=input.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let base=ActivityBaseReference::from_borrowed_activity_reference(input)
            .ok_or_else(||unpaired("Activity back-dispatcher getter issuer"))?;
        let window=base.0.window.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(||native_throwable_sdk::illegal_state_message(Some(&
                "OnBackInvokedDispatcher are not available on non-visual activities".to_utf16_vec())))?;
        let activity=base.paired_callback()?;
        output.write(unsafe { Reference::from_class_parts(Arc::into_raw(Arc::new(Dispatcher{window,_activity:activity})).cast(),retain,release, native_application_abi::ReferenceClass::ON_BACK_DISPATCHER) });Ok(())})())
}
struct ForeignCallback{value:Callback,activity:ActivityCallbackBinding}
impl crate::native_phone_window::SystemBackCallback for ForeignCallback{
    fn callback_identity(&self)->crate::native_window_on_back_invoked_dispatcher::CallbackIdentity{
        crate::native_window_on_back_invoked_dispatcher::CallbackIdentity::IssuedObject(self.value.identity)
    }
    fn retain_activity(&self)->Result<native_application_abi::SourceLease,CallbackFailure>{Ok(self.activity.retain()?.source_lease())}
    fn is_animation_callback(&self)->bool{false}
    fn to_string_utf16(&self)->Result<Vec<u16>,CallbackFailure>{
        let _active=self.activity.retain()?;
        // API: M:java.lang.Object#toString()
        unsafe extern "C" fn receive(context:*mut c_void,data:*const u16,length:usize)->*mut c_void{
            let output=&mut *context.cast::<Vec<u16>>();
            if output.try_reserve_exact(length).is_err(){return native_throwable_sdk::out_of_memory_failure().into_owned_handle();}
            if length!=0{output.extend_from_slice(std::slice::from_raw_parts(data,length));}std::ptr::null_mut()
        }
        let mut text=Vec::new();let failure=unsafe{(self.value.describe)(self.value.instance.as_ptr(),
            (&mut text as *mut Vec<u16>).cast(),receive)};
        if failure.is_null(){Ok(text)}else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}
    }
    unsafe fn on_back_invoked(&self)->Result<(),CallbackFailure>{
        let _active=self.activity.retain()?;
        let failure=(self.value.invoke)(self.value.instance.as_ptr());
        if failure.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(failure))}
    }
}
/// Original application registration, including null/priority/opt-out order.
/// # Safety
/// Paired getter receiver and resident declaration on its original MAIN owner.
// API: M:android.window.OnBackInvokedDispatcher#registerOnBackInvokedCallback(int,android.window.OnBackInvokedCallback)
#[no_mangle]
pub unsafe extern "C" fn native_on_back_invoked_dispatcher_sdk_register(input:*const Reference,priority:i32,
    callback:*const Callback)->*mut c_void{
    finish((||{let input=input.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !input.has_class(native_application_abi::ReferenceClass::ON_BACK_DISPATCHER){
            return Err(unpaired("OnBackInvokedDispatcher receiver has another getter issuer"));}
        let original=&*input.as_ptr().cast::<Dispatcher>();
        let callback=callback.as_ref().map(|callback|Arc::new(ForeignCallback{value:callback.clone(),
            activity:original._activity.inward_binding()})as Arc<dyn crate::native_phone_window::SystemBackCallback>);
        original.window.borrow_on_owner().register_application_back_callback(priority,callback)})())
}
fn unpaired(text:&'static str)->CallbackFailure{CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,text))}
