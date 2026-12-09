// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! WMS's mActivityManagerAppTransitionNotifier instance field initializer. Its finished
//! callback follows the same Root Record and delivers the original APP completion.

use crate::window_manager::wms_instance::WindowManagerService;
#[cfg(target_os = "android")]
use crate::native_activity_task_manager::ActivityTaskAppTransitionListener;
use std::sync::Weak;

/// The one listener identity created before the WMS constructor's LockGuard first statement.
pub(in crate::window_manager) struct AppTransitionNotifier {
    service: Weak<WindowManagerService>,
}

#[cfg(target_os = "android")]
impl ActivityTaskAppTransitionListener for AppTransitionNotifier {
    fn on_app_transition_finished_locked(self: std::sync::Arc<Self>, token: &binder::SpIBinder)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        AppTransitionNotifier::on_app_transition_finished_locked(&self, token)
    }
}

impl AppTransitionNotifier {
    pub(in crate::window_manager) fn on_app_transition_finished_locked(&self, token: &binder::SpIBinder)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let record = service.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?
            .activity_for_token(token).map_err(crate::window_manager::display_area::ordering_failure)?;
        let Some(record) = record else { return Ok(()); };
        record.notify_app_transition_finished(&service)
    }

    pub(in crate::window_manager) fn new(service: Weak<WindowManagerService>) -> Self {
        Self { service }
    }

    /// Java's cancelled callback has an intentionally empty body.
    #[allow(dead_code)]
    pub(in crate::window_manager) fn on_app_transition_cancelled_locked(&self, _keyguard_cancelled: bool) {}
}
