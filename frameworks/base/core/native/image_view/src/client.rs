// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/ImageView.java
// Copyright (C) 2006 The Android Open Source Project

//! ImageView SDK. Layout, Drawable callbacks and level state stay in Framework.
use native_application_abi::Reference;
use native_drawable_client::Drawable;
use native_handler_runtime::CallbackFailure;
use native_view_client::{ConstructorContext, View, ViewDeclaration, ViewResult, object_abi::Object};
use std::{ffi::c_void, mem::MaybeUninit, ptr};

/// The public enum values used by the original ImageView.
#[repr(i32)]
#[derive(Clone, Copy)]
pub enum ScaleType {
    /// Use the View's image matrix.
    Matrix = 0,
    /// Fill the View, scaling each axis independently.
    FitXy = 1,
    /// Fit uniformly and align to the start edge.
    FitStart = 2,
    /// Fit uniformly and center the image.
    FitCenter = 3,
    /// Fit uniformly and align to the end edge.
    FitEnd = 4,
    /// Center without scaling.
    Center = 5,
    /// Fill uniformly and crop to the View bounds.
    CenterCrop = 6,
    /// Center and scale down only when needed to fit.
    CenterInside = 7,
}

/// Stateless methods over the actual View and its ImageView superclass storage.
pub struct ImageView;

impl ImageView {
    /// Runs the original programmatic ImageView constructor for a typed subclass.
    pub fn new_subclass(context: &ConstructorContext, name: &[u16], declaration: ViewDeclaration)
        -> Result<ViewResult, CallbackFailure> {
        Self::new_context(context, name, Some(&declaration))
    }

    /// Runs the original XML ImageView superclass constructor for a typed subclass.
    pub fn new_styled_subclass(context: &ConstructorContext,
        attrs: Option<&native_system_resources_client::XmlParserSdkView>, name: &[u16],
        declaration: ViewDeclaration) -> Result<ViewResult, CallbackFailure> {
        extern "C" {
            fn native_image_view_sdk_new_styled(context: *const ConstructorContext,
                attrs: *const native_system_resources_client::XmlParserSdkView,
                name: *const u16, length: usize, declaration: *const ViewDeclaration,
                result: *mut Object) -> *mut c_void;
        }
        let mut output = MaybeUninit::uninit();
        unsafe {
            checked(native_image_view_sdk_new_styled(context, attrs.map_or(ptr::null(), ptr::from_ref),
                name.as_ptr(), name.len(), &declaration, output.as_mut_ptr()))?;
            Ok(ViewResult::from_owned(output.assume_init()))
        }
    }

    /// Original ImageView(Context) constructor.
    pub fn new(context: &ConstructorContext) -> Result<ViewResult, CallbackFailure> {
        Self::new_context(context, &[], None)
    }

    fn new_context(context: &ConstructorContext, name: &[u16], declaration: Option<&ViewDeclaration>)
        -> Result<ViewResult, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        unsafe {
            checked(native_image_view_sdk_new(context, name.as_ptr(), name.len(),
                declaration.map_or(ptr::null(), ptr::from_ref), output.as_mut_ptr()))?;
            Ok(ViewResult::from_owned(output.assume_init()))
        }
    }

    /// Original nullable Drawable value, retaining its exact allocation.
    pub fn drawable(view: &View) -> Result<Option<Drawable>, CallbackFailure> {
        unsafe {
            let mut present = false;
            let mut output = MaybeUninit::uninit();
            checked(native_image_view_sdk_get_drawable(view.as_reference(), &mut present, output.as_mut_ptr()))?;
            Ok(present.then(|| Drawable::from_value(output.assume_init())))
        }
    }

    /// Original Drawable replacement, including callback and layout changes.
    pub fn set_drawable(view: &View, drawable: Option<&Drawable>) -> Result<(), CallbackFailure> {
        unsafe {
            checked(native_image_view_sdk_set_drawable(
                view.as_reference(), drawable.map_or(ptr::null(), |drawable| drawable.as_reference()),
            ))
        }
    }

    /// Original image level persists across Drawable replacement.
    pub fn set_level(view: &View, level: i32) -> Result<(), CallbackFailure> {
        unsafe {
            checked(native_image_view_sdk_set_level(view.as_reference(), level))
        }
    }

    /// Original ImageView tint-list assignment, retained for later Drawable replacements.
    pub fn set_tint_list(view: &View, tint: Option<&native_color_state_list_client::ColorStateList>)
        -> Result<(), CallbackFailure> {
        unsafe {
            checked(native_image_view_sdk_set_tint_list(view.as_reference(),
                tint.map_or(ptr::null(), |list| list.as_native_handle())))
        }
    }

    /// Original ImageView scale type. A null enum raises the original NPE.
    pub fn set_scale_type(view: &View, scale_type: Option<ScaleType>) -> Result<(), CallbackFailure> {
        unsafe {
            checked(native_image_view_sdk_set_scale_type(
                view.as_reference(), scale_type.map_or(-1, |scale_type| scale_type as i32),
            ))
        }
    }

    /// Original ImageView.onDraw super-call from the declaring subclass.
    pub fn on_draw_super(view: &View, canvas: &native_canvas_sdk::Canvas) -> Result<(), CallbackFailure> {
        unsafe {
            checked(native_image_view_sdk_on_draw_super(view.as_reference(), canvas.as_reference()))
        }
    }
}

unsafe fn checked(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
}

extern "C" {
    fn native_image_view_sdk_new(context: *const ConstructorContext, class_name: *const u16,
        name_length: usize, declaration: *const ViewDeclaration, output: *mut Object) -> *mut c_void;
    fn native_image_view_sdk_get_drawable(view: *const Reference, present: *mut bool,
        output: *mut native_drawable_client::class_abi::DrawableValue) -> *mut c_void;
    fn native_image_view_sdk_set_drawable(view: *const Reference, drawable: *const Reference) -> *mut c_void;
    fn native_image_view_sdk_set_level(view: *const Reference, level: i32) -> *mut c_void;
    fn native_image_view_sdk_set_tint_list(view: *const Reference, tint: *const c_void) -> *mut c_void;
    fn native_image_view_sdk_set_scale_type(view: *const Reference, scale_type: i32) -> *mut c_void;
    fn native_image_view_sdk_on_draw_super(view: *const Reference, canvas: *const Reference) -> *mut c_void;
}
