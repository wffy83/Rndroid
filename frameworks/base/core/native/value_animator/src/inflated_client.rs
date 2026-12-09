// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AnimatorInflater's actual cached Animator result; no XML/evaluator in APP.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use native_view_client::ConstructorContext;
use super::{FloatProperty,ValueAnimator};
use std::{ffi::c_void,mem::MaybeUninit};
/// Same actual AnimatorInflater result and its original retained owner reference.
#[derive(Clone)]
pub struct InflatedAnimator(Reference);
impl InflatedAnimator{
    /// Same original actual ObjectAnimator through inherited ValueAnimator API.
    /// The allocating Frame validates the real derived object on each call.
    pub fn as_value_animator(&self)->ValueAnimator{unsafe { ValueAnimator::from_reference(&self.0) }}
    /// Sets this same original ObjectAnimator's nullable actual float target.
    pub fn set_float_target(&self, target: Option<&FloatProperty<'_>>) -> Result<(), CallbackFailure> {
        extern "C" { fn native_animator_sdk_set_float_target(value: *const Reference, target: *const FloatProperty<'_>) -> *mut c_void; }
        complete(unsafe { native_animator_sdk_set_float_target(&self.0, target.map_or(std::ptr::null(), std::ptr::from_ref)) })
    }
}
/// Original Context.getResources, then Context.getTheme, then the same Impl
/// AnimatorCache/loadAnimator overload. No pre-read flag or copied XML state.
pub fn load_animator(context:&ConstructorContext,id:u32)->Result<Option<InflatedAnimator>,CallbackFailure>{
    extern "C"{fn native_animator_inflater_sdk_load_animator(resources_present:bool,resources:*const c_void,theme:*const c_void,id:u32,
        present:*mut bool,output:*mut Reference)->*mut c_void;}
    let resources=context.resources()?;let theme=context.theme()?;
    let mut output=MaybeUninit::uninit();let mut present=false;
    complete(unsafe { native_animator_inflater_sdk_load_animator(resources.is_some(),
        resources.as_ref().map_or(std::ptr::null(),|value|value.borrowed_handle()),
        theme.as_ref().map_or(std::ptr::null(),|value|value.borrowed_handle()),id,&mut present,output.as_mut_ptr()) })?;
    Ok(present.then(||InflatedAnimator(unsafe { output.assume_init() })))
}
fn complete(failure:*mut c_void)->Result<(),CallbackFailure>{
    if failure.is_null(){Ok(())}else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}
}
