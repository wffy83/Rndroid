// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/animation/ValueAnimator.java
// Copyright (C) 2010 The Android Open Source Project

//! Stateless client for the shared ObjectAnimator owner and ValueAnimator duration scale.
#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_value_animator_client;

#[path = "animator_set_client.rs"]
mod animator_set;
pub use animator_set::{AnimatorSet, AnimatorSetListener};
#[cfg(native_framework_libcore)]
use crate::native_value_animator::object_abi;
#[cfg(not(native_framework_libcore))]
mod object_abi;
#[cfg(not(native_framework_libcore))]
mod duration_abi;
#[cfg(native_framework_libcore)]
use crate::native_value_animator::duration_abi;
mod value_client;
mod property_client;
mod inflated_client;
pub use inflated_client::{InflatedAnimator,load_animator};
pub use value_client::{AnimationListener, ValueAnimator, ValueListener, ValueUpdateAction, ValueUpdateListener};
pub use object_abi::{FloatProperty, IntProperty, Listener};
use native_application_abi::{Reference, SharedReference};
use std::ffi::c_void;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;
#[cfg(native_framework_libcore)]
use crate::native_value_animator::native_object_animator_add_first_listener;
extern "C" {
    fn native_object_animator_float_create(property: FloatProperty, values: *const f32, length: usize,
        output:*mut Reference) -> *mut c_void;
    fn native_object_animator_int_create(property:IntProperty,values:*const i32,length:usize,output:*mut Reference)->*mut c_void;
    fn native_object_animator_argb_create(property: IntProperty, values: *const i32,
        length: usize, output: *mut Reference) -> *mut c_void;
    fn native_object_animator_set_duration(owner: *const c_void, duration: i64) -> *mut c_void;
    fn native_object_animator_set_auto_cancel(owner:*const c_void,value:bool);
    fn native_object_animator_set_start_delay(owner:*const c_void,value:i64);
    fn native_object_animator_start(owner:*const c_void,root:*const Reference,
        source:*const native_application_abi::SourceBinding)->*mut c_void;
    #[cfg(not(native_framework_libcore))] fn native_object_animator_add_first_listener(owner: *const c_void, listener: Listener);
    fn native_object_animator_is_started(owner: *const c_void) -> bool;
    fn native_value_animator_duration_scale() -> f32;
    #[cfg(not(native_framework_libcore))] fn native_value_animator_set_duration_scale(scale: f32) -> *mut c_void;
    fn native_value_animator_scale_listener_new(callback: *const duration_abi::ScaleCallback) -> Reference;
    fn native_value_animator_scale_listener_register(listener: *const c_void) -> bool;
    fn native_value_animator_scale_listener_unregister(listener: *const c_void) -> bool;
}
#[derive(Clone)]
pub struct ObjectAnimator(native_application_abi::SharedReference);

impl Listener {
    /// Declares the original shared end callback for ObjectAnimator.
    pub fn on_end<F>(callback: F) -> Self
    where
        F: Fn() -> Result<(), CallbackFailure> + Send + Sync + 'static,
    {
        // API: M:android.animation.Animator.AnimatorListener#onAnimationEnd(android.animation.Animator)
        unsafe extern "C" fn invoke<F: Fn() -> Result<(), CallbackFailure>>(data: *const c_void) -> *mut c_void {
            let callback = unsafe { &*data.cast::<F>() };
            value_client::callback_result(callback)
        }
        let reference = value_client::arc_reference(Arc::new(callback));
        unsafe { Self::from_owner_parts(SharedReference::from_owned(reference), invoke::<F>) }
    }
}

