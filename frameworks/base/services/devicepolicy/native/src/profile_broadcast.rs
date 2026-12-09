// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DevicePolicy's process-local managed-profile manifest-broadcast policy.
//!
//! User owns the profile-removal event and its typed payload. Package, CrossProfileApps,
//! Permission, Role, and ActivityManager remain authoritative for receiver facts, permission
//! decisions, role membership, and delivery. This module only reproduces API 34
//! `DevicePolicyManagerInternal.broadcastIntentToManifestReceivers` ordering and filtering.

#[cfg(native_services_image)]
use native_framework::native_binder_process;

#[cfg(target_os = "android")]
use native_framework::native_intent;

use crate::native_activity_manager_runtime::broadcast::FLAG_RECEIVER_INCLUDE_BACKGROUND;
use native_binder_process::{BinderCallingIdentity, BinderTransactionContext};
use native_intent::{ComponentName, Intent};
use std::sync::Arc;

pub const PERMISSION_MODIFY_QUIET_MODE: &str = "android.permission.MODIFY_QUIET_MODE";

/// Package-owned facts used only by DevicePolicy's manifest broadcast helper.
pub trait DevicePolicyProfileBroadcastPackageSource: Send + Sync + 'static {
    fn ensure_device_policy_profile_broadcast_package_ready(&self) -> Result<(), String>;

    /// API-34 `IPackageManager.queryIntentReceivers` with DevicePolicy's exact `STOCK_PM_FLAGS`,
    /// using the current Binder identity and Package's enabled/component/visibility filtering.
    /// Resolver order must be retained.
    fn query_manifest_receivers_for_current_identity(
        &self,
        intent: &Intent,
        user_id: i32,
    ) -> Result<Vec<ComponentName>, String>;

    /// API-34 `PackageManagerInternal.getPackage(packageName).isCrossProfile()`.
    fn package_declares_cross_profile(&self, package_name: &str) -> Result<bool, String>;

    /// API-34's `getPackageInfo(..., callingUid, userId)` check. This method is invoked only
    /// while DevicePolicy holds a scoped cleared Binder identity; `filter_calling_uid` is the
    /// identity captured before that scope.
    fn package_enabled_after_identity_clear(
        &self,
        package_name: &str,
        user_id: i32,
        filter_calling_uid: u32,
    ) -> Result<bool, String>;

    /// API-34 `PackageManager.getApplicationInfoAsUser(...).uid` under the current identity.
    /// `None` is the caught `NameNotFoundException` outcome.
    fn package_uid_for_current_identity(
        &self,
        package_name: &str,
        user_id: i32,
    ) -> Result<Option<u32>, String>;

    /// Package-scoped `queryBroadcastReceiversAsUser(..., GET_RECEIVERS)`. Resolver order and
    /// Package's current enabled/visibility filtering must be retained.
    fn query_role_holder_manifest_receivers_for_current_identity(
        &self,
        intent: &Intent,
        role_holder_package: &str,
        user_id: i32,
    ) -> Result<Vec<ComponentName>, String>;
}

/// CrossProfileApps' permission/AppOps decision, not a DevicePolicy-local grant projection.
pub trait DevicePolicyProfileBroadcastCrossProfileSource: Send + Sync + 'static {
    fn ensure_device_policy_profile_broadcast_cross_profile_ready(&self) -> Result<(), String>;

    /// API-34 `verifyPackageHasInteractAcrossProfilePermission`, including the permission/AppOps
    /// combination. `None` is the caught `NameNotFoundException` outcome.
    fn verify_package_has_interact_across_profile_permission(
        &self,
        package_name: &str,
        user_id: i32,
    ) -> Result<Option<bool>, String>;
}

/// Permission's component check used only for the `MODIFY_QUIET_MODE` alternative.
pub trait DevicePolicyProfileBroadcastPermissionSource: Send + Sync + 'static {
    fn ensure_device_policy_profile_broadcast_permission_ready(&self) -> Result<(), String>;

    /// API-34 `ActivityManager.checkComponentPermission` against the package's complete UID.
    fn check_component_permission(&self, permission: &str, uid: u32) -> Result<bool, String>;
}

