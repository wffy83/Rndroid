// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Binder boundary and local DevicePolicy projection for Android 14 CrossProfileApps.
//!
//! `CrossProfileAppsService.onStart()` publishes its Binder and then its one
//! `CrossProfileAppsInternal` local service. Neither publication adds a worker, callback list, or
//! Binder-death relationship: all policy remains in the one authority and Binder calls execute on
//! their incoming system-server Binder thread.

use crate::native_cross_profile_apps_owner::authority::CrossProfileAppsAuthority;
use crate::native_cross_profile_apps_owner::model::*;
use crate::native_cross_profile_apps_owner::wire;
use binder::{BinderFeatures, ExceptionCode, Interface, Status, Strong};
use native_framework::native_binder_process::BinderTransactionContext;
use native_cross_profile_apps_aidl::aidl::com::android::server::pm::nativecrossprofileapps::INativeCrossProfileApps::{
    BnNativeCrossProfileApps, INativeCrossProfileApps,
};
use std::sync::{Arc, Mutex, MutexGuard};

/// Exact publication ordering state for the two `CrossProfileAppsService.onStart()` products.
///
/// This is a composition gate, not an Android authority and not a service lookup. The host owns
/// Binder/LocalServices registration and must acknowledge each completed registration explicitly.
#[derive(Default)]
pub(in crate::native_cross_profile_apps_owner) struct CrossProfileAppsLifecycle {
    state: Mutex<CrossProfileAppsLifecycleState>,
}

#[derive(Default)]
struct CrossProfileAppsLifecycleState {
    binder_released: bool,
    binder_published: bool,
    local_service_released: bool,
    local_service_published: bool,
}

impl CrossProfileAppsLifecycle {
    pub(in crate::native_cross_profile_apps_owner) fn release_binder_for_publication(&self) -> Result<(), String> {
        let mut state = self.lock()?;
        if state.binder_released {
            return Err(
                "CrossProfileApps Binder was released for publication more than once".to_owned(),
            );
        }
        if state.binder_published || state.local_service_released || state.local_service_published {
            return Err(
                "CrossProfileApps Binder release occurred after a later onStart publication edge"
                    .to_owned(),
            );
        }
        state.binder_released = true;
        Ok(())
    }

    pub(in crate::native_cross_profile_apps_owner) fn mark_binder_published(&self) -> Result<(), String> {
        let mut state = self.lock()?;
        if !state.binder_released {
            return Err(
                "CrossProfileApps Binder was marked published before host registration".to_owned(),
            );
        }
        if state.binder_published {
            return Err("CrossProfileApps Binder publication was marked more than once".to_owned());
        }
        if state.local_service_released || state.local_service_published {
            return Err(
                "CrossProfileApps Binder publication was marked after LocalServices handling"
                    .to_owned(),
            );
        }
        state.binder_published = true;
        Ok(())
    }

    pub(in crate::native_cross_profile_apps_owner) fn release_local_service_for_publication(&self) -> Result<(), String> {
        let mut state = self.lock()?;
        if !state.binder_published {
            return Err(
                "CrossProfileApps local service release requires published Binder registration"
                    .to_owned(),
            );
        }
        if state.local_service_released {
            return Err(
                "CrossProfileApps local service was released for publication more than once"
                    .to_owned(),
            );
        }
        if state.local_service_published {
            return Err(
                "CrossProfileApps local service release occurred after publication".to_owned(),
            );
        }
        state.local_service_released = true;
        Ok(())
    }

    pub(in crate::native_cross_profile_apps_owner) fn mark_local_service_published(&self) -> Result<(), String> {
        let mut state = self.lock()?;
        if !state.binder_published || !state.local_service_released {
            return Err(
                "CrossProfileApps local publication requires the prior Binder publication edge"
                    .to_owned(),
            );
        }
        if state.local_service_published {
            return Err(
                "CrossProfileApps local service publication was marked more than once".to_owned(),
            );
        }
        state.local_service_published = true;
        Ok(())
    }

    pub(in crate::native_cross_profile_apps_owner) fn require_local_service_published(&self) -> Result<(), String> {
        let state = self.lock()?;
        if !state.local_service_published {
            return Err(
                "CrossProfileApps local service is unavailable before host publication".to_owned(),
            );
        }
        Ok(())
    }

    pub(in crate::native_cross_profile_apps_owner) fn is_local_service_published(&self) -> Result<bool, String> {
        Ok(self.lock()?.local_service_published)
    }

