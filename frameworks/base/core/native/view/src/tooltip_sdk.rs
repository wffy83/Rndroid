// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Original View tooltip text's public SDK operations.
use super::{acquire_view_reference, object_owner::check_ui_owner};
use crate::native_spannable;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, ptr};

/// # Safety
/// The View and optional original CharSequence are live on the View's owner.
// API: M:android.view.View#setTooltipText(CharSequence)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_tooltip_text(
    view: &Reference,
    text: Option<&Reference>,
) -> *mut c_void {
    let result = (|| {
        let view = unsafe { acquire_view_reference(view)? };
        check_ui_owner(view.view())?;
        let text = text
            .map(|text| unsafe { native_spannable::sdk::acquire(text) })
            .transpose()?;
        unsafe {
            view.view()
                .set_tooltip_text(text.map(|text| text.resident()))
        }
    })();
    result
        .err()
        .map_or(ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// # Safety
/// The View and nullable output storage are valid through return on the View's owner.
// API: M:android.view.View#getTooltipText()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_tooltip_text(
    view: &Reference,
    present: *mut bool,
    output: *mut Reference,
) -> *mut c_void {
    let result = (|| {
        let view = unsafe { acquire_view_reference(view)? };
        check_ui_owner(view.view())?;
        let text = view.view().tooltip_text();
        unsafe {
            present.write(text.is_some());
            if let Some(text) = text {
                output.write(native_spannable::sdk::reference(text.rooted()));
            }
        }
        Ok::<(), CallbackFailure>(())
    })();
    result
        .err()
        .map_or(ptr::null_mut(), CallbackFailure::into_owned_handle)
}
