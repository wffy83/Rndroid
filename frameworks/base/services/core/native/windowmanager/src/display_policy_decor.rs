// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DisplayPolicy's ordinary add/remove/rotation decor-insets calculations.
//! The temporary layout uses the same InsetsState throughout the reverse window
//! traversal; it never changes the actual on-screen WindowState frames.
use super::*;

impl DisplayPolicy {
    pub(in crate::window_manager) fn simulate_layout_display_for_decor(&self, display_frames: &DisplayFrames)
        -> Result<i32, PlacementError> {
        TMP_CLIENT_FRAMES.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .attached_frame = None;
        let count = self.insets_source_windows_except_ime.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).len();
        for index in (0..count).rev() {
            let window = self.insets_source_windows_except_ime.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).get(index).cloned()
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            let window = window.outward_reference();
            let attributes = native_framework::native_window_manager_layout_params::WindowAttributesReference
                ::from_attributes(window.attributes.clone()).for_rotation(display_frames.rotation())?;
            let (state, unrestricted, cutout_safe) = display_frames.bar_geometry();
            let mode = window.windowing_mode_for_policy()?;
            let visible = window.requested_visible_types();
            let scale = window.global_scale_for_layout();
            let frame = {
                let mut layout = self.window_layout.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let mut frames = TMP_CLIENT_FRAMES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let state = state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                layout.compute_frames(attributes.attributes(), &state, cutout_safe, unrestricted,
                    mode, -1, -1, visible, scale, &mut frames)?;
                frames.frame
            };
            let providers = window.insets_source_providers_for_policy()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let count = providers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
            for index in (0..count).rev() {
                let provider = providers.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .values().nth(index).cloned()
                    .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
                let source = provider.create_simulated_source(display_frames, frame)?;
                state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).add_source(source);
            }
        }
        Ok(self.insets_source_windows_except_ime.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).len() as i32)
    }

    pub(in crate::window_manager) fn update_decor_insets_info(&self) -> Result<bool, CallbackFailure> {
        self.update_decor_insets_info_for_layout().map_err(PlacementError::into_callback_failure)
    }

    fn update_decor_insets_info_for_layout(&self) -> Result<bool, PlacementError> {
        let display = self.display.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let frames = display.display_frames_for_policy()?;
        let (rotation, width, height) = {
            let frames = frames.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let (_, unrestricted, _) = frames.bar_geometry();
            (frames.rotation(), unrestricted.width(), unrestricted.height())
        };
        let mut temporary = self.decor_insets.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).temporary.clone();
        temporary.update(&display, self, rotation, width, height)?;
        self.decor_insets.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .temporary = temporary.clone();
        let current = self.decor_insets_info(rotation, width, height)?;
        if temporary.config_frame == current.config_frame {
            if temporary.last_insets_source_count != current.last_insets_source_count {
                for index in (0..4).rev() {
                    if index == rotation { continue; }
                    let flip = (index + rotation) % 2 == 1;
                    let (width, height) = if flip { (height, width) } else { (width, height) };
                    let mut info = self.decor_insets.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner).by_rotation[index as usize].clone();
                    info.update(&display, self, index, width, height)?;
                    self.decor_insets.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .by_rotation[index as usize] = info;
                }
                self.decor_insets.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .by_rotation[rotation as usize] = temporary;
            }
            return Ok(false);
        }
        let mut decor = self.decor_insets.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        decor.invalidate();
        decor.by_rotation[rotation as usize] = temporary;
        Ok(true)
    }
}