    fn lock(&self) -> Result<MutexGuard<'_, CrossProfileAppsLifecycleState>, String> {
        self.state
            .lock()
            .map_err(|_| "CrossProfileApps publication-state lock is poisoned".to_owned())
    }
}

/// The one public Binder facade over `CrossProfileAppsServiceImpl`'s authority.
pub(in crate::native_cross_profile_apps_owner) struct NativeCrossProfileAppsService {
    authority: Arc<CrossProfileAppsAuthority>,
}

impl NativeCrossProfileAppsService {
    pub(in crate::native_cross_profile_apps_owner) fn new(authority: Arc<CrossProfileAppsAuthority>) -> Self {
        Self { authority }
    }

    pub(in crate::native_cross_profile_apps_owner) fn into_binder(self) -> Strong<dyn INativeCrossProfileApps> {
        BnNativeCrossProfileApps::new_binder(self, BinderFeatures::default())
    }

    fn transaction(&self) -> binder::Result<BinderTransactionContext> {
        // AOSP's Binder object has no separate post-publication readiness bit. Once the host has
        // registered this object, a concurrent first transaction must not be rejected merely
        // because host-side publication bookkeeping has not yet returned.
        Ok(BinderTransactionContext::capture())
    }

    fn caller(transaction: &BinderTransactionContext) -> CrossProfileCaller {
        CrossProfileCaller {
            uid: transaction.calling_uid(),
            pid: transaction.calling_pid(),
        }
    }
}

impl Interface for NativeCrossProfileAppsService {}

impl INativeCrossProfileApps for NativeCrossProfileAppsService {
    fn r#startActivityAsUser(
        &self,
        request: &wire::AidlStartActivityRequest,
    ) -> binder::Result<()> {
        let transaction = self.transaction()?;
        let request = wire::start_activity_request_from_aidl(request).map_err(illegal_argument)?;
        self.authority
            .start_activity_as_user(Self::caller(&transaction), request)
            .map_err(cross_profile_status)
    }

    fn r#startActivityAsUserByIntent(
        &self,
        request: &wire::AidlStartIntentRequest,
    ) -> binder::Result<()> {
        let transaction = self.transaction()?;
        let request = wire::start_intent_request_from_aidl(request).map_err(illegal_argument)?;
        self.authority
            .start_activity_as_user_by_intent(Self::caller(&transaction), request)
            .map_err(cross_profile_status)
    }

    fn r#getTargetUserProfiles(&self, calling_package: &str) -> binder::Result<Vec<i32>> {
        let transaction = self.transaction()?;
        self.authority
            .get_target_user_profiles(Self::caller(&transaction), calling_package)
            .and_then(|profiles| {
                profiles
                    .into_iter()
                    .map(wire::user_id_to_wire)
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(CrossProfileAppsError::IllegalState)
            })
            .map_err(cross_profile_status)
    }

    fn r#canInteractAcrossProfiles(&self, calling_package: &str) -> binder::Result<bool> {
        let transaction = self.transaction()?;
        self.authority
            .can_interact_across_profiles(Self::caller(&transaction), calling_package)
            .map_err(cross_profile_status)
    }

    fn r#canRequestInteractAcrossProfiles(&self, calling_package: &str) -> binder::Result<bool> {
        let transaction = self.transaction()?;
        self.authority
            .can_request_interact_across_profiles(Self::caller(&transaction), calling_package)
            .map_err(cross_profile_status)
    }

    fn r#setInteractAcrossProfilesAppOp(
        &self,
        user_id: i32,
        package_name: &str,
        new_mode: i32,
    ) -> binder::Result<()> {
        let transaction = self.transaction()?;
        let user_id = wire::user_id_from_wire(user_id).map_err(illegal_argument)?;
        self.authority
            .set_interact_across_profiles_app_op(
                Self::caller(&transaction),
                user_id,
                package_name,
                CrossProfileAppOpMode(new_mode),
            )
            .map_err(cross_profile_status)
    }

    fn r#canConfigureInteractAcrossProfiles(
        &self,
        user_id: i32,
        package_name: &str,
    ) -> binder::Result<bool> {
        let transaction = self.transaction()?;
        let user_id = wire::user_id_from_wire(user_id).map_err(illegal_argument)?;
        self.authority
            .can_configure_interact_across_profiles(
                Self::caller(&transaction),
                user_id,
                package_name,
            )
            .map_err(cross_profile_status)
    }

    fn r#canUserAttemptToConfigureInteractAcrossProfiles(
        &self,
        user_id: i32,
        package_name: &str,
    ) -> binder::Result<bool> {
        let transaction = self.transaction()?;
        let user_id = wire::user_id_from_wire(user_id).map_err(illegal_argument)?;
        self.authority
            .can_user_attempt_to_configure_interact_across_profiles(
                Self::caller(&transaction),
                user_id,
                package_name,
            )
            .map_err(cross_profile_status)
    }

    fn r#resetInteractAcrossProfilesAppOps(
        &self,
        user_id: i32,
        package_names: &[String],
    ) -> binder::Result<()> {
        let transaction = self.transaction()?;
        let user_id = wire::user_id_from_wire(user_id).map_err(illegal_argument)?;
        self.authority
            .reset_interact_across_profiles_app_ops(
                Self::caller(&transaction),
                user_id,
                package_names,
            )
            .map_err(cross_profile_status)
    }

    fn r#clearInteractAcrossProfilesAppOps(&self, user_id: i32) -> binder::Result<()> {
        let transaction = self.transaction()?;
        let user_id = wire::user_id_from_wire(user_id).map_err(illegal_argument)?;
        self.authority
            .clear_interact_across_profiles_app_ops(Self::caller(&transaction), user_id)
            .map_err(cross_profile_status)
    }
}

