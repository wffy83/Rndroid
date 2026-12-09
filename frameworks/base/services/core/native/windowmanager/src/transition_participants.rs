// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Transition snapshots on actual WMS WindowContainers.

use crate::window_manager::display_area::{AreaParent, DisplayAreaObject, WindowContainerState};
use crate::native_activity_task_manager::{TransitionRootParent, TransitionSurfaceState};
use native_framework::native_handler_runtime::CallbackFailure;

pub(in crate::window_manager) fn contains(container: &dyn DisplayAreaObject, identity: usize) -> Result<bool, CallbackFailure> {
    if container as *const dyn DisplayAreaObject as *const () as usize == identity {
        return Ok(true);
    }
    for child in container.animation_children()? {
        if contains(child.as_ref(), identity)? { return Ok(true); }
    }
    Ok(false)
}

pub(in crate::window_manager) fn has_leaf_in_transition(container: &dyn DisplayAreaObject,
    controller: &crate::native_activity_task_manager::ActivityTaskTransitionController) -> Result<bool, CallbackFailure> {
    let children = container.animation_children()?;
    if children.is_empty() {
        let identity = container as *const dyn DisplayAreaObject as *const () as usize;
        return controller.is_container_identity_in_transition(identity);
    }
    for child in children.iter().rev() {
        if has_leaf_in_transition(child.as_ref(), controller)? { return Ok(true); }
    }
    Ok(false)
}

pub(in crate::window_manager) fn surface_state(container: &dyn DisplayAreaObject, position: (i32, i32), visible: bool)
    -> Result<TransitionSurfaceState, CallbackFailure> {
    let configuration = container.window_configuration_for_ordering()?;
    let mut ancestors = Vec::new();
    let mut parent = container.parent_for_ordering();
    let mut layer = container.layer_state()?.last_layer();
    while let Some(current) = parent {
        if let AreaParent::DisplayContent(display) = &current {
            let display = display.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            ancestors.push(TransitionRootParent { surface: display.transition_windowing_layer()?,
                offset: [0, 0], layer });
            ancestors.push(TransitionRootParent {
                surface: display.policy_surface_control().map_err(crate::window_manager::display_area::ordering_failure)?,
                offset: [0, 0], layer: 0,
            });
            break;
        }
        let current = current.app_transition_target_parent()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if let Some(surface) = current.surface_control() {
            let bounds = current.window_configuration_for_ordering()?.bounds;
            ancestors.push(TransitionRootParent { surface, offset: [bounds.left, bounds.top], layer });
        }
        layer = current.layer_state()?.last_layer();
        parent = current.parent_for_ordering();
    }
    let parent_surface = ancestors.first().map(|parent| parent.surface.clone());
    Ok(TransitionSurfaceState {
        token: None, surface: container.surface_control(), parent_surface, ancestors,
        bounds: configuration.bounds, finish_crop: None, position,
        order: container.prefix_order_index()?, rotation: configuration.rotation,
        windowing_mode: configuration.windowing_mode,
        visible, flags: 0, task_info: None,
    })
}

pub(in crate::window_manager) fn position(container: &mut WindowContainerState) -> (i32, i32) {
    container.surface_position_state().0
}
