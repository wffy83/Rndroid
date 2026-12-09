// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/Toolbar.java
// Copyright (C) 2014 The Android Open Source Project

//! Public Toolbar operations on an admitted View loan.
#![deny(unsafe_op_in_unsafe_fn)]
use crate::{
    menu::{item_click, Menu, MenuItem, MenuItemClick},
    object_abi::Object,
    View, ViewResult,
};
use native_application_abi::Reference;
use native_drawable_client::{class_abi::DrawableValue, Drawable};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::MaybeUninit, ptr, rc::Rc};

type Result<T> = std::result::Result<T, CallbackFailure>;

/// Stateless methods over an actual android.widget.Toolbar View.
pub struct Toolbar;

impl Toolbar {
    /// Original Toolbar.getNavigationView() returning the actual navigation ImageButton.
    pub fn navigation_view(view: &View<'_>) -> Result<Option<ViewResult>> {
        let mut present = false;
        let mut output = MaybeUninit::uninit();
        unsafe {
            super::result(native_toolbar_sdk_get_navigation_view(
                view.as_reference(),
                &mut present,
                output.as_mut_ptr(),
            ))?;
            Ok(present.then(|| ViewResult::from_owned(output.assume_init())))
        }
    }

    /// Lazily gets the menu owned by this Toolbar and its ActionMenuView.
    pub fn menu(view: &View<'_>) -> Result<Menu> {
        let mut output = MaybeUninit::uninit();
        unsafe {
            super::result(native_toolbar_sdk_menu(view.as_reference(), output.as_mut_ptr()))?;
            Ok(Menu::from_owner(output.assume_init()))
        }
    }

    /// Appends an XML menu in this Toolbar's original Context.
    pub fn inflate_menu(view: &View<'_>, resource: u32) -> Result<()> {
        unsafe { super::result(native_toolbar_sdk_inflate_menu(view.as_reference(), resource)) }
    }

    /// Installs or clears the menu-item click listener on the Toolbar's owner.
    pub fn set_on_menu_item_click<F>(view: &View<'_>, callback: Option<Rc<F>>) -> Result<()>
    where
        F: Fn(&MenuItem) -> Result<bool> + 'static,
    {
        item_click(callback, |callback| unsafe {
            native_toolbar_sdk_item_click(view.as_reference(), callback)
        })
    }

    /// Gets the original optional overflow button Drawable.
    pub fn overflow_icon(view: &View<'_>) -> Result<Option<Drawable>> {
        let mut present = false;
        let mut output = MaybeUninit::uninit();
        unsafe {
            super::result(native_toolbar_sdk_overflow_icon(
                view.as_reference(),
                &mut present,
                output.as_mut_ptr(),
            ))?;
            Ok(present.then(|| Drawable::from_value(output.assume_init())))
        }
    }

    /// Sets or clears the original overflow button Drawable.
    pub fn set_overflow_icon(view: &View<'_>, icon: Option<&Drawable>) -> Result<()> {
        unsafe {
            super::result(native_toolbar_sdk_set_overflow_icon(
                view.as_reference(),
                icon.map_or(ptr::null(), |icon| icon.as_reference()),
            ))
        }
    }

    /// Posts opening the overflow menu when it has items.
    pub fn show_overflow_menu(view: &View<'_>) -> Result<bool> {
        Self::overflow(view, 0)
    }

    /// Cancels opening or closes the active overflow window.
    pub fn hide_overflow_menu(view: &View<'_>) -> Result<bool> {
        Self::overflow(view, 1)
    }

    /// Reports whether the overflow window is currently showing.
    pub fn is_overflow_menu_showing(view: &View<'_>) -> Result<bool> {
        Self::overflow(view, 2)
    }

    /// Dismisses the active overflow and submenu windows.
    pub fn dismiss_popup_menus(view: &View<'_>) -> Result<()> {
        unsafe { super::result(native_toolbar_sdk_dismiss_popup_menus(view.as_reference())) }
    }

    /// Reports whether this Toolbar has a currently expanded action item.
    pub fn has_expanded_action_view(view: &View<'_>) -> Result<bool> {
        Self::expanded(view, false)
    }

    /// Attempts to collapse the current action item through its original listener.
    pub fn collapse_action_view(view: &View<'_>) -> Result<()> {
        Self::expanded(view, true).map(|_| ())
    }

    fn overflow(view: &View<'_>, operation: u32) -> Result<bool> {
        let mut output = false;
        unsafe { super::result(native_toolbar_sdk_overflow(view.as_reference(), operation, &mut output))?; }
        Ok(output)
    }

    fn expanded(view: &View<'_>, collapse: bool) -> Result<bool> {
        let mut output = false;
        unsafe { super::result(native_toolbar_sdk_expanded(view.as_reference(), collapse, &mut output))?; }
        Ok(output)
    }
}

extern "C" {
    fn native_toolbar_sdk_get_navigation_view(input: *const Reference, present: *mut bool, output: *mut Object) -> *mut c_void;
    fn native_toolbar_sdk_menu(input: *const Reference, output: *mut Reference) -> *mut c_void;
    fn native_toolbar_sdk_inflate_menu(input: *const Reference, resource: u32) -> *mut c_void;
    fn native_toolbar_sdk_item_click(input: *const Reference, callback: Option<&MenuItemClick<'_>>) -> *mut c_void;
    fn native_toolbar_sdk_overflow_icon(input: *const Reference, present: *mut bool, output: *mut DrawableValue) -> *mut c_void;
    fn native_toolbar_sdk_set_overflow_icon(input: *const Reference, icon: *const Reference) -> *mut c_void;
    fn native_toolbar_sdk_overflow(input: *const Reference, operation: u32, output: *mut bool) -> *mut c_void;
    fn native_toolbar_sdk_dismiss_popup_menus(input: *const Reference) -> *mut c_void;
    fn native_toolbar_sdk_expanded(input: *const Reference, collapse: bool, output: *mut bool) -> *mut c_void;
}
