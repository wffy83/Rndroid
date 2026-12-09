// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/CompoundButton.java
//   Copyright (C) 2007 The Android Open Source Project

//! Public SDK operations on the original checkable widget.
use super::{new_button, r, with_compound_button, CheckedListener, CompoundButtonState, Result};
use crate::{
    native_autofill_manager::value,
    native_handler_runtime_owner::OwnerLocalValue,
    native_text_view::TextView,
    native_view::{
        acquire_view_reference, constructor_attributes, constructor_context,
        object_abi::{ConstructorContext, Object},
        object_owner::result as view_result,
        ConstructorResources, ViewObject,
    },
};
use native_application_abi::Reference;
use native_color_state_list_client::ColorStateList;
use native_drawable_client::class_abi::DrawableValue;
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::XmlParserSdkView;
use std::{
    ffi::c_void,
    ptr::{self, NonNull},
    sync::Arc,
};

#[path = "sdk_abi.rs"]
mod abi;

/// # Safety
/// Live Context and attributes. Output is writable and initialized on success.
// API: C:android.widget.CheckBox#<init>(android.content.Context), C:android.widget.CheckBox#<init>(android.content.Context,android.util.AttributeSet), C:android.widget.CheckBox#<init>(android.content.Context,android.util.AttributeSet,int), C:android.widget.CheckBox#<init>(android.content.Context,android.util.AttributeSet,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_check_box_sdk_new(
    context: &ConstructorContext,
    attributes: *const XmlParserSdkView,
    default_style: bool,
    style: u32,
    fallback: u32,
    output: *mut Object,
) -> *mut c_void {
    finish((|| {
        let context = unsafe { constructor_context::arguments(context)? };
        let mut parser = unsafe { constructor_attributes(attributes)? };
        let source = parser
            .as_ref()
            .map_or(0, |parser| parser.source_resource_id());
        let style = if default_style {
            r::CHECKBOXSTYLE
        } else {
            style
        };
        let (_, reference) = unsafe {
            new_button(
                context.context,
                &ConstructorResources::framework(),
                parser.as_mut(),
                source,
                [style, fallback],
                false,
            )?
        };
        unsafe { output.write(view_result(reference)) };
        Ok(())
    })())
}

/// # Safety
/// Complete original View on its owner through listener calls.
// API: M:android.widget.CompoundButton#toggle()
#[no_mangle]
pub unsafe extern "C" fn native_compound_button_sdk_toggle(view: &Reference) -> *mut c_void {
    finish(unsafe { apply(view, |owner, _| owner.toggle_if_checkable().map(|_| ())) })
}

/// # Safety
/// Original View and nullable AutofillValue kept through checked-change callbacks.
// API: M:android.view.View#autofill(android.view.autofill.AutofillValue)
#[no_mangle]
pub unsafe extern "C" fn native_compound_button_sdk_autofill(
    view: &Reference,
    input: *const Reference,
) -> *mut c_void {
    finish(unsafe {
        apply(view, |owner, button| {
            let input = input.as_ref().map(value::acquire).transpose()?;
            button.autofill(owner, input)
        })
    })
}

/// # Safety
/// The original View and writable result, initialized when present.
// API: M:android.view.View#getAutofillValue()
#[no_mangle]
pub unsafe extern "C" fn native_compound_button_sdk_autofill_value(
    view: &Reference,
    present: *mut bool,
    output: *mut Reference,
) -> *mut c_void {
    finish(unsafe {
        apply(view, |owner, button| {
            let value = button.autofill_value(owner)?;
            present.write(value.is_some());
            if let Some(value) = value {
                output.write(value::reference(value));
            }
            Ok(())
        })
    })
}

/// # Safety
/// Original View and writable result.
// API: M:android.view.View#getAutofillType()
#[no_mangle]
pub unsafe extern "C" fn native_compound_button_sdk_autofill_type(
    view: &Reference,
    output: *mut i32,
) -> *mut c_void {
    finish(unsafe {
        apply(view, |owner, _| {
            output.write(owner.get_autofill_type()?);
            Ok(())
        })
    })
}

/// # Safety
/// Complete original View and nullable Drawable loan through return.
// API: M:android.widget.CompoundButton#setButtonDrawable(android.graphics.drawable.Drawable)
#[no_mangle]
pub unsafe extern "C" fn native_compound_button_sdk_set_drawable(
    view: &Reference,
    drawable: *const Reference,
) -> *mut c_void {
    finish(unsafe {
        apply(view, |owner, button| {
            let drawable = drawable
                .as_ref()
                .map(|value| crate::native_graphics_drawable::sdk::acquire(value))
                .transpose()?;
            button.set_drawable(owner, drawable)
        })
    })
}

/// # Safety
/// Complete original View Context through resource and drawable callbacks.
// API: M:android.widget.CompoundButton#setButtonDrawable(int)
#[no_mangle]
pub unsafe extern "C" fn native_compound_button_sdk_set_drawable_resource(
    view: &Reference,
    resource: u32,
) -> *mut c_void {
    finish(unsafe {
        apply(view, |owner, button| {
            let drawable = if resource == 0 {
                None
            } else {
                owner.inherited_view().context_resource_drawable(resource)?
            };
            button.set_drawable(owner, drawable)
        })
    })
}

