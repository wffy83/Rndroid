// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Activity.java
// Copyright (C) 2006 The Android Open Source Project

//! Activity.startActivity uses the same launch preparation as its Window Context.

use super::{receiver, Reference};
use crate::native_activity::activity_launch::{start_attached_activity, StartActivityError};
use crate::native_bundle_object::BundleReference;
use std::{ffi::c_void, sync::PoisonError};

/// # Safety
/// All references are loaned by the original Activity, Intent and optional Bundle SDKs.
// API: M:android.content.Context#startActivity(android.content.Intent,android.os.Bundle)
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_start_activity(
    activity: *const Reference,
    intent: *const Reference,
    options: *const Reference,
) -> *mut c_void {
    let result = (|| {
        let activity = unsafe { receiver(activity)? };
        let intent =
            unsafe { intent.as_ref() }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let options = unsafe { options.as_ref() }
            .map(|options| {
                BundleReference::from_borrowed_reference(options)
                    .ok_or_else(|| native_throwable_sdk::class_cast_message(None))
            })
            .transpose()?;
        let context = activity
            .0
            .window_context
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        start_attached_activity(&activity, context.as_ref(), intent, options.as_ref())
            .map_err(StartActivityError::into_failure)
    })();
    result
        .err()
        .map_or(std::ptr::null_mut(), |failure| failure.into_owned_handle())
}