/// Narrow in-process projection of Android 14's one `CrossProfileAppsInternal` local service.
///
/// It is not Binder, does not copy the authority, and has no callback/death handling. In
/// particular, `set_interact_across_profiles_app_op` captures the *current* Binder identity at
/// the DevicePolicy call site, just as `CrossProfileAppsServiceImpl.LocalService` reads its
/// Injector there. DevicePolicy and any other original internal consumer retain their own
/// authorization and clean-identity scopes before they enter this adapter; it is not a
/// DevicePolicy-specific copy of CrossProfileApps.
#[derive(Clone)]
pub struct NativeCrossProfileAppsLocalAdapter {
    authority: Arc<CrossProfileAppsAuthority>,
    lifecycle: Arc<CrossProfileAppsLifecycle>,
}

impl NativeCrossProfileAppsLocalAdapter {
    pub(in crate::native_cross_profile_apps_owner) fn new(
        authority: Arc<CrossProfileAppsAuthority>,
        lifecycle: Arc<CrossProfileAppsLifecycle>,
    ) -> Self {
        Self {
            authority,
            lifecycle,
        }
    }

    pub fn verify_package_has_interact_across_profile_permission(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<bool, CrossProfileAppsLocalError> {
        self.authority
            .verify_package_has_interact_across_profile_permission(package_name, user_id)
    }

    pub fn verify_uid_has_interact_across_profile_permission(
        &self,
        package_name: &str,
        uid: u32,
    ) -> Result<bool, CrossProfileAppsError> {
        self.authority
            .verify_uid_has_interact_across_profile_permission(package_name, uid)
    }

    pub fn get_target_user_profiles(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<Vec<u32>, CrossProfileAppsError> {
        self.authority
            .get_target_user_profiles_for_local_caller(package_name, user_id)
    }

    pub fn set_interact_across_profiles_app_op(
        &self,
        package_name: &str,
        new_mode: CrossProfileAppOpMode,
        user_id: u32,
    ) -> Result<(), CrossProfileAppsError> {
        let transaction = BinderTransactionContext::capture();
        self.authority
            .set_interact_across_profiles_app_op_for_local_caller(
                NativeCrossProfileAppsService::caller(&transaction),
                package_name,
                new_mode,
                user_id,
            )
    }

    pub(in crate::native_cross_profile_apps_owner) fn app_ops_reset_endpoint_if_published(
        &self,
    ) -> Result<Option<NativeCrossProfileAppsAppOpsResetEndpoint>, String> {
        if !self.lifecycle.is_local_service_published()? {
            return Ok(None);
        }
        Ok(Some(NativeCrossProfileAppsAppOpsResetEndpoint {
            authority: Arc::clone(&self.authority),
            lifecycle: Arc::clone(&self.lifecycle),
        }))
    }

    pub(in crate::native_cross_profile_apps_owner) fn profile_broadcast_endpoint_if_published(
        &self,
    ) -> Result<Option<NativeCrossProfileAppsProfileBroadcastEndpoint>, String> {
        if !self.lifecycle.is_local_service_published()? {
            return Ok(None);
        }
        Ok(Some(NativeCrossProfileAppsProfileBroadcastEndpoint {
            authority: Arc::clone(&self.authority),
            lifecycle: Arc::clone(&self.lifecycle),
        }))
    }
}

/// The nullable `CrossProfileAppsInternal` projection consumed by DevicePolicy's AppOps reset.
///
/// This is intentionally narrower than the complete local service: it can only apply the one
/// `setInteractAcrossProfilesAppOp` effect used by
/// `DevicePolicyManagerInternal.resetOp`. The production host can obtain it only after the real
/// local service publication has completed, so an absent endpoint remains the same `null`
/// LocalServices result that makes API-34 `supportsResetOp` return false.
#[derive(Clone)]
pub struct NativeCrossProfileAppsAppOpsResetEndpoint {
    authority: Arc<CrossProfileAppsAuthority>,
    lifecycle: Arc<CrossProfileAppsLifecycle>,
}

impl NativeCrossProfileAppsAppOpsResetEndpoint {
    /// Applies a semantic reset outcome through the existing local-caller effect path.
    ///
    /// The endpoint is unavailable until the host has published the real
    /// `CrossProfileAppsInternal` local service. It captures the active Binder caller without
    /// clearing or replacing it; the authority performs only the API-34 identity scopes required
    /// by the downstream Package/AppOps calls.
    pub fn set_interact_across_profiles_app_op_for_local_reset(
        &self,
        package_name: &str,
        reset_mode: CrossProfileAppsLocalAppOpResetMode,
        user_id: u32,
    ) -> Result<(), CrossProfileAppsError> {
        self.lifecycle
            .require_local_service_published()
            .map_err(CrossProfileAppsError::IllegalState)?;
        let transaction = BinderTransactionContext::capture();
        self.authority
            .set_interact_across_profiles_app_op_for_local_reset(
                NativeCrossProfileAppsService::caller(&transaction),
                package_name,
                reset_mode,
                user_id,
            )
    }
}

/// Published `CrossProfileAppsInternal` projection consumed by DevicePolicy's profile broadcasts.
///
/// This is narrower than the complete local service and is obtainable only after the host has
/// published that service. It preserves API 34's sole recoverable lookup failure as `None`:
/// DevicePolicy catches `PackageManager.NameNotFoundException`, while a broken Package,
/// Permission, or AppOps authority remains an error and cannot silently deny the permission.
#[derive(Clone)]
pub struct NativeCrossProfileAppsProfileBroadcastEndpoint {
    authority: Arc<CrossProfileAppsAuthority>,
    lifecycle: Arc<CrossProfileAppsLifecycle>,
}

impl NativeCrossProfileAppsProfileBroadcastEndpoint {
    /// Verifies that the exact LocalServices publication edge remains complete.
    pub fn ensure_ready(&self) -> Result<(), String> {
        self.lifecycle.require_local_service_published()?;
        self.authority
            .ensure_profile_broadcast_ready()
            .map_err(|error| error.to_string())
    }

    /// Applies `CrossProfileAppsInternal.verifyPackageHasInteractAcrossProfilePermission`.
    ///
    /// `Ok(None)` is exactly the caught API-34 package-not-found outcome. `Ok(Some(false))` is a
    /// real Permission/AppOps denial, and every owner/composition failure remains `Err`.
    pub fn verify_package_has_interact_across_profile_permission(
        &self,
        package_name: &str,
        user_id: i32,
    ) -> Result<Option<bool>, String> {
        self.ensure_ready()?;
        let user_id =
            u32::try_from(user_id).map_err(|_| format!("negative Android user ID {user_id}"))?;
        match self
            .authority
            .verify_package_has_interact_across_profile_permission(package_name, user_id)
        {
            Ok(granted) => Ok(Some(granted)),
            Err(CrossProfileAppsLocalError::PackageNotFound { .. }) => Ok(None),
            Err(CrossProfileAppsLocalError::Authority(error)) => Err(error.to_string()),
        }
    }
}

fn cross_profile_status(error: CrossProfileAppsError) -> Status {
    match error {
        CrossProfileAppsError::Security(message) => security(message),
        CrossProfileAppsError::IllegalArgument(message) => illegal_argument(message),
        CrossProfileAppsError::IllegalState(message) => illegal_state(message),
    }
}

pub(in crate::native_cross_profile_apps_owner) fn illegal_argument(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT, Some(message.into()))
}

pub(in crate::native_cross_profile_apps_owner) fn illegal_state(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(message.into()))
}

pub(in crate::native_cross_profile_apps_owner) fn security(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::SECURITY, Some(message.into()))
}
