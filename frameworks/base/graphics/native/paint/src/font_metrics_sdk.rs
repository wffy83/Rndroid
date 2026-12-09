// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/Paint.java
// Copyright (C) 2006 The Android Open Source Project

//! Original Paint.getFontMetricsInt() and the SAME FontMetricsInt fields.
use crate::native_graphics_paint::{FontMetricsInt, FontMetricsIntReference};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::{Arc, Mutex}};
// API: M:android.graphics.Paint#getFontMetricsInt()
unsafe extern "C" fn retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<FontMetricsIntReference>()); }
// API: M:android.graphics.Paint#getFontMetricsInt()
unsafe extern "C" fn release(data: *const c_void) { drop(Arc::from_raw(data.cast::<FontMetricsIntReference>())); }
/// Borrowing this API projection preserves the same original metric fields,
/// including inherited BoringLayout metrics; it does not allocate other fields.
pub fn reference(value: FontMetricsIntReference) -> Reference {
    unsafe { Reference::from_class_parts(Arc::into_raw(Arc::new(value)).cast(), retain, release, REFERENCE_CLASS.identity()) }
}
/// # Safety
/// Same issuing Frame and original metric object alive through the borrow.
pub unsafe fn acquire(value: &Reference) -> Result<FontMetricsIntReference, CallbackFailure> {
    if !value.has_class(REFERENCE_CLASS.identity()) {
        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData, "original FontMetricsInt issuer required")));
    }
    Ok((*value.as_ptr().cast::<FontMetricsIntReference>()).clone())
}
/// Original no-argument getFontMetricsInt allocates its real result before the
/// mature HWUI query. No float rounding or copied metrics engine is used.
/// # Safety
/// Same actual serialized Paint owner and writable original API result.
// API: M:android.graphics.Paint#getFontMetricsInt()
#[no_mangle]
pub unsafe extern "C" fn native_graphics_paint_font_metrics_int_sdk(paint: *mut c_void, output: *mut Reference) -> *mut c_void {
    let result = (|| {
        let fields = Arc::new(Mutex::new(FontMetricsInt::default()));
        if paint.is_null() { return Err(native_throwable_sdk::null_pointer_failure()); }
        *fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = crate::native_graphics_paint::font_metrics_int(paint, None);
        output.write(reference(FontMetricsIntReference::from_shared(fields)));
        Ok::<_, CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// Original fields read, with no field guard across a Drawable/APP callback.
/// # Safety
/// Same FontMetricsInt receiver and writable five-int synchronous projection.
// API: F:android.graphics.Paint.FontMetricsInt#top, F:android.graphics.Paint.FontMetricsInt#ascent, F:android.graphics.Paint.FontMetricsInt#descent, F:android.graphics.Paint.FontMetricsInt#bottom, F:android.graphics.Paint.FontMetricsInt#leading
#[no_mangle]
pub unsafe extern "C" fn native_graphics_font_metrics_int_fields_sdk(value: *const Reference, output: *mut i32) -> *mut c_void {
    let result = (|| {
        let value = acquire(value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        value.with_fields(|fields| { output.write(fields.top); output.add(1).write(fields.ascent);
            output.add(2).write(fields.descent); output.add(3).write(fields.bottom); output.add(4).write(fields.leading); });
        Ok::<_, CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
