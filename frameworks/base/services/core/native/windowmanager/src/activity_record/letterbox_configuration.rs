// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ActivityRecord's fixed-orientation and aspect-ratio configuration, on the WMS owner.

use super::{configuration_phase, record_boundary, ActivityRecord, CallbackFailure,
    Configuration, ConfigurationFieldAccess, ConfigurationMember, ConfigurationMemberFields,
    DisplayAreaObject, DisplayContent, LetterboxUiController, Rect, SurfaceControl, Task};
use native_framework::native_display_info::DisplayInfo;
use std::sync::{Arc, atomic::Ordering};

const ASPECT_RATIO_ROUNDING_TOLERANCE: f32 = 0.005;
const DEFAULT_MULTI_WINDOW_ASPECT_RATIO: f32 = 1.01;

fn orientation(bounds: Rect) -> i32 {
    if bounds.width() > bounds.height() { 2 } else { 1 }
}

fn non_filling_organized_fragment(task: Option<&Arc<Task>>) -> Result<bool, CallbackFailure> {
    let Some(task) = task else { return Ok(false); };
    let Some(fragment) = task.organized_fragment_for_configuration()? else { return Ok(false); };
    Ok(!fragment.fills_parent_for_configuration()?)
}

impl ActivityRecord {
    pub(super) fn fixed_rotation_configuration_display_info(&self) -> Result<Option<DisplayInfo>, CallbackFailure> {
        Ok(self.fixed_rotation_transform_state()?.and_then(|state| {
            let state = state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.is_transforming.then(|| state.display_info.clone())
        }))
    }

    pub(super) fn resolve_fixed_orientation_configuration(&self, task: Option<&Arc<Task>>,
        resolved: &dyn ConfigurationFieldAccess, parent: &dyn ConfigurationFieldAccess,
        fixed_display: Option<&DisplayInfo>) -> Result<(), CallbackFailure> {
        let (bounds, parent_mode, parent_orientation) = configuration_phase::read_configuration(parent,
            |fields| (fields.window.bounds, fields.window.windowing_mode, fields.orientation))?;
        let display = self.display_for_record_nullable()?;
        let stable_bounds = self.stable_bounds_for_unrespected_orientation(task, display.as_deref(),
            bounds, fixed_display)?;
        if stable_bounds.is_none() && self.handles_orientation_change(self.override_orientation_for_parent()?)? {
            return Ok(());
        }
        if non_filling_organized_fragment(task)? { return Ok(()); }
        let requested = self.requested_configuration_orientation_for_launch(false)?;
        let eligible = requested != 0 && requested != parent_orientation;
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .eligible_for_fixed_orientation_letterbox = eligible;
        if !eligible && (requested == 0 || stable_bounds.is_none()) { return Ok(()); }
        let compat = self.compat_display_insets()?;
        if compat.as_ref().is_some_and(|insets| !insets.is_in_fixed_orientation_letterbox) { return Ok(()); }
        let inset_bounds = match stable_bounds {
            Some(stable) => stable,
            None => configuration_phase::read_configuration(parent, |fields| fields.window.app_bounds)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?,
        };
        let (containing, containing_app) = fixed_orientation_container(requested, bounds, inset_bounds);
        let old = configuration_phase::read_configuration(resolved, |fields| fields.window.bounds)?;
        resolved.with_configuration_fields(&mut |fields| fields.window.bounds = containing)?;

        let suggested = LetterboxUiController::fixed_orientation_aspect_ratio(self, display.as_deref())?;
        let default_multi_window = match display.as_ref() {
            Some(display) => !matches!(parent_mode, 0 | 1) && !display.get_ignore_orientation_request()?,
            None => false,
        };
        let desired = if default_multi_window { DEFAULT_MULTI_WINDOW_ASPECT_RATIO }
            else if suggested > 1.0 { suggested }
            else { Self::aspect_ratio_of_bounds(bounds) };
        let restricted = self.apply_aspect_ratio(task, containing_app, containing, desired)?;
        self.is_aspect_ratio_applied.store(restricted.is_some(), Ordering::Relaxed);
        let final_bounds = restricted.unwrap_or(containing);
        resolved.with_configuration_fields(&mut |fields| fields.window.bounds = final_bounds)?;
        if let Some(compat) = compat {
            let rotation = configuration_phase::read_configuration(parent, |fields| fields.window.rotation)?;
            let (width, height) = if matches!(rotation, 1 | 3) { (compat.height, compat.width) }
                else { (compat.width, compat.height) };
            if final_bounds.width() != width || final_bounds.height() != height {
                resolved.with_configuration_fields(&mut |fields| fields.window.bounds = old)?;
                return Ok(());
            }
            return Err(record_boundary("TaskFragment resource overrides with CompatDisplayInsets are not paired"));
        }
        task.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .compute_config_resource_overrides(resolved, parent, None)?;
        *self.letterbox_bounds_for_fixed_orientation_and_aspect_ratio.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(final_bounds);
        Ok(())
    }

