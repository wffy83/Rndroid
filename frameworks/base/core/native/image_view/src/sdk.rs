// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/ImageView.java
// Copyright (C) 2006 The Android Open Source Project

//! Framework projections for the actual android.widget.ImageView and its declared subclasses.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::XmlParserSdkView;
use crate::native_view::{ConstructorResources, ViewObject, class_abi::ClassOperations,
    object_abi::{ConstructorContext, Object}};
use std::{ffi::c_void, ptr};

fn result<T>(outcome: Result<T, CallbackFailure>, output: impl FnOnce(T)) -> *mut c_void {
    match outcome {
        Ok(value) => { output(value); ptr::null_mut() }
        Err(error) => error.into_owned_handle(),
    }
}

fn image_view(view: &dyn ViewObject) -> Result<&dyn crate::native_view::ImageViewSuperclass, CallbackFailure> {
    view.image_view_superclass().ok_or_else(|| native_throwable_sdk::class_cast_message(None))
}

// API: C:android.widget.ImageView#<init>(android.content.Context)
#[no_mangle]
pub unsafe extern "C" fn native_image_view_sdk_new(
    context: *const ConstructorContext, class_name: *const u16, name_length: usize,
    methods: *const ClassOperations, output: *mut Object,
) -> *mut c_void {
    result((|| {
        let args = crate::native_view::constructor_context::arguments(&*context)?;
        let class = crate::native_view::constructor_class(methods, &*args.context)?;
        let name = if name_length == 0 {
            crate::native_view::declaration_name!("android.widget.ImageView")
        } else {
            std::slice::from_raw_parts(class_name, name_length)
        };
        let image = super::ImageView::new_context(args.context, &ConstructorResources::framework(), name, class)?;
        Ok(crate::native_view::object_owner::result(image.inherited_view().reference()?))
    })(), |object| output.write(object))
}

// API: C:android.widget.ImageView#<init>(android.content.Context,android.util.AttributeSet)
#[no_mangle]
pub unsafe extern "C" fn native_image_view_sdk_new_styled(context: *const ConstructorContext,
    attrs: *const XmlParserSdkView, class_name: *const u16, name_length: usize,
    methods: *const ClassOperations, output: *mut Object) -> *mut c_void {
    result((|| {
        let args = crate::native_view::constructor_context::arguments(&*context)?;
        let class = crate::native_view::constructor_class(methods, &*args.context)?;
        let name = if name_length == 0 {
            crate::native_view::declaration_name!("android.widget.ImageView")
        } else {
            std::slice::from_raw_parts(class_name, name_length)
        };
        let mut parser = crate::native_view::constructor_attributes(attrs)?;
        let source = parser.as_ref().map_or(0, |parser| parser.source_resource_id());
        let image = super::ImageView::new_styled_with_class(args.context, name,
            &ConstructorResources::framework(), parser.as_mut(), source, class)?;
        Ok(crate::native_view::object_owner::result(image.inherited_view().reference()?))
    })(), |object| output.write(object))
}

// API: M:android.widget.ImageView#getDrawable()
#[no_mangle]
pub unsafe extern "C" fn native_image_view_sdk_get_drawable(
    view: *const Reference, present: *mut bool, output: *mut native_drawable_client::class_abi::DrawableValue,
) -> *mut c_void {
    result((|| {
        let view = crate::native_view::acquire_view_reference(view)?;
        let object = view.allocation()?;
        Ok(image_view(object.as_ref())?.image_drawable())
    })(), |drawable| {
        present.write(drawable.is_some());
        if let Some(drawable) = drawable {
            output.write(native_drawable_client::class_abi::DrawableValue::from_owner(crate::native_graphics_drawable::sdk::reference(&drawable)));
        }
    })
}

// API: M:android.widget.ImageView#setImageDrawable(android.graphics.drawable.Drawable)
#[no_mangle]
pub unsafe extern "C" fn native_image_view_sdk_set_drawable(
    view: *const Reference, drawable: *const Reference,
) -> *mut c_void {
    result((|| {
        let view = crate::native_view::acquire_view_reference(view)?;
        let object = view.allocation()?;
        let drawable = drawable.as_ref().map(|drawable| crate::native_graphics_drawable::sdk::acquire(drawable)).transpose()?;
        image_view(object.as_ref())?.set_image_drawable_super(drawable)
    })(), |()| ())
}

// API: M:android.widget.ImageView#setImageLevel(int)
#[no_mangle]
pub unsafe extern "C" fn native_image_view_sdk_set_level(view: *const Reference, level: i32) -> *mut c_void {
    result((|| {
        let view = crate::native_view::acquire_view_reference(view)?;
        let object = view.allocation()?;
        image_view(object.as_ref())?.set_image_level_super(level)
    })(), |()| ())
}

// API: M:android.widget.ImageView#setImageTintList(android.content.res.ColorStateList)
#[no_mangle]
pub unsafe extern "C" fn native_image_view_sdk_set_tint_list(view: *const Reference,
    tint: *const c_void) -> *mut c_void {
    result((|| {
        let view = crate::native_view::acquire_view_reference(view)?;
        let object = view.allocation()?;
        let tint = ptr::NonNull::new(tint.cast_mut()).map(|tint| {
            native_color_state_list_client::ColorStateList::from_borrowed_handle(tint)
        });
        image_view(object.as_ref())?.set_image_tint_list_super(tint)
    })(), |()| ())
}

// API: M:android.widget.ImageView#setScaleType(android.widget.ImageView.ScaleType)
#[no_mangle]
pub unsafe extern "C" fn native_image_view_sdk_set_scale_type(view: *const Reference, scale_type: i32) -> *mut c_void {
    result((|| {
        let view = crate::native_view::acquire_view_reference(view)?;
        let object = view.allocation()?;
        let image = image_view(object.as_ref())?;
        if scale_type == -1 { return Err(native_throwable_sdk::null_pointer_failure()); }
        if !(0..=7).contains(&scale_type) { return Err(native_throwable_sdk::illegal_argument_message(None)); }
        image.set_image_scale_type_super(scale_type)
    })(), |()| ())
}

// API: M:android.view.View#onDraw(android.graphics.Canvas)
#[no_mangle]
pub unsafe extern "C" fn native_image_view_sdk_on_draw_super(view: *const Reference, canvas: *const Reference) -> *mut c_void {
    result((|| {
        let view = crate::native_view::acquire_view_reference(view)?;
        let object = view.allocation()?;
        let canvas = canvas.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let canvas = crate::native_render_node::canvas::DrawingCanvasLease::from_sdk_reference(canvas)?;
        image_view(object.as_ref())?.draw_image_super(&canvas.borrowed())
    })(), |()| ())
}
