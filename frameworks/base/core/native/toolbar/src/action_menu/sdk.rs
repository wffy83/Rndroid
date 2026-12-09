// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/ActionMenuView.java
//   Copyright (C) 2010 The Android Open Source Project

//! Safe-API transport for the original ActionMenuView owner.
use super::{ActionMenuLayoutParams, ActionMenuView, Result};
use crate::{
    native_menu::{bind_action_menu_click, export_menu, MenuItemClick},
    native_view::{
        acquire_view_reference, constructor_attributes, constructor_context, layout_params_sdk,
        object_abi::{ConstructorContext, Object},
        object_owner::{check_ui_owner, result as view_result},
        ConstructorResources, ViewLayoutParamsReference, ViewObject,
    },
};
use native_application_abi::Reference;
use native_drawable_client::class_abi::DrawableValue;
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::XmlParserSdkView;
use std::{ffi::c_void, ptr};

fn finish(result: Result<()>) -> *mut c_void {
    result
        .err()
        .map_or(ptr::null_mut(), CallbackFailure::into_owned_handle)
}

unsafe fn parameter_source(source: &Reference) -> Result<ViewLayoutParamsReference> {
    if let Some(window) = crate::native_window_manager_layout_params::WindowAttributesReference::from_borrowed_reference(source) {
        Ok(ViewLayoutParamsReference::Window(window))
    } else {
        layout_params_sdk::receiver(source).map(ViewLayoutParamsReference::Group)
    }
}

/// # Safety
/// The output slot receives one original owned LayoutParams.
// API: C:android.widget.ActionMenuView.LayoutParams#<init>(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_action_menu_layout_params_new(
    width: i32, height: i32, output: *mut Reference,
) -> *mut c_void {
    finish(layout_params_sdk::reference(ActionMenuLayoutParams::sized(width, height))
        .map(|params| unsafe { output.write(params) }))
}

/// # Safety
/// The Context and optional XML attributes stay live through inflation.
// API: C:android.widget.ActionMenuView.LayoutParams#<init>(android.content.Context,android.util.AttributeSet)
#[no_mangle]
pub unsafe extern "C" fn native_action_menu_layout_params_xml(
    context: &ConstructorContext, attributes: Option<&XmlParserSdkView>, output: *mut Reference,
) -> *mut c_void {
    finish((|| {
        let context = unsafe { constructor_context::arguments(context)? }.context;
        let mut parser = unsafe { constructor_attributes(attributes.map_or(ptr::null(), ptr::from_ref))? };
        let params = unsafe { ActionMenuLayoutParams::from_attributes(context.as_ref(), parser.as_mut())? };
        unsafe { output.write(layout_params_sdk::reference(params)?) };
        Ok(())
    })())
}

/// # Safety
/// The original source and destination remain valid through return.
// API: C:android.widget.ActionMenuView.LayoutParams#<init>(android.view.ViewGroup.LayoutParams), C:android.widget.ActionMenuView.LayoutParams#<init>(android.widget.ActionMenuView.LayoutParams)
#[no_mangle]
pub unsafe extern "C" fn native_action_menu_layout_params_copy(
    source: &Reference, typed: bool, output: *mut Reference,
) -> *mut c_void {
    finish((|| {
        let params = unsafe { parameter_source(source)? };
        let copy = ActionMenuLayoutParams::copy(&params, typed)?;
        unsafe { output.write(layout_params_sdk::reference(copy)?) };
        Ok(())
    })())
}

/// # Safety
/// The original View and parser remain live on the same hierarchy owner.
// API: M:android.widget.ActionMenuView#generateLayoutParams(android.util.AttributeSet)
#[no_mangle]
pub unsafe extern "C" fn native_action_menu_view_sdk_generate_layout_xml(
    view: &Reference, attributes: Option<&XmlParserSdkView>, output: *mut Reference,
) -> *mut c_void {
    finish(unsafe { with_view(view, |view| {
        let mut parser = constructor_attributes(attributes.map_or(ptr::null(), ptr::from_ref))?;
        let params = view.layout_params_from_attributes(parser.as_mut())?;
        output.write(layout_params_sdk::reference(params)?);
        Ok(())
    }) })
}

/// # Safety
/// The original View and optional source are retained on the same owner.
// API: M:android.widget.ActionMenuView#generateDefaultLayoutParams(), M:android.widget.ActionMenuView#generateLayoutParams(android.view.ViewGroup.LayoutParams)
#[no_mangle]
pub unsafe extern "C" fn native_action_menu_view_sdk_generate_layout(
    view: &Reference, source: Option<&Reference>, output: *mut Reference,
) -> *mut c_void {
    finish(unsafe { with_view(view, |_| {
        let source = source.map(|source| parameter_source(source)).transpose()?;
        let params = ActionMenuView::layout_params_from_existing(source.as_ref())?;
        output.write(layout_params_sdk::reference(params)?);
        Ok(())
    }) })
}

/// # Safety
/// The View and applicable Configuration remain live on the original Looper.
// API: M:android.widget.ActionMenuView#onConfigurationChanged(android.content.res.Configuration), M:android.widget.ActionMenuView#onDetachedFromWindow()
#[no_mangle]
pub unsafe extern "C" fn native_action_menu_view_sdk_lifecycle(
    view: &Reference, configuration: Option<&Reference>, detached: bool,
) -> *mut c_void {
    finish(unsafe { with_view(view, |view| {
        if detached {
            return view.on_detached_from_window();
        }
        let configuration = configuration.map(crate::native_configuration::ConfigurationReference::from_borrowed_reference)
            .transpose()?;
        view.on_configuration_changed(configuration.as_ref())
    }) })
}

