// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/animation/LayoutTransition.java
// Copyright (C) 2010 The Android Open Source Project

//! Stateless LayoutTransition APIs; templates/running maps stay in Framework.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use native_interpolator_client::Interpolator;
use std::{ffi::c_void,mem::MaybeUninit};
/// Same original Framework LayoutTransition allocation and outward member roots.
#[derive(Clone)]
pub struct LayoutTransition(Reference);
/// Original strong field member on its actual declaring object. Its own field
/// declaration admits current/late listener roots in that object's ancestry;
/// it is not a weak transition and does not store a public self-root cycle.
#[derive(Clone)]
pub struct LayoutTransitionMember(Reference);
impl LayoutTransitionMember{
    /// Original LayoutTransition() at an APP field assignment; the field holds
    /// the same transition strongly.
    pub fn new() -> Result<Self, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        complete(unsafe { native_layout_transition_sdk_new(true, output.as_mut_ptr()) })?;
        Ok(Self(unsafe { output.assume_init() }))
    }
    /// Stores the same transition on the owning ViewGroup.
    pub fn set_on(&self, view: &native_view_client::View) -> Result<(), CallbackFailure> {
        complete(unsafe { native_view_group_sdk_set_layout_transition(view.as_reference(), &self.0) })
    }
    /// Same original enabled-type field, not another template instance.
    pub fn enable_transition_type(&self,kind:i32)->Result<(),CallbackFailure>{complete(unsafe{native_layout_transition_sdk_enable(&self.0,kind)})}
    /// Same original disabled-type field.
    pub fn disable_transition_type(&self,kind:i32)->Result<(),CallbackFailure>{complete(unsafe{native_layout_transition_sdk_disable(&self.0,kind)})}
    /// Same original instance interpolator; no shared-template mutation.
    pub fn set_interpolator(&self, kind: i32, curve: Option<&Interpolator>) -> Result<(), CallbackFailure> {
        set_interpolator(&self.0, kind, curve)
    }
}
impl LayoutTransition{
    /// Original constructor including real shared defaults.
    pub fn new()->Result<Self,CallbackFailure>{let mut output=MaybeUninit::uninit();
        complete(unsafe{native_layout_transition_sdk_new(false,output.as_mut_ptr())})?;Ok(Self(unsafe{output.assume_init()}))}
    /// Original strong field store and callback-listener pairing on this ViewGroup.
    pub fn set_on(view: &native_view_client::View, value: Option<&Self>) -> Result<(), CallbackFailure> {
        complete(unsafe { native_view_group_sdk_set_layout_transition(view.as_reference(),
            value.map_or(std::ptr::null(), |value| &value.0)) })
    }
    /// Same nullable original field, not a new transition or cached bool.
    pub fn for_view(view: &native_view_client::View) -> Result<Option<Self>, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let mut present = false;
        complete(unsafe { native_view_group_sdk_get_layout_transition(view.as_reference(),
            &mut present, output.as_mut_ptr()) })?;
        Ok(present.then(|| Self(unsafe { output.assume_init() })))
    }
    /// Original enabled-type switch.
    pub fn enable_transition_type(&self,kind:i32)->Result<(),CallbackFailure>{complete(unsafe{native_layout_transition_sdk_enable(&self.0,kind)})}
    /// Original disabled-type switch.
    pub fn disable_transition_type(&self,kind:i32)->Result<(),CallbackFailure>{complete(unsafe{native_layout_transition_sdk_disable(&self.0,kind)})}
    /// Same original instance nullable interpolator field.
    pub fn set_interpolator(&self, kind: i32, curve: Option<&Interpolator>) -> Result<(), CallbackFailure> {
        set_interpolator(&self.0, kind, curve)
    }
    /// Same original current running maps, not a readiness flag.
    pub fn is_running(&self)->Result<bool,CallbackFailure>{let mut value=false;
        complete(unsafe{native_layout_transition_sdk_running(&self.0,&mut value)})?;Ok(value)}
}
fn set_interpolator(value: &Reference, kind: i32, curve: Option<&Interpolator>) -> Result<(), CallbackFailure> {
    complete(unsafe { native_layout_transition_sdk_interpolator(value, kind,
        curve.map_or(std::ptr::null(), Interpolator::as_native_handle)) })
}
fn complete(error:*mut c_void)->Result<(),CallbackFailure>{if error.is_null(){Ok(())}else{Err(unsafe{CallbackFailure::from_owned_handle(error)})}}
extern "C"{
    fn native_layout_transition_sdk_new(member:bool,output:*mut Reference)->*mut c_void;
    fn native_layout_transition_sdk_enable(value:*const Reference,kind:i32)->*mut c_void;
    fn native_layout_transition_sdk_disable(value:*const Reference,kind:i32)->*mut c_void;
    fn native_layout_transition_sdk_interpolator(value:*const Reference,kind:i32,curve:*const c_void)->*mut c_void;
    fn native_layout_transition_sdk_running(value:*const Reference,output:*mut bool)->*mut c_void;
    fn native_view_group_sdk_set_layout_transition(view:*const Reference,value:*const Reference)->*mut c_void;
    fn native_view_group_sdk_get_layout_transition(view:*const Reference,present:*mut bool,output:*mut Reference)->*mut c_void;
}
