// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/Button.java
// Copyright (C) 2006 The Android Open Source Project

//! Stateless original Button constructor; APP contains no TextView/Editor state.
use native_handler_runtime::CallbackFailure;
use native_view_client::{ConstructorContext, ViewDeclaration, ViewResult};
use native_system_resources_client::XmlParserSdkView;
use std::{ffi::c_void,mem::MaybeUninit};
#[path = "checked_text_view/client.rs"]
mod checked_text_view;
pub use checked_text_view::CheckedTextView;
/// Stateless access to the original Framework Button constructor.
pub struct Button;
impl Button{
    /// The original XML Button constructor for a paired typed declaration.
    pub fn new_subclass(context: &ConstructorContext, attributes: Option<&XmlParserSdkView>,
        name: &[u16], declaration: ViewDeclaration) -> Result<ViewResult, CallbackFailure> {
        extern "C" {
            fn native_button_sdk_new(context: *const ConstructorContext, attributes: *const XmlParserSdkView,
                name: *const u16, length: usize, declaration: *const ViewDeclaration,
                output: *mut native_view_client::ViewObjectResult) -> *mut c_void;
        }
        let mut output = MaybeUninit::uninit();
        unsafe {
            let failure = native_button_sdk_new(context, attributes.map_or(std::ptr::null(), std::ptr::from_ref),
                name.as_ptr(), name.len(), &declaration, output.as_mut_ptr());
            if !failure.is_null() { return Err(CallbackFailure::from_owned_handle(failure)); }
            Ok(ViewResult::from_owned(output.assume_init()))
        }
    }
}

/// Stateless access to CompoundButton/Switch APIs on a Framework View.
pub struct CompoundButton;
impl CompoundButton {
    /// Original CompoundButton.setChecked(boolean).
    pub fn set_checked(view: &native_view_client::View, checked: bool) -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_compound_button_sdk_set_checked(
                view: *const native_application_abi::Reference,
                checked: bool,
            ) -> *mut c_void;
        }
        unsafe {
            let failure = native_compound_button_sdk_set_checked(view.as_reference(), checked);
            if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
        }
    }

    /// Original CompoundButton.isChecked().
    pub fn is_checked(view: &native_view_client::View) -> Result<bool, CallbackFailure> {
        extern "C" {
            fn native_compound_button_sdk_is_checked(
                view: *const native_application_abi::Reference,
                output: *mut bool,
            ) -> *mut c_void;
        }
        unsafe {
            let mut checked = false;
            let failure = native_compound_button_sdk_is_checked(view.as_reference(), &mut checked);
            if failure.is_null() { Ok(checked) } else { Err(CallbackFailure::from_owned_handle(failure)) }
        }
    }
}

#[path = "compound_button/client.rs"]
mod compound_button;
pub use compound_button::{CheckBox, CheckedChangeAction};
