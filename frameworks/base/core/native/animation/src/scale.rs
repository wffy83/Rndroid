// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/animation/Animation.java
// Copyright (C) 2006 The Android Open Source Project

//! Original ScaleAnimation fields and constructors; Animation remains the one
//! timing/lifecycle owner and Transformation retains its same mature Matrix.
use super::{Animation, Description, Transformation};
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::Resources;
use std::sync::Arc;

#[derive(Clone, Default)]
pub(super) struct Scale {
    // Only resident Arc headers are copied under Animation's short storage lock.
    // The actual Resources API object is acquired once after the XML super call.
    pub resources: Option<Arc<Resources>>,
    pub values: [f32; 4],
    pub types: [u32; 4],
    pub data: [u32; 4],
    pub pivots: [Description; 2],
    pub resolved_pivots: [f32; 2],
}
impl Scale {
    pub fn values(values: [f32; 4]) -> Self { Self { values, ..Self::default() } }
    pub fn initialize_pivot_point(&mut self) {
        for index in 0..2 {
            if self.pivots[index].kind == 0 { self.resolved_pivots[index] = self.pivots[index].value; }
        }
    }
    pub fn resolve(scale: f32, kind: u32, data: u32, size: i32, parent: i32,
        resources: Option<Arc<Resources>>) -> Result<f32, CallbackFailure> {
        let target = match kind {
            6 => native_framework_resources::typed_value::complex_to_fraction(data, size as f32, parent as f32),
            5 => {
                let resources = resources.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                // Even PX and size==0 evaluate this Resources' current Impl first.
                #[cfg(native_framework_libcore)]
                let metrics = crate::native_system_resources::display_metrics_for_resources(&resources)
                    .map_err(native_resources_read_abi::ResourceReadError::into_callback_failure)?;
                #[cfg(not(native_framework_libcore))]
                let metrics = native_display_metrics::DisplayMetricsObject::retain_sdk(&resources.display_metrics()?);
                crate::native_typed_value_owner::apply_dimension(data & 0xf,
                    native_framework_resources::typed_value::complex_to_float(data), &metrics)
            },
            _ => return Ok(scale),
        };
        Ok(if size == 0 { 1.0 } else { target / size as f32 })
    }
    pub fn apply(values: [f32; 4], pivots: [f32; 2], factor: f32, time: f32, output: &Transformation) {
        let mut sx = 1.0;
        let mut sy = 1.0;
        if values[0] != 1.0 || values[1] != 1.0 { sx = values[0] + ((values[1] - values[0]) * time); }
        if values[2] != 1.0 || values[3] != 1.0 { sy = values[2] + ((values[3] - values[2]) * time); }
        if pivots[0] == 0.0 && pivots[1] == 0.0 { output.set_scale(sx, sy); }
        else { output.set_scale_pivot(sx, sy, factor * pivots[0], factor * pivots[1]); }
    }
}

/// Original numeric ScaleAnimation constructors, sharing their one Animation.
/// XML constructors use this same Scale state after Animation's actual XML super.
pub struct ScaleAnimation(Arc<Animation>);
impl ScaleAnimation {
    /// Original four-float constructor, whose pivot fields are zero.
    pub fn new(from_x: f32, to_x: f32, from_y: f32, to_y: f32) -> Self {
        Self(Arc::new(Animation::scale_value(Scale::values([from_x, to_x, from_y, to_y]))))
    }
    /// Original six-float constructor with absolute pivots.
    pub fn new_with_pivot(from_x: f32, to_x: f32, from_y: f32, to_y: f32, x: f32, y: f32) -> Self {
        Self::new_with_pivot_types([from_x, to_x, from_y, to_y], 0, x, 0, y)
    }
    /// Original typed-pivot constructor. The four scales retain fromX/toX/fromY/toY
    /// order; type/value operands are unchanged, including unknown type integers.
    pub fn new_with_pivot_types(values: [f32; 4], x_type: i32, x: f32, y_type: i32, y: f32) -> Self {
        let mut scale = Scale::values(values);
        scale.pivots = [Description { kind: x_type, value: x }, Description { kind: y_type, value: y }];
        scale.initialize_pivot_point();
        Self(Arc::new(Animation::scale_value(scale)))
    }
    /// Same original complete Animation allocation for a platform holder.
    pub fn animation(&self) -> &Arc<Animation> { &self.0 }
    /// Original clone: new Animation/scratch objects, copied scales and shared Resources.
    pub fn clone_animation(&self) -> Self { Self(self.0.clone_animation()) }
}
impl std::ops::Deref for ScaleAnimation {
    type Target = Animation;
    fn deref(&self) -> &Animation { &self.0 }
}
