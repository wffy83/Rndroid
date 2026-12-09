// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/EditText.java
// Copyright (C) 2006 The Android Open Source Project

//! Stateless EditText constructor client. No TextView/Editor/Editable owner is
//! linked into the APP; the result is the original Framework View allocation.
use native_handler_runtime::CallbackFailure;
use native_view_client::{ConstructorContext, ViewDeclaration, ViewResult};
use native_system_resources_client::XmlParserSdkView;
use std::{ffi::c_void, mem::MaybeUninit};
/// Stateless access to the original Framework EditText constructor.
pub struct EditText;
impl EditText {
    /// Runs the original XML EditText constructor for a typed declaration.
    pub fn new_subclass(context: &ConstructorContext, attributes: Option<&XmlParserSdkView>,
        style: Option<i32>, name: &[u16], declaration: ViewDeclaration) -> Result<ViewResult, CallbackFailure> {
        extern "C" {
            fn native_edit_text_sdk_new(context: *const ConstructorContext, attributes: *const XmlParserSdkView,
                style: i32, has_style: bool, name: *const u16, length: usize, declaration: *const ViewDeclaration,
                 output: *mut native_view_client::ViewObjectResult) -> *mut c_void;
        }
        let mut output = MaybeUninit::uninit();
        unsafe {
            let failure = native_edit_text_sdk_new(context, attributes.map_or(std::ptr::null(), std::ptr::from_ref),
                style.unwrap_or(0), style.is_some(), name.as_ptr(), name.len(), &declaration, output.as_mut_ptr());
            if !failure.is_null() { return Err(CallbackFailure::from_owned_handle(failure)); }
            Ok(ViewResult::from_owned(output.assume_init()))
        }
    }
}
