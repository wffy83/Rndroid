// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

use crate::native_power::{
    NativePowerAuthority, PowerConstructionDependencies,
    PowerError, ShutdownEffects, UnpublishedPowerBinder, POWER_SERVICE_NAME,
};
use std::sync::Arc;

/// Ordered `SystemServer.startBootstrapServices()` composition for the sole `power` owner.
///
/// Integration registers the returned Binder under the existing `power` service name and installs
/// the same authority `Arc` as the in-process PowerManagerInternal implementation.  There is no
/// second service object or copied local-service state.
pub struct NativePowerSystemServer {
    authority: Arc<NativePowerAuthority>,
    binder: UnpublishedPowerBinder,
}

impl NativePowerSystemServer {
    pub fn construct(
        construction: PowerConstructionDependencies,
    ) -> Result<Self, PowerError> {
        let authority = NativePowerAuthority::new(construction)?;
        Ok(Self {
            binder: UnpublishedPowerBinder::new(authority.clone()),
            authority,
        })
    }

    pub fn service_name(&self) -> &'static str {
        POWER_SERVICE_NAME
    }

    /// The same Binder object for the original onStart publication; reading it changes no
    /// readiness state. ServiceManager owns the actual publication result.
    pub fn binder(&self) -> binder::SpIBinder {
        self.binder.as_binder()
    }

    /// Only the first operation of PMS.onStart. The caller must still publish the
    /// same LocalService and register the original Watchdog monitor/Handler afterward.
    /// No synthetic ready flag is set, including when Framework catches RemoteException.
    pub fn publish_binder_service(&self) -> Result<(), native_framework::native_framework_service_manager::BinderFailure> {
        use native_framework::native_framework_service_manager::{add_service_with_options,
            DUMP_FLAG_PRIORITY_DEFAULT, DUMP_FLAG_PRIORITY_CRITICAL};
        add_service_with_options(POWER_SERVICE_NAME, self.binder(), false,
            DUMP_FLAG_PRIORITY_DEFAULT | DUMP_FLAG_PRIORITY_CRITICAL)
    }

    /// Original second onStart operation. Duplicate registration remains an error;
    /// the same authority as Binder is retained in the shared LocalServices registry.
    pub fn publish_local_service(&self) -> Result<(), native_framework::native_local_services::DuplicateService> {
        crate::native_power::local_service::publish_local_service(self.authority.clone())
    }

    /// Last two original onStart operations, after Binder and LocalService publication.
    /// The same authority and Power Handler are registered; no replacement monitor state/thread.
    /// SystemServer must start the complete Watchdog earlier. This helper is not yet invoked.
    pub fn register_watchdog(&self) -> Result<(), PowerError> {
        let watchdog = crate::native_watchdog::Watchdog::process_shared()
            .map_err(|error| PowerError::Environment(error.to_string()))?;
        watchdog.add_monitor(self.authority.clone());
        watchdog.add_thread(self.authority.watchdog_handler());
        Ok(())
    }

    pub fn system_services_ready(&self) -> Result<(), PowerError> {
        self.authority.system_ready()
    }

    /// Original PowerManagerService.onBootPhase(PHASE_THIRD_PARTY_APPS_CAN_START).
    pub fn third_party_apps_can_start(&self) -> Result<(), PowerError> {
        self.authority.third_party_apps_can_start()
    }

    pub fn boot_completed(&self) -> Result<(), PowerError> {
        self.authority.boot_completed()
    }

    pub fn local_service(&self) -> Arc<NativePowerAuthority> {
        self.authority.clone()
    }

    /// Supply the one process-owned ShutdownThread to the already-published
    /// Power Binder after its actual UI and worker dependencies are composed.
    pub fn install_shutdown(&self, shutdown: Arc<dyn ShutdownEffects>) -> Result<(), &'static str> {
        self.binder.install_shutdown(shutdown)
    }

}
