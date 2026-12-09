// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/Paint.java
// Copyright (C) 2006 The Android Open Source Project

//! Retains the original synchronized Paint owner through every API alias.
use super::{NativePaintBorrow, Paint, PaintApiReference, PaintState};
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::{Arc, Mutex}};

pub(super) fn reference(paint:Paint)->PaintApiReference {
    let handle=Arc::into_raw(paint.0).cast::<c_void>();
    PaintApiReference{handle:handle.cast_mut(),source:unsafe {
        Reference::from_class_parts(handle,retain,release,REFERENCE_CLASS.identity()) }}
}
static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass = native_application_abi::DeclaredReferenceClass::new();
// API: C:android.graphics.Paint#<init>(int)
unsafe extern "C" fn retain(data:*const c_void){Arc::increment_strong_count(data.cast::<Mutex<PaintState>>());}
// API: C:android.graphics.Paint#<init>(int)
unsafe extern "C" fn release(data:*const c_void){drop(Arc::from_raw(data.cast::<Mutex<PaintState>>()));}

/// Original inward Paint field, retaining the same constructor or TextPaint allocation.
/// The integer is an opaque address, not permission for unguarded/concurrent payload access.
#[derive(Clone)]
pub struct SharedPaint { handle:usize,_source:SharedReference }
impl SharedPaint {
    /// # Safety
    /// Original Paint SDK pair; its source protects exactly this Paint through all releases.
    pub unsafe fn from_api(value:&PaintApiReference)->Result<Self,CallbackFailure> {
        if value.handle.is_null()||value.source.as_ptr().is_null(){return Err(native_throwable_sdk::null_pointer_failure());}
        Ok(Self{handle:value.handle as usize,_source:SharedReference::from_owned(value.source.clone())})
    }
    /// Original getNativeInstance refresh, with the same mutable shader/filter state.
    /// # Safety
    /// The mature call may not reenter this Paint while the borrow is held.
    pub unsafe fn borrow_native(&self)->Result<NativePaintBorrow<'_>,CallbackFailure> {
        super::borrow_native(self.handle as *const c_void)
    }

    pub(crate) unsafe fn draw_bitmap(&self, canvas: &crate::native_render_node::canvas::DrawingCanvas<'_>,
        bitmap: &crate::native_canvas::CanvasBitmap, alpha: f32) -> Result<(), CallbackFailure> {
        let handle = self.handle as *const c_void;
        let original = super::alpha(handle);
        if alpha < 1.0 { super::lock_paint(handle).set_alpha((alpha * original as f32) as i32)?; }
        canvas.draw_bitmap_with_owner_paint(Some(bitmap), 0.0, 0.0, handle)?;
        if alpha < 1.0 { super::lock_paint(handle).set_alpha(original)?; }
        Ok(())
    }
}
