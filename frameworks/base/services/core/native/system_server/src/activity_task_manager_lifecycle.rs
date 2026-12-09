// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SystemServer registration for the original ATMS Lifecycle and its one owner instance.

use crate::native_activity_task_manager::ActivityTaskManagerAuthority;
use crate::native_system_service::{SystemService, TargetUser};
use std::sync::Arc;

pub struct ActivityTaskManagerLifecycleSystemService {
    owner: Arc<ActivityTaskManagerAuthority>,
}

impl ActivityTaskManagerLifecycleSystemService {
    pub fn new(owner: Arc<ActivityTaskManagerAuthority>) -> Self {
        Self { owner }
    }
}

impl SystemService for ActivityTaskManagerLifecycleSystemService {
    fn name(&self) -> &'static str {
        "com.android.server.wm.ActivityTaskManagerService$Lifecycle"
    }

    fn on_start(&self) -> Result<(), String> {
        self.owner.on_start().map_err(|error| error.to_string())
    }

    fn on_user_unlocked(&self, user: &TargetUser) -> Result<(), String> {
        self.on_user_unlocked_typed(user).map_err(|error| match error {
            crate::native_system_service::SystemServicePhaseFailure::Diagnostic(message) => message,
            crate::native_system_service::SystemServicePhaseFailure::Original(error) => error.to_string(),
        })
    }

    fn on_user_unlocked_typed(&self, user: &TargetUser)
        -> Result<(), crate::native_system_service::SystemServicePhaseFailure> {
        let user_id = i32::try_from(user.user_id())
            .map_err(|_| crate::native_system_service::SystemServicePhaseFailure::Diagnostic(
                format!("ATMS unlocked user id out of range: {}", user.user_id())))?;
        self.owner
            .on_user_unlocked(user_id)
            .map_err(|error| crate::native_system_service::SystemServicePhaseFailure::Original(
                error.into_callback_failure()))
    }

    fn on_user_stopped(&self, user: &TargetUser) -> Result<(), String> {
        self.on_user_stopped_typed(user).map_err(|error| match error {
            crate::native_system_service::SystemServicePhaseFailure::Diagnostic(message) => message,
            crate::native_system_service::SystemServicePhaseFailure::Original(error) => error.to_string(),
        })
    }

    fn on_user_stopped_typed(&self, user: &TargetUser)
        -> Result<(), crate::native_system_service::SystemServicePhaseFailure> {
        let user_id = i32::try_from(user.user_id())
            .map_err(|_| crate::native_system_service::SystemServicePhaseFailure::Diagnostic(
                format!("ATMS stopped user id out of range: {}", user.user_id())))?;
        self.owner
            .on_user_stopped(user_id)
            .map_err(|error| crate::native_system_service::SystemServicePhaseFailure::Original(
                error.into_callback_failure()))
    }
}
