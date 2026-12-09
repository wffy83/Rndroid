// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/text/TextPaint.java
// Copyright (C) 2006 The Android Open Source Project

//! Original TextPaint(int) superclass object and its extra Java value fields.
//! Native Paint/Typeface behavior stays in the mature shared graphics owners.

#[cfg(not(native_framework_libcore))]
extern crate self as native_text_paint;
#[cfg(not(native_framework_libcore))]
extern crate native_graphics_paint;
#[cfg(not(native_framework_libcore))]
extern crate native_state_set;

use crate::native_graphics_paint::Paint;
use std::sync::{Arc, Mutex};
pub mod sdk;

/// Same original mutable TextPaint reference passed to Layout's paragraph
/// callbacks. This wraps the EXISTING field Arc, not a second TextPaint/Paint.
/// No element guard or exclusive Paint borrow crosses the virtual callback.
#[derive(Clone)]
pub struct TextPaintReference {
    fields: Arc<Mutex<TextPaint>>,
}

impl TextPaintReference {
    /// Projects the same original Layout/View field allocation.
    /// # Safety
    /// The field holds this original TextPaint for its full lifetime. Its
    /// inherited Paint object is never moved out or replaced; setters/assign
    /// mutate that same object. The original UI owner serializes operations.
    pub unsafe fn from_shared(fields: Arc<Mutex<TextPaint>>) -> Self { Self { fields } }

    /// Performs only a short original field or synchronous mature Native
    /// operation, dropping the monitor before returning to the span.
    /// # Safety
    /// The closure never calls virtual text/Layout/span/APP code, draws through
    /// Canvas, or reenters this object. It must not replace/move the inherited
    /// Paint allocation. Partial writes/returned CF remain exactly as performed.
    pub unsafe fn with_fields<R>(&self, operation: impl FnOnce(&mut TextPaint) -> R) -> R {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        operation(&mut fields)
    }

    /// Borrows this SAME inherited Paint API handle, not its mature HWUI peer.
    /// The element guard is dropped here, before Canvas's Shader getter/draw.
    /// # Safety
    /// This reference and original whole source survive the complete serial
    /// Canvas call/error return; the inherited Paint is not replaced or freed.
    pub unsafe fn paint_handle(&self) -> *mut std::ffi::c_void {
        self.with_fields(|fields| fields.paint.as_native_handle())
    }
}

/// One TextPaint, with one inherited Paint rather than copied graphics state.
pub struct TextPaint {
    /// The original inherited Paint allocation; setters act on this same object.
    pub paint: Paint,
    /// Zero means no background paint.
    pub background_color: u32,
    /// Original baseline shift, initialized to zero.
    pub baseline_shift: i32,
    /// Original link color, independent of the inherited Paint color.
    pub link_color: u32,
    /// The same mutable state array, not a value snapshot of View.drawableState.
    pub drawable_state: Option<crate::native_state_set::DrawableState>,
    /// Original field initializer, replaced by the actual Resources density in TextView.
    pub density: f32,
    /// Zero means no custom underline color.
    pub underline_color: u32,
    /// Original custom underline width in pixels.
    pub underline_thickness: f32,
}

impl TextPaint {
    /// Original TextPaint.set: Paint superclass first, then the same extra fields.
    /// # Safety
    /// The two actual Paint objects stay serialized/rooted through assign/release.
    pub unsafe fn set(&mut self, source: &Self) {
        crate::native_graphics_paint::assign(self.paint.as_native_handle(), source.paint.as_borrowed_native_handle());
        self.background_color = source.background_color;
        self.baseline_shift = source.baseline_shift;
        self.link_color = source.link_color;
        self.drawable_state = source.drawable_state.clone();
        self.density = source.density;
        self.underline_color = source.underline_color;
        self.underline_thickness = source.underline_thickness;
    }
    /// TextPaint(int) calls Paint(int) before initializing its own value fields.
    /// The original superclass failure propagates before TextPaint field
    /// initialization, retaining its same Throwable, source and owner.
    pub fn new(flags: u32) -> Result<Self, native_handler_runtime::CallbackFailure> {
        let paint = Paint::new(flags)?;
        Ok(Self { paint, background_color: 0, baseline_shift: 0, link_color: 0,
            drawable_state: None, density: 1.0, underline_color: 0,
            underline_thickness: 0.0 })
    }
}
