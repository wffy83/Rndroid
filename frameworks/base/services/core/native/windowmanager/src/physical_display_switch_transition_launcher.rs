// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! PhysicalDisplaySwitchTransitionLauncher constructor for one DisplayContent.

use crate::window_manager::display_content::DisplayContent;
use crate::native_activity_task_manager::{ActivityTaskManagerAuthority, ActivityTaskTransitionController};
use native_framework::native_context_impl::NativeApplicationContext;
use crate::window_manager::root_device_state::DeviceState;
use std::any::Any;
use std::sync::{Arc, Mutex, Weak};

/// Retains the same ATMS-owned TransitionController and WMS Context; no new
/// transition player, device-state authority, or callback is created here.
#[allow(dead_code)]
pub(in crate::window_manager) struct PhysicalDisplaySwitchTransitionLauncher {
    display_content: Weak<DisplayContent>,
    atm: Weak<ActivityTaskManagerAuthority>,
    context: NativeApplicationContext,
    transition_controller: Arc<ActivityTaskTransitionController>,
    state: Mutex<SwitchState>,
}

#[allow(dead_code)] // Transition is first consumed by a later physical-display update.
struct SwitchState {
    should_request_transition_on_display_switch: bool,
    device_state: DeviceState,
    transition: Option<Arc<dyn Any + Send + Sync>>,
}

impl PhysicalDisplaySwitchTransitionLauncher {
    pub(in crate::window_manager) fn new(display_content: &Arc<DisplayContent>,
        atm: Arc<ActivityTaskManagerAuthority>, context: NativeApplicationContext,
        transition_controller: Arc<ActivityTaskTransitionController>) -> Arc<Self> {
        Arc::new(Self { display_content: Arc::downgrade(display_content),
            atm: Arc::downgrade(&atm), context,
            transition_controller, state: Mutex::new(SwitchState {
                should_request_transition_on_display_switch: false,
                device_state: DeviceState::Unknown, transition: None,
            }) })
    }

    /// The first consumer of the DeviceStateController callback. Only the fold-state
    /// bookkeeping runs here; a physical-display update later evaluates resources,
    /// animator state and transition authority before requesting a transition.
    pub(in crate::window_manager) fn fold_state_changed(&self, new_state: DeviceState) {
        let mut state = self.state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let is_unfolding = state.device_state == DeviceState::Folded
            && matches!(new_state, DeviceState::HalfFolded | DeviceState::Open);
        if is_unfolding {
            state.should_request_transition_on_display_switch = true;
        } else if !matches!(new_state, DeviceState::HalfFolded | DeviceState::Open) {
            state.should_request_transition_on_display_switch = false;
        }
        state.device_state = new_state;
    }
}
