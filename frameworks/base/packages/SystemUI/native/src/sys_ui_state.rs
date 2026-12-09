// Copyright (C) 2019 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! The original default-display SysUiState, shared by navigation and Overview.
use crate::settings::display_tracker::DisplayTracker;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, PoisonError};

pub trait Callback: Send + Sync {
    fn on_system_ui_state_changed(&self, flags: i32) -> Result<(), CallbackFailure>;
}

#[derive(Default)]
struct State {
    flags: i32,
    to_set: i32,
    to_clear: i32,
    callbacks: Vec<Arc<dyn Callback>>,
}

/// Staging, commit and callback delivery follow the original MAIN owners.
pub struct SysUiState {
    display_tracker: Arc<DisplayTracker>,
    state: Mutex<State>,
}

impl SysUiState {
    pub(crate) fn new(display_tracker: Arc<DisplayTracker>) -> Arc<Self> {
        Arc::new(Self { display_tracker, state: Mutex::new(State::default()) })
    }

    pub fn flags(&self) -> i32 {
        self.state.lock().unwrap_or_else(PoisonError::into_inner).flags
    }

    pub fn add_callback(&self, callback: Arc<dyn Callback>) -> Result<(), CallbackFailure> {
        let flags = {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            state.callbacks.push(callback.clone());
            state.flags
        };
        callback.on_system_ui_state_changed(flags)
    }

    pub fn remove_callback(&self, callback: &Arc<dyn Callback>) {
        let removed = {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            state.callbacks.iter().position(|value| Arc::ptr_eq(value, callback))
                .map(|index| state.callbacks.remove(index))
        };
        drop(removed);
    }

    pub fn set_flag(&self, flag: i32, enabled: bool) -> &Self {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if enabled {
            state.to_set |= flag;
        } else {
            state.to_clear |= flag;
        }
        self
    }

    pub fn commit_update(&self, display: i32) -> Result<(), CallbackFailure> {
        if display == self.display_tracker.default_display_id() {
            let (old, next, callbacks) = {
                let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
                let next = (state.flags | state.to_set) & !state.to_clear;
                (state.flags, next, state.callbacks.clone())
            };
            if next != old {
                // The original callback sees the old value if it calls getFlags again.
                for callback in callbacks {
                    callback.on_system_ui_state_changed(next)?;
                }
                self.state.lock().unwrap_or_else(PoisonError::into_inner).flags = next;
            }
        } else {
            native_log_output::warning(native_log_output::MAIN, "SysUiState",
                &format!("Ignoring flag update for display: {display}"));
        }
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.to_set = 0;
        state.to_clear = 0;
        Ok(())
    }
}