unsafe fn with_view<T>(
    input: *const Reference,
    operation: impl FnOnce(&ActionMenuView) -> Result<T>,
) -> Result<T> {
    let view = unsafe { acquire_view_reference(input)? };
    check_ui_owner(view.view())?;
    let holder = view.allocation()?;
    let action = holder
        .action_menu_view()
        .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
    operation(action)
}

/// # Safety
/// The original constructor arguments remain live and output is writable.
// API: C:android.widget.ActionMenuView#<init>(android.content.Context), C:android.widget.ActionMenuView#<init>(android.content.Context,android.util.AttributeSet)
#[no_mangle]
pub unsafe extern "C" fn native_action_menu_view_sdk_new(
    context: &ConstructorContext,
    attrs: *const XmlParserSdkView,
    output: *mut Object,
) -> *mut c_void {
    finish((|| {
        let context = unsafe { constructor_context::arguments(context)? }.context;
        let mut parser = unsafe { constructor_attributes(attrs)? };
        let layout = parser
            .as_ref()
            .map_or(0, |parser| parser.source_resource_id());
        let view = unsafe {
            ActionMenuView::new(
                context,
                &ConstructorResources::framework(),
                parser.as_mut(),
                layout,
            )?
        };
        unsafe { output.write(view_result(view.inherited_view().reference()?)) };
        Ok(())
    })())
}

/// # Safety
/// The retained original View is on its owner and output is writable.
// API: M:android.widget.ActionMenuView#getMenu()
#[no_mangle]
pub unsafe extern "C" fn native_action_menu_view_sdk_menu(
    view: *const Reference,
    output: *mut Reference,
) -> *mut c_void {
    finish(unsafe {
        with_view(view, |view| {
            output.write(export_menu(view.menu()?)?);
            Ok(())
        })
    })
}

/// # Safety
/// The retained original View is on its owner and writable output remains live.
// API: M:android.widget.ActionMenuView#getPopupTheme()
#[no_mangle]
pub unsafe extern "C" fn native_action_menu_view_sdk_popup_theme(
    view: *const Reference,
    output: *mut u32,
) -> *mut c_void {
    finish(unsafe {
        with_view(view, |view| {
            output.write(view.popup_theme());
            Ok(())
        })
    })
}

/// # Safety
/// The retained original View is on its owner through the themed Context change.
// API: M:android.widget.ActionMenuView#setPopupTheme(int)
#[no_mangle]
pub unsafe extern "C" fn native_action_menu_view_sdk_set_popup_theme(
    view: *const Reference,
    theme: u32,
) -> *mut c_void {
    finish(unsafe { with_view(view, |view| view.set_popup_theme(theme)) })
}

/// # Safety
/// The original View and optional Drawable stay live on the hierarchy owner.
// API: M:android.widget.ActionMenuView#setOverflowIcon(android.graphics.drawable.Drawable)
#[no_mangle]
pub unsafe extern "C" fn native_action_menu_view_sdk_set_overflow_icon(
    view: *const Reference,
    icon: *const Reference,
) -> *mut c_void {
    finish(unsafe {
        with_view(view, |view| {
            let icon = icon
                .as_ref()
                .map(|icon| crate::native_graphics_drawable::sdk::acquire(icon))
                .transpose()?;
            view.set_overflow_icon(icon)
        })
    })
}

/// # Safety
/// The View and writable nullable result slots remain valid.
// API: M:android.widget.ActionMenuView#getOverflowIcon()
#[no_mangle]
pub unsafe extern "C" fn native_action_menu_view_sdk_overflow_icon(
    view: *const Reference,
    present: *mut bool,
    output: *mut DrawableValue,
) -> *mut c_void {
    finish(unsafe {
        with_view(view, |view| {
            let icon = view.overflow_icon()?;
            present.write(icon.is_some());
            if let Some(icon) = icon {
                output.write(DrawableValue::from_owner(
                    crate::native_graphics_drawable::sdk::reference(&icon),
                ));
            }
            Ok(())
        })
    })
}

/// # Safety
/// Live View on the original owner through window and callback work.
// API: M:android.widget.ActionMenuView#showOverflowMenu(), M:android.widget.ActionMenuView#hideOverflowMenu(), M:android.widget.ActionMenuView#isOverflowMenuShowing()
#[no_mangle]
pub unsafe extern "C" fn native_action_menu_view_sdk_overflow(
    view: *const Reference,
    operation: u32,
    output: *mut bool,
) -> *mut c_void {
    finish(unsafe {
        with_view(view, |view| {
            let value = match operation {
                0 => view.show_overflow_menu()?,
                1 => view.hide_overflow_menu()?,
                2 => view.is_overflow_menu_showing(),
                _ => return Err(native_throwable_sdk::illegal_argument_message(None)),
            };
            output.write(value);
            Ok(())
        })
    })
}

/// # Safety
/// Live View on the original owner through both popup dismissals.
// API: M:android.widget.ActionMenuView#dismissPopupMenus()
#[no_mangle]
pub unsafe extern "C" fn native_action_menu_view_sdk_dismiss(
    view: *const Reference,
) -> *mut c_void {
    finish(unsafe { with_view(view, |view| view.dismiss_popup_menus()) })
}

/// # Safety
/// The View and optional callback descriptor remain valid on the original Looper.
// API: M:android.widget.ActionMenuView#setOnMenuItemClickListener(android.widget.ActionMenuView.OnMenuItemClickListener)
#[no_mangle]
pub unsafe extern "C" fn native_action_menu_view_sdk_click(
    view: *const Reference,
    callback: Option<&MenuItemClick<'_>>,
) -> *mut c_void {
    finish(unsafe {
        with_view(view, |view| {
            view.set_item_click_listener(bind_action_menu_click(callback)?);
            Ok(())
        })
    })
}
