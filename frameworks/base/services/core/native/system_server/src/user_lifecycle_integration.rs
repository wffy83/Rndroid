// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original UserManagerService.LifeCycle registration over the existing User authority.
use native_framework::native_activity_thread_runtime::NativeApplicationContext;
use native_framework::native_content_settings_client::NativeSettingsIntClient;
use native_framework::native_handler_runtime::CallbackFailure;
use crate::native_package_service::PackageSnapshotAuthority;
use crate::native_system_service::{SystemService, SystemServicePhaseFailure, TargetUser,
    PHASE_ACTIVITY_MANAGER_READY};
use crate::native_user_service::{UnpublishedNativeUserService, USER_SERVICE_NAME};
use std::sync::Arc;

pub(crate) struct UserLifecycleSystemService {
    pub service: Arc<UnpublishedNativeUserService>,
    pub package: PackageSnapshotAuthority,
    pub context: NativeApplicationContext,
    pub settings: NativeSettingsIntClient,
}

impl SystemService for UserLifecycleSystemService {
    fn name(&self) -> &'static str { "com.android.server.pm.UserManagerService$LifeCycle" }

    fn on_start(&self) -> Result<(), String> {
        self.on_start_typed().map_err(|error| format!("{error:?}"))
    }

    fn on_start_typed(&self) -> Result<(), SystemServicePhaseFailure> {
        native_framework::native_framework_service_manager::add_service(
            USER_SERVICE_NAME, self.service.binder().as_binder())
            .map_err(|error| phase_failure(Box::new(error)))?;
        self.service.publication_complete().map_err(|error| phase_failure(Box::new(error)))
    }

    fn on_boot_phase(&self, phase: i32) -> Result<(), String> {
        self.on_boot_phase_typed(phase).map_err(|error| format!("{error:?}"))
    }

    fn on_boot_phase_typed(&self, phase: i32) -> Result<(), SystemServicePhaseFailure> {
        if phase == PHASE_ACTIVITY_MANAGER_READY {
            self.service.authority().activity_manager_ready(&self.context, self.settings.clone(),
                || self.package.is_device_upgrading()).map_err(phase_failure)?;
        }
        Ok(())
    }

    fn on_user_starting(&self, user: &TargetUser) -> Result<(), String> {
        self.on_user_starting_typed(user).map_err(|error| format!("{error:?}"))
    }

    fn on_user_starting_typed(&self, user: &TargetUser) -> Result<(), SystemServicePhaseFailure> {
        if user.user_id() != 0 {
            return Err(SystemServicePhaseFailure::Diagnostic(
                "User LifeCycle non-system start/quiet-profile AppOps path is unfinished".into()));
        }
        self.service.authority().on_system_user_starting(user.is_full())
            .map_err(|error| phase_failure(Box::new(error)))
    }

    fn on_user_unlocking(&self, user: &TargetUser) -> Result<(), String> {
        self.service.authority().on_user_unlocking(user.user_id() as i32);
        Ok(())
    }
}

fn phase_failure(error: Box<dyn std::error::Error + Send + Sync>) -> SystemServicePhaseFailure {
    let error = match error.downcast::<CallbackFailure>() {
        Ok(failure) => return SystemServicePhaseFailure::Original(*failure),
        Err(error) => error,
    };
    let error = match error.downcast::<binder::Status>() {
        Ok(status) => match native_framework::native_binder_death::proxy::into_uncaught_exception(*status) {
            Ok(original) => return SystemServicePhaseFailure::Original(unsafe {
                CallbackFailure::from_uncaught(original)
            }),
            Err(status) => Box::new(status) as Box<dyn std::error::Error + Send + Sync>,
        },
        Err(error) => error,
    };
    // Keep the actual producer object. A legacy opaque error is not reclassified or given
    // a fabricated Throwable/stack; its richer producer readout remains a separate P1.
    SystemServicePhaseFailure::Original(CallbackFailure::from_boxed(error))
}
