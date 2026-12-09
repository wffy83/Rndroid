// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Zero-state joins from CrossProfileApps' consumer contracts to existing AOSP owners.

use crate::native_activity_manager_service::cross_profile_apps::ActivityManagerCrossProfileAppsProjection;
use crate::native_appops_service::NativeCrossProfileAppsAppOpsSource;
use crate::native_cross_profile_apps_owner::{
    CrossProfileAppOpMode, CrossProfileAppsActivityManagerSource, CrossProfileAppsAppOpsSource,
    CrossProfileAppsChangedBroadcast, CrossProfileAppsDevicePolicySource,
    CrossProfileAppsPackageSource, CrossProfileAppsPermissionSource, CrossProfileAppsUserSource,
    CrossProfileBroadcastTarget, CrossProfileIntent, CrossProfileResolvedActivity,
};
use crate::native_device_policy_service::NativeDevicePolicyCrossProfileAppsProjection;
use crate::native_package_service::{
    NativeCrossProfileAppsPackageAdapter, PackageCrossProfileDirectBootMatch,
};
use crate::native_permission_manager::system_server::PermissionCrossProfileAppsProjection;
use crate::native_user_service::{NativeUserAuthority, NativeUserCrossProfileAppsProjection};
use std::sync::Arc;

pub struct CrossProfileAppsPackageBridge {
    package: NativeCrossProfileAppsPackageAdapter,
    users: Arc<NativeUserAuthority>,
}

impl CrossProfileAppsPackageBridge {
    pub fn new(
        package: NativeCrossProfileAppsPackageAdapter,
        users: Arc<NativeUserAuthority>,
    ) -> Self {
        Self { package, users }
    }
}

impl CrossProfileAppsPackageSource for CrossProfileAppsPackageBridge {
    fn ensure_cross_profile_apps_package_ready(&self) -> Result<(), String> {
        self.package.ensure_cross_profile_apps_package_ready()
    }

