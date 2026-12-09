// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/FrameLayout.java
// Copyright (C) 2006 The Android Open Source Project

//! Original FrameLayout.LayoutParams margin-field projection for View Insets.
use native_application_abi::Reference;
use std::ffi::c_void;

/// # Safety
/// The original serialized parameter reference and writable output slots remain
/// live until return. Only read the four values when present is true.
// API: F:android.view.ViewGroup.MarginLayoutParams#leftMargin, F:android.view.ViewGroup.MarginLayoutParams#topMargin, F:android.view.ViewGroup.MarginLayoutParams#rightMargin, F:android.view.ViewGroup.MarginLayoutParams#bottomMargin
#[no_mangle]
pub unsafe extern "C" fn native_frame_layout_sdk_layout_params_inset_margins(
    params: *const Reference, present: *mut bool, output: *mut i32) -> *mut c_void {
    let result = (|| {
        let params = crate::native_view::layout_params_sdk::receiver(&*params)?;
        let is_frame = params.is_frame_layout();
        present.write(is_frame);
        if is_frame {
            let margins = params.margin_fields().expect("FrameLayout.LayoutParams has its MarginLayoutParams base");
            std::ptr::copy_nonoverlapping(margins.margins().as_ptr(), output, 4);
        }
        Ok::<_, native_handler_runtime::CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), native_handler_runtime::CallbackFailure::into_owned_handle)
}
