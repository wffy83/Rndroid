// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/FrameLayout.java
// Copyright (C) 2006 The Android Open Source Project

//! Stateless original FrameLayout API. APPs never share the owner's Rust layout.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use native_view_client::{ConstructorContext, LayoutParams, LayoutParamsDeclaration, View, ViewDeclaration,
    ViewObjectResult, ViewResult};
use native_system_resources_client::XmlParserSdkView;
use std::{ffi::c_void, mem::MaybeUninit};

extern "C" {
    fn native_frame_layout_sdk_new(context: *const ConstructorContext,
        attributes: *const XmlParserSdkView, name: *const u16, length: usize,
        declaration: *const ViewDeclaration, output: *mut ViewObjectResult) -> *mut c_void;
    fn native_frame_layout_sdk_new_context(context: *const ConstructorContext,
        name: *const u16, length: usize, declaration: *const ViewDeclaration,
         output: *mut ViewObjectResult) -> *mut c_void;
    fn native_frame_layout_sdk_on_measure(view: *const Reference, width: i32, height: i32) -> *mut c_void;
    fn native_frame_layout_sdk_on_layout(view: *const Reference, changed: bool,
        left: i32, top: i32, right: i32, bottom: i32) -> *mut c_void;
}

/// Original FrameLayout class's constructors/protected methods, without SDK state.
pub struct FrameLayout;
impl FrameLayout {
    /// Original FrameLayout.LayoutParams XML constructor with typed subclass fields.
    pub fn subclass_layout_params_from_xml(context: &ConstructorContext, attrs: &XmlParserSdkView,
        declaration: LayoutParamsDeclaration) -> Result<LayoutParams, CallbackFailure> {
        let (instance, name) = declaration.constructor_parts();
        unsafe { Self::new_layout_params(context, attrs, Some(instance), Some(name)) }
    }

    /// Original sized FrameLayout.LayoutParams constructor with typed subclass fields.
    pub fn sized_subclass_layout_params(width: i32, height: i32, declaration: LayoutParamsDeclaration)
        -> Result<LayoutParams, CallbackFailure> {
        let (instance, name) = declaration.constructor_parts();
        unsafe { Self::sized_layout_params(width, height, Some(instance), Some(name)) }
    }

    /// Original FrameLayout.LayoutParams copy constructor with typed subclass fields.
    pub fn copy_subclass_layout_params(source: &LayoutParams, declaration: LayoutParamsDeclaration)
        -> Result<LayoutParams, CallbackFailure> {
        let (instance, name) = declaration.constructor_parts();
        unsafe { Self::copied_layout_params(source, Some(instance), Some(name)) }
    }

