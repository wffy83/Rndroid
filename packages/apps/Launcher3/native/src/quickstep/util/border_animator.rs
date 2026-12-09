// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original default BorderAnimator + SimpleParams cold constructor group.
//! Same shared AnimatedFloat owner; no animator or layout listener is started.
use crate::anim::animated_float::ResidentAnimatedFloat;
use native_graphics_paint_client::Paint;
use native_handler_runtime::CallbackFailure;
use native_view_client::ViewWeak;
use std::sync::{Arc, Mutex, MutexGuard};
pub struct BorderAnimator {
    fields: Arc<Fields>,
}
struct Fields {
    radius_px: i32,
    border_width_px: i32,
    _appearance_duration_ms: i64,
    _disappearance_duration_ms: i64,
    interpolator: native_interpolator_client::Interpolator,
    target_view: ViewWeak,
    bounds: native_rect_client::Rect,
    progress: Mutex<f32>,
    paint: Mutex<Option<Paint>>,
    animation: once_cell::sync::OnceCell<ResidentAnimatedFloat>,
}
impl BorderAnimator {
    /// Original class initialization precedes new BorderAnimator's arguments.
    pub fn class_interpolator() -> Result<native_interpolator_client::Interpolator, CallbackFailure>
    {
        crate::image::class_fields()?
            .interpolator_fields
            .emphasized_decelerate()
    }
    pub fn new(
        radius_px: i32,
        color: u32,
        border_width_px: i32,
        target_view: ViewWeak,
        interpolator: native_interpolator_client::Interpolator,
    ) -> Result<Self, CallbackFailure> {
        // SimpleParams's Rect initializer precedes the outer AnimatedFloat/Paint.
        let bounds = native_rect_client::Rect::new()?;
        let fields = Arc::new(Fields {
            radius_px,
            border_width_px,
            _appearance_duration_ms: 300,
            _disappearance_duration_ms: 133,
            interpolator,
            target_view,
            bounds,
            progress: Mutex::new(0.0),
            paint: Mutex::new(None),
            animation: once_cell::sync::OnceCell::new(),
        });
        let same = Arc::downgrade(&fields);
        let animation = ResidentAnimatedFloat::new(Arc::new(move || {
            let fields = same
                .upgrade()
                .ok_or_else(|| crate::boundary("border AnimatedFloat lost its original owner"))?;
            fields.update_outline()
        }));
        fields
            .animation
            .set(animation)
            .unwrap_or_else(|_| unreachable!("same final border AnimatedFloat"));
        *lock(&fields.paint) = Some(Paint::new(1)?);
        {
            let mut paint = lock(&fields.paint);
            let paint = paint.as_mut().unwrap();
            paint.set_color(color);
            paint.set_stroke_style();
            paint.set_alpha(0)?;
        }
        Ok(Self { fields })
    }
    pub unsafe fn draw_border(
        &self,
        canvas: &native_canvas_sdk::Canvas,
    ) -> Result<(), CallbackFailure> {
        let fields = &self.fields;
        let width = fields.border_width_px as f32 * *lock(&fields.progress);
        let alignment = -width / 2.0;
        let bounds = fields.bounds.values()?;
        let radius = fields.radius_px as f32 - alignment;
        canvas.draw_round_rect(
            Some([
                bounds[0] as f32 + alignment,
                bounds[1] as f32 + alignment,
                bounds[2] as f32 - alignment,
                bounds[3] as f32 - alignment,
            ]),
            radius,
            radius,
            lock(&fields.paint).as_ref(),
        )
    }
}
impl Fields {
    fn update_outline(&self) -> Result<(), CallbackFailure> {
        let progress = self
            .interpolator
            .get_interpolation(self.animation.get().unwrap().value());
        *lock(&self.progress) = progress;
        {
            let mut paint = lock(&self.paint);
            paint
                .as_mut()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .set_alpha(native_java_math_sdk::round_float(255.0 * progress))?;
        }
        {
            let mut paint = lock(&self.paint);
            paint
                .as_mut()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .set_stroke_width(self.border_width_px as f32 * *lock(&self.progress));
        }
        self.target_view.rooted()?.view().invalidate()
    }
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