    fn stable_bounds_for_unrespected_orientation(&self, task: Option<&Arc<Task>>, display: Option<&DisplayContent>,
        bounds: Rect, fixed_display: Option<&DisplayInfo>) -> Result<Option<Rect>, CallbackFailure> {
        let Some(display) = display else { return Ok(None); };
        let requested = self.requested_configuration_orientation_for_launch(false)?;
        if requested == 0 { return Ok(None); }
        let info = match fixed_display {
            Some(info) => info.clone(),
            None => display.display_info_for_policy().map_err(record_boundary)?,
        };
        let (_, stable) = task.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .calculate_inset_frames(bounds, &info)?;
        let stable_orientation = orientation(stable);
        Ok((stable_orientation != orientation(bounds) && stable_orientation != requested).then_some(stable))
    }

    pub(super) fn resolve_aspect_ratio_restriction(&self, task: Option<&Arc<Task>>, resolved: &dyn ConfigurationFieldAccess,
        parent: &dyn ConfigurationFieldAccess, fixed_display: Option<&DisplayInfo>) -> Result<(), CallbackFailure> {
        let (bounds, app) = configuration_phase::read_configuration(parent,
            |fields| (fields.window.bounds, fields.window.app_bounds))?;
        let restriction = self.apply_aspect_ratio(task, app.unwrap_or_default(), bounds, 0.0)?;
        self.is_aspect_ratio_applied.store(restriction.is_some(), Ordering::Relaxed);
        if let Some(restriction) = restriction {
            resolved.with_configuration_fields(&mut |fields| fields.window.bounds = restriction)?;
        }
        let resolved_bounds = configuration_phase::read_configuration(resolved, |fields| fields.window.bounds)?;
        if !resolved_bounds.is_empty() && resolved_bounds != bounds {
            task.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .compute_config_resource_overrides(resolved, parent, fixed_display)?;
        }
        Ok(())
    }