    /// The original XML superclass call for a typed FrameLayout subclass.
    pub fn new_subclass(
        context: &ConstructorContext, attributes: Option<&XmlParserSdkView>, name: &[u16],
        declaration: ViewDeclaration,
    ) -> Result<ViewResult, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        unsafe {
            check(native_frame_layout_sdk_new(context, attributes.map_or(std::ptr::null(), std::ptr::from_ref),
                name.as_ptr(), name.len(), &declaration, output.as_mut_ptr()))?;
            Ok(ViewResult::from_owned(output.assume_init()))
        }
    }

    /// Original FrameLayout.LayoutParams instanceof and its four public margins.
    pub fn layout_params_margins_if_frame(params: &native_view_client::LayoutParams)
        -> Result<Option<[i32; 4]>, CallbackFailure> {
        extern "C" {
            fn native_frame_layout_sdk_layout_params_inset_margins(
                params: *const Reference, present: *mut bool, output: *mut i32,
            ) -> *mut c_void;
        }
        let mut present = false;
        let mut output = [0; 4];
        unsafe {
            check(native_frame_layout_sdk_layout_params_inset_margins(
                params.as_reference(), &mut present, output.as_mut_ptr(),
            ))?;
        }
        Ok(present.then_some(output))
    }

    /// Write the original FrameLayout topMargin after checking the parameter's class.
    pub fn set_layout_params_top_margin(params: &native_view_client::LayoutParams, top: i32)
        -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_frame_layout_sdk_layout_params_top_margin(
                value: *const Reference, top: i32,
            ) -> *mut c_void;
        }
        unsafe { check(native_frame_layout_sdk_layout_params_top_margin(params.as_reference(), top)) }
    }

    /// Read the original FrameLayout gravity field after checking its class.
    pub fn layout_params_gravity(params: &native_view_client::LayoutParams)
        -> Result<i32, CallbackFailure> {
        extern "C" {
            fn native_frame_layout_sdk_layout_params_gravity(
                value: *const Reference, output: *mut i32,
            ) -> *mut c_void;
        }
        let mut gravity = 0;
        unsafe { check(native_frame_layout_sdk_layout_params_gravity(params.as_reference(), &mut gravity))?; }
        Ok(gravity)
    }

    /// Write the original FrameLayout gravity field. A layout request remains separate.
    pub fn set_layout_params_gravity(params: &native_view_client::LayoutParams, gravity: i32)
        -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_frame_layout_sdk_layout_params_set_gravity(
                value: *const Reference, gravity: i32,
            ) -> *mut c_void;
        }
        unsafe { check(native_frame_layout_sdk_layout_params_set_gravity(params.as_reference(), gravity)) }
    }

    /// Create the original FrameLayout.LayoutParams(int, int).
    pub fn layout_params(width: i32, height: i32) -> Result<native_view_client::LayoutParams, CallbackFailure> {
        // The base constructor has no APP declaring data or callback.
        unsafe { Self::sized_layout_params(width, height, None, None) }
    }

    /// Original integer LayoutParams superclass constructor.
    /// # Safety
    /// Same image/main declaring payload and optional code lease.
    pub unsafe fn sized_layout_params(width:i32,height:i32,declaring:Option<&Reference>,declaring_name:Option<&[u16]>)
        ->Result<native_view_client::LayoutParams,CallbackFailure>{
        extern "C"{fn native_frame_layout_sdk_layout_params_size(width:i32,height:i32,
            declaring:*const Reference,output:*mut native_view_client::LayoutParams,name:*const u16,name_length:usize)->*mut c_void;}
        let mut output=MaybeUninit::uninit();
        check(native_frame_layout_sdk_layout_params_size(width,height,
            declaring.map_or(std::ptr::null(),|value|value),output.as_mut_ptr(),declaring_name.map_or(std::ptr::null(),|name|name.as_ptr()),declaring_name.map_or(0,|name|name.len())))?;
        Ok(output.assume_init())
    }
    /// Original statically selected ViewGroup.LayoutParams copy overload.
    /// # Safety
    /// Same original source and declaring/main image. No margins are copied by this overload.
    pub unsafe fn copied_layout_params(source:&native_view_client::LayoutParams,
        declaring:Option<&Reference>,declaring_name:Option<&[u16]>)
        ->Result<native_view_client::LayoutParams,CallbackFailure>{
        extern "C"{fn native_frame_layout_sdk_layout_params_copy(source:*const Reference,
            declaring:*const Reference,output:*mut native_view_client::LayoutParams,name:*const u16,name_length:usize)->*mut c_void;}
        let mut output=MaybeUninit::uninit();
        check(native_frame_layout_sdk_layout_params_copy(source.as_reference(),
            declaring.map_or(std::ptr::null(),|value|value),output.as_mut_ptr(),declaring_name.map_or(std::ptr::null(),|name|name.as_ptr()),declaring_name.map_or(0,|name|name.len())))?;
        Ok(output.assume_init())
    }
    /// Original LayoutParams(Context, AttributeSet) superconstructor for the
    /// actual APP declaring parameter object; its Context is not retained.
    /// # Safety
    /// Same live Context/parser and main-owned declaring payload/code image.
    pub unsafe fn new_layout_params(context:&ConstructorContext,attributes:&XmlParserSdkView,
        declaring:Option<&Reference>,declaring_name:Option<&[u16]>)
        ->Result<native_view_client::LayoutParams,CallbackFailure>{
        extern "C" {
            fn native_frame_layout_sdk_layout_params_new(context:*const ConstructorContext,
                attributes:*const XmlParserSdkView,declaring:*const Reference,
                output:*mut native_view_client::LayoutParams,name:*const u16,name_length:usize)->*mut c_void;
        }
        let mut output=MaybeUninit::uninit();
        check(native_frame_layout_sdk_layout_params_new(context,attributes,
            declaring.map_or(std::ptr::null(),|value|value),
            output.as_mut_ptr(),
            declaring_name.map_or(std::ptr::null(),|name|name.as_ptr()),declaring_name.map_or(0,|name|name.len())))?;
        Ok(output.assume_init())
    }
    /// The original FrameLayout(Context) constructor.
    pub fn new_context(context: &ConstructorContext) -> Result<ViewResult, CallbackFailure> {
        let name: Vec<_> = "android.widget.FrameLayout".encode_utf16().collect();
        let mut output = MaybeUninit::uninit();
        unsafe {
            check(native_frame_layout_sdk_new_context(context, name.as_ptr(), name.len(),
                std::ptr::null(), output.as_mut_ptr()))?;
            Ok(ViewResult::from_owned(output.assume_init()))
        }
    }
    /// Original explicit FrameLayout super.onMeasure, retaining the real receiver.
    pub fn on_measure(view: &View, width: i32, height: i32) -> Result<(), CallbackFailure> {
        unsafe { check(native_frame_layout_sdk_on_measure(view.as_reference(), width, height)) }
    }
    /// Original explicit FrameLayout super.onLayout; no APP virtual redispatch.
    pub fn on_layout(view: &View, changed: bool, bounds: [i32; 4]) -> Result<(), CallbackFailure> {
        let [left, top, right, bottom] = bounds;
        unsafe { check(native_frame_layout_sdk_on_layout(view.as_reference(), changed, left, top, right, bottom)) }
    }
}
unsafe fn check(error: *mut c_void) -> Result<(), CallbackFailure> {
    if error.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(error)) }
}