/// # Safety
/// Original CompoundButton and Icon leases on the button's owner Looper.
// API: M:android.widget.CompoundButton#setButtonIcon(android.graphics.drawable.Icon)
#[no_mangle]
pub unsafe extern "C" fn native_compound_button_sdk_set_icon(view: &Reference, icon: *const Reference) -> *mut c_void {
    finish(unsafe {
        apply(view, |owner, button| {
            let icon = icon.as_ref().map(crate::native_icon_owner::Icon::from_reference).transpose()?;
            button.set_icon(owner, icon.as_deref())
        })
    })
}

/// # Safety
/// Original View loan and writable nullable Drawable result slots.
// API: M:android.widget.CompoundButton#getButtonDrawable()
#[no_mangle]
pub unsafe extern "C" fn native_compound_button_sdk_drawable(
    view: &Reference,
    present: *mut bool,
    output: *mut DrawableValue,
) -> *mut c_void {
    finish(unsafe {
        apply(view, |_, button| {
            let drawable = button.drawable();
            present.write(drawable.is_some());
            if let Some(drawable) = drawable {
                output.write(DrawableValue::from_owner(
                    crate::native_graphics_drawable::sdk::reference(&drawable),
                ));
            }
            Ok(())
        })
    })
}

/// # Safety
/// Original View and nullable live ColorStateList borrowed through return.
// API: M:android.widget.CompoundButton#setButtonTintList(android.content.res.ColorStateList)
#[no_mangle]
pub unsafe extern "C" fn native_compound_button_sdk_set_tint(
    view: &Reference,
    tint: *mut c_void,
) -> *mut c_void {
    finish(unsafe {
        apply(view, |owner, button| {
            button.set_tint(
                owner,
                NonNull::new(tint).map(|handle| ColorStateList::from_borrowed_handle(handle)),
            )
        })
    })
}

/// # Safety
/// Complete View and an exclusive writable retained result slot.
// API: M:android.widget.CompoundButton#getButtonTintList()
#[no_mangle]
pub unsafe extern "C" fn native_compound_button_sdk_tint(
    view: &Reference,
    output: *mut *mut c_void,
) -> *mut c_void {
    finish(unsafe {
        apply(view, |_, button| {
            output.write(
                button
                    .tint()
                    .map_or(ptr::null_mut(), ColorStateList::into_native_handle),
            );
            Ok(())
        })
    })
}

/// # Safety
/// Complete original View and valid nullable BlendMode enum.
// API: M:android.widget.CompoundButton#setButtonTintBlendMode(android.graphics.BlendMode), M:android.widget.CompoundButton#setButtonTintMode(android.graphics.PorterDuff.Mode)
#[no_mangle]
pub unsafe extern "C" fn native_compound_button_sdk_set_blend_mode(
    view: &Reference,
    present: bool,
    mode: i32,
) -> *mut c_void {
    finish(unsafe {
        apply(view, |owner, button| {
            if present && !(0..=28).contains(&mode) {
                return Err(native_throwable_sdk::illegal_argument_message(None));
            }
            button.set_blend_mode(owner, present.then_some(mode))
        })
    })
}

/// # Safety
/// Complete original View and exclusive writable nullable result.
// API: M:android.widget.CompoundButton#getButtonTintBlendMode(), M:android.widget.CompoundButton#getButtonTintMode()
#[no_mangle]
pub unsafe extern "C" fn native_compound_button_sdk_blend_mode(
    view: &Reference,
    present: *mut bool,
    output: *mut i32,
) -> *mut c_void {
    finish(unsafe {
        apply(view, |_, button| {
            let mode = button.blend_mode();
            present.write(mode.is_some());
            output.write(mode.unwrap_or_default());
            Ok(())
        })
    })
}

/// # Safety
/// Original View and optional listener on their actual installing Looper.
// API: M:android.widget.CompoundButton#setOnCheckedChangeListener(android.widget.CompoundButton.OnCheckedChangeListener)
#[no_mangle]
pub unsafe extern "C" fn native_compound_button_sdk_set_listener(
    view: &Reference,
    listener: *const abi::Listener,
) -> *mut c_void {
    finish(unsafe {
        apply(view, |_, button| {
            let listener = if let Some(listener) = listener.as_ref() {
                if listener.instance.as_ptr().is_null() {
                    return Err(native_throwable_sdk::null_pointer_failure());
                }
                let local = OwnerLocalValue::bind(
                    abi::Listener {
                        instance: listener.instance.clone(),
                        invoke: listener.invoke,
                    },
                    None,
                )
                .map_err(|_| {
                    CallbackFailure::new(native_handler_runtime::LooperError::WrongThread)
                })?;
                Some(
                    Arc::new(move |source: &crate::native_view::ViewReference, checked| {
                        let view = view_result(source.clone());
                        local
                            .with(|listener| {
                                let error =
                                    (listener.invoke)(listener.instance.as_ptr(), &view, checked);
                                if error.is_null() {
                                    Ok(())
                                } else {
                                    Err(CallbackFailure::from_owned_handle(error))
                                }
                            })
                            .map_err(CallbackFailure::new)?
                    }) as Arc<CheckedListener>,
                )
            } else {
                None
            };
            button.set_listener(listener);
            Ok(())
        })
    })
}

unsafe fn apply(
    view: &Reference,
    call: impl FnOnce(&TextView, &CompoundButtonState) -> Result<()>,
) -> Result<()> {
    let view = unsafe { acquire_view_reference(view)? };
    with_compound_button(&view, call)
}

fn finish(result: Result<()>) -> *mut c_void {
    result
        .err()
        .map_or(ptr::null_mut(), CallbackFailure::into_owned_handle)
}
