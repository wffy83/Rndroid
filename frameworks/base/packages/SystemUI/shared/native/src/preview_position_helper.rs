// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original shared PreviewPositionHelper and thumbnail crop/rotation algorithm.
use crate::thumbnail_data::ThumbnailData;
use native_graphics_matrix_sdk::Matrix;
use native_handler_runtime::CallbackFailure;
use std::sync::Mutex;

/// Original shared thumbnail-position state, including its same Matrix allocation.
pub struct PreviewPositionHelper {
    /// Original transform Matrix, owned by this same helper.
    pub matrix: Matrix,
    is_orientation_changed: Mutex<bool>,
    _desired_stage_position: Mutex<i32>,
    // mSplitBounds is the original null until the separate task-bind path.
}
impl PreviewPositionHelper {
    /// Constructs the original Matrix and false/zero cold state in field order.
    pub fn new() -> Result<Self, CallbackFailure> {
        Ok(Self {
            matrix: Matrix::new()?,
            is_orientation_changed: Mutex::new(false),
            _desired_stage_position: Mutex::new(0),
        })
    }

    /// Original orientation change computed during thumbnail layout.
    pub fn is_orientation_changed(&self) -> bool { *self.is_orientation_changed.lock().unwrap() }

    /// Original clear before considering the current bitmap.
    pub fn clear_orientation_change(&self) { *self.is_orientation_changed.lock().unwrap() = false; }

    /// Positions the real bitmap, preserving the original clip hints and RTL edge alignment.
    pub fn update_thumbnail_matrix(&self, bitmap: [i32; 2], thumbnail: &ThumbnailData,
        canvas: [i32; 2], large_screen: bool, current_rotation: i32, rtl: bool)
        -> Result<(), CallbackFailure> {
        let [bitmap_width, bitmap_height] = bitmap;
        let [canvas_width, canvas_height] = canvas;
        let mut delta = thumbnail.rotation - current_rotation;
        if delta < 0 { delta += 4; }
        let supports_rotation = thumbnail.windowing_mode == 1 && !large_screen;
        let mut orientation_differs = matches!(delta, 1 | 3) && supports_rotation;
        let scale = thumbnail.scale;
        let mut rotated = false;
        let mut clip = [0.0f32; 4];
        let thumbnail_scale;

        if canvas_width == 0 || canvas_height == 0 || scale == 0.0 {
            thumbnail_scale = 0.0;
        } else {
            rotated = delta > 0 && supports_rotation;
            let surface_width = bitmap_width as f32 / scale;
            let surface_height = bitmap_height as f32 / scale;
            let mut available_width = surface_width;
            let mut available_height = surface_height;
            let canvas_aspect = canvas_width as f32 / canvas_height as f32;
            let available_aspect = if rotated { available_height / available_width }
                else { available_width / available_height };
            let aspect_differs = (canvas_aspect - available_aspect).abs()
                / ((canvas_aspect + available_aspect) / 2.0).abs() > 0.1;
            if rotated && aspect_differs {
                rotated = false;
                orientation_differs = false;
            }
            if aspect_differs {
                clip = thumbnail.letterbox.map(|edge| edge as f32);
                available_width = surface_width - (clip[0] + clip[2]);
                available_height = surface_height - (clip[1] + clip[3]);
            }
            let [target_width, target_height] = if orientation_differs {
                [canvas_height as f32, canvas_width as f32]
            } else { [canvas_width as f32, canvas_height as f32] };
            let target_aspect = target_width / target_height;
            let mut cropped_width = available_width;
            let mut cropped_height = cropped_width / target_aspect;
            if cropped_height > available_height {
                cropped_height = available_height;
                if cropped_height < target_height { cropped_height = target_height.min(surface_height); }
                cropped_width = cropped_height * target_aspect;
                if cropped_width > surface_width {
                    cropped_width = surface_width;
                    cropped_height = cropped_width / target_aspect;
                }
            }
            if rtl {
                clip[0] += available_width - cropped_width;
                if clip[2] < 0.0 { clip[0] += clip[2]; clip[2] = 0.0; }
            } else {
                clip[2] += available_width - cropped_width;
                if clip[0] < 0.0 { clip[2] += clip[0]; clip[0] = 0.0; }
            }
            clip[3] += available_height - cropped_height;
            if clip[1] < 0.0 { clip[3] += clip[1]; clip[1] = 0.0; }
            else if clip[3] < 0.0 { clip[1] += clip[3]; clip[3] = 0.0; }
            thumbnail_scale = target_width / (cropped_width * scale);
        }

        if rotated {
            self.matrix.set_rotate(90.0 * delta as f32, 0.0, 0.0)?;
            let [x, y] = match delta {
                1 => [bitmap_height, 0],
                2 => [bitmap_width, bitmap_height],
                3 => [0, bitmap_width],
                _ => [0, 0],
            };
            self.matrix.post_translate(x as f32, y as f32)?;
        } else {
            self.matrix.reset()?;
            self.matrix.post_translate(-clip[0] * scale, -clip[1] * scale)?;
        }
        self.matrix.post_scale(thumbnail_scale, thumbnail_scale, 0.0, 0.0)?;
        *self.is_orientation_changed.lock().unwrap() = orientation_differs;
        Ok(())
    }
}
