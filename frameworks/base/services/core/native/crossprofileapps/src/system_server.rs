// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Production composition for Android 14's `CrossProfileAppsService` owner.
//!
//! The original SystemServer constructs this Package-side service and `onStart()` immediately
//! publishes `crossprofileapps`, then publishes its one `CrossProfileAppsInternal` local service.
//! It has no boot phase, persistence restore, receiver, callback registry, Handler/Looper, or
//! executor of its own. This composition preserves that topology and leaves every dependency at
//! its original AOSP owner.

use crate::native_cross_profile_apps_owner::authority::CrossProfileAppsAuthority;
use crate::native_cross_profile_apps_owner::binder_service::{
    CrossProfileAppsLifecycle, NativeCrossProfileAppsAppOpsResetEndpoint,
    NativeCrossProfileAppsLocalAdapter, NativeCrossProfileAppsProfileBroadcastEndpoint,
    NativeCrossProfileAppsService,
};
use crate::native_cross_profile_apps_owner::model::*;
use binder::Strong;
use native_cross_profile_apps_aidl::aidl::com::android::server::pm::nativecrossprofileapps::INativeCrossProfileApps::INativeCrossProfileApps;
use std::sync::Arc;

/// Mandatory live AOSP-owner adapters used by the one CrossProfileApps authority.
///
/// Every adapter is queried live. None is a cache, mock, no-op, fallback, or second authority.
/// The D04 binding is deliberately explicit: use `UnavailableUntilD04` during D01-D03, in which
/// case launch APIs reject after their normal CrossProfileApps validation rather than pretending
/// to start an Activity.
pub struct NativeCrossProfileAppsSystemServerDependencies {
    pub package: Arc<dyn CrossProfileAppsPackageSource>,
    pub users: Arc<dyn CrossProfileAppsUserSource>,
    pub permissions: Arc<dyn CrossProfileAppsPermissionSource>,
    pub app_ops: Arc<dyn CrossProfileAppsAppOpsSource>,
    pub device_policy: Arc<dyn CrossProfileAppsDevicePolicySource>,
    pub activity_manager: Arc<dyn CrossProfileAppsActivityManagerSource>,
    pub metrics: Arc<dyn CrossProfileAppsMetricsSource>,
    pub activity_task_manager: CrossProfileAppsActivityTaskManagerBinding,
}

/// One constructed but not-yet-observable CrossProfileApps owner.
///
/// Host order is exactly:
///
/// 1. register the Binder returned by `release_binder_for_publication` under
///    `Context.CROSS_PROFILE_APPS_SERVICE` / `crossprofileapps`, then call
///    `mark_binder_published`;
/// 2. register the adapter returned by `release_local_service_for_publication` as the existing
///    `CrossProfileAppsInternal` LocalServices edge, then call `mark_local_service_published`.
///
/// The object has no late worker start and no synthetic readiness phase. D04 may call
/// `attach_activity_task_manager` exactly once when the real ActivityTaskManager authority is
/// live; before that only launch calls fail closed.
#[must_use = "the host must publish the Binder and the CrossProfileAppsInternal local service"]
pub struct UnpublishedNativeCrossProfileAppsService {
    binder: Strong<dyn INativeCrossProfileApps>,
    local_adapter: NativeCrossProfileAppsLocalAdapter,
    authority: Arc<CrossProfileAppsAuthority>,
    lifecycle: Arc<CrossProfileAppsLifecycle>,
}

