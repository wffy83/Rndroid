// Copyright (C) 2022 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original FreeformComponents assembly and its actual feature/Settings guard.
use crate::{
    freeform_task_listener::FreeformTaskListener,
    freeform_task_transition_handler::FreeformTaskTransitionHandler,
    freeform_task_transition_observer::FreeformTaskTransitionObserver,
};
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

/// Same original three assembled fields; filtering this object does not cancel
/// the constructors already evaluated by the phone module.
pub struct FreeformComponents {
    /// Original supplied task listener.
    pub task_listener: Arc<FreeformTaskListener>,
    /// Original optional transition handler.
    pub transition_handler: Option<Arc<FreeformTaskTransitionHandler>>,
    /// Original optional transition observer.
    pub transition_observer: Option<Arc<FreeformTaskTransitionObserver>>,
}
impl FreeformComponents {
    /// Original constructor only assigns the already-evaluated three arguments.
    pub fn new(
        task_listener: Arc<FreeformTaskListener>,
        transition_handler: Option<Arc<FreeformTaskTransitionHandler>>,
        transition_observer: Option<Arc<FreeformTaskTransitionObserver>>,
    ) -> Arc<Self> {
        Arc::new(Self {
            task_listener,
            transition_handler,
            transition_observer,
        })
    }
    /// Original hasSystemFeature || Global.getInt, retaining short-circuit
    /// order and the exact caller's resolver, not a product/manifest constant.
    pub fn is_freeform_enabled(context: &Context) -> Result<bool, CallbackFailure> {
        let manager = context
            .package_manager()
            .map_err(|error| error.into_callback_failure())?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if manager
            .has_system_feature(Some("android.software.freeform_window_management"), 0)
            .map_err(|error| error.into_callback_failure())?
        {
            return Ok(true);
        }
        let resolver = context
            .content_resolver()
            .map_err(|error| error.into_callback_failure())?;
        native_settings_app_sdk::global_int(
            &resolver.resolver_client(),
            "enable_freeform_support",
            0,
        )
        .map(|value| value != 0)
    }
}
