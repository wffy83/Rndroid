// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/LinearLayout.java
// Copyright (C) 2006 The Android Open Source Project

//! Stateless original LinearLayout SDK; no LinearLayout fields/algorithm enter APP.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use native_view_client::{ConstructorContext, View, ViewDeclaration, ViewResult};
use native_system_resources_client::XmlParserSdkView;
use std::{ffi::c_void,mem::MaybeUninit};
/// Stateless original LinearLayout constructor, superclass and property APIs.
pub struct LinearLayout;
impl LinearLayout {
    /// Constructs the original LinearLayout(Context) on the Context's owner.
    pub fn new(context: &ConstructorContext) -> Result<ViewResult, CallbackFailure> {
        let name: Vec<_> = "android.widget.LinearLayout".encode_utf16().collect();
        let mut output = MaybeUninit::uninit();
        unsafe {
            check(native_linear_layout_sdk_new(context, std::ptr::null(), name.as_ptr(),
                name.len(), std::ptr::null(), output.as_mut_ptr()))?;
            Ok(ViewResult::from_owned(output.assume_init()))
        }
    }

    /// Reads gravity from the original checked LinearLayout.LayoutParams.
    pub fn layout_gravity(params: &native_view_client::LayoutParams)
        -> Result<Option<i32>, CallbackFailure> {
        let mut value = 0;
        let mut present = false;
        unsafe { check(native_linear_layout_sdk_layout_gravity(params.as_reference(), &mut value, &mut present, false)) }?;
        Ok(present.then_some(value))
    }

    /// Writes gravity on the original parameters without requesting layout.
    pub fn set_layout_gravity(params: &native_view_client::LayoutParams, mut gravity: i32)
        -> Result<(), CallbackFailure> {
        let mut present = false;
        unsafe { check(native_linear_layout_sdk_layout_gravity(params.as_reference(), &mut gravity, &mut present, true)) }
    }

    /// Invokes the original LinearLayout superclass layout on the checked View.
    pub fn on_layout_super(view: &View, changed: bool, [left, top, right, bottom]: [i32; 4])
        -> Result<(), CallbackFailure> {
        unsafe { check(native_linear_layout_sdk_on_layout(view.as_reference(), changed, left, top, right, bottom)) }
    }
    /// Updates gravity on the same checked LinearLayout receiver.
    pub fn set_gravity(view: &View, gravity: i32) -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_linear_layout_sdk_set_gravity(value: *const Reference, gravity: i32) -> *mut c_void;
        }
        unsafe { check(native_linear_layout_sdk_set_gravity(view.as_reference(), gravity)) }
    }
    /// Original LinearLayout.LayoutParams(width, height), with its own margin/weight/gravity fields.
    pub fn layout_params(width: i32, height: i32) -> Result<native_view_client::LayoutParams, CallbackFailure> {
        extern "C" {
            fn native_linear_layout_sdk_layout_params_new(width: i32, height: i32, output: *mut native_view_client::LayoutParams) -> *mut c_void;
        }
        let mut output = MaybeUninit::uninit();
        unsafe {
            check(native_linear_layout_sdk_layout_params_new(width, height, output.as_mut_ptr()))?;
            Ok(output.assume_init())
        }
    }
    /// Updates weight on the same checked LinearLayout parameter allocation.
    pub fn set_layout_weight(params: &native_view_client::LayoutParams, value: f32)
        -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_linear_layout_sdk_layout_weight(params: *const Reference, write: bool,
                value: *mut f32) -> *mut c_void;
        }
        let mut value = value;
        unsafe { check(native_linear_layout_sdk_layout_weight(params.as_reference(), true, &mut value)) }
    }
    /// Checks the original LinearLayout parameters before accessing their fields.
    pub fn check_layout_params(params:&native_view_client::LayoutParams)->Result<(),CallbackFailure>{
        extern "C"{fn native_linear_layout_sdk_layout_weight(params:*const Reference,write:bool,value:*mut f32)->*mut c_void;}
        let mut value = 0.0;
        unsafe { check(native_linear_layout_sdk_layout_weight(params.as_reference(), false, &mut value)) }
    }
    /// Set the original orientation through the View's checked LinearLayout receiver.
    pub fn set_orientation(view: &View, value: i32) -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_linear_layout_sdk_set_orientation(reference: *const Reference, value: i32) -> *mut c_void;
        }
        unsafe { check(native_linear_layout_sdk_set_orientation(view.as_reference(), value)) }
    }
    /// Constructs the original LinearLayout for this typed subclass.
    pub fn new_subclass(
        context: &ConstructorContext, attributes: Option<&XmlParserSdkView>,
        name: &[u16], declaration: ViewDeclaration,
    ) -> Result<ViewResult, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        unsafe {
            check(native_linear_layout_sdk_new(context, attributes.map_or(std::ptr::null(), std::ptr::from_ref),
                name.as_ptr(), name.len(), &declaration, output.as_mut_ptr()))?;
            Ok(ViewResult::from_owned(output.assume_init()))
        }
    }
    /// Invokes the original LinearLayout superclass measurement on the checked View.
    pub fn on_measure_super(view:&View,width:i32,height:i32)->Result<(),CallbackFailure>{
        unsafe { check(native_linear_layout_sdk_on_measure(view.as_reference(), width, height)) }
    }
}

extern "C" {
    fn native_linear_layout_sdk_layout_gravity(params: *const Reference, gravity: *mut i32,
        present: *mut bool, write: bool) -> *mut c_void;
}
unsafe fn check(value:*mut c_void)->Result<(),CallbackFailure>{if value.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(value))}}
extern "C"{
    fn native_linear_layout_sdk_new(context:*const ConstructorContext,attributes:*const XmlParserSdkView,name:*const u16,name_length:usize,
        declaration:*const ViewDeclaration,output:*mut native_view_client::object_abi::Object)->*mut c_void;
    fn native_linear_layout_sdk_on_measure(reference:*const Reference,width:i32,height:i32)->*mut c_void;
    fn native_linear_layout_sdk_on_layout(reference: *const Reference, changed: bool,
        left: i32, top: i32, right: i32, bottom: i32) -> *mut c_void;
}
