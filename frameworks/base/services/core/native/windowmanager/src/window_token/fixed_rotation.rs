// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The shared WindowToken transform and its temporary Shell animation leash.
use super::*;
use crate::window_manager::display_area::ordering_failure;
use native_framework::native_configuration::{ConfigurationReference, update_from_field_sources_original};
use native_framework::{delta_rotation, rotate_point, rotate_surface};

pub(in crate::window_manager) fn merge_rotated_override(owner: &dyn ConfigurationContainerFieldAccess,
    state: Option<&Arc<Mutex<FixedRotationTransformState>>>) -> Result<(), CallbackFailure> {
    let rotated = state.and_then(|state| {
        let state = state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        state.is_transforming.then(|| state.rotated_override_configuration.clone())
    });
    if let Some(rotated) = rotated {
        let resolved = ConfigurationContainerMemberFields::new(owner, ConfigurationContainerMember::Resolved);
        update_from_field_sources_original(&resolved, &ConfigurationReference::from_value(rotated), false)?;
    }
    Ok(())
}

impl WindowTokenReference {
    fn fixed_rotation_owner(&self) -> &dyn DisplayAreaObject {
        match self {
            Self::Activity(activity) => activity.as_ref(),
            Self::Token(token) => token.as_ref(),
        }
    }

    pub(in crate::window_manager) fn with_active_fixed_rotation<R>(&self, query: impl FnOnce(&FixedRotationTransformState) -> R)
        -> Result<Option<R>, CallbackFailure> {
        Ok(self.fixed_rotation_transform_state()?.and_then(|state| {
            let state = state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.is_transforming.then(|| query(&state))
        }))
    }

    pub(in crate::window_manager) fn has_same_fixed_rotation(&self, other: &Self) -> Result<bool, CallbackFailure> {
        Ok(match (self.fixed_rotation_transform_state()?, other.fixed_rotation_transform_state()?) {
            (Some(first), Some(second)) => Arc::ptr_eq(&first, &second),
            _ => false,
        })
    }

    pub(in crate::window_manager) fn fixed_rotation_associates(&self) -> Result<Vec<Self>, CallbackFailure> {
        Ok(self.fixed_rotation_transform_state()?.map_or_else(Vec::new, |state| {
            state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .associated_tokens.iter().filter_map(WeakWindowTokenReference::upgrade).collect()
        }))
    }

