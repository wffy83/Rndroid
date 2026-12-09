// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/OverScroller.java
// Copyright (C) 2010 The Android Open Source Project

//! Original OverScroller API over the same Framework owner.
use crate::native_over_scroller::{OverScroller, ScrollStep};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::{Arc, Mutex}};
#[path="abi.rs"] pub mod abi;
type Owner=Mutex<OverScroller>;
fn reference(owner:OverScroller)->Reference{
    unsafe { Reference::from_class_parts(Arc::into_raw(Arc::new(Mutex::new(owner))).cast(),retain,release, REFERENCE_CLASS.identity()) }
}
// API: C:android.widget.OverScroller#<init>(android.content.Context,android.view.animation.Interpolator)
unsafe extern "C" fn retain(data:*const c_void){Arc::increment_strong_count(data.cast::<Owner>());}
// API: C:android.widget.OverScroller#<init>(android.content.Context,android.view.animation.Interpolator)
unsafe extern "C" fn release(data:*const c_void){drop(Arc::from_raw(data.cast::<Owner>()));}
unsafe fn receiver(input:*const Reference)->Result<Arc<Owner>,CallbackFailure>{
    let input=input.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !input.has_class(REFERENCE_CLASS.identity()){
        return Err(CallbackFailure::new(InvalidScroller));
    }
    Arc::increment_strong_count(input.as_ptr().cast::<Owner>());Ok(Arc::from_raw(input.as_ptr().cast::<Owner>()))
}
/// Original constructor. Both axis virtual density reads occur in their original
/// sequence while the actual same Context/source is rooted, before the result escapes.
/// # Safety
/// Same Context constructor facet; any non-null curve has actual Send+Sync
/// immutable declaring fields/retention, with code independently live through return.
// API: C:android.widget.OverScroller#<init>(android.content.Context,android.view.animation.Interpolator)
#[no_mangle]
pub unsafe extern "C" fn native_over_scroller_sdk_new(context:*const crate::native_view::object_abi::ConstructorContext,
    curve:*const abi::Interpolator,output:*mut Reference)->*mut c_void{
    let result=(||{
        let arguments=crate::native_view::constructor_context::arguments(
            context.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let curve = curve.as_ref().map(|curve| Arc::new(curve.clone()));
        let result = OverScroller::with_interpolator(arguments.context.as_ref(), curve)?;
        output.write(reference(result));Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same original scroller reference; the output is writable.
// API: M:android.widget.OverScroller#isFinished()
#[no_mangle]
pub unsafe extern "C" fn native_over_scroller_sdk_is_finished(input:*const Reference,output:*mut bool)->*mut c_void{
    let result=receiver(input).map(|owner|{output.write(owner.lock().unwrap().is_finished());});
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same original scroller reference on its serialized Android owner.
// API: M:android.widget.OverScroller#forceFinished(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_over_scroller_sdk_force_finished(input:*const Reference,value:bool)->*mut c_void{
    let result=receiver(input).map(|owner|owner.lock().unwrap().force_finished(value));
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same original scroller reference and writable int output.
// API: M:android.widget.OverScroller#getCurrX()
#[no_mangle]
pub unsafe extern "C" fn native_over_scroller_sdk_current_x(input:*const Reference,output:*mut i32)->*mut c_void{
    let result=receiver(input).map(|owner|output.write(owner.lock().unwrap().current()[0]));
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same original scroller reference and writable int output.
// API: M:android.widget.OverScroller#getCurrY()
#[no_mangle]
pub unsafe extern "C" fn native_over_scroller_sdk_current_y(input:*const Reference,output:*mut i32)->*mut c_void{
    let result=receiver(input).map(|owner|output.write(owner.lock().unwrap().current()[1]));
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same original scroller reference; no APP callback runs under the state guard.
// API: M:android.widget.OverScroller#startScroll(int,int,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_over_scroller_sdk_start_scroll(input:*const Reference,x:i32,y:i32,dx:i32,dy:i32)->*mut c_void{
    let result=receiver(input).map(|owner|owner.lock().unwrap().start_scroll(x,y,dx,dy,250));
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same original scroller reference.
// API: M:android.widget.OverScroller#abortAnimation()
#[no_mangle]
pub unsafe extern "C" fn native_over_scroller_sdk_abort(input:*const Reference)->*mut c_void{
    let result=receiver(input).map(|owner|owner.lock().unwrap().abort_animation());
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same original caller and scroller. Foreign interpolation is outside ALL
/// state loans; reentry sees the original same fields, not a copied scroller.
// API: M:android.widget.OverScroller#computeScrollOffset()
#[no_mangle]
pub unsafe extern "C" fn native_over_scroller_sdk_compute(input:*const Reference,output:*mut bool)->*mut c_void{
    let result=(||{
        let owner=receiver(input)?;
        let step=owner.lock().unwrap().prepare_scroll_offset()?;
        let value=match step{
            ScrollStep::Finished=>false,ScrollStep::Updated=>true,
            ScrollStep::Interpolate(curve,input)=>{
                let q=curve.get_interpolation(input)?;owner.lock().unwrap().update_scroll(q);true
            },
        };output.write(value);Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
#[derive(Debug)]struct InvalidScroller;
impl std::fmt::Display for InvalidScroller{fn fmt(&self,out:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
    out.write_str("OverScroller reference has another allocating issuer")}}
impl std::error::Error for InvalidScroller{}

/// # Safety
/// Same original scroller and exclusively writable output.
// API: M:android.widget.OverScroller#getFinalX()
#[no_mangle]
pub unsafe extern "C" fn native_over_scroller_sdk_final_x(input:*const Reference,out:*mut i32)->*mut c_void{
    receiver(input).map(|owner|out.write(owner.lock().unwrap().final_position()[0])).err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// # Safety
/// Same original scroller and exclusively writable output.
// API: M:android.widget.OverScroller#getFinalY()
#[no_mangle]
pub unsafe extern "C" fn native_over_scroller_sdk_final_y(input:*const Reference,out:*mut i32)->*mut c_void{
    receiver(input).map(|owner|out.write(owner.lock().unwrap().final_position()[1])).err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// # Safety
/// Same original scroller and exclusively writable output.
// API: M:android.widget.OverScroller#getCurrVelocity()
#[no_mangle]
pub unsafe extern "C" fn native_over_scroller_sdk_velocity(input:*const Reference,out:*mut f32)->*mut c_void{
    receiver(input).map(|owner|out.write(owner.lock().unwrap().current_velocity())).err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// # Safety
/// Same original scroller on its serialized owner; no interpolation runs here.
// API: M:android.widget.OverScroller#startScroll(int,int,int,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_over_scroller_sdk_start_scroll_duration(input:*const Reference,x:i32,y:i32,dx:i32,dy:i32,duration:i32)->*mut c_void{
    receiver(input).map(|owner|owner.lock().unwrap().start_scroll(x,y,dx,dy,duration)).err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same original scroller and writable spring-start result; both axes always run.
// API: M:android.widget.OverScroller#springBack(int,int,int,int,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_over_scroller_sdk_spring_back(input:*const Reference,x:i32,y:i32,min_x:i32,max_x:i32,min_y:i32,max_y:i32,out:*mut bool)->*mut c_void{
    receiver(input).map(|owner|out.write(owner.lock().unwrap().spring_back(x,y,min_x,max_x,min_y,max_y))).err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same original scroller; preserves X-before-Y writes and failure prefix.
// API: M:android.widget.OverScroller#fling(int,int,int,int,int,int,int,int,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_over_scroller_sdk_fling(input:*const Reference,x:i32,y:i32,vx:i32,vy:i32,min_x:i32,max_x:i32,min_y:i32,max_y:i32,over_x:i32,over_y:i32)->*mut c_void{
    receiver(input).and_then(|owner|owner.lock().unwrap().fling(x,y,vx,vy,min_x,max_x,min_y,max_y,over_x,over_y)).err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// # Safety
/// The original scroller stays live and the output is writable.
// API: M:android.widget.OverScroller#getDuration()
#[no_mangle]
pub unsafe extern "C" fn native_over_scroller_sdk_duration(input: *const Reference,
    output: *mut i32) -> *mut c_void {
    receiver(input).map(|owner| output.write(owner.lock().unwrap().duration()))
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// # Safety
/// The original scroller stays live through the update.
// API: M:android.widget.OverScroller#setFinalX(int)
#[no_mangle]
pub unsafe extern "C" fn native_over_scroller_sdk_set_final_x(input: *const Reference,
    position: i32) -> *mut c_void {
    receiver(input).map(|owner| owner.lock().unwrap().set_final_x(position))
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// # Safety
/// The original scroller stays live through both axis updates.
// API: M:android.widget.OverScroller#extendDuration(int)
#[no_mangle]
pub unsafe extern "C" fn native_over_scroller_sdk_extend_duration(input: *const Reference,
    extension: i32) -> *mut c_void {
    receiver(input).map(|owner| owner.lock().unwrap().extend_duration(extension))
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
