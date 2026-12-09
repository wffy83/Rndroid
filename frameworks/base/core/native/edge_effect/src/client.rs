// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/EdgeEffect.java
// Copyright (C) 2010 The Android Open Source Project

//! Stateless Android EdgeEffect API; no scroll/effect state lives in the APP.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,mem::MaybeUninit};
/// Same original mutable Framework EdgeEffect object.
#[derive(Clone)]
pub struct EdgeEffect(Reference);
impl EdgeEffect {
    /// Original one-argument constructor on its live Context.
    pub fn new(context: &native_view_client::ConstructorContext) -> Result<Self, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        unsafe {
            check(native_edge_effect_sdk_new(context, output.as_mut_ptr()))?;
            Ok(Self(output.assume_init()))
        }
    }
    /// Original nullable AttributeSet constructor on this SAME Context.
    pub fn new_with_attributes(context: &native_view_client::ConstructorContext,
        attributes: Option<&native_system_resources_client::XmlParserSdkView>) -> Result<Self, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        unsafe {
            check(native_edge_effect_sdk_new_with_attributes(context,
                attributes.map_or(std::ptr::null(), |value| value), output.as_mut_ptr()))?;
            Ok(Self(output.assume_init()))
        }
    }
    /// Same original state predicate.
    pub fn is_finished(&self)->Result<bool,CallbackFailure>{let mut value=false;
        check(unsafe{native_edge_effect_sdk_is_finished(&self.0,&mut value)})?;Ok(value)}
    /// Original state/distance/velocity writes only.
    pub fn finish(&self)->Result<(),CallbackFailure>{check(unsafe{native_edge_effect_sdk_finish(&self.0)})}
    /// Original getDistance field.
    pub fn distance(&self)->Result<f32,CallbackFailure>{let mut value=0.;
        check(unsafe{native_edge_effect_sdk_distance(&self.0,&mut value)})?;Ok(value)}
    /// Original geometry calculation, without animation activation.
    pub fn set_size(&self,width:i32,height:i32)->Result<(),CallbackFailure>{
        check(unsafe{native_edge_effect_sdk_set_size(&self.0,width,height)})}
}
fn check(error:*mut c_void)->Result<(),CallbackFailure>{if error.is_null(){Ok(())}
    else{Err(unsafe{CallbackFailure::from_owned_handle(error)})}}
extern "C"{
    fn native_edge_effect_sdk_new(context:*const native_view_client::ConstructorContext,output:*mut Reference)->*mut c_void;
    fn native_edge_effect_sdk_new_with_attributes(context:*const native_view_client::ConstructorContext,
        attributes:*const native_system_resources_client::XmlParserSdkView,output:*mut Reference)->*mut c_void;
    fn native_edge_effect_sdk_is_finished(value:*const Reference,output:*mut bool)->*mut c_void;
    fn native_edge_effect_sdk_finish(value:*const Reference)->*mut c_void;
    fn native_edge_effect_sdk_distance(value:*const Reference,output:*mut f32)->*mut c_void;
    fn native_edge_effect_sdk_set_size(value:*const Reference,width:i32,height:i32)->*mut c_void;
}

impl EdgeEffect{
    /// Original onPull with its explicit displacement.
    pub fn on_pull(&self,delta:f32,displacement:f32)->Result<(),CallbackFailure>{check(unsafe{native_edge_effect_sdk_pull(&self.0,delta,displacement)})}
    /// Original single-argument overload uses displacement 0.5.
    pub fn on_pull_default(&self,delta:f32)->Result<(),CallbackFailure>{self.on_pull(delta,0.5)}
    /// Original consumed distance from this same shared effect.
    pub fn on_pull_distance(&self,delta:f32,displacement:f32)->Result<f32,CallbackFailure>{let mut out=0.;check(unsafe{native_edge_effect_sdk_pull_distance(&self.0,delta,displacement,&mut out)})?;Ok(out)}
    /// Original release, not object destruction.
    pub fn on_release(&self)->Result<(),CallbackFailure>{check(unsafe{native_edge_effect_sdk_release_pull(&self.0)})}
    /// Original velocity absorption.
    pub fn on_absorb(&self,velocity:i32)->Result<(),CallbackFailure>{check(unsafe{native_edge_effect_sdk_absorb(&self.0,velocity)})}
    /// Original ARGB color setter.
    pub fn set_color(&self,color:u32)->Result<(),CallbackFailure>{check(unsafe{native_edge_effect_sdk_set_color(&self.0,color)})}
    /// Original current Paint color.
    pub fn color(&self)->Result<u32,CallbackFailure>{let mut out=0;check(unsafe{native_edge_effect_sdk_get_color(&self.0,&mut out)})?;Ok(out)}
    /// Original nullable BlendMode, represented by its stable native value 0 through 28.
    pub fn set_blend_mode(&self,mode:Option<i32>)->Result<(),CallbackFailure>{check(unsafe{native_edge_effect_sdk_set_blend(&self.0,mode.is_some(),mode.unwrap_or(0))})}
    /// Original nullable BlendMode result, without an APP-side mode cache.
    pub fn blend_mode(&self)->Result<Option<i32>,CallbackFailure>{let mut present=false;let mut out=0;check(unsafe{native_edge_effect_sdk_get_blend(&self.0,&mut present,&mut out)})?;Ok(present.then_some(out))}
    /// Original maximum effect height.
    pub fn max_height(&self)->Result<i32,CallbackFailure>{let mut out=0;check(unsafe{native_edge_effect_sdk_max_height(&self.0,&mut out)})?;Ok(out)}
    /// Original draw and continuation result; no hidden endRecording or restore on failure.
    /// # Safety
    /// Same serialized graphics owner and actual nullable Canvas/source through RETURN.
    pub unsafe fn draw(&self,canvas:Option<&native_canvas_sdk::Canvas>)->Result<bool,CallbackFailure>{let mut out=false;
        check(native_edge_effect_sdk_draw(&self.0,canvas.map_or(std::ptr::null(),|value|value.as_reference()),&mut out))?;Ok(out)}
}
extern "C"{
    fn native_edge_effect_sdk_pull(value:*const Reference,delta:f32,displacement:f32)->*mut c_void;
    fn native_edge_effect_sdk_pull_distance(value:*const Reference,delta:f32,displacement:f32,out:*mut f32)->*mut c_void;
    fn native_edge_effect_sdk_release_pull(value:*const Reference)->*mut c_void;
    fn native_edge_effect_sdk_absorb(value:*const Reference,velocity:i32)->*mut c_void;
    fn native_edge_effect_sdk_set_color(value:*const Reference,color:u32)->*mut c_void;
    fn native_edge_effect_sdk_get_color(value:*const Reference,out:*mut u32)->*mut c_void;
    fn native_edge_effect_sdk_set_blend(value:*const Reference,present:bool,mode:i32)->*mut c_void;
    fn native_edge_effect_sdk_get_blend(value:*const Reference,present:*mut bool,out:*mut i32)->*mut c_void;
    fn native_edge_effect_sdk_max_height(value:*const Reference,out:*mut i32)->*mut c_void;
    fn native_edge_effect_sdk_draw(value:*const Reference,canvas:*const Reference,out:*mut bool)->*mut c_void;
}
