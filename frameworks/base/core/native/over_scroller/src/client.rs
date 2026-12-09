// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/OverScroller.java
// Copyright (C) 2010 The Android Open Source Project

//! Stateless OverScroller API; scroll/clock/axis fields stay in Framework.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use native_view_client::ConstructorContext;
use std::{ffi::c_void,mem::MaybeUninit};
mod abi;
pub use abi::{Interpolation, Interpolator};
/// Same original Framework OverScroller allocation.
#[derive(Clone)]
pub struct OverScroller(Reference);
impl OverScroller{
    /// Original custom or default Interpolator constructor on this live Context.
    pub fn new(context: &ConstructorContext, curve: Option<&Interpolator>) -> Result<Self, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        unsafe {
            check(native_over_scroller_sdk_new(context,
                curve.map_or(std::ptr::null(), |curve| curve), output.as_mut_ptr()))?;
            Ok(Self(output.assume_init()))
        }
    }
    /// Original finished predicate.
    pub fn is_finished(&self)->Result<bool,CallbackFailure>{let mut output=false;
        check(unsafe{native_over_scroller_sdk_is_finished(&self.0,&mut output)})?;Ok(output)}
    /// Does not move current position.
    pub fn force_finished(&self,value:bool)->Result<(),CallbackFailure>{check(unsafe{
        native_over_scroller_sdk_force_finished(&self.0,value)})}
    /// Original current x position.
    pub fn current_x(&self)->Result<i32,CallbackFailure>{let mut output=0;
        check(unsafe{native_over_scroller_sdk_current_x(&self.0,&mut output)})?;Ok(output)}
    /// Original current y position.
    pub fn current_y(&self)->Result<i32,CallbackFailure>{let mut output=0;
        check(unsafe{native_over_scroller_sdk_current_y(&self.0,&mut output)})?;Ok(output)}
    /// Original four-argument default-duration overload.
    pub fn start_scroll(&self,x:i32,y:i32,dx:i32,dy:i32)->Result<(),CallbackFailure>{check(unsafe{
        native_over_scroller_sdk_start_scroll(&self.0,x,y,dx,dy)})}
    /// Moves to the actual final positions before finishing.
    pub fn abort_animation(&self)->Result<(),CallbackFailure>{check(unsafe{native_over_scroller_sdk_abort(&self.0)})}
    /// Original compute; the custom callback may reenter this SAME object.
    pub fn compute_scroll_offset(&self)->Result<bool,CallbackFailure>{let mut output=false;
        check(unsafe{native_over_scroller_sdk_compute(&self.0,&mut output)})?;Ok(output)}
}
fn check(error:*mut c_void)->Result<(),CallbackFailure>{if error.is_null(){Ok(())}
    else{Err(unsafe{CallbackFailure::from_owned_handle(error)})}}
extern "C"{
    fn native_over_scroller_sdk_new(context:*const ConstructorContext,curve:*const Interpolator,output:*mut Reference)->*mut c_void;
    fn native_over_scroller_sdk_is_finished(input:*const Reference,output:*mut bool)->*mut c_void;
    fn native_over_scroller_sdk_force_finished(input:*const Reference,value:bool)->*mut c_void;
    fn native_over_scroller_sdk_current_x(input:*const Reference,output:*mut i32)->*mut c_void;
    fn native_over_scroller_sdk_current_y(input:*const Reference,output:*mut i32)->*mut c_void;
    fn native_over_scroller_sdk_start_scroll(input:*const Reference,x:i32,y:i32,dx:i32,dy:i32)->*mut c_void;
    fn native_over_scroller_sdk_abort(input:*const Reference)->*mut c_void;
    fn native_over_scroller_sdk_compute(input:*const Reference,output:*mut bool)->*mut c_void;
}

