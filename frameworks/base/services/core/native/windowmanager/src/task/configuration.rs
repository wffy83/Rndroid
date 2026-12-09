// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Task/TaskFragment configuration resolution for the actual initial organizer roots.
use super::{Task, AreaParent, DisplayAreaObject, TaskDisplayAreaTask, WindowContainerState,
    Configuration, CallbackFailure, task_boundary};
use native_framework::native_display_info::DisplayInfo;
use native_framework::native_rect::Rect;
use std::sync::Arc;
use crate::window_manager::root_window_container::configuration_container as config_tree;
use crate::window_manager::root_window_container::{ConfigurationContainerState, configuration_container::{
    ConfigurationContainerFieldAccess, ConfigurationContainerMember,
    ConfigurationContainerMemberFields, prepare_requests_temporary,
    update_requested_override_from_fields,
}};
use native_framework::native_configuration::{ConfigurationFieldAccess,
    copy_value_from_fields_original, ConfigurationReference};

impl ConfigurationContainerFieldAccess for Task {
    fn with_configuration_container_fields(&self,
        visit: &mut dyn FnMut(&mut ConfigurationContainerState)) -> Result<(), CallbackFailure> {
        let visited = {
            let mut storage = self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(state) = storage.as_mut() {
                visit(state.configuration_container_fields());
                true
            } else { false }
        };
        if visited { Ok(()) } else { Err(native_throwable_sdk::null_pointer_failure()) }
    }
}