    fn package_enabled_after_identity_clear(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<bool, String> {
        self.package
            .package_enabled_after_identity_clear(package_name, user_id)
    }

    fn package_installed_after_identity_clear(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<bool, String> {
        self.package
            .package_installed_after_identity_clear(package_name, user_id)
    }

    fn package_uid_for_current_identity(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<Option<u32>, String> {
        self.package
            .package_uid_for_current_identity(package_name, user_id)
    }

    fn app_op_permission_packages(
        &self,
        _permission: &str,
        _user_id: u32,
    ) -> Result<Option<Vec<String>>, String> {
        Err(
            "Package getAppOpPermissionPackages cross-user and visibility projection is not attached"
                .to_owned(),
        )
    }

    fn query_activities_for_original_caller(
        &self,
        intent: &CrossProfileIntent,
        filter_calling_uid: u32,
        user_id: u32,
    ) -> Result<Vec<CrossProfileResolvedActivity>, String> {
        self.package
            .query_activities_for_original_caller(&intent.intent, filter_calling_uid, user_id)
            .map(|activities| {
                activities
                    .into_iter()
                    .map(|activity| CrossProfileResolvedActivity {
                        component: activity.component().clone(),
                        exported: activity.exported(),
                    })
                    .collect()
            })
    }

    fn query_broadcast_receivers_for_current_identity(
        &self,
        intent: &CrossProfileIntent,
        user_id: u32,
    ) -> Result<Vec<CrossProfileBroadcastTarget>, String> {
        let direct_boot = if self
            .users
            .is_user_unlocking_or_unlocked(user_id)
            .map_err(|error| error.to_string())?
        {
            PackageCrossProfileDirectBootMatch::AwareAndUnaware
        } else {
            PackageCrossProfileDirectBootMatch::AwareOnly
        };
        self.package
            .query_broadcast_receivers_for_current_identity(&intent.intent, user_id, direct_boot)
            .map(|receivers| {
                receivers
                    .into_iter()
                    .map(|receiver| CrossProfileBroadcastTarget {
                        component: receiver.component().clone(),
                    })
                    .collect()
            })
    }

    fn app_declares_cross_profile(&self, package_name: &str) -> Result<bool, String> {
        self.package.app_declares_cross_profile(package_name)
    }

    fn installed_application_package_names_for_current_caller(
        &self,
        calling_uid: u32,
        calling_user_id: u32,
    ) -> Result<Vec<String>, String> {
        self.package
            .installed_application_package_names_for_current_caller(calling_uid, calling_user_id)
    }
}

pub struct CrossProfileAppsUserBridge {
    users: NativeUserCrossProfileAppsProjection,
}

impl CrossProfileAppsUserBridge {
    pub fn new(users: NativeUserCrossProfileAppsProjection) -> Self {
        Self { users }
    }
}

impl CrossProfileAppsUserSource for CrossProfileAppsUserBridge {
    fn ensure_cross_profile_apps_user_ready(&self) -> Result<(), String> {
        self.users.ensure_cross_profile_apps_user_ready()
    }

    fn enabled_profile_ids_including_quiet(&self, user_id: u32) -> Result<Vec<u32>, String> {
        self.users.enabled_profile_ids_including_quiet(user_id)
    }

    fn profile_ids(&self, user_id: u32, enabled_only: bool) -> Result<Vec<u32>, String> {
        self.users.profile_ids(user_id, enabled_only)
    }

    fn is_same_profile_group_after_identity_clear(
        &self,
        first_user_id: u32,
        second_user_id: u32,
    ) -> Result<bool, String> {
        self.users
            .is_same_profile_group_after_identity_clear(first_user_id, second_user_id)
    }

    fn is_managed_profile_after_identity_clear(&self, user_id: u32) -> Result<bool, String> {
        self.users.is_managed_profile_after_identity_clear(user_id)
    }
}

pub struct CrossProfileAppsPermissionBridge {
    permission: PermissionCrossProfileAppsProjection,
    context: native_framework::native_activity_thread_runtime::NativeApplicationContext,
}

impl CrossProfileAppsPermissionBridge {
    pub fn new(permission: PermissionCrossProfileAppsProjection,
        context: native_framework::native_activity_thread_runtime::NativeApplicationContext) -> Self {
        Self { permission, context }
    }
}

impl CrossProfileAppsPermissionSource for CrossProfileAppsPermissionBridge {
    fn ensure_cross_profile_apps_permission_ready(&self) -> Result<(), String> {
        self.permission.ensure_cross_profile_apps_permission_ready()
    }

    fn check_component_permission(&self, permission: &str, uid: u32) -> Result<bool, String> {
        self.permission.check_component_permission(permission, uid)
    }

    fn check_interact_across_profiles_preflight(
        &self,
        package_name: &str,
        _pid: i32,
        uid: u32,
    ) -> Result<bool, String> {
        let uid = i32::try_from(uid)
            .map_err(|_| format!("CrossProfileApps UID {uid} exceeds the signed Android range"))?;
        self.context.check_interact_across_profiles_preflight(uid, Some(package_name))
            .map(|result| result == 0).map_err(|error| error.to_string())
    }
}

pub struct CrossProfileAppsAppOpsBridge {
    appops: Arc<NativeCrossProfileAppsAppOpsSource>,
}

impl CrossProfileAppsAppOpsBridge {
    pub fn new(appops: Arc<NativeCrossProfileAppsAppOpsSource>) -> Self {
        Self { appops }
    }
}

impl CrossProfileAppsAppOpsSource for CrossProfileAppsAppOpsBridge {
    fn ensure_cross_profile_apps_app_ops_ready(&self) -> Result<(), String> {
        self.appops.ensure_ready()
    }

    fn package_belongs_to_uid(&self, uid: u32, package_name: &str) -> Result<bool, String> {
        self.appops.package_belongs_to_uid(uid, package_name)
    }

    fn current_interact_across_profiles_mode_after_identity_clear(
        &self,
        uid: u32,
        package_name: &str,
    ) -> Result<CrossProfileAppOpMode, String> {
        self.appops
            .current_interact_across_profiles_mode_after_identity_clear(uid, package_name)
            .map(CrossProfileAppOpMode)
    }

    fn set_interact_across_profiles_uid_mode(
        &self,
        uid: u32,
        new_mode: CrossProfileAppOpMode,
    ) -> Result<(), String> {
        self.appops
            .set_interact_across_profiles_uid_mode(uid, new_mode.0)
    }

    fn default_interact_across_profiles_mode(&self) -> Result<CrossProfileAppOpMode, String> {
        self.appops
            .default_interact_across_profiles_mode()
            .map(CrossProfileAppOpMode)
    }
}

pub struct CrossProfileAppsDevicePolicyBridge {
    device_policy: NativeDevicePolicyCrossProfileAppsProjection,
}

impl CrossProfileAppsDevicePolicyBridge {
    pub fn new(device_policy: NativeDevicePolicyCrossProfileAppsProjection) -> Self {
        Self { device_policy }
    }
}

impl CrossProfileAppsDevicePolicySource for CrossProfileAppsDevicePolicyBridge {
    fn ensure_cross_profile_apps_device_policy_ready(&self) -> Result<(), String> {
        self.device_policy.ensure_ready()
    }

    fn all_cross_profile_packages_after_identity_clear(
        &self,
        calling_user_id: u32,
    ) -> Result<Vec<String>, String> {
        self.device_policy
            .all_cross_profile_packages(calling_user_id)
    }

    fn default_cross_profile_packages_after_identity_clear(&self) -> Result<Vec<String>, String> {
        self.device_policy.default_cross_profile_packages()
    }

    fn profile_owner_after_identity_clear(
        &self,
        user_id: u32,
    ) -> Result<Option<native_framework::native_intent::ComponentName>, String> {
        self.device_policy.profile_owner(user_id)
    }
}

pub struct CrossProfileAppsActivityManagerBridge {
    activity_manager: ActivityManagerCrossProfileAppsProjection,
}

impl CrossProfileAppsActivityManagerBridge {
    pub fn new(activity_manager: ActivityManagerCrossProfileAppsProjection) -> Self {
        Self { activity_manager }
    }
}

impl CrossProfileAppsActivityManagerSource for CrossProfileAppsActivityManagerBridge {
    fn ensure_cross_profile_apps_activity_manager_ready(&self) -> Result<(), String> {
        self.activity_manager
            .ensure_cross_profile_apps_activity_manager_ready()
    }

    fn kill_uid_for_permission_change(&self, uid: u32) -> Result<(), String> {
        self.activity_manager.kill_uid_for_permission_change(uid)
    }

    fn send_can_interact_across_profiles_changed(
        &self,
        broadcast: CrossProfileAppsChangedBroadcast,
    ) -> Result<(), String> {
        self.activity_manager
            .send_can_interact_across_profiles_changed(
                &broadcast.package_name,
                broadcast.target.component,
                broadcast.user_id,
                broadcast.flags.registered_only,
                broadcast.flags.include_background,
                broadcast.flags.foreground,
            )
            .map(|_| ())
    }
}
