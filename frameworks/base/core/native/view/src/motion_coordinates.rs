// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! The original View local/screen MotionEvent transformations.
use super::{CallbackFailure, View};
use crate::{native_graphics_matrix_client::Matrix, native_motion_event::MotionEvent};

impl View {
    /// # Safety
    /// Use the same View, native event and attached hierarchy on the owner Looper.
    pub(crate) unsafe fn to_global_motion_event(
        &self,
        event: &MotionEvent,
    ) -> Result<bool, CallbackFailure> {
        if self.attach_info().is_none() {
            return Ok(false);
        }
        let mut matrix = Matrix::new();
        unsafe { self.transform_matrix_to_global(&mut matrix)? };
        let mut values = [0.0; 9];
        matrix.get_values(&mut values);
        event.transform(&values);
        Ok(true)
    }

    /// # Safety
    /// Use the same View, native event and attached hierarchy on the owner Looper.
    pub(crate) unsafe fn to_local_motion_event(
        &self,
        event: &MotionEvent,
    ) -> Result<bool, CallbackFailure> {
        if self.attach_info().is_none() {
            return Ok(false);
        }
        let mut matrix = Matrix::new();
        unsafe { self.transform_matrix_to_local(&mut matrix)? };
        let mut values = [0.0; 9];
        matrix.get_values(&mut values);
        event.transform(&values);
        Ok(true)
    }

    unsafe fn transform_matrix_to_global(
        &self,
        matrix: &mut Matrix,
    ) -> Result<(), CallbackFailure> {
        if let Some(parent) = self.parent()? {
            if let Some(view) = parent.field_view() {
                unsafe { view.transform_matrix_to_global(matrix)? };
                let [x, y] = view.scroll();
                pre_translate(matrix, x.wrapping_neg() as f32, y.wrapping_neg() as f32);
            } else if let Some(scroll) = parent.root_scroll_y() {
                let attach = self
                    .attach_info()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let fields = attach
                    .fields
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                pre_translate(matrix, fields.window_left as f32, fields.window_top as f32);
                pre_translate(matrix, 0.0, scroll.wrapping_neg() as f32);
            }
        }
        let [left, top, _, _] = self.bounds();
        pre_translate(matrix, left as f32, top as f32);
        if !unsafe { self.has_identity_matrix()? } {
            let own = unsafe { self.get_matrix()? };
            matrix.pre_concat(
                &own.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner),
            );
        }
        Ok(())
    }

    unsafe fn transform_matrix_to_local(&self, matrix: &mut Matrix) -> Result<(), CallbackFailure> {
        if let Some(parent) = self.parent()? {
            if let Some(view) = parent.field_view() {
                unsafe { view.transform_matrix_to_local(matrix)? };
                let [x, y] = view.scroll();
                matrix.post_translate(x as f32, y as f32);
            } else if let Some(scroll) = parent.root_scroll_y() {
                let attach = self
                    .attach_info()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let fields = attach
                    .fields
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                matrix.post_translate(
                    fields.window_left.wrapping_neg() as f32,
                    fields.window_top.wrapping_neg() as f32,
                );
                matrix.post_translate(0.0, scroll as f32);
            }
        }
        let [left, top, _, _] = self.bounds();
        matrix.post_translate(left.wrapping_neg() as f32, top.wrapping_neg() as f32);
        if !unsafe { self.has_identity_matrix()? } {
            let inverse = unsafe { self.get_inverse_matrix()? };
            matrix.post_concat(
                &inverse
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner),
            );
        }
        Ok(())
    }
}

fn pre_translate(matrix: &mut Matrix, x: f32, y: f32) {
    let mut translation = Matrix::new();
    translation.set_translate(x, y);
    matrix.pre_concat(&translation);
}
