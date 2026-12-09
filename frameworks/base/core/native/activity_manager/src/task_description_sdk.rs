// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityManager.java
// Copyright (C) 2007 The Android Open Source Project

//! TaskDescription reference shared by the original APP constructor and Activity receiver.
use super::TaskDescription;
use native_application_abi::Reference;
use crate::native_bitmap::Bitmap;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::Arc};

// API: C:android.app.ActivityManager.TaskDescription#<init>(String,android.graphics.Bitmap,int)
unsafe extern "C" fn retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<TaskDescription>()); }
// API: C:android.app.ActivityManager.TaskDescription#<init>(String,android.graphics.Bitmap,int)
unsafe extern "C" fn release(data: *const c_void) { drop(Arc::from_raw(data.cast::<TaskDescription>())); }

impl TaskDescription {
    /// Resolve a live capability issued by the original TaskDescription constructor.
    /// # Safety
    /// The reference must remain valid through retain; output owns the same mutable description.
    pub unsafe fn from_borrowed_reference(reference: &Reference) -> Result<Arc<Self>, CallbackFailure> {
        if !reference.has_class(REFERENCE_CLASS.identity()) {
            return Err(native_throwable_sdk::class_cast_message(None));
        }
        Arc::increment_strong_count(reference.as_ptr().cast::<TaskDescription>());
        Ok(Arc::from_raw(reference.as_ptr().cast()))
    }
}

/// Original legacy Bitmap constructor, retaining one canonical TaskDescription.
/// # Safety
/// Label and Bitmap are nullable valid call-time borrows. Output can receive one owned reference.
// API: C:android.app.ActivityManager.TaskDescription#<init>(String,android.graphics.Bitmap,int)
#[no_mangle]
pub unsafe extern "C" fn native_task_description_sdk_new_bitmap(label: *const u16, length: usize,
    bitmap: *const Reference, color: i32, output: *mut Reference) -> *mut c_void {
    let result = (|| {
        let label = (!label.is_null()).then(|| std::slice::from_raw_parts(label, length).to_vec());
        let bitmap = bitmap.as_ref().map(|bitmap| Bitmap::from_borrowed_reference(bitmap)).transpose()?;
        let description = TaskDescription::new_with_bitmap(label, bitmap, color)?;
        output.write(unsafe { Reference::from_class_parts(Arc::into_raw(description).cast(), retain, release, REFERENCE_CLASS.identity()) });
        Ok::<(), CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