/// Role's live holder projection for the single API-34 DevicePolicy management role.
pub trait DevicePolicyProfileBroadcastRoleSource: Send + Sync + 'static {
    fn ensure_device_policy_profile_broadcast_role_ready(&self) -> Result<(), String>;

    /// Returns the first holder in Role's ordered list while DevicePolicy holds a scoped cleared
    /// Binder identity, matching `getRoleHolderPackageNameOnUser`.
    fn device_policy_management_role_holder_after_identity_clear(
        &self,
        user_id: i32,
    ) -> Result<Option<String>, String>;
}

/// Narrow handoff to D03's one real BroadcastQueue authority.
pub trait DevicePolicyProfileBroadcastQueue: Send + Sync + 'static {
    fn ensure_device_policy_profile_broadcast_delivery_ready(&self) -> Result<(), String>;

    /// Enqueues one already-explicit manifest broadcast. Implementations must use D03's existing
    /// queue and Handler; they must not invoke a receiver inline or retain a second queue.
    fn enqueue_device_policy_manifest_broadcast(
        &self,
        intent: Intent,
        owner_payload: Vec<u8>,
        user_id: i32,
    ) -> Result<(), String>;
}

/// Mandatory live-owner dependencies for the profile manifest stage.
pub struct DevicePolicyProfileBroadcastDependencies {
    pub package: Arc<dyn DevicePolicyProfileBroadcastPackageSource>,
    pub cross_profile: Arc<dyn DevicePolicyProfileBroadcastCrossProfileSource>,
    pub permission: Arc<dyn DevicePolicyProfileBroadcastPermissionSource>,
    pub role: Arc<dyn DevicePolicyProfileBroadcastRoleSource>,
    pub broadcasts: Arc<dyn DevicePolicyProfileBroadcastQueue>,
}

pub(in crate::native_device_policy_service) struct DevicePolicyProfileBroadcastDispatcher {
    package: Arc<dyn DevicePolicyProfileBroadcastPackageSource>,
    cross_profile: Arc<dyn DevicePolicyProfileBroadcastCrossProfileSource>,
    permission: Arc<dyn DevicePolicyProfileBroadcastPermissionSource>,
    role: Arc<dyn DevicePolicyProfileBroadcastRoleSource>,
    broadcasts: Arc<dyn DevicePolicyProfileBroadcastQueue>,
}

impl DevicePolicyProfileBroadcastDispatcher {
    pub(in crate::native_device_policy_service) fn new(dependencies: DevicePolicyProfileBroadcastDependencies) -> Self {
        Self {
            package: dependencies.package,
            cross_profile: dependencies.cross_profile,
            permission: dependencies.permission,
            role: dependencies.role,
            broadcasts: dependencies.broadcasts,
        }
    }

    pub(in crate::native_device_policy_service) fn ensure_ready(&self) -> Result<(), String> {
        self.package
            .ensure_device_policy_profile_broadcast_package_ready()?;
        self.cross_profile
            .ensure_device_policy_profile_broadcast_cross_profile_ready()?;
        self.permission
            .ensure_device_policy_profile_broadcast_permission_ready()?;
        self.role
            .ensure_device_policy_profile_broadcast_role_ready()?;
        self.broadcasts
            .ensure_device_policy_profile_broadcast_delivery_ready()
    }

    pub(in crate::native_device_policy_service) fn broadcast_intent_to_manifest_receivers(
        &self,
        intent: &Intent,
        parent_user_id: i32,
        requires_permission: bool,
        owner_payload: &[u8],
    ) -> Result<(), String> {
        if parent_user_id < 0 {
            return Err(format!(
                "manifest broadcast requires a concrete parent user; parent={parent_user_id}"
            ));
        }
        let transaction = BinderTransactionContext::capture();
        self.ensure_ready()?;
        log::info!(
            "Sending {:?} broadcast to manifest receivers in user {parent_user_id}",
            intent.action
        );
        self.broadcast_intent_to_cross_profile_manifest_receivers(
            intent,
            owner_payload,
            parent_user_id,
            transaction.calling_uid(),
            requires_permission,
        )?;
        self.broadcast_explicit_intent_to_role_holder(intent, owner_payload, parent_user_id)
    }

