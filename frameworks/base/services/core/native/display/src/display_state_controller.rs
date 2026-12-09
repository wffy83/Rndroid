// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/display/state/DisplayStateController.java
// Copyright (C) 2022 The Android Open Source Project

//! Original display.state.DisplayStateController; policy first, proximity second, enable/transition last.
#![allow(missing_docs)]
use crate::display_service::{proximity_state_controller::ProximityStateController, display_device_config::Result};
use std::sync::{Arc, Mutex};
pub struct DisplayStateController {
    proximity: Arc<ProximityStateController>,
    perform_screen_off_transition: Mutex<bool>,
}
impl DisplayStateController {
    pub fn new(proximity: Arc<ProximityStateController>) -> Self {
        Self { proximity, perform_screen_off_transition: Mutex::new(false) }
    }
    pub fn update(&self, policy: i32, doze_screen_state: i32, use_proximity: bool,
        enabled: bool, in_transition: bool) -> Result<i32> {
        *self.perform_screen_off_transition.lock().unwrap_or_else(|e| e.into_inner()) = false;
        let mut state = match policy {
            0 => { *self.perform_screen_off_transition.lock().unwrap_or_else(|e| e.into_inner()) = true; 1 },
            1 => if doze_screen_state != 0 { doze_screen_state } else { 3 },
            _ => 2,
        };
        self.proximity.update(use_proximity, state)?;
        if !enabled || in_transition || self.proximity.screen_off_because_of_proximity() { state = 1; }
        Ok(state)
    }
    pub fn should_perform_screen_off_transition(&self) -> bool {
        *self.perform_screen_off_transition.lock().unwrap_or_else(|e| e.into_inner())
    }
}
