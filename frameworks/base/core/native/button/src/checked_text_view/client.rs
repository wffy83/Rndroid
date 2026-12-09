// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Safe SDK access to the original CheckedTextView subclass.
#![deny(unsafe_op_in_unsafe_fn)]

use native_application_abi::Reference;
use native_color_state_list_client::ColorStateList;
use native_drawable_client::{class_abi::DrawableValue, Drawable};
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::XmlParserSdkView;
use native_view_client::{ConstructorContext, View, ViewObjectResult, ViewResult};
use std::{ffi::c_void, mem::MaybeUninit, ptr::{self, NonNull}};

/// An owned original CheckedTextView on its View's Looper.
pub struct CheckedTextView(ViewResult);

impl CheckedTextView {
    /// Constructs a row using the default checked-text theme style.
    pub fn new(context: &ConstructorContext, attributes: Option<&XmlParserSdkView>) -> Result<Self, CallbackFailure> {
        Self::with_style(context, attributes, None, 0)
    }

    /// Constructs a row using the supplied style attribute and fallback resource.
    pub fn with_style(context: &ConstructorContext, attributes: Option<&XmlParserSdkView>,
        style: Option<u32>, fallback: u32) -> Result<Self, CallbackFailure> {
        let raw = receive(|output| unsafe {
            native_checked_text_view_sdk_new(context, attributes.map_or(ptr::null(), ptr::from_ref),
                style.is_none(), style.unwrap_or_default(), fallback, output)
        })?;
        Ok(Self(ViewResult::from_owned(raw)))
    }

    /// Borrows the original View operations, including the same TextView.
    pub fn view(&self) -> &View<'static> { self.0.view() }

    /// Transfers the original View result to a parent hierarchy.
    pub fn into_view_result(self) -> ViewResult { self.0 }

    /// Reads the current check state of the row.
    pub fn is_checked(view: &View<'_>) -> Result<bool, CallbackFailure> {
        receive(|output| unsafe { native_checked_text_view_sdk_checked(view.as_reference(), output) })
    }

    /// Sets the current check state of the row.
    pub fn set_checked(view: &View<'_>, checked: bool) -> Result<(), CallbackFailure> {
        check(unsafe { native_checked_text_view_sdk_set_checked(view.as_reference(), false, checked) })
    }

    /// Inverts the current check state.
    pub fn toggle(view: &View<'_>) -> Result<(), CallbackFailure> {
        check(unsafe { native_checked_text_view_sdk_set_checked(view.as_reference(), true, false) })
    }

    /// Sets or clears the row's checkmark drawable.
    pub fn set_check_mark_drawable(view: &View<'_>, mark: Option<&Drawable>) -> Result<(), CallbackFailure> {
        check(unsafe {
            native_checked_text_view_sdk_set_mark(view.as_reference(), mark.map_or(ptr::null(), |mark| mark.as_reference()))
        })
    }

    /// Resolves the checkmark resource against the row's Context. Zero clears it.
    pub fn set_check_mark_resource(view: &View<'_>, resource: u32) -> Result<(), CallbackFailure> {
        check(unsafe { native_checked_text_view_sdk_set_mark_resource(view.as_reference(), resource) })
    }

    /// Returns the row's retained checkmark drawable.
    pub fn check_mark_drawable(view: &View<'_>) -> Result<Option<Drawable>, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let present = receive(|present| unsafe { native_checked_text_view_sdk_mark(view.as_reference(), present, output.as_mut_ptr()) })?;
        Ok(present.then(|| Drawable::from_value(unsafe { output.assume_init() })))
    }

    /// Sets or clears the checkmark's color state list.
    pub fn set_check_mark_tint_list(view: &View<'_>, tint: Option<&ColorStateList>) -> Result<(), CallbackFailure> {
        let tint = tint.map_or(ptr::null(), ColorStateList::as_native_handle).cast_mut();
        check(unsafe { native_checked_text_view_sdk_set_tint(view.as_reference(), tint) })
    }

    /// Returns the original nullable checkmark tint list.
    pub fn check_mark_tint_list(view: &View<'_>) -> Result<Option<ColorStateList>, CallbackFailure> {
        let handle = receive(|output| unsafe { native_checked_text_view_sdk_tint(view.as_reference(), output) })?;
        Ok(NonNull::new(handle).map(|value| unsafe { ColorStateList::from_native_handle(value) }))
    }

    /// Sets the checkmark's nullable BlendMode numeric value.
    pub fn set_check_mark_tint_blend_mode(view: &View<'_>, mode: Option<i32>) -> Result<(), CallbackFailure> {
        check(unsafe { native_checked_text_view_sdk_set_blend(view.as_reference(), mode.is_some(), mode.unwrap_or_default()) })
    }

    /// Returns the checkmark's nullable BlendMode numeric value.
    pub fn check_mark_tint_blend_mode(view: &View<'_>) -> Result<Option<i32>, CallbackFailure> {
        let mut output = 0;
        let present = receive(|present| unsafe { native_checked_text_view_sdk_blend(view.as_reference(), present, &mut output) })?;
        Ok(present.then_some(output))
    }

    /// Sets the checkmark tint using a nullable PorterDuff.Mode numeric value.
    pub fn set_check_mark_tint_mode(view: &View<'_>, mode: Option<i32>) -> Result<(), CallbackFailure> {
        Self::set_check_mark_tint_blend_mode(view, mode.filter(|value| (0..=17).contains(value)))
    }

    /// Returns the equivalent PorterDuff.Mode when the current BlendMode has one.
    pub fn check_mark_tint_mode(view: &View<'_>) -> Result<Option<i32>, CallbackFailure> {
        Ok(Self::check_mark_tint_blend_mode(view)?.filter(|value| (0..=17).contains(value)))
    }
}

fn receive<T>(call: impl FnOnce(*mut T) -> *mut c_void) -> Result<T, CallbackFailure> {
    let mut output = MaybeUninit::uninit();
    check(call(output.as_mut_ptr()))?;
    Ok(unsafe { output.assume_init() })
}

fn check(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() {
        Ok(())
    } else {
        Err(unsafe { CallbackFailure::from_owned_handle(failure) })
    }
}

extern "C" {
    fn native_checked_text_view_sdk_new(context: &ConstructorContext, attributes: *const XmlParserSdkView,
        default_style: bool, attr: u32, res: u32, output: *mut ViewObjectResult) -> *mut c_void;
    fn native_checked_text_view_sdk_checked(view: &Reference, output: *mut bool) -> *mut c_void;
    fn native_checked_text_view_sdk_set_checked(view: &Reference, toggle: bool, checked: bool) -> *mut c_void;
    fn native_checked_text_view_sdk_set_mark(view: &Reference, mark: *const Reference) -> *mut c_void;
    fn native_checked_text_view_sdk_set_mark_resource(view: &Reference, resource: u32) -> *mut c_void;
    fn native_checked_text_view_sdk_mark(view: &Reference, present: *mut bool, output: *mut DrawableValue) -> *mut c_void;
    fn native_checked_text_view_sdk_set_tint(view: &Reference, tint: *mut c_void) -> *mut c_void;
    fn native_checked_text_view_sdk_tint(view: &Reference, output: *mut *mut c_void) -> *mut c_void;
    fn native_checked_text_view_sdk_set_blend(view: &Reference, present: bool, blend: i32) -> *mut c_void;
    fn native_checked_text_view_sdk_blend(view: &Reference, present: *mut bool, output: *mut i32) -> *mut c_void;
}
