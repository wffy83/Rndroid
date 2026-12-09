// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native system_server composition handoff for AlarmManager.

use crate::native_alarm::{
    AlarmConstants, AlarmError, NativeAlarmDependencies,
    NativeAlarmManagerInternal, NativeAlarmManagerService, ALARM_SERVICE_NAME, ALARM_THREAD_NAME,
};
use std::sync::Arc;

/// An owner prepared for the original onStart sequence. Phase 500 remains separate.
pub struct UnpublishedNativeAlarmOwner {
    /// Single AlarmManager authority retained by system_server.
    pub owner: Arc<NativeAlarmManagerService>,
    /// The one API-34 IAlarmManager Binder, retained before original onStart publication.
    pub binder: binder::SpIBinder,
    /// Original LocalService object retained after its registration.
    pub local: NativeAlarmManagerInternal,
}

impl UnpublishedNativeAlarmOwner {
    /// Runs the original onStart sequence up to, but not including, LocalService/Binder
    /// publication. The owner remains unpublished even after this succeeds.
    /// # Safety
    /// Shared Thread parent/uncaught setup must already match the original SystemServer entry.
    unsafe fn on_start_before_publication(&self) -> Result<(), AlarmStartFailure> {
        self.owner.on_start_clock_and_state_receivers()
            .map_err(AlarmStartFailure::Start)?;
        self.owner.on_start_thread_and_activity_manager()
            .map_err(AlarmStartFailure::Thread)
    }

    /// Runs the complete original onStart: prefix under its original locks, then LocalService
    /// registration followed by Binder ServiceManager registration. A partial publication is
    /// retained on failure, as in SystemService.onStart; no synthetic rollback is attempted.
    /// # Safety
    /// Shared Thread parent/uncaught setup must already match the original SystemServer entry.
    pub unsafe fn on_start(&self) -> Result<(), AlarmStartFailure> {
        self.on_start_before_publication()?;
        crate::native_alarm::local_service::publish(self.local.clone())
            .map_err(AlarmStartFailure::LocalPublish)?;
        native_framework::native_framework_service_manager::add_service(ALARM_SERVICE_NAME,
            self.binder.clone()).map_err(AlarmStartFailure::BinderPublish)
    }

    /// Returns the fixed AOSP ServiceManager registration name.
    pub fn binder_service_name(&self) -> &'static str {
        ALARM_SERVICE_NAME
    }

    /// Returns the fixed AOSP kernel-waiter thread name.
    pub fn alarm_thread_name(&self) -> &'static str {
        ALARM_THREAD_NAME
    }
}

/// Distinguishes the original onStart prefix failure from Thread construction/start failure.
#[derive(Debug)]
pub enum AlarmStartFailure {
    /// A pre-thread onStart operation failed with its original owner error.
    Start(AlarmError),
    /// The original AlarmThread construction or start failed.
    Thread(crate::native_alarm::AlarmThreadStartFailure),
    /// The original LocalServices registration rejected a duplicate AlarmManagerInternal.
    LocalPublish(native_framework::native_local_services::DuplicateService),
    /// ServiceManager's original Binder publication returned a failure.
    BinderPublish(native_framework::native_framework_service_manager::BinderFailure),
}
impl std::fmt::Display for AlarmStartFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Start(error) => write!(f, "AlarmManager onStart: {error}"),
            Self::Thread(error) => write!(f, "AlarmManager AlarmThread: {error}"),
            Self::LocalPublish(error) => write!(f, "AlarmManager LocalService publication: {error}"),
            Self::BinderPublish(error) => write!(f, "AlarmManager Binder publication: {error}"),
        }
    }
}
impl std::error::Error for AlarmStartFailure {}

impl AlarmStartFailure {
    /// Transfers onStart's actual producer payload through SystemService's typed boundary.
    /// Thread metadata is borrowed from its original construction/start result, never captured
    /// or inferred here. Missing readout and publication diagnostics remain opaque errors.
    pub fn into_callback_failure(self) -> native_handler_runtime::CallbackFailure {
        match self {
            Self::Start(error) => error.into_callback_failure(),
            Self::Thread(error) => {
                let original = match &error {
                    crate::native_alarm::AlarmThreadStartFailure::Construction(error) => error.uncaught(),
                    crate::native_alarm::AlarmThreadStartFailure::Start(error) =>
                        native_thread_client::start_failure_uncaught(error),
                };
                match original {
                    Some(original) => unsafe { native_handler_runtime::CallbackFailure::from_uncaught(original) },
                    None => native_handler_runtime::CallbackFailure::new(error),
                }
            }
            error => native_handler_runtime::CallbackFailure::new(error),
        }
    }
}

/// Builds constructor-owned fields. This is not a readiness receipt or permission to publish.
pub fn compose_native_alarm(
    dependencies: NativeAlarmDependencies,
    constants: AlarmConstants,
) -> Result<UnpublishedNativeAlarmOwner, AlarmError> {
    let owner = NativeAlarmManagerService::compose(dependencies, constants)?;
    Ok(UnpublishedNativeAlarmOwner {
        binder: crate::native_alarm::binder_transport::new_binder(owner.clone()),
        local: NativeAlarmManagerInternal::new(owner.clone()),
        owner,
    })
}
