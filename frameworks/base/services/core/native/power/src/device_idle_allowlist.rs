// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Staged PowerManagerService state reached by DeviceIdle verification allowlisting.
//!
//! The current path only publishes permanent and temporary appId arrays while Power is not in an
//! idle mode. API 34 therefore records the arrays and performs no wake-lock transition. The later
//! Power domain must carry this exact state into its existing `NativePowerAuthority`; no second
//! instance may be composed.

#![allow(missing_docs)]

use std::sync::{Arc, Mutex, MutexGuard};

const PER_USER_RANGE: i32 = 100_000;

#[derive(Default)]
struct State {
    permanent_app_ids: Vec<i32>,
    temporary_app_ids: Vec<i32>,
}

/// The single staged Power owner for DeviceIdle's verification allowlist path.
#[derive(Clone, Default)]
pub struct NativePowerDeviceIdleAllowlistOwner {
    state: Arc<Mutex<State>>,
}

impl NativePowerDeviceIdleAllowlistOwner {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_device_idle_allowlist(&self, app_ids: &[i32]) -> Result<(), String> {
        validate_app_ids(app_ids)?;
        self.lock_state().permanent_app_ids = app_ids.to_vec();
        Ok(())
    }

    pub fn set_device_idle_temp_allowlist(&self, app_ids: &[i32]) -> Result<(), String> {
        validate_app_ids(app_ids)?;
        self.lock_state().temporary_app_ids = app_ids.to_vec();
        Ok(())
    }

    fn lock_state(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

fn validate_app_ids(app_ids: &[i32]) -> Result<(), String> {
    if app_ids
        .iter()
        .any(|app_id| *app_id < 0 || *app_id >= PER_USER_RANGE)
    {
        return Err("Power DeviceIdle allowlist contains an invalid appId".to_owned());
    }
    if app_ids.windows(2).any(|pair| pair[0] >= pair[1]) {
        return Err("Power DeviceIdle allowlist appIds are not strictly sorted".to_owned());
    }
    Ok(())
}
