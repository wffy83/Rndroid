// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original BaseActivityInterface task/grid geometry. The same live profile
//! fields are read at each original call; no Recents-specific DP snapshot/cache.
use crate::{
    config::feature_flags::FeatureFlags, device_profile::DeviceProfile,
    quickstep::util::recents_oriented_state::Handler,
};
use native_application_client::InwardApplicationContext;
use native_handler_runtime::CallbackFailure;
use native_view_client::ConstructorContext;
pub struct BaseActivityInterface<S=crate::launcher_state::LauncherState> {
    pub rotation_supported: bool,
    pub target_state: S,
    pub background_state: S,
}
impl<S> BaseActivityInterface<S>{
    /// Original generic superclass constructor, shared by both concrete
    /// interfaces. Rust's type parameter replaces only Java generic erasure.
    pub fn with_states(rotation_supported:bool,target_state:S,background_state:S)->Self{
        Self{rotation_supported,target_state,background_state}
    }
}
impl BaseActivityInterface {
    pub fn launcher() -> Self {
        Self::with_states(true,crate::launcher_state::LauncherState::Overview,
            crate::launcher_state::LauncherState::BackgroundApp)
    }
    fn claimed_space(
        dp: &DeviceProfile,
        app: &InwardApplicationContext,
    ) -> Result<i32, CallbackFailure> {
        let above = if dp.is_tablet && FeatureFlags::enable_grid_only_overview(app)? {
            0
        } else {
            dp.overview_actions_top_margin_px
                .wrapping_add(dp.overview_actions_height)
        };
        let below = if dp.is_taskbar_present {
            dp.taskbar_height
                .wrapping_add(dp.taskbar_bottom_margin.wrapping_mul(2))
        } else {
            dp.insets()[3]
        };
        Ok(above.wrapping_add(below))
    }
    pub fn task_dimension(
        app: &InwardApplicationContext,
        dp: &DeviceProfile,
    ) -> Result<[f32; 2], CallbackFailure> {
        let mut result = [dp.width_px as f32, dp.height_px as f32];
        if dp.is_tablet
            && !crate::util::display_controller::DisplayController::is_transient_taskbar(app)?
        {
            result[1] -= dp.taskbar_height as f32;
        }
        Ok(result)
    }
    pub fn calculate_grid_size(
        &self,
        dp: &DeviceProfile,
        app: &InwardApplicationContext,
    ) -> Result<[i32; 4], CallbackFailure> {
        let insets = dp.insets();
        let (top, side) = {
            let layout = dp.layout();
            (
                layout.overview_task_thumbnail_top_margin_px,
                layout.overview_grid_side_margin,
            )
        };
        let bottom = Self::claimed_space(dp, app)?;
        Ok([
            insets[0].max(side),
            insets[1].wrapping_add(top),
            dp.width_px.wrapping_sub(insets[2].max(side)),
            dp.height_px.wrapping_sub(insets[3].max(bottom)),
        ])
    }
    pub fn calculate_task_size(
        &self,
        context: &ConstructorContext,
        app: &InwardApplicationContext,
        dp: &DeviceProfile,
        orientation: Handler,
    ) -> Result<[i32; 4], CallbackFailure> {
        if dp.is_tablet {
            if FeatureFlags::enable_grid_only_overview(app)? {
                self.calculate_grid_task_size(context, app, dp, orientation)
            } else {
                self.calculate_focus_task_size(context, app, dp)
            }
        } else {
            let resources = context
                .resources()?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let max = resources
                .float(crate::r::DIMEN_OVERVIEW_MAX_SCALE)
                .map_err(|error| error.into_callback_failure())?;
            let (margin, top) = {
                let layout = dp.layout();
                (
                    layout.overview_task_margin_px,
                    layout.overview_task_thumbnail_top_margin_px,
                )
            };
            let bottom = Self::claimed_space(dp, app)?;
            let horizontal = resources
                .dimension(crate::r::DIMEN_OVERVIEW_MINIMUM_NEXT_PREV_SIZE)
                .map_err(|error| error.into_callback_failure())?
                .wrapping_add(margin);
            let insets = dp.insets();
            self.fit(
                app,
                dp,
                [
                    insets[0].wrapping_add(horizontal),
                    insets[1].wrapping_add(top),
                    dp.width_px.wrapping_sub(insets[2]).wrapping_sub(horizontal),
                    dp.height_px.wrapping_sub(insets[3]).wrapping_sub(bottom),
                ],
                max,
            )
        }
    }
    pub fn calculate_focus_task_size(
        &self,
        context: &ConstructorContext,
        app: &InwardApplicationContext,
        dp: &DeviceProfile,
    ) -> Result<[i32; 4], CallbackFailure> {
        let resources = context
            .resources()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let max = resources
            .float(crate::r::DIMEN_OVERVIEW_MAX_SCALE)
            .map_err(|error| error.into_callback_failure())?;
        let grid = self.calculate_grid_size(dp, app)?;
        self.fit(app, dp, grid, max)
    }
    fn fit(
        &self,
        app: &InwardApplicationContext,
        dp: &DeviceProfile,
        potential: [i32; 4],
        max: f32,
    ) -> Result<[i32; 4], CallbackFailure> {
        let task = Self::task_dimension(app, dp)?;
        let scale = java_min(
            java_min(
                potential[2].wrapping_sub(potential[0]) as f32 / task[0],
                potential[3].wrapping_sub(potential[1]) as f32 / task[1],
            ),
            max,
        );
        let width = native_java_math_sdk::round_float(scale * task[0]);
        let height = native_java_math_sdk::round_float(scale * task[1]);
        let left = potential[0]
            .wrapping_add(potential[2].wrapping_sub(potential[0]).wrapping_sub(width) / 2);
        let top = potential[1]
            .wrapping_add(potential[3].wrapping_sub(potential[1]).wrapping_sub(height) / 2);
        Ok([
            left,
            top,
            left.wrapping_add(width),
            top.wrapping_add(height),
        ])
    }
    pub fn calculate_grid_task_size(
        &self,
        context: &ConstructorContext,
        app: &InwardApplicationContext,
        dp: &DeviceProfile,
        orientation: Handler,
    ) -> Result<[i32; 4], CallbackFailure> {
        let resources = context
            .resources()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let potential = if FeatureFlags::enable_grid_only_overview(app)? {
            self.calculate_grid_size(dp, app)?
        } else {
            self.calculate_focus_task_size(context, app, dp)?
        };
        let (top, spacing) = {
            let layout = dp.layout();
            (
                layout.overview_task_thumbnail_top_margin_px,
                layout.overview_row_spacing,
            )
        };
        let row_height = potential[3]
            .wrapping_sub(potential[1])
            .wrapping_add(top)
            .wrapping_sub(spacing) as f32
            / 2.0;
        let task = Self::task_dimension(app, dp)?;
        let scale = (row_height - top as f32) / task[1];
        let width = native_java_math_sdk::round_float(scale * task[0]);
        let height = native_java_math_sdk::round_float(scale * task[1]);
        let rtl = crate::utilities::Utilities::is_rtl(&resources)?;
        let recents_rtl = if orientation == Handler::Seascape {
            rtl
        } else {
            !rtl
        };
        let left = if recents_rtl {
            potential[2].wrapping_sub(width)
        } else {
            potential[0]
        };
        Ok([
            left,
            potential[1],
            left.wrapping_add(width),
            potential[1].wrapping_add(height),
        ])
    }
    pub fn fullscreen_pivot(
        app: &InwardApplicationContext,
        dp: &DeviceProfile,
        task: [i32; 4],
    ) -> Result<[f32; 2], CallbackFailure> {
        let dimension = Self::task_dimension(app, dp)?;
        let scale = java_min(
            dimension[0] / task[2].wrapping_sub(task[0]) as f32,
            dimension[1] / task[3].wrapping_sub(task[1]) as f32,
        );
        if scale == 1.0 {
            Ok([
                task[0].wrapping_add(task[2]) >> 1,
                task[1].wrapping_add(task[3]) >> 1,
            ]
            .map(|v| v as f32))
        } else {
            let factor = scale / (scale - 1.0);
            Ok([task[0] as f32 * factor, task[1] as f32 * factor])
        }
    }
}
fn java_min(a: f32, b: f32) -> f32 {
    if a.is_nan() || b.is_nan() {
        f32::NAN
    } else {
        a.min(b)
    }
}
