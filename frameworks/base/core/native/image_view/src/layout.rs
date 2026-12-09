// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ImageView.java measurement, drawable bounds, and Canvas drawing.
//! The original Drawable and Matrix remain shared with the Frame/HWUI owners.
use super::{ImageView, Result, with_drawable};
use crate::native_graphics_drawable::Rect;
use crate::native_render_node::canvas::DrawingCanvas;
use crate::native_view::{MeasureSpec, resolve_size_and_state};

const MATRIX: i32 = 0;
const FIT_XY: i32 = 1;
const CENTER: i32 = 5;
const CENTER_CROP: i32 = 6;
const CENTER_INSIDE: i32 = 7;

impl ImageView {
    pub(super) unsafe fn measure_image(&self, width_spec: i32, height_spec: i32) -> Result<()> {
        let (width, height, adjust, max_width, max_height) = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.drawable.is_none() {
                fields.drawable_width = -1;
                fields.drawable_height = -1;
                (0, 0, false, fields.max_width, fields.max_height)
            } else {
                (fields.drawable_width.max(1), fields.drawable_height.max(1),
                    fields.adjust_bounds, fields.max_width, fields.max_height)
            }
        };
        let [left, top, right, bottom] = self.view.padding();
        let horizontal = left.wrapping_add(right);
        let vertical = top.wrapping_add(bottom);
        let resize_width = adjust && MeasureSpec::mode(width_spec) != MeasureSpec::EXACTLY;
        let resize_height = adjust && MeasureSpec::mode(height_spec) != MeasureSpec::EXACTLY;
        let desired_width = width.wrapping_add(horizontal);
        let desired_height = height.wrapping_add(vertical);
        let (measured_width, measured_height) = if resize_width || resize_height {
            let mut measured_width = resolve_adjusted_size(desired_width, max_width, width_spec);
            let mut measured_height = resolve_adjusted_size(desired_height, max_height, height_spec);
            let aspect = width as f32 / height as f32;
            let actual = measured_width.wrapping_sub(horizontal) as f32
                / measured_height.wrapping_sub(vertical) as f32;
            if f64::from((actual - aspect).abs()) > 0.0000001 {
                let mut width_adjusted = false;
                if resize_width {
                    let width = ((aspect * measured_height.wrapping_sub(vertical) as f32) as i32)
                        .wrapping_add(horizontal);
                    if !resize_height && !self.compatibility.adjust_bounds {
                        measured_width = resolve_adjusted_size(width, max_width, width_spec);
                    }
                    if width <= measured_width {
                        measured_width = width;
                        width_adjusted = true;
                    }
                }
                if resize_height && !width_adjusted {
                    let height = ((measured_width.wrapping_sub(horizontal) as f32 / aspect) as i32)
                        .wrapping_add(vertical);
                    if !resize_width && !self.compatibility.adjust_bounds {
                        measured_height = resolve_adjusted_size(height, max_height, height_spec);
                    }
                    if height <= measured_height {
                        measured_height = height;
                    }
                }
            }
            (measured_width, measured_height)
        } else {
            let width = desired_width.max(self.view.suggested_minimum_width()?);
            let height = desired_height.max(self.view.suggested_minimum_height()?);
            (resolve_size_and_state(width, width_spec, 0), resolve_size_and_state(height, height_spec, 0))
        };
        self.view.set_measured_dimension(self, measured_width, measured_height)
    }

    pub(super) unsafe fn configure_bounds(&self) -> Result<()> {
        let (drawable, width, height) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if !fields.have_frame { return Ok(()); }
            let Some(drawable) = fields.drawable.clone() else { return Ok(()); };
            (drawable, fields.drawable_width, fields.drawable_height)
        };
        let [left, top, right, bottom] = self.view.bounds();
        let [padding_left, padding_top, padding_right, padding_bottom] = self.view.padding();
        let view_width = right.wrapping_sub(left).wrapping_sub(padding_left).wrapping_sub(padding_right);
        let view_height = bottom.wrapping_sub(top).wrapping_sub(padding_top).wrapping_sub(padding_bottom);
        let fits = width == view_width && height == view_height;
        let scale_type = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).scale_type;
        if width <= 0 || height <= 0 || scale_type == FIT_XY {
            with_drawable(&drawable, |drawable| drawable.set_bounds(Rect {
                left: 0, top: 0, right: view_width, bottom: view_height,
            }))?;
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).use_draw_matrix = false;
            return Ok(());
        }

        with_drawable(&drawable, |drawable| drawable.set_bounds(Rect {
            left: 0, top: 0, right: width, bottom: height,
        }))?;
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match fields.scale_type {
            MATRIX => fields.use_draw_matrix = !fields.matrix.is_identity(),
            _ if fits => fields.use_draw_matrix = false,
            CENTER => {
                fields.use_draw_matrix = true;
                fields.matrix.set_translate(
                    java_round(view_width.wrapping_sub(width) as f32 * 0.5),
                    java_round(view_height.wrapping_sub(height) as f32 * 0.5));
            }
            CENTER_CROP => {
                fields.use_draw_matrix = true;
                let x_scale = view_width as f32 / width as f32;
                let y_scale = view_height as f32 / height as f32;
                let (scale, dx, dy) = if width.wrapping_mul(view_height) > view_width.wrapping_mul(height) {
                    (y_scale, (view_width as f32 - width as f32 * y_scale) * 0.5, 0.0)
                } else {
                    (x_scale, 0.0, (view_height as f32 - height as f32 * x_scale) * 0.5)
                };
                fields.matrix.set_scale(scale, scale);
                fields.matrix.post_translate(java_round(dx), java_round(dy));
            }
            CENTER_INSIDE => {
                fields.use_draw_matrix = true;
                let scale = if width <= view_width && height <= view_height {
                    1.0
                } else {
                    (view_width as f32 / width as f32).min(view_height as f32 / height as f32)
                };
                let dx = java_round((view_width as f32 - width as f32 * scale) * 0.5);
                let dy = java_round((view_height as f32 - height as f32 * scale) * 0.5);
                fields.matrix.set_scale(scale, scale);
                fields.matrix.post_translate(dx, dy);
            }
            scale_type => {
                fields.use_draw_matrix = true;
                fields.temp_src = crate::native_graphics_matrix_client::RectF {
                    left: 0.0, top: 0.0, right: width as f32, bottom: height as f32,
                };
                fields.temp_dst = crate::native_graphics_matrix_client::RectF {
                    left: 0.0, top: 0.0, right: view_width as f32, bottom: view_height as f32,
                };
                let fields = &mut *fields;
                fields.matrix.set_rect_to_rect(&fields.temp_src, &fields.temp_dst, scale_type - 1);
            }
        }
        Ok(())
    }

    pub(super) unsafe fn draw_image(&self, canvas: &DrawingCanvas<'_>) -> Result<()> {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(drawable) = fields.drawable.clone() else { return Ok(()); };
        if fields.drawable_width == 0 || fields.drawable_height == 0 { return Ok(()); }
        let [padding_left, padding_top, padding_right, padding_bottom] = self.view.padding();
        if !fields.use_draw_matrix && padding_left == 0 && padding_top == 0 {
            drop(fields);
            return with_drawable(&drawable, |drawable| drawable.draw(canvas));
        }
        let save_count = canvas.save();
        if fields.crop_to_padding {
            let [scroll_x, scroll_y] = self.view.scroll();
            let [left, top, right, bottom] = self.view.bounds();
            canvas.clip_rect(
                scroll_x.wrapping_add(padding_left) as f32,
                scroll_y.wrapping_add(padding_top) as f32,
                scroll_x.wrapping_add(right).wrapping_sub(left).wrapping_sub(padding_right) as f32,
                scroll_y.wrapping_add(bottom).wrapping_sub(top).wrapping_sub(padding_bottom) as f32);
        }
        canvas.translate(padding_left as f32, padding_top as f32);
        let mut fields = fields;
        if fields.use_draw_matrix {
            canvas.concat(Some(&mut fields.matrix))?;
        }
        // Drawable.draw can synchronously invoke its retained APP overrides.
        drop(fields);
        with_drawable(&drawable, |drawable| drawable.draw(canvas))?;
        canvas.restore_to_count(save_count)
    }
}

fn resolve_adjusted_size(desired: i32, max: i32, spec: i32) -> i32 {
    match MeasureSpec::mode(spec) {
        MeasureSpec::UNSPECIFIED => desired.min(max),
        MeasureSpec::AT_MOST => desired.min(MeasureSpec::size(spec)).min(max),
        MeasureSpec::EXACTLY => MeasureSpec::size(spec),
        _ => desired,
    }
}

fn java_round(value: f32) -> f32 {
    // Math.round(float) uses half toward positive infinity without first
    // rounding value+0.5 at the precision of a float.
    ((f64::from(value) + 0.5).floor() as i32) as f32
}
