// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! StringBlock's private Height, not a second paragraph style/metrics owner.
use crate::native_graphics_paint::FontMetricsIntReference;
use native_handler_runtime::CallbackFailure;
use crate::native_spannable::SpanObject;
use crate::native_text_paint::TextPaintReference;
use crate::native_text_style::{LineHeightSpan, StyleText};
use std::{any::Any, sync::{Arc, atomic::{AtomicU32, Ordering}}};

// The original unsynchronized class-static float. Relaxed access introduces no
// cross-thread publication or new cache owner; the actual field remains here.
static PROPORTION: AtomicU32 = AtomicU32::new(0);
pub(in crate::native_apk_assets) struct Height { size: i32 }
impl Height {
    pub(in crate::native_apk_assets) fn new(size: i32) -> Arc<Self> { Arc::new(Self { size }) }
}
impl SpanObject for Height {
    fn as_any(&self) -> &dyn Any { self }
    fn line_height_span(&self) -> Option<&dyn LineHeightSpan> { Some(self) }
    fn paragraph_style(&self) -> bool { true }
    fn wrap_together(&self) -> bool { true }
}
impl LineHeightSpan for Height {
    fn with_density(&self) -> bool { true }
    fn choose_height(&self, _text: &dyn StyleText, _range: [i32; 2], _vertical: [i32; 2],
        metrics: &FontMetricsIntReference, paint: Option<&TextPaintReference>)
        -> Result<(), CallbackFailure> {
        let mut size = self.size;
        if let Some(paint) = paint {
            // Only this plain field read is under the same original Paint
            // fields lock. No virtual getter or original Paint construction.
            let density = unsafe { paint.with_fields(|paint| paint.density) };
            size = (size as f32 * density) as i32;
        }
        let grow = unsafe { metrics.with_fields(|fm| fm.bottom.wrapping_sub(fm.top) < size) };
        if grow {
            unsafe { metrics.with_fields(|fm| {
                fm.top = fm.bottom.wrapping_sub(size);
                fm.ascent = fm.ascent.wrapping_sub(size);
            }) };
            return Ok(());
        }
        if f32::from_bits(PROPORTION.load(Ordering::Relaxed)) == 0.0 {
            let mut paint = crate::native_graphics_paint::Paint::new(1)?;
            paint.set_text_size(100.0);
            let mut bounds = crate::native_rect::Rect::default();
            let characters = [65, 66, 67, 68, 69, 70, 71];
            unsafe { crate::native_graphics_paint::text_bounds(paint.as_borrowed_native_handle(),
                Some(&characters), [0, 7], Some(&mut bounds)) }?;
            let ascent = unsafe { crate::native_graphics_paint::ascent(paint.as_native_handle()) };
            PROPORTION.store((bounds.top as f32 / ascent).to_bits(), Ordering::Relaxed);
        }
        let proportion = f32::from_bits(PROPORTION.load(Ordering::Relaxed));
        // Java negates int top before the float multiplication and applies
        // Math.ceil(double) followed by its saturating/NaN-to-zero int cast.
        let need = unsafe { metrics.with_fields(|fm|
            (f64::from(fm.top.wrapping_neg() as f32 * proportion)).ceil() as i32) };
        unsafe { metrics.with_fields(|fm| {
            if size.wrapping_sub(fm.descent) >= need {
                fm.top = fm.bottom.wrapping_sub(size);
                fm.ascent = fm.descent.wrapping_sub(size);
            } else if size >= need {
                fm.ascent = need.wrapping_neg();
                fm.top = fm.ascent;
                fm.descent = fm.top.wrapping_add(size);
                fm.bottom = fm.descent;
            } else {
                fm.ascent = size.wrapping_neg();
                fm.top = fm.ascent;
                fm.descent = 0;
                fm.bottom = fm.descent;
            }
        }) };
        Ok(())
    }
}
