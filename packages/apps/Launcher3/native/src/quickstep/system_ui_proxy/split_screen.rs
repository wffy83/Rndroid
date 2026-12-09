// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

use super::SystemUiProxy;
use crate::quickstep::top_task_tracker::TopTaskTracker;
use native_handler_runtime::CallbackFailure;
use native_shell_split_screen_wire as wire;
use std::sync::{Arc, PoisonError};

impl SystemUiProxy {
    pub(in crate::quickstep) fn register_split_screen_listener(&self,
        listener: Option<&Arc<TopTaskTracker>>) -> Result<(), CallbackFailure> {
        let endpoint = self.fields.lock().unwrap_or_else(PoisonError::into_inner).split_screen.clone();
        if let Some(endpoint) = endpoint {
            let binder = listener.map(|listener| listener.as_binder()).transpose()?;
            if let Err(error) = wire::update_listener(&endpoint, binder.as_ref(), true) {
                if !error.remote_exception {
                    return Err(error.failure);
                }
                native_log_output::warning(native_log_output::MAIN, "SystemUiProxy",
                    "Failed call registerSplitScreenListener");
            }
        }
        let retired = std::mem::replace(
            &mut self.fields.lock().unwrap_or_else(PoisonError::into_inner).split_screen_listener,
            listener.cloned(),
        );
        drop(retired);
        Ok(())
    }

    pub(super) fn restore_split_screen_listener(&self) -> Result<(), CallbackFailure> {
        let listener = self.fields.lock().unwrap_or_else(PoisonError::into_inner).split_screen_listener.clone();
        self.register_split_screen_listener(listener.as_ref())
    }
}