impl Task {
    /// Borrow this same original inline member; no Configuration is copied.
    pub(super) fn tree_configuration_fields(&self, member: ConfigurationContainerMember)
        -> ConfigurationContainerMemberFields<'_> {
        ConfigurationContainerMemberFields::new(self, member)
    }
    fn member_fields<T>(&self, member: ConfigurationContainerMember,
        visit: impl FnMut(&mut Configuration) -> T) -> Result<T, CallbackFailure> {
        config_tree::read_configuration(&self.tree_configuration_fields(member), visit)
    }
    fn resolved_fields<T>(&self, visit: impl FnMut(&mut Configuration) -> T) -> Result<T, CallbackFailure> {
        self.member_fields(ConfigurationContainerMember::Resolved, visit)
    }
    pub(super) fn on_requested_configuration_from_fields(&self,
        source: &dyn ConfigurationFieldAccess) -> Result<(), CallbackFailure> {
        update_requested_override_from_fields(self, source, &mut || Ok(false))?;
        match self.parent_for_ordering() {
            Some(parent) => self.on_configuration_changed(&parent.configuration_source_for_tree(ConfigurationContainerMember::Full)?),
            None => self.on_configuration_changed(&ConfigurationReference::empty()),
        }
    }
    pub(super) fn requested_configuration_copy_original(&self) -> Result<Configuration, CallbackFailure> {
        copy_value_from_fields_original(&self.tree_configuration_fields(ConfigurationContainerMember::Requested))
    }
    pub(super) fn request_bounds_original(&self, bounds: Rect) -> Result<(), CallbackFailure> {
        if self.member_fields(ConfigurationContainerMember::Requested, |fields| fields.window.bounds == bounds)? { return Ok(()); }
        prepare_requests_temporary(self)?;
        let temporary = self.tree_configuration_fields(ConfigurationContainerMember::RequestsTemporary);
        temporary.with_configuration_fields(&mut |fields| fields.window.bounds = bounds)?;
        self.on_requested_configuration_from_fields(&temporary)
    }
    pub(super) fn request_windowing_mode_original(&self, mode: i32) -> Result<(), CallbackFailure> {
        prepare_requests_temporary(self)?;
        let temporary = self.tree_configuration_fields(ConfigurationContainerMember::RequestsTemporary);
        temporary.with_configuration_fields(&mut |fields| fields.window.windowing_mode = mode)?;
        self.on_requested_configuration_from_fields(&temporary)
    }
    pub(super) fn request_activity_type_original(&self, activity_type: i32) -> Result<(), CallbackFailure> {
        prepare_requests_temporary(self)?;
        let temporary = self.tree_configuration_fields(ConfigurationContainerMember::RequestsTemporary);
        temporary.with_configuration_fields(&mut |fields| fields.window.activity_type = activity_type)?;
        self.on_requested_configuration_from_fields(&temporary)
    }
    fn with_config_container<T>(&self, call: impl FnOnce(&mut WindowContainerState) -> T)
        -> Result<T, CallbackFailure> {
        let value = {
            let mut storage = self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            storage.as_mut().map(call)
        };
        value.ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn is_leaf_for_configuration(&self) -> Result<bool, CallbackFailure> {
        Ok(!self.children_for_ordering()?.iter().any(|child| child.clone().as_task().is_some()))
    }
    fn merged_to_task_children(&self, parent: Option<&dyn ConfigurationFieldAccess>)
        -> Result<(), CallbackFailure> {
        config_tree::apply_merged_parent(self, parent)?;
        let count = self.visibility_child_count()?;
        for index in (0..count).rev() { self.visibility_child_at(index)?.on_merged_configuration_for_parent()?; }
        Ok(())
    }
    pub(super) fn original_merged_configuration_changed(&self) -> Result<(), CallbackFailure> {
        let parent = self.parent_for_ordering().map(|parent|
            parent.configuration_source_for_tree(ConfigurationContainerMember::Merged)).transpose()?;
        self.merged_to_task_children(parent.as_ref().map(|parent| parent as &dyn ConfigurationFieldAccess))
    }

    fn resolve_task_override(&self, parent: &dyn ConfigurationFieldAccess) -> Result<(), CallbackFailure> {
        let previous = self.resolved_fields(|fields| fields.window.bounds)?;
        config_tree::resolve_requested_override(self)?;
        let mut mode = self.resolved_fields(|fields| fields.window.windowing_mode)?;
        if self.activity_type() == 2 && mode == 0 {
            mode = 1;
            self.resolved_fields(|fields| fields.window.windowing_mode = mode)?;
        }
        let area = self.display_area_for_info().map_err(task_boundary)?;
        if !self.supports_multi_window_for_info(area.as_deref())? {
            let candidate = if mode == 0 { config_tree::read_configuration(parent, |fields| fields.window.windowing_mode)? } else { mode };
            if candidate != 0 && candidate != 1 && candidate != 2 {
                self.resolved_fields(|fields| fields.window.windowing_mode = 1)?;
            }
        }
        if self.is_leaf_for_configuration()? {
            let requested = self.resolved_fields(|fields| fields.window.windowing_mode)?;
            mode = if requested == 0 { config_tree::read_configuration(parent, |fields| fields.window.windowing_mode)? } else { requested };
            self.member_fields(ConfigurationContainerMember::Full, |fields| fields.window.windowing_mode = mode)?;
            if mode == 1 {
                if !self.is_created_by_organizer_for_configuration()? { self.resolved_fields(|fields| fields.window.bounds = Rect::default())?; }
            } else {
                self.adjust_minimum_task_dimensions(previous, parent, mode)?;
                if mode == 5 { return Err(task_boundary("Task positive freeform-bound resolver is not paired")); }
            }
        }
        self.compute_task_resource_overrides(parent)
    }
    fn is_created_by_organizer_for_configuration(&self) -> Result<bool, CallbackFailure> {
        let value = { self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .map(|fragment| fragment.created_by_organizer) };
        value.ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn adjust_minimum_task_dimensions(&self, previous: Rect,
        parent: &dyn ConfigurationFieldAccess, mode: i32) -> Result<(), CallbackFailure> {
        let dimensions = { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .map(|fields| (fields.min_width, fields.min_height)) };
        let (mut min_width, mut min_height) = dimensions.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if mode != 2 {
            let display = self.display_content_for_info().map_err(task_boundary)?;
            let default_dp = display.as_ref().map(|display| display.min_task_size_for_info())
                .transpose().map_err(task_boundary)?.unwrap_or(220);
            let size = (default_dp as f32 * (config_tree::read_configuration(parent, |fields| fields.density_dpi)? as f32 / 160.0)) as i32;
            if min_width == -1 { min_width = size; }
            if min_height == -1 { min_height = size; }
        }
        let mut bounds = self.resolved_fields(|fields| fields.window.bounds)?;
        if bounds.is_empty() {
            if config_tree::read_configuration(parent, |fields| fields.window.bounds.width())? >= min_width
                && config_tree::read_configuration(parent, |fields| fields.window.bounds.height())? >= min_height { return Ok(()); }
            bounds = config_tree::read_configuration(parent, |fields| fields.window.bounds)?;
        }
        if min_width > bounds.width() {
            if !previous.is_empty() && bounds.right == previous.right { bounds.left = bounds.right.wrapping_sub(min_width); }
            else { bounds.right = bounds.left.wrapping_add(min_width); }
        }
        if min_height > bounds.height() {
            if !previous.is_empty() && bounds.bottom == previous.bottom { bounds.top = bounds.bottom.wrapping_sub(min_height); }
            else { bounds.bottom = bounds.top.wrapping_add(min_height); }
        }
        self.resolved_fields(|fields| fields.window.bounds = bounds)
    }
    fn compute_task_resource_overrides(&self, parent: &dyn ConfigurationFieldAccess) -> Result<(), CallbackFailure> {
        let resolved = self.tree_configuration_fields(ConfigurationContainerMember::Resolved);
        self.compute_config_resource_overrides(&resolved, parent, None)
    }

    /// TaskFragment's original resource overrides on either its own or an ActivityRecord's configuration.
    pub(in crate::window_manager) fn compute_config_resource_overrides(&self, resolved: &dyn ConfigurationFieldAccess,
        parent: &dyn ConfigurationFieldAccess, override_display: Option<&DisplayInfo>) -> Result<(), CallbackFailure> {
        if override_display.is_some() {
            resolved.with_configuration_fields(&mut |fields| {
                fields.screen_layout = 0;
                fields.screen_width_dp = 0;
                fields.screen_height_dp = 0;
                if let Some(bounds) = fields.window.app_bounds.as_mut() { *bounds = Rect::default(); }
            })?;
        }
        let (own_mode, own_density, own_bounds, own_app_bounds) = config_tree::read_configuration(resolved,
            |fields| (fields.window.windowing_mode, fields.density_dpi, fields.window.bounds, fields.window.app_bounds))?;
        let (parent_mode, parent_density, parent_bounds, parent_app_bounds) = config_tree::read_configuration(parent,
            |fields| (fields.window.windowing_mode, fields.density_dpi, fields.window.bounds, fields.window.app_bounds))?;
        let mode = if own_mode == 0 { parent_mode } else { own_mode };
        let density = (if own_density == 0 { parent_density } else { own_density }) as f32 / 160.0;
        let bounds = if own_bounds.is_empty() { parent_bounds } else { own_bounds };
        let inside = own_bounds.is_empty() || parent_bounds.contains(own_bounds);
        let mut non_decor = match own_app_bounds.filter(|bounds| !bounds.is_empty()) {
            Some(app) => app,
            None => {
                let mut app = bounds;
                if mode != 5 {
                    let containing = if inside { parent_app_bounds }
                        else { self.display_area_for_info().map_err(task_boundary)?.map(|area|
                            config_tree::read_configuration(&config_tree::ConfigurationTreeSource::new(area,
                                ConfigurationContainerMember::Full), |fields| fields.window.app_bounds))
                            .transpose()?.flatten() };
                    if let Some(containing) = containing.filter(|bounds| !bounds.is_empty()) {
                        app.intersect(containing);
                    }
                }
                resolved.with_configuration_fields(&mut |fields| fields.window.app_bounds = Some(app))?;
                app
            }
        };
        let needs_size = config_tree::read_configuration(resolved,
            |fields| fields.screen_width_dp == 0 || fields.screen_height_dp == 0)?;
        if needs_size {
            let mut stable = non_decor;
            if matches!(mode, 2 | 5) {
                non_decor = bounds;
                stable = bounds;
            } else if let Some(display) = self.display_content_for_info().map_err(task_boundary)? {
                let info = match override_display {
                    Some(info) => info.clone(),
                    None => display.display_info_for_policy().map_err(task_boundary)?,
                };
                (non_decor, stable) = Self::calculate_inset_frames_for_display(&display, bounds, &info)?;
            }
            let (parent_width, parent_height) = config_tree::read_configuration(parent,
                |fields| (fields.screen_width_dp, fields.screen_height_dp))?;
            let width = (stable.width() as f32 / density + 0.5) as i32;
            let height = (stable.height() as f32 / density + 0.5) as i32;
            resolved.with_configuration_fields(&mut |fields| {
                if fields.screen_width_dp == 0 {
                    fields.screen_width_dp = if inside { width.min(parent_width) } else { width };
                }
                if fields.screen_height_dp == 0 {
                    fields.screen_height_dp = if inside { height.min(parent_height) } else { height };
                }
            })?;
            if config_tree::read_configuration(resolved, |fields| fields.smallest_screen_width_dp == 0)? {
                let pip_transition = mode == 2 && !bounds.is_empty() && bounds == parent_bounds;
                if matches!(mode, 2 | 5) && !pip_transition {
                    let width = (0.5 + bounds.width().min(bounds.height()) as f32 / density) as i32;
                    resolved.with_configuration_fields(&mut |fields| fields.smallest_screen_width_dp = width)?;
                } else if mode == 6 && self.is_embedded_fragment()? && inside && own_bounds != parent_bounds {
                    resolved.with_configuration_fields(&mut |fields| {
                        fields.smallest_screen_width_dp = fields.screen_width_dp.min(fields.screen_height_dp);
                    })?;
                }
            }
        }
        resolved.with_configuration_fields(&mut |fields| {
            if fields.orientation == 0 {
                fields.orientation = if fields.screen_width_dp <= fields.screen_height_dp { 1 } else { 2 };
            }
        })?;
        if config_tree::read_configuration(resolved, |fields| fields.screen_layout == 0)? {
            let parent_layout = config_tree::read_configuration(parent, |fields| fields.screen_layout)?;
            resolved.with_configuration_fields(&mut |fields| {
                let width = if fields.screen_width_dp != 0 { fields.screen_width_dp }
                    else { (non_decor.width() as f32 / density + 0.5) as i32 };
                let height = if fields.screen_height_dp != 0 { fields.screen_height_dp }
                    else { (non_decor.height() as f32 / density + 0.5) as i32 };
                fields.screen_layout = WindowContainerState::compute_screen_layout(parent_layout, width, height);
            })?;
        }
        Ok(())
    }

    /// TaskFragment.calculateInsetFrames uses the policy of the attached display and
    /// the caller's active or fixed-rotation DisplayInfo.
    pub(in crate::window_manager) fn calculate_inset_frames(&self, bounds: Rect, info: &DisplayInfo)
        -> Result<(Rect, Rect), CallbackFailure> {
        let Some(display) = self.display_content_for_info().map_err(task_boundary)? else {
            return Ok((bounds, bounds));
        };
        Self::calculate_inset_frames_for_display(&display, bounds, info)
    }

    pub(in crate::window_manager) fn position_for_letterbox(&self) -> Result<(i32, i32), CallbackFailure> {
        self.with_config_container(crate::window_manager::transition_participants::position)
    }

    fn calculate_inset_frames_for_display(display: &crate::window_manager::display_content::DisplayContent,
        bounds: Rect, info: &DisplayInfo) -> Result<(Rect, Rect), CallbackFailure> {
        let frame = Rect { left: 0, top: 0, right: info.logical_width, bottom: info.logical_height };
        let decor = display.display_policy_for_insets().map_err(task_boundary)?
            .decor_insets_info(info.rotation, info.logical_width, info.logical_height)
            .map_err(|error| error.into_callback_failure())?;
        let (mut non_decor, mut stable) = (bounds, bounds);
        Self::intersect_task_insets_if_fits(&mut non_decor, frame, decor.non_decor_insets());
        Self::intersect_task_insets_if_fits(&mut stable, frame, decor.config_insets());
        Ok((non_decor, stable))
    }

    fn intersect_task_insets_if_fits(bounds: &mut Rect, frame: Rect, insets: Rect) {
        if bounds.right <= frame.right { bounds.right = bounds.right.min(frame.right.wrapping_sub(insets.right)); }
        if bounds.bottom <= frame.bottom { bounds.bottom = bounds.bottom.min(frame.bottom.wrapping_sub(insets.bottom)); }
        if bounds.left >= frame.left { bounds.left = bounds.left.max(frame.left.wrapping_add(insets.left)); }
        if bounds.top >= frame.top { bounds.top = bounds.top.max(frame.top.wrapping_add(insets.top)); }
    }
    fn original_configuration_container_changed(&self, parent: &dyn ConfigurationFieldAccess) -> Result<(), CallbackFailure> {
        config_tree::save_previous_resolution(self)?;
        self.resolve_task_override(parent)?;
        config_tree::commit_resolved_parent(self, parent)?;
        self.original_merged_configuration_changed()?;
        if config_tree::resolved_override_changed(self)? {
            let count = self.with_config_container(|state| state.change_listener_count())?;
            for index in (0..count).rev() {
                let listener = self.with_config_container(|state| state.change_listener_at(index))?
                    .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
                listener.on_requested_override_configuration_changed(&self.tree_configuration_fields(ConfigurationContainerMember::Resolved))?;
            }
        }
        let count = self.with_config_container(|state| state.change_listener_count())?;
        for index in (0..count).rev() {
            let listener = self.with_config_container(|state| state.change_listener_at(index))?
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            listener.on_merged_override_configuration_changed(&self.tree_configuration_fields(ConfigurationContainerMember::Merged))?;
        }
        let count = self.visibility_child_count()?;
        for index in (0..count).rev() {
            self.visibility_child_at(index)?.on_configuration_changed(&self.tree_configuration_fields(ConfigurationContainerMember::Full))?;
        }
        self.update_organizer_surface_position_non_organized()?;
        self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?.schedule_animation_locked()?;
        if let Some(overlay) = self.layer_state()?.overlay {
            overlay.dispatch_configuration_changed(&self.tree_configuration_fields(ConfigurationContainerMember::Full))?;
        }
        let organized = { self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .map(|fragment| fragment.task_fragment_organizer.is_some()) }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if organized { return Err(task_boundary("Task positive embedded organizer configuration callbacks are not paired")); }
        Ok(())
    }
    pub(super) fn on_configuration_changed_original(&self, parent: &dyn ConfigurationFieldAccess)
        -> Result<(), CallbackFailure> {
        if let Some(display) = self.display_content_for_info().map_err(task_boundary)? {
            if display.pinned_controller_for_activity()?.is_freezing_task_configuration(self)? { return Ok(()); }
        }
        // Only the original pre-change window geometry/flags are copied here;
        // they are never used as a setTo/updateFrom source.
        let previous = self.member_fields(ConfigurationContainerMember::Full, |fields| fields.window.clone())?;
        let requested_mode = self.member_fields(ConfigurationContainerMember::Requested, |fields| fields.window.windowing_mode)?;
        let next_mode = if requested_mode == 0 { config_tree::read_configuration(parent, |fields| fields.window.windowing_mode)? } else { requested_mode };
        if previous.windowing_mode != 5 && next_mode == 5 && self.member_fields(ConfigurationContainerMember::Requested, |fields| fields.window.bounds.is_empty())? {
            if let Some(bounds) = *self.last_non_fullscreen_bounds.lock().unwrap_or_else(std::sync::PoisonError::into_inner) {
                if !bounds.is_empty() { self.member_fields(ConfigurationContainerMember::Requested, |fields| fields.window.bounds = bounds)?; }
            }
        }
        self.original_configuration_container_changed(parent)?;
        self.update_surface_size(self.sync_transaction_for_children()?)?;
        let current = self.member_fields(ConfigurationContainerMember::Full, |fields| fields.window.clone())?;
        if (previous.windowing_mode == 2) != (current.windowing_mode == 2) {
            return Err(task_boundary("Task positive PiP configuration notification is not paired"));
        }
        if (previous.windowing_mode != 0 && previous.windowing_mode != 1)
            != (current.windowing_mode != 0 && current.windowing_mode != 1) {
            let activities = self.activities_top_to_bottom().map_err(task_boundary)?.into_iter()
                .map(|activity| activity as Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>).collect();
            self.atm.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .schedule_update_multi_window_mode(activities)?;
        }
        // Exact canStartChangeTransition short circuit for initial empty roots.
        if (self.is_leaf_for_configuration()? || self.is_created_by_organizer_for_configuration()?)
            && !self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?.transition_animation_disabled()? {
            if let Some(display) = self.display_content_for_info().map_err(task_boundary)? {
                if self.surface_control().is_some() && !display.in_transition_for_window()?
                    && self.is_visible_for_system_bars()?
                    && self.visible_requested().map_err(task_boundary)?
                    && display.ok_to_animate_for_activity(false, false)?
                    && current.windowing_mode != 2 && self.has_parent()
                    && config_tree::read_configuration(&self.parent_for_ordering().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                        .configuration_source_for_tree(ConfigurationContainerMember::Full)?, |fields| fields.window.windowing_mode)? != 2 {
                    let controller = self.with_config_container(|state| state.transition_controller())?;
                    let changing = if controller.is_container_in_transition(self)? {
                        previous.windowing_mode != current.windowing_mode
                            || previous.bounds.width() != current.bounds.width()
                            || previous.bounds.height() != current.bounds.height()
                    } else { (previous.windowing_mode == 5) != (current.windowing_mode == 5) };
                    if changing { return Err(task_boundary("Task positive initializeChangeTransition is not paired")); }
                }
            }
        }
        if current.windowing_mode == 5 {
            let bounds = self.with_config_container(|state| state.requested_override_configuration().window.bounds)?;
            if !bounds.is_empty() { *self.last_non_fullscreen_bounds.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(bounds); }
        }
        self.save_launching_state_if_needed_for_finish()?;
        if self.update_task_organizer_state(false)? {
            self.update_organizer_surface_position_non_organized()?;
            if self.same_organizer_reference().is_none() { self.update_surface_size(self.sync_transaction_for_children()?)?; }
        } else { self.dispatch_task_info_changed_if_needed(false)?; }
        if !matches!(self.parent_for_ordering(), Some(AreaParent::Task(_))) {
            let Some(area) = self.display_area_for_info().map_err(task_boundary)? else { return Ok(()); };
            let this = self.self_reference.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if previous.windowing_mode != current.windowing_mode { area.on_root_task_windowing_mode_changed(&this)?; }
            let requested = self.with_config_container(|state| state.requested_override_configuration().window.bounds)?;
            if self.same_organizer_reference().is_none() && !requested.is_empty()
                && previous.rotation != current.rotation {
                return Err(task_boundary("Task non-organized positive rotation bounds adjustment is not paired"));
            }
            if crate::window_manager::display_area::window_always_on_top(&previous)
                != crate::window_manager::display_area::window_always_on_top(&current) {
                area.position_child_for_launch(this, i32::MAX, false)?;
            }
        }
        Ok(())
    }
}