impl OverScroller {
    /// Original getFinalX over the same Framework fields.
    pub fn final_x(&self)->Result<i32,CallbackFailure>{let mut out=std::mem::MaybeUninit::uninit();
        check(unsafe{native_over_scroller_sdk_final_x(&self.0,out.as_mut_ptr())})?;Ok(unsafe{out.assume_init()})}
    /// Original getFinalY over the same Framework fields.
    pub fn final_y(&self)->Result<i32,CallbackFailure>{let mut out=std::mem::MaybeUninit::uninit();
        check(unsafe{native_over_scroller_sdk_final_y(&self.0,out.as_mut_ptr())})?;Ok(unsafe{out.assume_init()})}
    /// Original getDuration on the running scroller.
    pub fn duration(&self) -> Result<i32, CallbackFailure> {
        let mut output = 0;
        check(unsafe { native_over_scroller_sdk_duration(&self.0, &mut output) })?;
        Ok(output)
    }
    /// Retargets the original X spline without constructing a second scroller.
    pub fn set_final_x(&self, position: i32) -> Result<(), CallbackFailure> {
        check(unsafe { native_over_scroller_sdk_set_final_x(&self.0, position) })
    }
    /// Extends the original animation from each axis's elapsed time.
    pub fn extend_duration(&self, extension: i32) -> Result<(), CallbackFailure> {
        check(unsafe { native_over_scroller_sdk_extend_duration(&self.0, extension) })
    }
    /// Original getCurrVelocity over the same Framework fields.
    pub fn velocity(&self)->Result<f32,CallbackFailure>{let mut out=std::mem::MaybeUninit::uninit();
        check(unsafe{native_over_scroller_sdk_velocity(&self.0,out.as_mut_ptr())})?;Ok(unsafe{out.assume_init()})}
    /// Original explicit-duration overload; no APP-side clock or motion state.
    pub fn start_scroll_duration(&self,x:i32,y:i32,dx:i32,dy:i32,duration:i32)->Result<(),CallbackFailure>{
        check(unsafe{native_over_scroller_sdk_start_scroll_duration(&self.0,x,y,dx,dy,duration)})}
    /// Original springBack result, after both independent axes are evaluated.
    pub fn spring_back(&self,x:i32,y:i32,bounds:[i32;4])->Result<bool,CallbackFailure>{let mut out=false;
        check(unsafe{native_over_scroller_sdk_spring_back(&self.0,x,y,bounds[0],bounds[1],bounds[2],bounds[3],&mut out)})?;Ok(out)}
    /// Original bounded fling with independent axis overfling distances.
    pub fn fling(&self,x:i32,y:i32,vx:i32,vy:i32,bounds:[i32;4],over:[i32;2])->Result<(),CallbackFailure>{
        check(unsafe{native_over_scroller_sdk_fling(&self.0,x,y,vx,vy,bounds[0],bounds[1],bounds[2],bounds[3],over[0],over[1])})}
}
extern "C"{
    fn native_over_scroller_sdk_final_x(input:*const Reference,out:*mut i32)->*mut c_void;
    fn native_over_scroller_sdk_final_y(input:*const Reference,out:*mut i32)->*mut c_void;
    fn native_over_scroller_sdk_duration(input: *const Reference, output: *mut i32) -> *mut c_void;
    fn native_over_scroller_sdk_set_final_x(input: *const Reference, position: i32) -> *mut c_void;
    fn native_over_scroller_sdk_extend_duration(input: *const Reference, extension: i32) -> *mut c_void;
    fn native_over_scroller_sdk_velocity(input:*const Reference,out:*mut f32)->*mut c_void;
    fn native_over_scroller_sdk_start_scroll_duration(input:*const Reference,x:i32,y:i32,dx:i32,dy:i32,duration:i32)->*mut c_void;
    fn native_over_scroller_sdk_spring_back(input:*const Reference,x:i32,y:i32,min_x:i32,max_x:i32,min_y:i32,max_y:i32,out:*mut bool)->*mut c_void;
    fn native_over_scroller_sdk_fling(input:*const Reference,x:i32,y:i32,vx:i32,vy:i32,min_x:i32,max_x:i32,min_y:i32,max_y:i32,over_x:i32,over_y:i32)->*mut c_void;
}
