// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original ColorDisplayServiceInternal registration and callbacks.
use super::Result;
use native_framework::native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Weak};

pub type ColorResult<T> = Result<T>;

pub trait WhiteBalanceCallback: Send + Sync {
    fn changed(&self, active: bool) -> ColorResult<()>;
}

pub trait ReduceBrightColorsCallback: Send + Sync {
    fn activation_changed(&self, active: bool, user_initiated: bool) -> ColorResult<()>;
    fn strength_changed(&self, strength: i32) -> ColorResult<()>;
}

#[derive(Clone)]
pub struct WhiteBalanceListener(Arc<dyn WhiteBalanceCallback>);

impl WhiteBalanceListener {
    pub fn new(callback: Arc<dyn WhiteBalanceCallback>) -> Self {
        Self(callback)
    }

    pub fn changed(&self, active: bool) -> ColorResult<()> {
        self.0.changed(active).map_err(|error| CallbackFailure::from_boxed(error).into())
    }
}

#[derive(Clone)]
pub struct ReduceBrightColorsListener(Arc<dyn ReduceBrightColorsCallback>);

impl ReduceBrightColorsListener {
    pub fn new(callback: Arc<dyn ReduceBrightColorsCallback>) -> Self {
        Self(callback)
    }

    pub fn activation_changed(&self, active: bool, user: bool) -> ColorResult<()> {
        self.0.activation_changed(active, user).map_err(|error| CallbackFailure::from_boxed(error).into())
    }

    pub fn strength_changed(&self, strength: i32) -> ColorResult<()> {
        self.0.strength_changed(strength).map_err(|error| CallbackFailure::from_boxed(error).into())
    }
}

pub trait ColorTransformController: Send + Sync {
    fn apply_app_saturation(&self, matrix: &[f32; 9], translation: &[f32; 3]) -> ColorResult<()>;
}

/// Display keeps the original weak ActivityRecord callback.
#[derive(Clone)]
pub struct ColorTransformControllerRef(Weak<dyn ColorTransformController>);

impl ColorTransformControllerRef {
    pub fn new(callback: &Arc<dyn ColorTransformController>) -> Self {
        Self(Arc::downgrade(callback))
    }

    pub fn is_live(&self) -> bool {
        self.0.strong_count() != 0
    }

    pub fn apply(
        &self,
        matrix: &[f32; 9],
        translation: &[f32; 3],
    ) -> std::result::Result<Option<()>, CallbackFailure> {
        let Some(callback) = self.0.upgrade() else { return Ok(None); };
        callback.apply_app_saturation(matrix, translation)
            .map(Some)
            .map_err(CallbackFailure::from_boxed)
    }
}
