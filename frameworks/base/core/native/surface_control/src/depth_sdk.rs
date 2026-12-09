// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/SurfaceControl.java
// Copyright (C) 2013 The Android Open Source Project

//! Original API projection on the same allocating Transaction wrapper.
use super::{SurfaceControl,sdk_transaction::TransactionObject};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
/// # Safety
/// Optional Binder is borrowed during this original static operation.
// API: M:android.view.SurfaceControl.Transaction#setDefaultApplyToken(android.os.IBinder)
#[no_mangle]
pub unsafe extern "C" fn native_surface_control_sdk_set_default_apply_token(token:*mut binder::unstable_api::AIBinder){
    extern "C"{fn AIBinder_incStrong(value:*mut binder::unstable_api::AIBinder);}
    let token=if token.is_null(){None}else{AIBinder_incStrong(token);binder::unstable_api::new_spibinder(token)};
    crate::native_surface_control_client::Transaction::set_default_apply_token(token.as_ref());
}
fn finish(result:Result<(),CallbackFailure>)->*mut c_void{result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)}
/// # Safety
/// Actual allocating API receivers remain borrowed until synchronous RETURN.
// API: M:android.view.SurfaceControl.Transaction#setBackgroundBlurRadius(android.view.SurfaceControl,int)
#[no_mangle]
pub unsafe extern "C" fn native_surface_control_sdk_background_blur(transaction:*const Reference,surface:*const Reference,radius:i32)->*mut c_void{
    finish((||{let transaction=TransactionObject::from_borrowed_reference(transaction.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let surface=SurfaceControl::from_borrowed_reference(surface.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        transaction.with_transaction(|transaction|transaction.set_background_blur_radius(&surface,radius).map(|_|()))})())
}
/// # Safety
/// Same live original Transaction/SurfaceControl API arguments.
// API: M:android.view.SurfaceControl.Transaction#setOpaque(android.view.SurfaceControl,boolean)
#[no_mangle]
pub unsafe extern "C" fn native_surface_control_sdk_opaque(transaction:*const Reference,surface:*const Reference,opaque:bool)->*mut c_void{
    finish((||{let transaction=TransactionObject::from_borrowed_reference(transaction.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let surface=SurfaceControl::from_borrowed_reference(surface.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        transaction.with_transaction(|transaction|transaction.set_opaque(&surface,opaque).map(|_|()))})())
}
/// # Safety
/// Same retained allocating Transaction; bool selects the two original APIs.
// API: M:android.view.SurfaceControl.Transaction#setEarlyWakeupStart(), M:android.view.SurfaceControl.Transaction#setEarlyWakeupEnd()
#[no_mangle]
pub unsafe extern "C" fn native_surface_control_sdk_early_wakeup(transaction:*const Reference,start:bool)->*mut c_void{
    finish((||{let transaction=TransactionObject::from_borrowed_reference(transaction.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        transaction.with_transaction(|transaction|{if start{transaction.set_early_wakeup_start();}else{transaction.set_early_wakeup_end();}});Ok(())})())
}
