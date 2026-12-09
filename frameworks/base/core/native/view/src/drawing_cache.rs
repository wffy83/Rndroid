// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! View's legacy software drawing cache and the shared AttachInfo scratch Canvas.
use super::{resource_failure, ConstructorResources, DrawingCanvas, View, ViewObject, ViewReadLoan};
use crate::native_bitmap::Bitmap;
use crate::native_canvas::Canvas;
use crate::native_view_configuration::ViewConfiguration;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

const DRAWING_CACHE_ENABLED: i32 = 0x8000;
const WILL_NOT_CACHE_DRAWING: i32 = 0x20000;
const DRAWING_CACHE_VALID: i32 = 0x8000;
const DRAWN: i32 = 0x20;
const SKIP_DRAW: i32 = 0x80;
const DIRTY_MASK: i32 = 0x0020_0000;

impl View {
    pub(crate) unsafe fn set_drawing_cache_enabled(&self, enabled: bool) -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).caching_failed = false;
        self.set_flags(if enabled { DRAWING_CACHE_ENABLED } else { 0 }, DRAWING_CACHE_ENABLED)
    }

    pub(crate) fn is_drawing_cache_enabled(&self) -> bool {
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).view_flags & DRAWING_CACHE_ENABLED != 0
    }

    pub(super) fn drawing_cache_failed(&self) -> bool {
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).caching_failed
    }

    pub(super) fn drawing_cache(&self, scaled: bool) -> Option<Arc<Bitmap>> {
        let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
        if scaled { fields.drawing_cache.clone() } else { fields.unscaled_drawing_cache.clone() }
    }

    pub(super) unsafe fn get_drawing_cache(&self, receiver: &dyn ViewObject, read: &ViewReadLoan<'_>, scaled: bool)
        -> Result<Option<Arc<Bitmap>>, CallbackFailure> {
        let flags = self.fields.lock().unwrap_or_else(|e| e.into_inner()).view_flags;
        if flags & WILL_NOT_CACHE_DRAWING != 0 { return Ok(None); }
        if flags & DRAWING_CACHE_ENABLED != 0 { self.build_drawing_cache(receiver, read, scaled)?; }
        Ok(self.drawing_cache(scaled))
    }

    pub(super) unsafe fn build_drawing_cache(&self, receiver: &dyn ViewObject, read: &ViewReadLoan<'_>, scaled: bool)
        -> Result<(), CallbackFailure> {
        {
            let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            let has_bitmap = if scaled { fields.drawing_cache.is_some() } else { fields.unscaled_drawing_cache.is_some() };
            if fields.private_flags & DRAWING_CACHE_VALID != 0 && has_bitmap { return Ok(()); }
        }
        use crate::native_trace_client::{is_tag_enabled, trace_begin, trace_end, TRACE_TAG_VIEW};
        if is_tag_enabled(TRACE_TAG_VIEW) {
            let name = String::from_utf16_lossy(&self.class_name);
            let name = name.rsplit(['.', '$']).next().unwrap_or(&name);
            trace_begin(TRACE_TAG_VIEW, Some(&format!("buildDrawingCache/SW Layer for {name}")));
        }
        let result = self.build_drawing_cache_impl(receiver, read, scaled);
        trace_end(TRACE_TAG_VIEW);
        result
    }

    unsafe fn build_drawing_cache_impl(&self, receiver: &dyn ViewObject, read: &ViewReadLoan<'_>, scaled: bool)
        -> Result<(), CallbackFailure> {
        let (color, layer) = {
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            fields.caching_failed = false;
            (fields.drawing_cache_background_color, fields.layer_type)
        };
        let attach = self.attach_info();
        let (scale, use_32_bit, accelerated) = attach.as_ref().map_or((None, false, false), |info| {
            let fields = info.fields.lock().unwrap_or_else(|e| e.into_inner());
            (fields.scaling_required.then_some(fields.application_scale), fields.use_32_bit_drawing_cache,
                fields.hardware_accelerated)
        });
        let scale = if scaled { scale } else { None };
        let (mut width, mut height) = (self.width(), self.height());
        if let Some(scale) = scale {
            width = (width as f32 * scale + 0.5) as i32;
            height = (height as f32 * scale + 0.5) as i32;
        }
        let opaque = color != 0 || receiver.is_opaque()?;
        let low_color_depth = opaque && !use_32_bit;
        let projected = width.wrapping_mul(height).wrapping_mul(if low_color_depth { 2 } else { 4 });
        let context = self.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let max_size = ViewConfiguration::get(context.as_ref(), &ConstructorResources::framework().configuration)?
            .scaled_maximum_drawing_cache_size();
        if width <= 0 || height <= 0 || projected > max_size {
            if width > 0 && height > 0 {
                let name = String::from_utf16_lossy(&self.class_name);
                let name = name.rsplit(['.', '$']).next().unwrap_or(&name);
                crate::native_log_output::warning(crate::native_log_output::MAIN, "View", &format!(
                    "{name} not displayed because it is too large to fit into a software layer (or drawing cache), needs {projected} bytes, only {max_size} available"));
            }
            self.destroy_flag_drawing_cache()?;
            self.fields.lock().unwrap_or_else(|e| e.into_inner()).caching_failed = true;
            return Ok(());
        }
        let (bitmap, clear) = match self.drawing_cache(scaled) {
            Some(bitmap) if bitmap.width() == width && bitmap.height() == height => (bitmap, true),
            old => {
                if let Some(old) = old { old.recycle(); }
                let bitmap = match Bitmap::create(width, height, Some(if low_color_depth { 3 } else { 5 })) {
                    Ok(bitmap) => bitmap,
                    Err(error) if is_out_of_memory(&error) => {
                        let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
                        if scaled { fields.drawing_cache = None; } else { fields.unscaled_drawing_cache = None; }
                        fields.caching_failed = true;
                        return Ok(());
                    }
                    Err(error) => return Err(error),
                };
                let resources = self.fields.lock().unwrap_or_else(|e| e.into_inner()).resources.clone()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let metrics = crate::native_system_resources::reference_display_metrics(resources.borrowed_handle())
                    .map_err(resource_failure)?;
                bitmap.set_density(metrics.density_dpi);
                {
                    let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
                    if scaled { fields.drawing_cache = Some(bitmap.clone()); }
                    else { fields.unscaled_drawing_cache = Some(bitmap.clone()); }
                }
                if opaque && use_32_bit { bitmap.set_has_alpha(false)?; }
                (bitmap, color != 0)
            }
        };
        let canvas = if let Some(info) = attach.as_ref() {
            let canvas = info.fields.lock().unwrap_or_else(|e| e.into_inner()).drawing_cache_canvas.clone();
            let canvas = match canvas { Some(canvas) => canvas, None => Canvas::new()? };
            canvas.set_bitmap(Some(bitmap.clone()))?;
            // The scratch Canvas is unavailable while callbacks can draw a child cache.
            info.fields.lock().unwrap_or_else(|e| e.into_inner()).drawing_cache_canvas = None;
            canvas
        } else {
            Canvas::new_with_bitmap(Some(bitmap.clone()))?
        };
        if clear { bitmap.erase_color(color)?; }
        receiver.compute_scroll()?;
        let restore = canvas.save();
        if let Some(scale) = scale { canvas.scale(scale, scale); }
        let [x, y] = self.scroll();
        canvas.translate(x.wrapping_neg() as f32, y.wrapping_neg() as f32);
        let skip = {
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            fields.private_flags |= DRAWN;
            if !accelerated || layer != 0 { fields.private_flags |= DRAWING_CACHE_VALID; }
            let skip = fields.private_flags & SKIP_DRAW != 0;
            if skip { fields.private_flags &= !DIRTY_MASK; }
            skip
        };
        let draw = DrawingCanvas::Raster(&canvas);
        if skip {
            receiver.dispatch_draw_in_read(&draw, read)?;
            self.draw_autofilled_highlight(&draw)?;
            self.draw_overlay(&draw)?;
        } else {
            receiver.draw_in_read(&draw, read)?;
        }
        canvas.restore_to_count(restore)?;
        canvas.set_bitmap(None)?;
        if let Some(info) = attach {
            info.fields.lock().unwrap_or_else(|e| e.into_inner()).drawing_cache_canvas = Some(canvas);
        }
        Ok(())
    }

    pub(crate) fn is_opaque_base(&self) -> bool {
        let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
        fields.private_flags & 0x0180_0000 == 0x0180_0000 && fields.transformation_info.as_ref()
            .map_or(1.0, |info| info.alpha * info.transition_alpha) >= 1.0
    }

    pub(crate) fn has_opaque_scrollbars(&self) -> bool {
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags & 0x0100_0000 != 0
    }
}

fn is_out_of_memory(error: &CallbackFailure) -> bool {
    native_throwable_sdk::borrowed_readout(error)
        .and_then(|throwable| unsafe { throwable.root()?.description.as_ref() })
        .is_some_and(|description| description.resolved_class_name() == Some("java.lang.OutOfMemoryError"))
}
