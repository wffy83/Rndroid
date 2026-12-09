// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Framework DeviceStateManager.FoldStateListener's constructor and state callback.

use crate::native_device_state_framework::DeviceStateCallback;
use std::error::Error;
use std::sync::{Arc, Mutex};

type CallbackResult = Result<(), Box<dyn Error + Send + Sync>>;
type OriginalResult = Result<(), native_handler_runtime::CallbackFailure>;
mod resource_ids { include!(concat!(env!("OUT_DIR"), "/device_state_resource_ids.rs")); }
enum Delegate {
    Existing(Box<dyn Fn(bool) -> CallbackResult + Send + Sync>),
    Original(Box<dyn Fn(bool) -> OriginalResult + Send + Sync>),
}

/// The Context's folded-state resource is captured at construction. The same callback is
/// retained by DeviceStateManagerGlobal and only notifies when the folded boolean changes.
pub struct FoldStateListener {
    folded_device_states: Vec<i32>,
    last_result: Mutex<Option<bool>>,
    delegate: Delegate,
}

impl FoldStateListener {
    /// Invokes the caller's `Context.getResources().getIntArray(config_foldedDeviceStates)`
    /// at the original constructor position, before callback registration.
    pub fn new(load_folded_states: impl FnOnce() -> Result<Vec<i32>, String>,
        delegate: impl Fn(bool) -> CallbackResult + Send + Sync + 'static)
        -> Result<Arc<Self>, String> {
        Ok(Arc::new(Self {
            folded_device_states: load_folded_states()?,
            last_result: Mutex::new(None),
            delegate: Delegate::Existing(Box::new(delegate)),
        }))
    }

    /// Original Context-specific resource read and owned Throwable path. The
    /// folded-state array and nullable lastResult stay in this shared Frame owner.
    pub fn new_original(load_folded_states: impl FnOnce(u32) -> Result<Vec<i32>, native_handler_runtime::CallbackFailure>,
        delegate: impl Fn(bool) -> OriginalResult + Send + Sync + 'static)
        -> Result<Arc<Self>, native_handler_runtime::CallbackFailure> {
        let folded_device_states = load_folded_states(resource_ids::CONFIG_FOLDEDDEVICESTATES)?;
        Ok(Arc::new(Self { folded_device_states, last_result: Mutex::new(None),
            delegate: Delegate::Original(Box::new(delegate)) }))
    }

    fn update(&self, state: i32) -> Option<bool> {
        let folded = self.folded_device_states.contains(&state);
        let mut last = self.last_result.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if last.as_ref() == Some(&folded) { return None; }
        // Java commits lastResult before invoking the nullable delegate, including failure.
        *last = Some(folded);
        Some(folded)
    }

    /// Original nullable `getFolded()` result, retained after a delegate failure.
    pub fn folded(&self) -> Option<bool> {
        *self.last_result.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl DeviceStateCallback for FoldStateListener {
    fn on_state_changed(&self, state: i32) -> CallbackResult {
        let Some(folded) = self.update(state) else { return Ok(()); };
        match &self.delegate {
            Delegate::Existing(delegate) => delegate(folded),
            Delegate::Original(delegate) => delegate(folded).map_err(|failure| Box::new(failure) as Box<dyn Error + Send + Sync>),
        }
    }
    fn on_state_changed_original(&self, state: i32) -> OriginalResult {
        let Some(folded) = self.update(state) else { return Ok(()); };
        match &self.delegate {
            Delegate::Existing(delegate) => delegate(folded).map_err(native_handler_runtime::CallbackFailure::from_boxed),
            Delegate::Original(delegate) => delegate(folded),
        }
    }
}