    fn broadcast_intent_to_cross_profile_manifest_receivers(
        &self,
        intent: &Intent,
        owner_payload: &[u8],
        user_id: i32,
        calling_uid: u32,
        requires_permission: bool,
    ) -> Result<(), String> {
        let receivers = match self
            .package
            .query_manifest_receivers_for_current_identity(intent, user_id)
        {
            Ok(receivers) => receivers,
            Err(error) => {
                // API 34 catches IPackageManager's RemoteException for this first stage and then
                // still proceeds to the explicit role-holder stage.
                log::warn!(
                    "Cannot get manifest receivers for {:?}: {error}",
                    intent.action
                );
                return Ok(());
            }
        };

        for component in receivers {
            let package_name = component.package_name();
            let cross_profile_allowed = self.check_cross_profile_package_permissions(
                package_name,
                user_id,
                calling_uid,
                requires_permission,
            )?;
            let quiet_mode_allowed = if cross_profile_allowed {
                false
            } else {
                self.check_modify_quiet_mode_permission(package_name, user_id)?
            };
            if !cross_profile_allowed && !quiet_mode_allowed {
                continue;
            }

            log::info!("Sending {:?} broadcast to {package_name}", intent.action);
            let mut explicit_intent = intent.clone();
            explicit_intent.component = Some(component);
            explicit_intent.add_flags(FLAG_RECEIVER_INCLUDE_BACKGROUND);
            self.broadcasts.enqueue_device_policy_manifest_broadcast(
                explicit_intent,
                owner_payload.to_vec(),
                user_id,
            )?;
        }
        Ok(())
    }

    fn check_cross_profile_package_permissions(
        &self,
        package_name: &str,
        user_id: i32,
        calling_uid: u32,
        requires_permission: bool,
    ) -> Result<bool, String> {
        if !self.package.package_declares_cross_profile(package_name)? {
            return Ok(false);
        }
        if !requires_permission {
            return Ok(true);
        }

        let enabled = {
            let _identity = BinderCallingIdentity::clear();
            self.package
                .package_enabled_after_identity_clear(package_name, user_id, calling_uid)?
        };
        if !enabled {
            return Ok(false);
        }
        match self
            .cross_profile
            .verify_package_has_interact_across_profile_permission(package_name, user_id)?
        {
            Some(granted) => Ok(granted),
            None => {
                log::warn!("Cannot find package {package_name} to check cross-profile permissions");
                Ok(false)
            }
        }
    }

    fn check_modify_quiet_mode_permission(
        &self,
        package_name: &str,
        user_id: i32,
    ) -> Result<bool, String> {
        let Some(uid) = self
            .package
            .package_uid_for_current_identity(package_name, user_id)?
        else {
            log::warn!("Cannot find package {package_name} to check permissions");
            return Ok(false);
        };
        self.permission
            .check_component_permission(PERMISSION_MODIFY_QUIET_MODE, uid)
    }

    fn broadcast_explicit_intent_to_role_holder(
        &self,
        intent: &Intent,
        owner_payload: &[u8],
        user_id: i32,
    ) -> Result<(), String> {
        let role_holder = {
            let _identity = BinderCallingIdentity::clear();
            self.role
                .device_policy_management_role_holder_after_identity_clear(user_id)?
        };
        let Some(package_name) = role_holder else {
            return Ok(());
        };
        let receivers = self
            .package
            .query_role_holder_manifest_receivers_for_current_identity(
                intent,
                &package_name,
                user_id,
            )?;
        if receivers.is_empty() {
            log::info!(
                "Found no receivers for {:?} in role holder {package_name}",
                intent.action
            );
            return Ok(());
        }
        for component in receivers {
            let mut explicit_intent = intent.clone();
            explicit_intent.package_name = Some(package_name.clone());
            explicit_intent.component = Some(component);
            explicit_intent.add_flags(FLAG_RECEIVER_INCLUDE_BACKGROUND);
            self.broadcasts.enqueue_device_policy_manifest_broadcast(
                explicit_intent,
                owner_payload.to_vec(),
                user_id,
            )?;
        }
        Ok(())
    }
}
