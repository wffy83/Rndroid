// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/Vibrator.java
// Copyright (C) 2006 The Android Open Source Project

//! Original SystemVibrator API operations on the Context-cached SAME object.
//! No ID/info/device capability cache or vibrator authority lives in this facade.
use super::{SystemVibrator,into_callback_failure};
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,sync::Arc};
// API: M:android.os.Vibrator#hasVibrator()
unsafe extern "C" fn retain(data:*const c_void){Arc::increment_strong_count(data.cast::<SystemVibrator>());}
// API: M:android.os.Vibrator#hasVibrator()
unsafe extern "C" fn release(data:*const c_void){drop(Arc::from_raw(data.cast::<SystemVibrator>()));}
// API: M:android.os.Vibrator#hasVibrator()
unsafe extern "C" fn has(data:*const c_void,output:*mut bool)->*mut c_void{
    match (*data.cast::<SystemVibrator>()).has_vibrator(){Ok(value)=>{output.write(value);std::ptr::null_mut()},
        Err(error)=>into_callback_failure(error).into_owned_handle()}
}
pub(super) fn reference(value:&Arc<SystemVibrator>,context:SharedReference)->native_vibrator_reference::VibratorReference{
    native_vibrator_reference::VibratorReference{object:unsafe { SharedReference::from_owned(
        Reference::from_class_parts(Arc::into_raw(value.clone()).cast(),retain,release, REFERENCE_CLASS.identity())) },
        context,has_vibrator:has}
}
unsafe fn receiver<'a>(value:*const Reference)->Result<&'a SystemVibrator,CallbackFailure>{
    let value=value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !value.has_class(REFERENCE_CLASS.identity()){
        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidInput,
            "Vibrator argument is not the original Context-issued SystemVibrator")));
    }Ok(&*value.as_ptr().cast::<SystemVibrator>())
}
/// Original final areAllPrimitivesSupported: getInfo precedes array dereference,
/// empty query is true, and each primitive tests the SAME info's capability/map.
/// # Safety
/// Original live API object and nullable primitive array remain borrowed to RETURN.
// API: M:android.os.Vibrator#areAllPrimitivesSupported(int...)
#[no_mangle]
pub unsafe extern "C" fn native_vibrator_sdk_all_primitives(value:*const Reference,ids:*const i32,
    length:usize,present:bool,output:*mut bool)->*mut c_void{
    let result=(||{let info=receiver(value)?.info().map_err(into_callback_failure)?;
        if !present{return Err(native_throwable_sdk::null_pointer_failure());}
        let ids=if length==0{&[]}else{std::slice::from_raw_parts(ids,length)};
        for id in ids{if !info.is_primitive_supported(*id){output.write(false);return Ok(());}}
        output.write(true);Ok::<_,CallbackFailure>(())})();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
type IntReceiver=unsafe extern "C" fn(*mut c_void,*const i32,usize)->*mut c_void;
/// Original getPrimitiveDurations: getInfo, new int[length], then same-map reads.
/// # Safety
/// Original borrowed nullable array and synchronous collector survive RETURN.
// API: M:android.os.Vibrator#getPrimitiveDurations(int...)
#[no_mangle]
pub unsafe extern "C" fn native_vibrator_sdk_primitive_durations(value:*const Reference,ids:*const i32,
    length:usize,present:bool,context:*mut c_void,receive:IntReceiver)->*mut c_void{
    let result=(||{let info=receiver(value)?.info().map_err(into_callback_failure)?;
        if !present{return Err(native_throwable_sdk::null_pointer_failure());}
        let mut values=Vec::new();values.try_reserve_exact(length).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        let ids=if length==0{&[]}else{std::slice::from_raw_parts(ids,length)};
        for id in ids{values.push(info.primitive_duration(*id));}
        let error=receive(context,values.as_ptr(),values.len());
        if error.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(error))}
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
