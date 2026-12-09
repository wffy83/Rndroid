// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! JobSchedulerService.StandbyTracker's one AppStandby listener registration.

use crate::native_job_store::service::{JobSchedulerService, ServiceError};
use crate::native_appstandby_networkpolicy::{
    AppIdleStateChangeListener, NativeAppStandbyNetworkPolicyOwner,
};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Weak};

struct StandbyCallback(Weak<JobSchedulerService>);
impl AppIdleStateChangeListener for StandbyCallback {
    fn on_app_idle_state_changed(&self, _package: &str, _user: i32, _idle: bool,
        _bucket: i32, _reason: i32) -> Result<(), CallbackFailure> {
        // API-34 moved this notification's Job work to QuotaController.
        Ok(())
    }

    fn on_user_interaction_started(&self, _package: &str, _user: i32)
        -> Result<(), CallbackFailure> {
        let Some(_service) = self.0.upgrade() else { return Ok(()); };
        // This non-default callback always resolves PackageManagerInternal.getPackageUid
        // before UsageStats.getTimeSinceLastJobRun, then counts actual deferred JobStatus rows
        // and conditionally writes BatteryStats and FrameworkStatsLog. No missing source may
        // be interpreted as an unknown UID or zero deferred jobs.
        Err(CallbackFailure::new(ServiceError::Incomplete(
            "StandbyTracker user-interaction Package/Usage/JobStatus/BatteryStats chain")))
    }
}

/// The original app-standby listener identity retained by the AppStandby owner.
pub(crate) struct StandbyTracker {
    _app_standby: Arc<NativeAppStandbyNetworkPolicyOwner>,
    _listener: Arc<StandbyCallback>,
}
impl StandbyTracker {
    /// Registers after CountQuotaTracker setup and before JobSchedulerInternal publication.
    /// AppStandby does not replay current bucket state during this registration.
    pub(crate) fn new(service: &Arc<JobSchedulerService>) -> Result<Self, ServiceError> {
        let app_standby = NativeAppStandbyNetworkPolicyOwner::get().ok_or(ServiceError::Incomplete(
            "JobSchedulerService AppStandbyInternal LocalService"))?;
        let listener = Arc::new(StandbyCallback(Arc::downgrade(service)));
        app_standby.add_listener(listener.clone());
        Ok(Self { _app_standby: app_standby, _listener: listener })
    }
}
