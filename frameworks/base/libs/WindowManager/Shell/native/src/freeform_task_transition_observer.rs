// Copyright (C) 2022 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original Freeform observer empty map, guarded init callback and registration.
use crate::{
    freeform_components::FreeformComponents, fullscreen_task_listener::WindowDecor,
    handler_executor::Runnable, shell_init::ShellInit, transition_class::ClassFields,
    transitions::{TransitionObserver, Transitions},
};
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use std::collections::HashMap;
use std::sync::{Arc, Weak};

/// Same original observer. The private inverse Transitions edge is inward;
/// registering this same Arc does not create a second observer or C protocol.
pub struct FreeformTaskTransitionObserver {
    transitions: Weak<Transitions>,
    _window_decor: Arc<dyn WindowDecor>,
    _transition_to_task_info: HashMap<binder::SpIBinder, Vec<native_task_organizer_sdk::TaskInfo>>,
}
impl FreeformTaskTransitionObserver {
    /// Original HashMap field initializer precedes assignments and guarded
    /// ShellInit registration. Feature/Settings are not read if the flag is false.
    pub fn new(
        context: &Context,
        shell_init: &ShellInit,
        transitions: &Arc<Transitions>,
        window_decor: Arc<dyn WindowDecor>,
        classes: &ClassFields,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let map = HashMap::new();
        let owner = Arc::new(Self {
            transitions: Arc::downgrade(transitions),
            _window_decor: window_decor,
            _transition_to_task_info: map,
        });
        if classes.enabled()? && FreeformComponents::is_freeform_enabled(context)? {
            let same = owner.clone();
            shell_init.add_init_callback(
                Runnable::new(move || same.on_init()),
                "FreeformTaskTransitionObserver",
            )?;
        }
        Ok(owner)
    }
    fn on_init(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let transitions = self
            .transitions
            .upgrade()
            .ok_or_else(retired)?;
        transitions.register_observer(self.clone());
        Ok(())
    }
}
impl TransitionObserver for FreeformTaskTransitionObserver {
    fn ready(&self, _token: &binder::SpIBinder, _info: &native_transition_player_sdk::TransitionInfo,
        _start: Option<&native_surface_control_sdk::Transaction>, _finish: Option<&native_surface_control_sdk::Transaction>,
    ) -> Result<(), CallbackFailure> {
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "Freeform window decor transition callbacks are not paired")))
    }
}
fn retired() -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::BrokenPipe,
        "NativeBoundary: original Freeform observer graph was retired",
    ))
}
