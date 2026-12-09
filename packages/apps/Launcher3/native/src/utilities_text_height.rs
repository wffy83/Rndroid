// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Utilities.calculateTextHeight, consuming the same shared Paint/Math.
use native_java_math_sdk as native_math_sdk;
use crate::utilities::Utilities;
use native_handler_runtime::CallbackFailure;
impl Utilities {
    pub fn calculate_text_height(text_size: f32) -> Result<i32, CallbackFailure> {
        Self::get()?;
        let mut paint = native_graphics_paint_client::Paint::new(0)?;
        paint.set_text_size(text_size);
        let metrics = paint.font_metrics();
        Ok(native_math_sdk::ceil(f64::from(metrics.bottom - metrics.top)) as i32)
    }
}