    fn apply_aspect_ratio(&self, task: Option<&Arc<Task>>, app: Rect, container: Rect, desired: f32)
        -> Result<Option<Rect>, CallbackFailure> {
        if self.has_inherited_letterbox_behavior()? {
            return Err(record_boundary("Inherited max aspect ratio projection is not paired"));
        }
        let maximum = self.info_value().activity_max_aspect_ratio;
        let root = task.map(Task::root_task_for_launch_ticks).transpose().map_err(record_boundary)?;
        let minimum = self.min_aspect_ratio()?;
        let full = ConfigurationMemberFields::new(self, ConfigurationMember::Full);
        if task.is_none() || root.is_none() || (maximum < 1.0 && minimum < 1.0 && desired < 1.0)
            || configuration_phase::read_configuration(&full, |fields| fields.ui_mode & 0xf == 7)?
            || non_filling_organized_fragment(task)? {
            return Ok(None);
        }

        let ratio = Self::aspect_ratio_of_bounds(app);
        let desired = if desired < 1.0 { ratio } else { desired };
        let desired = if maximum >= 1.0 && desired > maximum { maximum }
            else if minimum >= 1.0 && desired < minimum { minimum } else { desired };
        let (mut width, mut height) = (app.width(), app.height());
        if ratio - desired > ASPECT_RATIO_ROUNDING_TOLERANCE {
            if width < height { height = (width as f32 * desired + 0.5) as i32; }
            else { width = (height as f32 * desired + 0.5) as i32; }
        } else if desired - ratio > ASPECT_RATIO_ROUNDING_TOLERANCE {
            let adjust_width = match self.requested_configuration_orientation_for_launch(false)? {
                1 => true,
                2 => false,
                _ => width < height,
            };
            if adjust_width { width = (height as f32 / desired + 0.5) as i32; }
            else { height = (width as f32 / desired + 0.5) as i32; }
        }
        if app.width() <= width && app.height() <= height { return Ok(None); }
        let mut out = Rect { left: app.left, top: app.top, right: app.left.wrapping_add(width),
            bottom: app.top.wrapping_add(height) };
        if out.right >= app.right {
            out.left = container.left;
            out.right = container.right;
        }
        if out.bottom >= app.bottom {
            out.top = container.top;
            out.bottom = container.bottom;
        }
        Ok(Some(out))
    }

    pub(in crate::window_manager) fn aspect_ratio_of_bounds(bounds: Rect) -> f32 {
        let (width, height) = (bounds.width(), bounds.height());
        if width == 0 || height == 0 { 0.0 } else { width.max(height) as f32 / width.min(height) as f32 }
    }

    pub(in crate::window_manager) fn orientation_for_letterbox_reachability(&self) -> Result<i32, CallbackFailure> {
        if self.has_inherited_letterbox_behavior()? {
            return Err(record_boundary("Inherited letterbox reachability orientation is not paired"));
        }
        self.requested_configuration_orientation_for_launch(false)
    }

