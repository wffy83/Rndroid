// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original TaskView.FullscreenDrawParams; each Task owns its own allocation,
//! while TaskThumbnailView.TEMP_PARAMS retains its one original shared instance.
use native_application_client::InwardApplicationContext;
use native_handler_runtime::CallbackFailure;
use native_view_client::ConstructorContext;
use std::sync::{Arc, Mutex};

pub struct FullscreenDrawParams {
    pub corner_radius: f32,
    window_corner_radius: f32,
    current_drawn_corner_radius: Mutex<f32>,
}
impl FullscreenDrawParams {
    pub fn new(context: &ConstructorContext) -> Result<Arc<Self>, CallbackFailure> {
        let corner_radius = task_corner_radius(context)?;
        let window_corner_radius = native_screen_decorations_utils_sdk::window_corner_radius(context)?;
        Ok(Arc::new(Self {
            corner_radius,
            window_corner_radius,
            current_drawn_corner_radius: Mutex::new(corner_radius),
        }))
    }
    pub fn from_application(
        context: InwardApplicationContext,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let original = context.rooted()?;
        let constructor = native_context_sdk::Context::from_borrowed(original.as_abi())
            .constructor_context()?;
        Self::new(&constructor)
    }
    pub fn current_drawn_corner_radius(&self) -> f32 {
        *self
            .current_drawn_corner_radius
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
    pub fn set_progress(&self, fullscreen_progress: f32, parent_scale: f32, task_view_scale: f32) {
        let value = (self.corner_radius
            + fullscreen_progress * (self.window_corner_radius - self.corner_radius))
            / parent_scale
            / task_view_scale;
        *self
            .current_drawn_corner_radius
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = value;
    }
}
fn task_corner_radius(context: &ConstructorContext) -> Result<f32, CallbackFailure> {
    let resources = context
        .resources()?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !native_screen_decorations_utils_sdk::supports_rounded_corners_on_windows(&resources)? {
        return resources
            .dimension_float(crate::r::DIMEN_TASK_CORNER_RADIUS_SMALL)
            .map_err(|error| error.into_callback_failure());
    }
    let overridden = resources
        .dimension_float(crate::r::DIMEN_TASK_CORNER_RADIUS_OVERRIDE)
        .map_err(|error| error.into_callback_failure())?;
    if overridden > 0.0 {
        Ok(overridden)
    } else {
        crate::util::themes::dialog_corner_radius(context)
    }
}
