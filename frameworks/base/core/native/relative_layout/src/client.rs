// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/RelativeLayout.java
// Copyright (C) 2006 The Android Open Source Project

//! Stateless original RelativeLayout API; no owner layout crosses into an APP.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use native_view_client::{ConstructorContext, View, ViewDeclaration, ViewObjectResult, ViewResult, LayoutParams};
use native_system_resources_client::XmlParserSdkView;
use std::{ffi::c_void, mem::MaybeUninit};
extern "C" {
    fn native_relative_layout_sdk_get_gravity(view: *const Reference, output: *mut i32) -> *mut c_void;
    fn native_relative_layout_sdk_set_gravity(view: *const Reference, gravity: i32) -> *mut c_void;
    fn native_relative_layout_sdk_new(context: *const ConstructorContext, attributes: *const XmlParserSdkView,
        style: i32, name: *const u16, name_length: usize, declaration: *const ViewDeclaration,
         output: *mut ViewObjectResult) -> *mut c_void;
    fn native_relative_layout_sdk_on_measure(value: *const Reference, width: i32, height: i32) -> *mut c_void;
    fn native_relative_layout_sdk_on_layout(value: *const Reference, changed: bool,
        left: i32, top: i32, right: i32, bottom: i32) -> *mut c_void;
    fn native_relative_layout_sdk_add_rule(value: *const Reference, verb: i32, subject: i32) -> *mut c_void;
    fn native_relative_layout_sdk_add_boolean_rule(value: *const Reference, verb: i32) -> *mut c_void;
    fn native_relative_layout_sdk_remove_rule(value: *const Reference, verb: i32) -> *mut c_void;
    fn native_relative_layout_sdk_get_rule(value: *const Reference, verb: i32, output: *mut i32) -> *mut c_void;
}
/// Stateless original RelativeLayout constructor, layout and parameter APIs.
pub struct RelativeLayout;
impl RelativeLayout {
    /// Reads gravity from the checked RelativeLayout receiver.
    pub fn gravity(view: &View) -> Result<i32, CallbackFailure> {
        let mut gravity = 0;
        unsafe { check(native_relative_layout_sdk_get_gravity(view.as_reference(), &mut gravity)) }?;
        Ok(gravity)
    }
    /// Applies gravity through the checked RelativeLayout receiver.
    pub fn set_gravity(view: &View, gravity: i32) -> Result<(), CallbackFailure> {
        unsafe { check(native_relative_layout_sdk_set_gravity(view.as_reference(), gravity)) }
    }
    /// Checks whether the original View parameters belong to RelativeLayout.
    pub fn check_layout_params(view:&View,params:Option<&LayoutParams>)->Result<bool,CallbackFailure>{
        extern "C"{fn native_relative_layout_sdk_check_params(view:*const Reference,params:*const Reference,output:*mut bool)->*mut c_void;}
        let mut value = false;
        let params = params.map_or(std::ptr::null(), |value| value.as_reference());
        unsafe { check(native_relative_layout_sdk_check_params(view.as_reference(), params, &mut value)) }?;
        Ok(value)
    }
    /// Runs the original XML superclass constructor for a typed subclass.
    pub fn new_subclass(context: &ConstructorContext, attributes: Option<&XmlParserSdkView>,
        style: i32, name: &[u16], declaration: ViewDeclaration) -> Result<ViewResult, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        unsafe {
            check(native_relative_layout_sdk_new(context, attributes.map_or(std::ptr::null(), std::ptr::from_ref),
                style, name.as_ptr(), name.len(), &declaration, output.as_mut_ptr()))?;
            Ok(ViewResult::from_owned(output.assume_init()))
        }
    }
    /// Invokes the original RelativeLayout superclass measurement on the checked View.
    pub fn on_measure(view: &View, width: i32, height: i32) -> Result<(), CallbackFailure> {
        unsafe { check(native_relative_layout_sdk_on_measure(view.as_reference(), width, height)) }
    }
    /// Invokes the original RelativeLayout superclass layout on the checked View.
    pub fn on_layout(view: &View, changed: bool, bounds: [i32; 4]) -> Result<(), CallbackFailure> {
        unsafe { check(native_relative_layout_sdk_on_layout(view.as_reference(), changed, bounds[0], bounds[1], bounds[2], bounds[3])) }
    }
    /// Adds a rule to the original checked RelativeLayout.LayoutParams.
    pub fn add_rule(params: &LayoutParams, verb: i32, subject: i32) -> Result<(), CallbackFailure> {
        unsafe { check(native_relative_layout_sdk_add_rule(params.as_reference(), verb, subject)) }
    }
    /// Adds the original one-argument RelativeLayout rule.
    pub fn add_boolean_rule(params: &LayoutParams, verb: i32) -> Result<(), CallbackFailure> {
        unsafe { check(native_relative_layout_sdk_add_boolean_rule(params.as_reference(), verb)) }
    }
    /// Removes a rule from the original checked RelativeLayout.LayoutParams.
    pub fn remove_rule(params: &LayoutParams, verb: i32) -> Result<(), CallbackFailure> {
        unsafe { check(native_relative_layout_sdk_remove_rule(params.as_reference(), verb)) }
    }
    /// Reads a rule from the original checked RelativeLayout.LayoutParams.
    pub fn get_rule(params: &LayoutParams, verb: i32) -> Result<i32, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        unsafe {
            check(native_relative_layout_sdk_get_rule(params.as_reference(), verb, output.as_mut_ptr()))?;
            Ok(output.assume_init())
        }
    }
}
unsafe fn check(error: *mut c_void) -> Result<(), CallbackFailure> {
    if error.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(error)) }
}