impl UnpublishedNativeCrossProfileAppsService {
    /// API-34 `Context.CROSS_PROFILE_APPS_SERVICE`, published once by SystemServer.
    pub fn service_name() -> &'static str {
        CROSS_PROFILE_APPS_SERVICE
    }

    /// Releases the one Binder for host registration. The host retains the clone across a Binder
    /// registration retry and acknowledges only a successful registration through
    /// `mark_binder_published`.
    pub fn release_binder_for_publication(
        &self,
    ) -> Result<Strong<dyn INativeCrossProfileApps>, String> {
        self.lifecycle.release_binder_for_publication()?;
        Ok(self.binder.clone())
    }

    /// The one narrow direct projection of `CrossProfileAppsInternal` for its real local consumers.
    ///
    /// The host must connect it to the original DevicePolicy local-service edge, not expose it as
    /// an extra Binder service or hand it to a second owner. DevicePolicy maps only
    /// `CrossProfileAppsLocalError::PackageNotFound` from its package-permission query to the
    /// original `false` result; all other authority failures retain their error path.
    pub fn release_local_service_for_publication(
        &self,
    ) -> Result<NativeCrossProfileAppsLocalAdapter, String> {
        self.lifecycle.release_local_service_for_publication()?;
        Ok(self.local_adapter.clone())
    }

    /// Records completed `crossprofileapps` Binder registration before the local service is
    /// released, matching the two statements in `CrossProfileAppsService.onStart()`.
    pub fn mark_binder_published(&self) -> Result<(), String> {
        self.lifecycle.mark_binder_published()
    }

    /// Records completed publication of the one direct DevicePolicy adapter.
    pub fn mark_local_service_published(&self) -> Result<(), String> {
        self.lifecycle.mark_local_service_published()
    }

    /// Nullable lookup of the one `CrossProfileAppsInternal` effect used by DevicePolicy's
    /// AppOps reset path.
    ///
    /// This returns `None` until `mark_local_service_published` has acknowledged successful host
    /// registration. Integration must preserve that absence when exposing
    /// `DevicePolicyManagerInternal.supportsResetOp`; it must not attach a not-yet-published
    /// adapter and advertise a reset owner early.
    pub fn app_ops_reset_local_service(
        &self,
    ) -> Result<Option<NativeCrossProfileAppsAppOpsResetEndpoint>, String> {
        self.local_adapter.app_ops_reset_endpoint_if_published()
    }

    /// Nullable lookup of the published local-service edge used by DevicePolicy's managed-profile
    /// manifest-broadcast policy.
    ///
    /// DPMS starts before CrossProfileApps in API 34, so its profile-broadcast dispatcher must
    /// attach this endpoint after `mark_local_service_published`. Returning `None` beforehand
    /// preserves the real LocalServices ordering and prevents a broad, unpublished adapter from
    /// being mistaken for a ready permission authority.
    pub fn profile_broadcast_local_service(
        &self,
    ) -> Result<Option<NativeCrossProfileAppsProfileBroadcastEndpoint>, String> {
        self.local_adapter.profile_broadcast_endpoint_if_published()
    }

    /// Connects the sole D04 ActivityTaskManager handoff after it reaches real Native readiness.
    /// This has no thread or lifecycle side effect and cannot replace an existing attachment.
    pub fn attach_activity_task_manager(
        &self,
        source: Arc<dyn CrossProfileAppsActivityTaskManagerSource>,
    ) -> Result<(), CrossProfileAppsError> {
        self.authority.attach_activity_task_manager(source)
    }
}

/// Constructs the only CrossProfileApps authority and its two AOSP publication products.
///
/// Construction performs no SystemService lookup and starts no thread. All seven source adapters
/// are mandatory and must report their own live readiness before the owner can exist.
pub fn compose_native_cross_profile_apps(
    dependencies: NativeCrossProfileAppsSystemServerDependencies,
) -> Result<UnpublishedNativeCrossProfileAppsService, CrossProfileAppsError> {
    let lifecycle = Arc::new(CrossProfileAppsLifecycle::default());
    let authority = CrossProfileAppsAuthority::new(
        dependencies.package,
        dependencies.users,
        dependencies.permissions,
        dependencies.app_ops,
        dependencies.device_policy,
        dependencies.activity_manager,
        dependencies.metrics,
        dependencies.activity_task_manager,
    )?;
    let service = NativeCrossProfileAppsService::new(Arc::clone(&authority));
    let binder = service.into_binder();
    let local_adapter =
        NativeCrossProfileAppsLocalAdapter::new(Arc::clone(&authority), Arc::clone(&lifecycle));
    Ok(UnpublishedNativeCrossProfileAppsService {
        binder,
        local_adapter,
        authority,
        lifecycle,
    })
}
