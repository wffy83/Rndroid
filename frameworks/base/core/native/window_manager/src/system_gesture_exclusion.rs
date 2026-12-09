// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IWindowManager exclusion registration on WindowManagerGlobal's
//! SAME cached service. The Stub/DisplayContent own all actual listener state.
#[cfg(native_framework_libcore)]
use crate::native_binder_failure_sdk;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{get_service,LocalWindowManager,DESCRIPTOR};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use crate::native_system_gesture_exclusion_listener::{Listener,CallFailure};
use std::{ffi::c_void,sync::Arc};
fn change(listener:Option<Arc<Listener>>,display:i32,register:bool)->Result<(),CallFailure>{
    let service=get_service().map_err(|error|CallFailure::local(error.into_callback_failure()))?
        .ok_or_else(||CallFailure::local(native_throwable_sdk::null_pointer_failure()))?;
    if let Some(local)=&service.local{
        return unsafe{(local.table::<LocalWindowManager>().gesture_exclusion_listener)(local.context(),display,listener,register)}
            .map_err(CallFailure::local);
    }
    let reply=native_binder_failure_sdk::transact_with_descriptor(&service.binder,
        &DESCRIPTOR.to_utf16_vec(),if register{66}else{67},0,true,|mut parcel|{
            let binder=listener.as_ref().map(|listener|listener.as_binder()).transpose()?;
            native_binder_failure_sdk::write_strong_binder(&mut parcel,binder.as_ref())?;
            native_binder_failure_sdk::write_int(&mut parcel,display)
        }).map_err(CallFailure::from)?;
    let reply=reply.parcel.ok_or_else(||CallFailure::local(CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::InvalidData,"IWindowManager exclusion registration reply absent"))))?;
    native_binder_failure_sdk::read_exception(reply.borrowed_ref()).map_err(CallFailure::from)
}
unsafe fn request(reference:*const Reference,display:i32,register:bool,remote:*mut bool)->*mut c_void{
    let listener=reference.as_ref().map(|reference|Listener::from_reference(reference)).transpose();
    let result=listener.map_err(CallFailure::local).and_then(|listener|change(listener,display,register));
    match result{Ok(())=>std::ptr::null_mut(),Err(failure)=>{remote.write(failure.remote_exception);failure.original.into_owned_handle()}}
}
/// # Safety
/// listener borrows the original constructor-issued Stub or null, remote is
/// writable. No owned source/value output is read when a failure is returned.
// API: M:android.view.IWindowManager#registerSystemGestureExclusionListener(android.view.ISystemGestureExclusionListener,int)
#[no_mangle]
pub unsafe extern "C" fn native_wm_register_gesture_exclusion(listener:*const Reference,display:i32,remote:*mut bool)->*mut c_void{
    request(listener,display,true,remote)
}
/// # Safety
/// Same original Stub identity and output/failure contract as registration.
// API: M:android.view.IWindowManager#unregisterSystemGestureExclusionListener(android.view.ISystemGestureExclusionListener,int)
#[no_mangle]
pub unsafe extern "C" fn native_wm_unregister_gesture_exclusion(listener:*const Reference,display:i32,remote:*mut bool)->*mut c_void{
    request(listener,display,false,remote)
}
