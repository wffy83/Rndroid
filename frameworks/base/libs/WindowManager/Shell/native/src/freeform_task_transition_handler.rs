// Copyright (C) 2022 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original Freeform handler constructor and ShellInit setter.
use crate::{
    caption_window_decor_view_model::CaptionWindowDecorViewModel,
    handler_executor::Runnable,
    shell_init::ShellInit,
    task_operations::FreeformTaskTransitionStarter,
    transition_class::ClassFields,
    transitions::{TransitionHandler, Transitions},
};
use native_display_change_sdk::WindowContainerTransaction;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, Weak};

/// Original WindowDecorViewModel's selected same-owner setter facet. It does
/// not rebuild the view model, TaskOperations or transition starter.
pub trait FreeformWindowDecor: Send + Sync {
    /// Original setFreeformTaskTransitionStarter, on this same model object.
    fn set_freeform_task_transition_starter(
        &self,
        starter: Option<Arc<dyn FreeformTaskTransitionStarter>>,
    );
}
impl FreeformWindowDecor for CaptionWindowDecorViewModel {
    fn set_freeform_task_transition_starter(
        &self,
        starter: Option<Arc<dyn FreeformTaskTransitionStarter>>,
    ) {
        CaptionWindowDecorViewModel::set_freeform_task_transition_starter(self, starter);
    }
}

/// Same original handler; resident inverse edges are weak and calls upgrade
/// the actual model they access.
pub struct FreeformTaskTransitionHandler {
    _transitions: Weak<Transitions>,
    window_decor: Weak<dyn FreeformWindowDecor>,
    _pending_transition_tokens: Mutex<Vec<binder::SpIBinder>>,
}
impl FreeformTaskTransitionHandler {
    /// Original empty token list, field assignment, then the real class flag.
    pub fn new(
        shell_init: &ShellInit,
        transitions: &Arc<Transitions>,
        window_decor: &Arc<dyn FreeformWindowDecor>,
        classes: &ClassFields,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let owner = Arc::new(Self {
            _transitions: Arc::downgrade(transitions),
            window_decor: Arc::downgrade(window_decor),
            _pending_transition_tokens: Mutex::new(Vec::new()),
        });
        if classes.enabled()? {
            let same = owner.clone();
            shell_init.add_init_callback(
                Runnable::new(move || same.on_init()),
                "FreeformTaskTransitionHandler",
            )?;
        }
        Ok(owner)
    }
    fn on_init(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let model = self
            .window_decor
            .upgrade()
            .ok_or_else(retired)?;
        let same: Arc<dyn FreeformTaskTransitionStarter> = self.clone();
        model.set_freeform_task_transition_starter(Some(same));
        Ok(())
    }
    fn future_operation(&self) -> Result<(), CallbackFailure> {
        Err(CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "NativeDiagnostic: Freeform transition/task operations are not migrated",
        )))
    }
}
impl TransitionHandler for FreeformTaskTransitionHandler {
    // Original TransitionHandler's setAnimScaleSetting default is empty.
    fn set_animation_scale(&self, _scale: f32) -> Result<(), CallbackFailure> {
        Ok(())
    }
}
impl FreeformTaskTransitionStarter for FreeformTaskTransitionHandler {
    fn start_windowing_mode_transition(
        &self,
        _target: i32,
        _transaction: &WindowContainerTransaction,
    ) -> Result<(), CallbackFailure> {
        self.future_operation()
    }
    fn start_minimized_mode_transition(
        &self,
        _transaction: &WindowContainerTransaction,
    ) -> Result<(), CallbackFailure> {
        self.future_operation()
    }
    fn start_remove_transition(
        &self,
        _transaction: &WindowContainerTransaction,
    ) -> Result<(), CallbackFailure> {
        self.future_operation()
    }
}
fn retired() -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::BrokenPipe,
        "NativeBoundary: original Freeform graph was retired",
    ))
}
