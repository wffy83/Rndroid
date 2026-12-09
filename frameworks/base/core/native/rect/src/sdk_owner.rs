// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Rect's actual mutable API allocation, folded only into the original Frame.
//! The value-only native_rect crate remains free of Framework/runtime dependencies.

#[cfg(not(native_framework_libcore))]
extern crate self as native_rect_sdk_owner;

use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use crate::native_rect::Rect;
use std::{ffi::c_void,sync::{Arc,Mutex}};

/// Actual original SDK issuer; used by the same-platform View list setter.
/// # Safety
/// A paired original Rect API argument retained through the synchronous call.
pub unsafe fn acquire(value:&Reference)->Result<Arc<Mutex<Rect>>,CallbackFailure>{
    if !value.has_class(REFERENCE_CLASS.identity()){
        return Err(CallbackFailure::new(InvalidRectIssuer));
    }
    Arc::increment_strong_count(value.as_ptr().cast::<Mutex<Rect>>());
    Ok(Arc::from_raw(value.as_ptr().cast::<Mutex<Rect>>()))
}
// API: C:android.graphics.Rect#<init>()
unsafe extern "C" fn retain(data:*const c_void){Arc::increment_strong_count(data.cast::<Mutex<Rect>>());}
// API: C:android.graphics.Rect#<init>()
unsafe extern "C" fn release(data:*const c_void){drop(Arc::from_raw(data.cast::<Mutex<Rect>>()));}

/// Projects an already-owned original mutable Rect, without copying coordinates.
pub fn reference(value: Arc<Mutex<Rect>>) -> Reference {
    unsafe { Reference::from_class_parts(Arc::into_raw(value).cast(), retain, release, REFERENCE_CLASS.identity()) }
}

/// Original empty Rect allocation. No shared base value type/layout is sent to an APP.
/// # Safety
/// output is an exclusive uninitialized paired API result slot.
// API: C:android.graphics.Rect#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_rect_sdk_new(output:*mut Reference)->*mut c_void{
    output.write(reference(Arc::new(Mutex::new(Rect::default()))));
    std::ptr::null_mut()
}
/// Original Rect.set fields, without replacing the object held by any List/consumer.
/// # Safety
/// Same actual Rect API issuer and serialized original mutation owner.
// API: M:android.graphics.Rect#set(int,int,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_rect_sdk_set(input:*const Reference,left:i32,top:i32,right:i32,bottom:i32)->*mut c_void{
    let result=(||{
        let value=acquire(input.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        *value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)=Rect{left,top,right,bottom};
        Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original Rect.contains(int, int), reading the same actual mutable allocation.
/// # Safety
/// Input is retained and output is a writable paired API result slot.
// API: M:android.graphics.Rect#contains(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_rect_sdk_contains(input:*const Reference,x:i32,y:i32,output:*mut bool)->*mut c_void{
    let result=(||{
        let value=acquire(input.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let value=*value.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        output.write(value.contains_point(x,y));
        Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
#[derive(Debug)]
struct InvalidRectIssuer;
/// Original public Rect fields, read from the same canonical mutable object.
/// # Safety
/// Input is retained, output spans four writable i32 slots for this call.
// API: F:android.graphics.Rect#left, F:android.graphics.Rect#top, F:android.graphics.Rect#right, F:android.graphics.Rect#bottom
#[no_mangle]
pub unsafe extern "C" fn native_rect_sdk_values(input:*const Reference,output:*mut i32)->*mut c_void{
    let result=(||{
        let value=acquire(input.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let value=*value.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        std::ptr::copy_nonoverlapping([value.left,value.top,value.right,value.bottom].as_ptr(),output,4);
        Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
impl std::fmt::Display for InvalidRectIssuer{
    fn fmt(&self,out:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
        out.write_str("Rect API argument is not its original resident allocation")
    }
}
impl std::error::Error for InvalidRectIssuer{}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