    fn replace_fixed_rotation(&self, state: Arc<Mutex<FixedRotationTransformState>>)
        -> Result<bool, CallbackFailure> {
        let previous = self.fixed_rotation_transform_state()?;
        if let Some(previous) = previous {
            if Arc::ptr_eq(&previous, &state) { return Ok(false); }
            self.remove_fixed_rotation_leash()?;
            previous.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .associated_tokens.retain(|token| token.upgrade().is_some_and(|token| !token.same_object(self)));
        }
        self.with_state(|fields| fields.fixed_rotation_transform_state = Some(state.clone()))?;
        state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).associated_tokens.push(self.downgrade());
        Ok(true)
    }

    pub(in crate::window_manager) fn apply_fixed_rotation(&self, display: &DisplayContent,
        info: DisplayInfo, frames: DisplayFrames, rotated: Configuration) -> Result<(), CallbackFailure> {
        if !display.transition_controller_for_activity_start()?.is_shell_transitions_enabled() {
            return Err(ordering_failure("WindowToken legacy SeamlessRotator fixed rotation is not paired"));
        }
        display.display_policy_for_insets().map_err(ordering_failure)?
            .simulate_layout_display_for_decor(&frames)
            .map_err(crate::window_manager::root_window_container::PlacementError::into_callback_failure)?;
        let state = Arc::new(Mutex::new(FixedRotationTransformState {
            display_info: info, display_frames: Arc::new(frames),
            rotated_override_configuration: rotated, associated_tokens: Vec::with_capacity(3),
            is_transforming: true,
        }));
        self.replace_fixed_rotation(state)?;
        self.prepare_associated_fixed_rotation()
    }

    pub(in crate::window_manager) fn link_fixed_rotation(&self, source: &Self) -> Result<(), CallbackFailure> {
        if let Some(state) = source.fixed_rotation_transform_state()? {
            if self.replace_fixed_rotation(state)? { self.prepare_associated_fixed_rotation()?; }
        }
        Ok(())
    }

    fn prepare_associated_fixed_rotation(&self) -> Result<(), CallbackFailure> {
        if let Err(error) = self.on_fixed_rotation_prepared() {
            let restored = self.disassociate_fixed_rotation().and_then(|()| self.cancel_fixed_rotation());
            if let Err(restored) = restored {
                native_framework::native_log_output::error_record(native_framework::native_log_output::SYSTEM,
                    "WindowToken", &format!("Could not restore configuration after fixed rotation setup: {restored}"));
            }
            return Err(error);
        }
        Ok(())
    }

    fn on_fixed_rotation_prepared(&self) -> Result<(), CallbackFailure> {
        let owner = self.fixed_rotation_owner();
        let parent = owner.parent_for_ordering().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        owner.on_configuration_changed(&parent.configuration_source_for_tree(ConfigurationContainerMember::Full)?)?;
        if let Some(activity) = self.as_activity_record() {
            if let Some(process) = activity.process_for_launch_power() {
                process.register_activity_configuration_listener(activity.clone())?;
            }
        }
        Ok(())
    }

    /// Clears every token sharing the same transform. The display mutation runs with
    /// the state still published but inactive, as WindowToken expects during layout.
    pub(in crate::window_manager) fn finish_fixed_rotation(&self, apply_display_rotation: Option<&dyn Fn() -> Result<(), CallbackFailure>>)
        -> Result<(), CallbackFailure> {
        let Some(state) = self.fixed_rotation_transform_state()? else {
            return apply_display_rotation.map_or(Ok(()), |apply| apply());
        };
        let related = self.fixed_rotation_associates()?;
        let mut result = Ok(());
        for token in related.iter().rev() {
            result = result.and(token.remove_fixed_rotation_leash());
        }
        state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_transforming = false;
        result = result.and(apply_display_rotation.map_or(Ok(()), |apply| apply()));
        for token in related.iter().rev() {
            let retired = token.with_state(|fields| {
                if fields.fixed_rotation_transform_state.as_ref().is_some_and(|stored| Arc::ptr_eq(stored, &state)) {
                    fields.fixed_rotation_transform_state.take()
                } else { None }
            });
            result = result.and(retired.and_then(|retired| {
                if retired.is_some() && apply_display_rotation.is_none() {
                    token.cancel_fixed_rotation()?;
                }
                Ok(())
            }));
        }
        result
    }

    pub(in crate::window_manager) fn disassociate_fixed_rotation(&self) -> Result<(), CallbackFailure> {
        self.remove_fixed_rotation_leash()?;
        let previous = self.with_state(|fields| fields.fixed_rotation_transform_state.take())?;
        if let Some(previous) = previous {
            previous.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .associated_tokens.retain(|token| token.upgrade().is_some_and(|token| !token.same_object(self)));
        }
        Ok(())
    }

    fn cancel_fixed_rotation(&self) -> Result<(), CallbackFailure> {
        let owner = self.fixed_rotation_owner();
        let Some(parent) = owner.parent_for_ordering() else { return Ok(()); };
        let original = owner.window_configuration_for_ordering()?.rotation;
        if let Some(activity) = self.as_activity_record().filter(|activity| activity.is_visible()) {
            let display = self.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            display.request_activity_fixed_rotation_cancel(activity)?;
        }
        owner.on_configuration_changed(&parent.configuration_source_for_tree(ConfigurationContainerMember::Full)?)?;
        if let Some(activity) = self.as_activity_record() {
            activity.on_cancel_fixed_rotation(original)?;
        }
        Ok(())
    }

    fn fixed_rotation_parent_surface(&self) -> Result<Option<Arc<SurfaceControl>>, CallbackFailure> {
        Ok(match self.fixed_rotation_owner().parent_for_ordering() {
            Some(AreaParent::DisplayContent(display)) => Some(display.upgrade()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?.transition_windowing_layer()?),
            Some(parent) => parent.app_transition_target_parent()?.and_then(|parent| parent.surface_control()),
            None => None,
        })
    }

    pub(in crate::window_manager) fn get_or_create_fixed_rotation_leash(&self, transaction: &mut Transaction)
        -> Result<Option<Arc<SurfaceControl>>, CallbackFailure> {
        if let Some(leash) = self.with_state(|state| state.fixed_rotation_transform_leash.clone())? {
            return Ok(Some(leash));
        }
        let owner = self.fixed_rotation_owner();
        if self.with_active_fixed_rotation(|_| ())?.is_none() { return Ok(None); }
        let Some(parent) = owner.parent_for_ordering() else { return Ok(None); };
        let (parent_bounds, parent_rotation) = read_configuration(
            &parent.configuration_source_for_tree(ConfigurationContainerMember::Full)?,
            |fields| (fields.window.bounds, fields.window.display_rotation))?;
        let display_rotation = owner.window_configuration_for_ordering()?.display_rotation;
        let delta = delta_rotation(display_rotation, parent_rotation);
        if delta == 0 { return Ok(None); }
        let surface = owner.surface_control().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let display = self.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let service = display.window_manager_for_orientation()?;
        let mut name = self.name_utf16()?;
        name.extend(" - rotation-leash".encode_utf16());
        let mut builder = display.make_policy_child_surface_builder(&service)
            .map_err(|error| error.into_callback_failure())?;
        let parent_surface = self.fixed_rotation_parent_surface()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let leash = builder.set_container_layer().set_parent(parent_surface).set_hidden(false)
            .set_name_utf16(&name).set_callsite("WindowToken.getOrCreateFixedRotationLeash")
            .build().map_err(|error| error.into_callback_failure())?;
        let (position, _, _) = self.with_state(|fields| fields.container.surface_position_state())?;
        transaction.set_position(&leash, position.0 as f32, position.1 as f32)?;
        transaction.reparent_nullable(&surface, Some(&leash))?;
        let pending = owner.pending_transaction()?;
        PendingTransactionLease::new(pending).map_err(ordering_failure)?.transaction()
            .set_fixed_transform_hint(&leash, display_rotation)?;
        self.with_state(|state| state.fixed_rotation_transform_leash = Some(leash.clone()))?;
        rotate_surface(Some(transaction), Some(&surface), delta)?;
        let mut point = native_framework::native_graphics_point_client::Point::new(position.0, position.1);
        let (width, height) = (parent_bounds.width(), parent_bounds.height());
        let (width, height) = if delta % 2 != 0 { (height, width) } else { (width, height) };
        rotate_point(Some(&mut point), delta, width, height)?;
        transaction.set_position(&leash, point.x as f32, point.y as f32)?;
        Ok(Some(leash))
    }

    fn remove_fixed_rotation_leash(&self) -> Result<(), CallbackFailure> {
        let Some(leash) = self.with_state(|state| state.fixed_rotation_transform_leash.clone())?
        else { return Ok(()); };
        let sync = self.with_state(|state| state.container.sync_transaction_reference())?.owner()?;
        let mut sync = PendingTransactionLease::new(sync).map_err(ordering_failure)?;
        if let Some(surface) = self.fixed_rotation_owner().surface_control() {
            sync.transaction().reparent_nullable(&surface, self.fixed_rotation_parent_surface()?.as_deref())?;
        }
        sync.transaction().remove(&leash)?;
        self.with_state(|state| state.fixed_rotation_transform_leash = None)?;
        Ok(())
    }
}
