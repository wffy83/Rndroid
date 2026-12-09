// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/CheckedTextView.java
//   Copyright (C) 2007 The Android Open Source Project

//! Public CheckedTextView API on the actual scoped TextView owner.
use super::{r, CheckedTextView, Result, TextView};
use crate::native_view::{
    acquire_view_reference, constructor_attributes, constructor_context,
    object_abi::{ConstructorContext, Object}, object_owner::{check_ui_owner, result as view_result},
    ConstructorResources,
};
use native_application_abi::Reference;
use native_color_state_list_client::ColorStateList;
use native_drawable_client::class_abi::DrawableValue;
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::XmlParserSdkView;
use std::{ffi::c_void, ptr::{self, NonNull}};

/// # Safety
/// The Context and optional attributes are live on their original caller.
// API: C:android.widget.CheckedTextView#<init>(android.content.Context), C:android.widget.CheckedTextView#<init>(android.content.Context,android.util.AttributeSet), C:android.widget.CheckedTextView#<init>(android.content.Context,android.util.AttributeSet,int), C:android.widget.CheckedTextView#<init>(android.content.Context,android.util.AttributeSet,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_checked_text_view_sdk_new(
    context: &ConstructorContext, attributes: *const XmlParserSdkView, default_style: bool,
    attr: u32, res: u32, output: *mut Object,
) -> *mut c_void {
    finish((|| {
        let context = unsafe { constructor_context::arguments(context)? };
        let mut parser = unsafe { constructor_attributes(attributes)? };
        let source = parser.as_ref().map_or(0, |parser| parser.source_resource_id());
        let attr = if default_style { r::CHECKEDTEXTVIEWSTYLE } else { attr };
        let (_, view) = unsafe {
            CheckedTextView::new(context.context, &ConstructorResources::framework(), parser.as_mut(), source, [attr, res])?
        };
        unsafe { output.write(view_result(view)) };
        Ok(())
    })())
}

/// # Safety
/// The list row and its writable result remain on the original Looper.
// API: M:android.widget.CheckedTextView#isChecked()
#[no_mangle]
pub unsafe extern "C" fn native_checked_text_view_sdk_checked(view: &Reference, output: *mut bool) -> *mut c_void {
    finish(unsafe { with_widget(view, |owner, _| {
        output.write(owner.checked_state()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?);
        Ok(())
    }) })
}

/// # Safety
/// The same row is live on its Looper through state notification.
// API: M:android.widget.CheckedTextView#setChecked(boolean), M:android.widget.CheckedTextView#toggle()
#[no_mangle]
pub unsafe extern "C" fn native_checked_text_view_sdk_set_checked(view: &Reference, toggle: bool, checked: bool) -> *mut c_void {
    finish(unsafe { with_widget(view, |owner, _| {
        if toggle { owner.toggle_if_checkable().map(|_| ()) }
        else { owner.set_checked_if_checkable(checked).map(|_| ()) }
    }) })
}

/// # Safety
/// The receiver and optional checkmark stay live through drawable callbacks.
// API: M:android.widget.CheckedTextView#setCheckMarkDrawable(android.graphics.drawable.Drawable)
#[no_mangle]
pub unsafe extern "C" fn native_checked_text_view_sdk_set_mark(view: &Reference, mark: *const Reference) -> *mut c_void {
    finish(unsafe { with_widget(view, |owner, fields| {
        let mark = mark.as_ref().map(|mark| crate::native_graphics_drawable::sdk::acquire(mark)).transpose()?;
        fields.set_mark(owner, mark, 0)
    }) })
}

/// # Safety
/// Keep the original row and its Context alive during drawable resolution.
// API: M:android.widget.CheckedTextView#setCheckMarkDrawable(int)
#[no_mangle]
pub unsafe extern "C" fn native_checked_text_view_sdk_set_mark_resource(view: &Reference, resource: u32) -> *mut c_void {
    finish(unsafe { with_widget(view, |owner, fields| fields.set_mark_resource(owner, resource)) })
}

