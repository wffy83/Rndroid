// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! DisplayRotationReversionController's original per-display field allocation.

use crate::window_manager::display_content::DisplayContent;
use native_framework::native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, Weak};

#[allow(dead_code)]
pub(in crate::window_manager) struct DisplayRotationReversionController {
    display: Weak<DisplayContent>,
    state: Mutex<State>,
}
struct State {
    user_rotation_overridden: i32,
    user_rotation_mode_overridden: i32,
    slots: [bool; 3],
}

#[allow(dead_code)]
impl DisplayRotationReversionController {
    pub(in crate::window_manager) fn new(display: &Arc<DisplayContent>) -> Self {
        Self {
            display: Arc::downgrade(display),
            state: Mutex::new(State { user_rotation_overridden: -1,
            user_rotation_mode_overridden: 0,
            slots: [false; 3] }),
        }
    }

    pub(in crate::window_manager) fn is_rotation_reversion_enabled(&self) -> Result<bool, CallbackFailure> {
        let display = self.display.upgrade().ok_or_else(|| crate::window_manager::display_area::ordering_failure(
            "Rotation reversion DisplayContent retired"))?;
        if display.has_rotation_compat_policy() { return Ok(true); }
        if display.display_rotation_for_configuration().map_err(crate::window_manager::display_area::ordering_failure)?
            .has_fold_controller() { return Ok(true); }
        display.get_ignore_orientation_request()
    }

    pub(in crate::window_manager) fn slots_copy(&self) -> [bool; 3] {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).slots
    }

    pub(in crate::window_manager) fn update_for_no_sensor_override(&self) -> Result<(), CallbackFailure> {
        let active = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).slots[0];
        let display = self.display.upgrade().ok_or_else(|| crate::window_manager::display_area::ordering_failure(
            "Rotation reversion DisplayContent retired"))?;
        let no_sensor = display.top_fullscreen_activity_has_no_sensor_orientation()?;
        if !active {
            if no_sensor {
                let any_override = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .slots.iter().any(|slot| *slot);
                if !any_override {
                    let mode = display.display_rotation_for_configuration()
                        .map_err(crate::window_manager::display_area::ordering_failure)?.user_rotation_mode();
                    self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .user_rotation_mode_overridden = mode;
                    let rotation = display.display_rotation_for_configuration()
                        .map_err(crate::window_manager::display_area::ordering_failure)?.user_rotation();
                    self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .user_rotation_overridden = rotation;
                }
                self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).slots[0] = true;
            }
        } else if !no_sensor {
            self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).slots[0] = false;
            if self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .slots.iter().any(|slot| *slot) { return Ok(()); }
            if display.display_rotation_for_configuration().map_err(crate::window_manager::display_area::ordering_failure)?
                .is_rotation_frozen()? {
                let (mode, rotation) = {
                    let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    (state.user_rotation_mode_overridden, state.user_rotation_overridden)
                };
                display.display_rotation_for_configuration().map_err(crate::window_manager::display_area::ordering_failure)?
                    .set_user_rotation_on_default_display(mode, rotation)?;
            }
        }
        Ok(())
    }
}
