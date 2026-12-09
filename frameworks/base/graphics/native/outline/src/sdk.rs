// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/Outline.java
// Copyright (C) 2014 The Android Open Source Project

//! The same mutable Outline temporarily passed to ViewOutlineProvider. An API
//! clone retains the actual allocation; it is not a borrowed-pointer facade.
use crate::native_graphics_outline::Outline;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,sync::Arc};

// API: M:android.view.ViewOutlineProvider#getOutline(android.view.View,android.graphics.Outline)
unsafe extern "C" fn retain(data:*const c_void){Arc::increment_strong_count(data.cast::<Outline>());}
// API: M:android.view.ViewOutlineProvider#getOutline(android.view.View,android.graphics.Outline)
unsafe extern "C" fn release(data:*const c_void){drop(Arc::from_raw(data.cast::<Outline>()));}
/// Same AttachInfo temporary, including mutations made by reentrant providers.
pub fn reference(value:&Arc<Outline>)->Reference{
    unsafe { Reference::from_class_parts(Arc::into_raw(value.clone()).cast(),retain,release, REFERENCE_CLASS.identity()) }
}
unsafe fn original<'a>(value:*const Reference)->Result<&'a Outline,CallbackFailure>{
    let value=value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !value.has_class(REFERENCE_CLASS.identity()){
        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidInput,
            "Outline is not the original owner-issued object")));}
    Ok(&*value.as_ptr().cast::<Outline>())
}
/// # Safety
/// Same live original Outline API reference and synchronous caller.
// API: M:android.graphics.Outline#setRoundRect(int,int,int,int,float)
#[no_mangle]
pub unsafe extern "C" fn native_outline_sdk_set_round_rect(value:*const Reference,
    left:i32,top:i32,right:i32,bottom:i32,radius:f32)->*mut c_void{
    original(value).map(|value|value.set_round_rect(crate::native_rect::Rect{left,top,right,bottom},radius))
        .err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original setConvexPath (API 34 delegates to setPath).
/// # Safety
/// Same original serialized graphics objects remain retained through return.
// API: M:android.graphics.Outline#setConvexPath(android.graphics.Path)
#[no_mangle]
pub unsafe extern "C" fn native_outline_sdk_set_convex_path(value:*const Reference,path:*const Reference)->*mut c_void{
    let result=(||{
        let value=original(value)?;
        let path=crate::native_graphics_path_sdk_owner::acquire(path.as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let path=path.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        value.set_path(&path).map_err(|message|CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other,message)))
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
