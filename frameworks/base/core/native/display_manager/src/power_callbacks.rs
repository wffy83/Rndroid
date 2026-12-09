// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original DisplayPowerCallbacks on the calling thread and identity.
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

pub trait DisplayPowerCallbacks: Send + Sync + 'static {
    fn on_state_changed(&self) -> Result<(), CallbackFailure>;
    fn on_proximity_positive(&self) -> Result<(), CallbackFailure>;
    fn on_proximity_negative(&self) -> Result<(), CallbackFailure>;
    fn on_display_state_change(&self, all_inactive: bool, all_off: bool) -> Result<(), CallbackFailure>;
    fn acquire_suspend_blocker(&self, name: &str) -> Result<(), CallbackFailure>;
    fn release_suspend_blocker(&self, name: &str) -> Result<(), CallbackFailure>;
}

/// Retains the same original PMS callback object.
#[derive(Clone)]
pub struct DisplayPowerCallbacksHandle(Arc<dyn DisplayPowerCallbacks>);

impl DisplayPowerCallbacksHandle {
    pub fn new(callbacks: Arc<dyn DisplayPowerCallbacks>) -> Self { Self(callbacks) }
    pub fn on_state_changed(&self) -> Result<(), CallbackFailure> {
        self.0.on_state_changed()
    }
    pub fn on_proximity_positive(&self) -> Result<(), CallbackFailure> {
        self.0.on_proximity_positive()
    }
    pub fn on_proximity_negative(&self) -> Result<(), CallbackFailure> {
        self.0.on_proximity_negative()
    }
    pub fn on_display_state_change(&self, inactive: bool, off: bool) -> Result<(), CallbackFailure> {
        self.0.on_display_state_change(inactive, off)
    }
    pub fn acquire_suspend_blocker(&self, name: &str) -> Result<(), CallbackFailure> {
        self.0.acquire_suspend_blocker(name)
    }
    pub fn release_suspend_blocker(&self, name: &str) -> Result<(), CallbackFailure> {
        self.0.release_suspend_blocker(name)
    }
}