impl ObjectAnimator {
    /// Same original ObjectAnimator through its inherited ValueAnimator APIs.
    /// This retains the SAME issuer/allocation; it does not construct another
    /// base animator, copy keyframes or reinterpret APP/native Rust layouts.
    pub fn as_value_animator(&self)->ValueAnimator{unsafe { ValueAnimator::from_reference(self.0.as_reference()) }}
    /// Property callbacks use the target's original weak reference, never a strong owner substitute.
    pub fn of_float(property: FloatProperty, values: &[f32]) ->Result<Self,CallbackFailure> {
        let mut output=std::mem::MaybeUninit::uninit();
        checked(unsafe{native_object_animator_float_create(property,values.as_ptr(),values.len(),output.as_mut_ptr())})?;
        Ok(Self(unsafe{native_application_abi::SharedReference::from_owned(output.assume_init())}))
    }
    /// Original IntProperty/PVH values, including its missing start keyframe.
    pub fn of_int(property:IntProperty,values:&[i32])->Result<Self,CallbackFailure>{
        let mut output=std::mem::MaybeUninit::uninit();
        checked(unsafe{native_object_animator_int_create(property,values.as_ptr(),values.len(),output.as_mut_ptr())})?;
        Ok(Self(unsafe{native_application_abi::SharedReference::from_owned(output.assume_init())}))
    }
    /// Original typed ObjectAnimator.ofArgb and its Framework ArgbEvaluator.
    pub fn of_argb(property: IntProperty, values: &[i32]) -> Result<Self, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        checked(unsafe { native_object_animator_argb_create(property, values.as_ptr(), values.len(),
            output.as_mut_ptr()) })?;
        Ok(Self(unsafe { native_application_abi::SharedReference::from_owned(output.assume_init()) }))
    }
    pub fn set_duration(&self, duration: i64) -> Result<(), CallbackFailure> {
        checked(unsafe{native_object_animator_set_duration(self.0.as_ptr(),duration)})
    }
    /// Original ObjectAnimator candidate flag, not a client-side animation table.
    pub fn set_auto_cancel(&self,value:bool){unsafe{native_object_animator_set_auto_cancel(self.0.as_ptr(),value);}}
    /// Original shared ValueAnimator delay setter, with its original negative clamp/log.
    pub fn set_start_delay(&self,value:i64){unsafe{native_object_animator_set_start_delay(self.0.as_ptr(),value);}}
    /// Original auto-cancel then ValueAnimator start on this actual Looper.
    pub fn start(&self,root:&Reference,source:&native_application_abi::SourceBinding)->Result<(),CallbackFailure>{
        checked(unsafe{native_object_animator_start(self.0.as_ptr(),root,source)})
    }
    pub fn add_first_listener(&self, listener: Listener) {
        unsafe { native_object_animator_add_first_listener(self.0.as_ptr(), listener); }
    }
    pub fn is_started(&self) -> bool { unsafe { native_object_animator_is_started(self.0.as_ptr()) } }
}
fn checked(value:*mut c_void)->Result<(),CallbackFailure>{
    if value.is_null(){Ok(())}else{Err(unsafe{CallbackFailure::from_owned_handle(value)})}
}
pub fn duration_scale() -> f32 { unsafe { native_value_animator_duration_scale() } }
/// Original ValueAnimator.areAnimatorsEnabled reads this SAME shared static.
/// Pure client lowering reuses its existing actual duration-scale API read.
pub fn are_animators_enabled()->bool{duration_scale()!=0.0}
pub fn set_duration_scale(scale: f32) -> Result<(), CallbackFailure> {
    #[cfg(native_framework_libcore)]
    {
        crate::native_value_animator::set_duration_scale(scale)
    }
    #[cfg(not(native_framework_libcore))]
    {
        checked(unsafe { native_value_animator_set_duration_scale(scale) })
    }
}
#[derive(Clone)]
pub struct DurationScaleListener(Reference);
impl DurationScaleListener {
    pub fn new(callback: impl Fn(f32) -> Result<(), CallbackFailure> + Send + Sync + 'static) -> Self {
        struct Callback(Box<dyn Fn(f32) -> Result<(), CallbackFailure> + Send + Sync>);
        unsafe extern "C" fn retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<Callback>()); }
        unsafe extern "C" fn release(data: *const c_void) { drop(Arc::from_raw(data.cast::<Callback>())); }
        unsafe extern "C" fn changed(data: *const c_void, value: f32) -> *mut c_void {
            match ((*data.cast::<Callback>()).0)(value) {
                Ok(()) => std::ptr::null_mut(), Err(error) => error.into_owned_handle(),
            }
        }
        let callback = duration_abi::ScaleCallback { owner: unsafe { SharedReference::from_owned(Reference::from_raw_parts(
            Arc::into_raw(Arc::new(Callback(Box::new(callback)))).cast(), retain, release )) }, changed };
        Self(unsafe { native_value_animator_scale_listener_new(&callback) })
    }
}
pub fn register_duration_scale_listener(listener: Option<&DurationScaleListener>) -> bool {
    unsafe { native_value_animator_scale_listener_register(listener.map_or(std::ptr::null(), |value| value.0.as_ptr())) }
}
pub fn unregister_duration_scale_listener(listener: Option<&DurationScaleListener>) -> bool {
    unsafe { native_value_animator_scale_listener_unregister(listener.map_or(std::ptr::null(), |value| value.0.as_ptr())) }
}