    pub(in crate::window_manager) fn retained_for_letterbox(&self) -> Result<Arc<Self>, CallbackFailure> {
        self.color_controller.record.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    pub(in crate::window_manager) fn letterbox_for_layout(&self) -> Result<Arc<LetterboxUiController>, CallbackFailure> {
        self.prefix.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .map(|prefix| prefix.letterbox.clone()).ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    pub(in crate::window_manager) fn create_letterbox_background_surface(&self, name: &str)
        -> Result<Arc<SurfaceControl>, CallbackFailure> {
        let service = self.service_for_window_layout()?;
        let display = self.display_for_record()?;
        let parent = self.surface_control().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut builder = display.make_policy_child_surface_builder(&service)
            .map_err(|error| error.into_callback_failure())?;
        builder.set_parent(parent).set_name(name).set_hidden(true).set_color_layer()
            .set_callsite("LetterboxSurface.createSurface").build().map_err(|error| error.into_callback_failure())
    }

    pub(in crate::window_manager) fn letterbox_placement(&self, task: &Arc<Task>)
        -> Result<(Rect, (i32, i32), Arc<SurfaceControl>), CallbackFailure> {
        let (origin, parent) = if self.is_in_letterbox_animation()? {
            (task.position_for_letterbox()?, task.surface_control())
        } else {
            (self.with_container_for_removal(crate::window_manager::transition_participants::position)?, self.surface_control())
        };
        let rotated = self.fixed_rotation_transform_state()?.and_then(|state| {
            let state = state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.is_transforming.then_some(state.rotated_override_configuration.window.bounds)
        });
        let outer = match rotated {
            Some(bounds) => bounds,
            None if !matches!(self.windowing_mode_for_visibility().map_err(record_boundary)?, 0 | 1) => {
                task.configuration_pair().map_err(record_boundary)?.0.window.bounds
            }
            None => {
                let root = task.root_task_for_launch_ticks().map_err(record_boundary)?;
                root.parent_for_ordering().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .configuration_pair().map_err(record_boundary)?.0.window.bounds
            }
        };
        Ok((outer, origin, parent.ok_or_else(native_throwable_sdk::null_pointer_failure)?))
    }

    pub(in crate::window_manager) fn letterbox_reachability_configuration(&self) -> Result<(Rect, Configuration), CallbackFailure> {
        let config = self.parent_for_ordering().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .configuration_pair().map_err(record_boundary)?.0;
        let scaled = *self.size_compat_bounds.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let bounds = match scaled {
            Some(bounds) => bounds,
            None => self.with_container_for_removal(|container| container.resolved_override_configuration().window.bounds)?,
        };
        Ok((bounds, config))
    }

    pub(in crate::window_manager) fn recompute_configuration_for_letterbox(&self) -> Result<(), CallbackFailure> {
        if let Some(opaque) = self.letterbox_for_layout()?.first_opaque_activity_beneath() {
            return opaque.recompute_configuration_for_letterbox();
        }
        let parent = self.parent_for_ordering().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let fields = parent.configuration_source_for_tree(ConfigurationMember::Full)?;
        self.on_configuration_changed(&fields)
    }

    pub(super) fn update_resolved_bounds_position(&self, task: Option<&Arc<Task>>, resolved: &dyn ConfigurationFieldAccess,
        parent: &dyn ConfigurationFieldAccess) -> Result<(), CallbackFailure> {
        let screen = configuration_phase::read_configuration(resolved, |fields| fields.window.bounds)?;
        if screen.is_empty() { return Ok(()); }
        let (bounds, app, orientation, mode) = configuration_phase::read_configuration(parent,
            |fields| (fields.window.bounds, fields.window.app_bounds, fields.orientation, fields.window.windowing_mode))?;
        let app = app.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut offset = [0, 0];
        if bounds.width() != screen.width() && screen.width() <= app.width() {
            let multiplier = LetterboxUiController::horizontal_position_multiplier(self, screen, app, orientation, mode)?;
            offset[0] = (((app.width() - screen.width()) as f32 * multiplier).ceil() as i32)
                .wrapping_sub(screen.left).wrapping_add(app.left).max(0);
        }
        if bounds.height() != screen.height() && screen.height() <= app.height() {
            let multiplier = LetterboxUiController::vertical_position_multiplier(self, screen, bounds, orientation, mode)?;
            let display = self.display_for_record_nullable()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let policy = display.display_policy_for_insets().map_err(record_boundary)?;
            let parent_height = if policy.is_immersive_mode() { bounds.height() } else { app.height() };
            offset[1] = (((parent_height - screen.height()) as f32 * multiplier).ceil() as i32)
                .wrapping_sub(screen.top).wrapping_add(app.top).max(0);
        }
        let has_app = configuration_phase::read_configuration(resolved, |fields| fields.window.app_bounds.is_some())?;
        if !has_app { return Err(native_throwable_sdk::null_pointer_failure()); }
        resolved.with_configuration_fields(&mut |fields| {
            fields.window.bounds.offset(offset[0], offset[1]);
            if let Some(resolved_app) = fields.window.app_bounds.as_mut() {
                resolved_app.offset(offset[0], offset[1]);
                if resolved_app.top == app.top { fields.window.bounds.top = bounds.top; }
            }
        })?;
        task.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .compute_config_resource_overrides(resolved, parent, None)
    }
}

fn fixed_orientation_container(requested: i32, parent: Rect, app: Rect) -> (Rect, Rect) {
    if requested == 2 {
        let bottom = app.top.wrapping_add(parent.width()).wrapping_sub(1).min(app.bottom);
        (Rect { left: parent.left, top: app.top, right: parent.right, bottom }, Rect { bottom, ..app })
    } else {
        let right = app.left.wrapping_add(parent.height()).min(app.right);
        (Rect { left: app.left, top: parent.top, right, bottom: parent.bottom }, Rect { right, ..app })
    }
}
