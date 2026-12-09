// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/Toolbar.java
// Copyright (C) 2014 The Android Open Source Project

//! Framework SDK projections for android.widget.Toolbar.
#![deny(unsafe_op_in_unsafe_fn)]
use super::Toolbar;
use crate::{
    native_menu::{bind_action_menu_click, export_menu, MenuItemClick},
    native_view::{object_abi::Object, object_owner::check_ui_owner},
};
use native_application_abi::Reference;
use native_drawable_client::class_abi::DrawableValue;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, ptr};

type Result<T> = std::result::Result<T, CallbackFailure>;

unsafe fn with_toolbar<T>(
    input: *const Reference,
    operation: impl FnOnce(&Toolbar) -> Result<T>,
) -> Result<T> {
    let view = unsafe { crate::native_view::acquire_view_reference(input)? };
    check_ui_owner(view.view())?;
    let object = view.allocation()?;
    let toolbar = object.native_toolbar().ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
    operation(toolbar)
}

fn finish(result: Result<()>) -> *mut c_void {
    result.err().map_or(ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original Toolbar.getNavigationView() returning the actual navigation ImageButton.
/// # Safety
/// view is a live Toolbar SDK Reference on the serialized UI owner.
// API: M:android.widget.Toolbar#getNavigationView()
#[no_mangle]
pub unsafe extern "C" fn native_toolbar_sdk_get_navigation_view(
    view: *const Reference,
    present: *mut bool,
    output: *mut Object,
) -> *mut c_void {
    finish(unsafe { with_toolbar(view, |toolbar| {
        let nav = toolbar.navigation_view()?;
        present.write(nav.is_some());
        if let Some(nav) = nav {
            output.write(crate::native_view::object_owner::result(nav));
        }
        Ok(())
    }) })
}

/// # Safety
/// The original Toolbar stays live on its UI owner and output is writable.
// API: M:android.widget.Toolbar#getMenu()
#[no_mangle]
pub unsafe extern "C" fn native_toolbar_sdk_menu(
    view: *const Reference, output: *mut Reference,
) -> *mut c_void {
    finish(unsafe { with_toolbar(view, |toolbar| {
        output.write(export_menu(toolbar.menu()?)?);
        Ok(())
    }) })
}

/// # Safety
/// The original Toolbar and its Context remain live on the hierarchy owner.
// API: M:android.widget.Toolbar#inflateMenu(int)
#[no_mangle]
pub unsafe extern "C" fn native_toolbar_sdk_inflate_menu(
    view: *const Reference, resource: u32,
) -> *mut c_void {
    finish(unsafe { with_toolbar(view, |toolbar| toolbar.inflate_menu(resource)) })
}

/// # Safety
/// The Toolbar and callback descriptor remain live on the admitting Looper.
// API: M:android.widget.Toolbar#setOnMenuItemClickListener(android.widget.Toolbar.OnMenuItemClickListener)
#[no_mangle]
pub unsafe extern "C" fn native_toolbar_sdk_item_click(
    view: *const Reference, callback: Option<&MenuItemClick<'_>>,
) -> *mut c_void {
    finish(unsafe { with_toolbar(view, |toolbar| {
        toolbar.set_menu_item_click_listener(bind_action_menu_click(callback)?);
        Ok(())
    }) })
}

/// # Safety
/// The original Toolbar and writable result slots remain valid through return.
// API: M:android.widget.Toolbar#getOverflowIcon()
#[no_mangle]
pub unsafe extern "C" fn native_toolbar_sdk_overflow_icon(
    view: *const Reference, present: *mut bool, output: *mut DrawableValue,
) -> *mut c_void {
    finish(unsafe { with_toolbar(view, |toolbar| {
        let icon = toolbar.overflow_icon()?;
        present.write(icon.is_some());
        if let Some(icon) = icon.as_ref() {
            output.write(DrawableValue::from_owner(crate::native_graphics_drawable::sdk::reference(icon)));
        }
        Ok(())
    }) })
}

/// # Safety
/// The original Toolbar and nullable Drawable remain live on their UI owner.
// API: M:android.widget.Toolbar#setOverflowIcon(android.graphics.drawable.Drawable)
#[no_mangle]
pub unsafe extern "C" fn native_toolbar_sdk_set_overflow_icon(
    view: *const Reference, icon: *const Reference,
) -> *mut c_void {
    finish(unsafe { with_toolbar(view, |toolbar| {
        let icon = icon.as_ref().map(|icon| crate::native_graphics_drawable::sdk::acquire(icon)).transpose()?;
        toolbar.set_overflow_icon(icon)
    }) })
}

/// # Safety
/// The original Toolbar stays live on its UI owner and output is writable.
// API: M:android.widget.Toolbar#showOverflowMenu(), M:android.widget.Toolbar#hideOverflowMenu(), M:android.widget.Toolbar#isOverflowMenuShowing()
#[no_mangle]
pub unsafe extern "C" fn native_toolbar_sdk_overflow(
    view: *const Reference, operation: u32, output: *mut bool,
) -> *mut c_void {
    finish(unsafe { with_toolbar(view, |toolbar| {
        let value = match operation {
            0 => toolbar.show_overflow_menu()?,
            1 => toolbar.hide_overflow_menu()?,
            2 => toolbar.is_overflow_menu_showing(),
            _ => return Err(native_throwable_sdk::illegal_argument_message(None)),
        };
        output.write(value);
        Ok(())
    }) })
}

/// # Safety
/// The original Toolbar remains live on its UI owner through dismissal.
// API: M:android.widget.Toolbar#dismissPopupMenus()
#[no_mangle]
pub unsafe extern "C" fn native_toolbar_sdk_dismiss_popup_menus(view: *const Reference) -> *mut c_void {
    finish(unsafe { with_toolbar(view, |toolbar| toolbar.dismiss_popup_menus()) })
}

/// # Safety
/// The original Toolbar stays live on its UI owner and output is writable.
// API: M:android.widget.Toolbar#hasExpandedActionView(), M:android.widget.Toolbar#collapseActionView()
#[no_mangle]
pub unsafe extern "C" fn native_toolbar_sdk_expanded(
    view: *const Reference, collapse: bool, output: *mut bool,
) -> *mut c_void {
    finish(unsafe { with_toolbar(view, |toolbar| {
        let value = if collapse { toolbar.collapse_action_view()? } else { toolbar.has_expanded_action_view() };
        output.write(value);
        Ok(())
    }) })
}