/// # Safety
/// The same row is live on its Looper. Output is writable when present.
// API: M:android.widget.CheckedTextView#getCheckMarkDrawable()
#[no_mangle]
pub unsafe extern "C" fn native_checked_text_view_sdk_mark(view: &Reference, present: *mut bool, output: *mut DrawableValue) -> *mut c_void {
    finish(unsafe { with_widget(view, |_, fields| {
        let mark = fields.mark();
        present.write(mark.is_some());
        if let Some(mark) = mark {
            output.write(DrawableValue::from_owner(crate::native_graphics_drawable::sdk::reference(&mark)));
        }
        Ok(())
    }) })
}

/// # Safety
/// Keep the receiver and optional borrowed ColorStateList live through return.
// API: M:android.widget.CheckedTextView#setCheckMarkTintList(android.content.res.ColorStateList)
#[no_mangle]
pub unsafe extern "C" fn native_checked_text_view_sdk_set_tint(view: &Reference, tint: *mut c_void) -> *mut c_void {
    finish(unsafe { with_widget(view, |owner, widget| {
        let tint = NonNull::new(tint).map(|tint| ColorStateList::from_borrowed_handle(tint));
        let retired = widget.fields().tint.replace(tint);
        drop(retired);
        widget.apply_tint(owner)
    }) })
}

/// # Safety
/// The original row remains live and output is an exclusive result slot.
// API: M:android.widget.CheckedTextView#getCheckMarkTintList()
#[no_mangle]
pub unsafe extern "C" fn native_checked_text_view_sdk_tint(view: &Reference, output: *mut *mut c_void) -> *mut c_void {
    finish(unsafe { with_widget(view, |_, widget| {
        let tint = widget.fields().tint.clone().flatten();
        output.write(tint.map_or(ptr::null_mut(), ColorStateList::into_native_handle));
        Ok(())
    }) })
}

/// # Safety
/// The row stays live through the tint update on its Looper.
// API: M:android.widget.CheckedTextView#setCheckMarkTintBlendMode(android.graphics.BlendMode), M:android.widget.CheckedTextView#setCheckMarkTintMode(android.graphics.PorterDuff.Mode)
#[no_mangle]
pub unsafe extern "C" fn native_checked_text_view_sdk_set_blend(view: &Reference, present: bool, blend: i32) -> *mut c_void {
    finish(unsafe { with_widget(view, |owner, widget| {
        if present && !(0..=28).contains(&blend) {
            return Err(native_throwable_sdk::illegal_argument_message(None));
        }
        widget.fields().blend = Some(present.then_some(blend));
        widget.apply_tint(owner)
    }) })
}

/// # Safety
/// Keep the row live on its Looper and both result pointers exclusive.
// API: M:android.widget.CheckedTextView#getCheckMarkTintBlendMode(), M:android.widget.CheckedTextView#getCheckMarkTintMode()
#[no_mangle]
pub unsafe extern "C" fn native_checked_text_view_sdk_blend(view: &Reference, present: *mut bool, output: *mut i32) -> *mut c_void {
    finish(unsafe { with_widget(view, |_, widget| {
        let blend = widget.fields().blend.flatten();
        present.write(blend.is_some());
        output.write(blend.unwrap_or_default());
        Ok(())
    }) })
}

unsafe fn with_widget(view: &Reference, call: impl FnOnce(&TextView, &CheckedTextView) -> Result<()>) -> Result<()> {
    let view = unsafe { acquire_view_reference(view)? };
    check_ui_owner(view.view())?;
    let object = view.allocation()?;
    let owner = object.text_view_superclass()
        .map(|text| text.text_view_owner())
        .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
    let widget = owner.parent_methods().checked_text_view()
        .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
    call(owner, widget)
}

fn finish(result: Result<()>) -> *mut c_void {
    result.err().map_or(ptr::null_mut(), CallbackFailure::into_owned_handle)
}
