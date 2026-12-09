// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Mechanical Android 14 `CrossProfileAppsServiceImpl` authority.
//!
//! The service has no Handler, Looper, executor, callback registry, persistent record, or worker
//! in AOSP.  Its synchronous Binder work is intentionally kept on the incoming Binder thread;
//! only the already-owned ActivityManager broadcast path becomes asynchronous.

use crate::native_cross_profile_apps_owner::model::*;
use native_framework::native_binder_process::BinderCallingIdentity;
use native_framework::native_intent::{ComponentName, Intent};
use std::sync::{Arc, Mutex, MutexGuard};

pub struct CrossProfileAppsAuthority {
    package: Arc<dyn CrossProfileAppsPackageSource>,
    users: Arc<dyn CrossProfileAppsUserSource>,
    permissions: Arc<dyn CrossProfileAppsPermissionSource>,
    app_ops: Arc<dyn CrossProfileAppsAppOpsSource>,
    device_policy: Arc<dyn CrossProfileAppsDevicePolicySource>,
    activity_manager: Arc<dyn CrossProfileAppsActivityManagerSource>,
    metrics: Arc<dyn CrossProfileAppsMetricsSource>,
    // D04 is the one deliberately late edge.  Its absence is a first-class fail-closed state,
    // never a substitute launch implementation.
    activity_task_manager: Mutex<CrossProfileAppsActivityTaskManagerBinding>,
}

impl CrossProfileAppsAuthority {
    // Each argument is a distinct AOSP owner dependency. Keeping them separate preserves both
    // their ownership boundary and the required readiness-check order below.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        package: Arc<dyn CrossProfileAppsPackageSource>,
        users: Arc<dyn CrossProfileAppsUserSource>,
        permissions: Arc<dyn CrossProfileAppsPermissionSource>,
        app_ops: Arc<dyn CrossProfileAppsAppOpsSource>,
        device_policy: Arc<dyn CrossProfileAppsDevicePolicySource>,
        activity_manager: Arc<dyn CrossProfileAppsActivityManagerSource>,
        metrics: Arc<dyn CrossProfileAppsMetricsSource>,
        activity_task_manager: CrossProfileAppsActivityTaskManagerBinding,
    ) -> Result<Arc<Self>, CrossProfileAppsError> {
        package
            .ensure_cross_profile_apps_package_ready()
            .map_err(|error| unavailable("Package", error))?;
        users
            .ensure_cross_profile_apps_user_ready()
            .map_err(|error| unavailable("User", error))?;
        permissions
            .ensure_cross_profile_apps_permission_ready()
            .map_err(|error| unavailable("Permission", error))?;
        app_ops
            .ensure_cross_profile_apps_app_ops_ready()
            .map_err(|error| unavailable("AppOps", error))?;
        device_policy
            .ensure_cross_profile_apps_device_policy_ready()
            .map_err(|error| unavailable("DevicePolicy", error))?;
        activity_manager
            .ensure_cross_profile_apps_activity_manager_ready()
            .map_err(|error| unavailable("ActivityManager", error))?;
        metrics
            .ensure_cross_profile_apps_metrics_ready()
            .map_err(|error| unavailable("DevicePolicy metrics", error))?;
        if let CrossProfileAppsActivityTaskManagerBinding::Attached(source) = &activity_task_manager
        {
            source
                .ensure_cross_profile_apps_activity_task_manager_ready()
                .map_err(|error| unavailable("ActivityTaskManager", error))?;
        }

        Ok(Arc::new(Self {
            package,
            users,
            permissions,
            app_ops,
            device_policy,
            activity_manager,
            metrics,
            activity_task_manager: Mutex::new(activity_task_manager),
        }))
    }

    /// Attaches the one D04 owner after it has reached real Native readiness.  An attach is
    /// intentionally one-way: replacing an ATMS reference would change Binder-death/task
    /// topology below a live CrossProfileApps Binder.
    pub fn attach_activity_task_manager(
        &self,
        source: Arc<dyn CrossProfileAppsActivityTaskManagerSource>,
    ) -> Result<(), CrossProfileAppsError> {
        source
            .ensure_cross_profile_apps_activity_task_manager_ready()
            .map_err(|error| unavailable("ActivityTaskManager", error))?;
        let mut binding = self.activity_task_manager_binding()?;
        match &*binding {
            CrossProfileAppsActivityTaskManagerBinding::UnavailableUntilD04 => {
                *binding = CrossProfileAppsActivityTaskManagerBinding::Attached(source);
                Ok(())
            }
            CrossProfileAppsActivityTaskManagerBinding::Attached(_) => {
                Err(CrossProfileAppsError::IllegalState(
                    "CrossProfileApps ActivityTaskManager was attached more than once".to_owned(),
                ))
            }
        }
    }

    /// Revalidates the owner edges used by DevicePolicy's profile-broadcast LocalService call.
    ///
    /// LocalServices publication is process-lifetime stable, but Package and Permission retain
    /// their own restore/restart readiness. The narrow DPMS endpoint calls this before reporting
    /// itself ready so a retained handle cannot turn a dead owner into an ordinary permission
    /// denial. Permission's projection includes its real AppOps preflight attachment.
    pub(in crate::native_cross_profile_apps_owner) fn ensure_profile_broadcast_ready(&self) -> Result<(), CrossProfileAppsError> {
        self.package
            .ensure_cross_profile_apps_package_ready()
            .map_err(|error| unavailable("Package", error))?;
        self.permissions
            .ensure_cross_profile_apps_permission_ready()
            .map_err(|error| unavailable("Permission", error))
    }

    pub fn get_target_user_profiles(
        &self,
        caller: CrossProfileCaller,
        calling_package: &str,
    ) -> Result<Vec<u32>, CrossProfileAppsError> {
        self.verify_calling_package(caller, calling_package)?;
        self.metrics
            .log_cross_profile_apps_event(CrossProfileAppsMetric::GetTargetUserProfiles {
                package_name: calling_package.to_owned(),
            });
        self.get_target_user_profiles_unchecked(calling_package, caller.user_id())
    }

    pub fn start_activity_as_user(
        &self,
        caller: CrossProfileCaller,
        request: CrossProfileStartActivityRequest,
    ) -> Result<(), CrossProfileAppsError> {
        self.verify_calling_package(caller, &request.calling_package)?;
        self.metrics
            .log_cross_profile_apps_event(CrossProfileAppsMetric::StartActivityAsUser {
                package_name: request.calling_package.clone(),
            });

        let caller_user_id = caller.user_id();
        let allowed =
            self.get_target_user_profiles_unchecked(&request.calling_package, caller_user_id)?;
        if !allowed.contains(&request.target_user_id) {
            return Err(CrossProfileAppsError::Security(format!(
                "{} cannot access unrelated user {}",
                request.calling_package, request.target_user_id
            )));
        }
        if request.calling_package != request.component.package_name() {
            return Err(CrossProfileAppsError::Security(format!(
                "{} attempts to start an activity in other package - {}",
                request.calling_package,
                request.component.package_name()
            )));
        }

        let mut launch_intent = if request.launch_main_activity {
            let mut intent = Intent::with_action(ACTION_MAIN);
            intent.add_category(CATEGORY_LAUNCHER);
            if request.target_task.is_none() || request.options.present {
                intent.add_flags(FLAG_ACTIVITY_NEW_TASK | FLAG_ACTIVITY_RESET_TASK_IF_NEEDED);
            } else {
                intent.add_flags(FLAG_ACTIVITY_RESET_TASK_IF_NEEDED);
            }
            // API 34 resolves the main intent by package (not component), then restores the
            // exact component for ATMS after the exported/launcher check.
            intent.package_name = Some(request.component.package_name().to_owned());
            CrossProfileIntent::new(intent, Vec::new())
        } else {
            if caller_user_id != request.target_user_id {
                let has_cross_profile = self.has_interact_across_profiles_permission(
                    &request.calling_package,
                    caller.uid,
                    caller.pid,
                )?;
                let has_start_cross_profile =
                    self.is_permission_granted(START_CROSS_PROFILE_ACTIVITIES, caller.uid)?;
                if !has_cross_profile && !has_start_cross_profile {
                    return Err(CrossProfileAppsError::Security(format!(
                        "Attempt to launch activity without one of the required {} or {} permissions.",
                        INTERACT_ACROSS_PROFILES, START_CROSS_PROFILE_ACTIVITIES
                    )));
                }
                if !self.is_same_profile_group(caller_user_id, request.target_user_id)? {
                    return Err(CrossProfileAppsError::Security(
                        "Attempt to launch activity when target user is not in the same profile group."
                            .to_owned(),
                    ));
                }
            }
            let intent = Intent {
                component: Some(request.component.clone()),
                ..Intent::default()
            };
            CrossProfileIntent::new(intent, Vec::new())
        };

        self.verify_activity_can_handle_intent_and_exported(
            &launch_intent,
            &request.component,
            caller.uid,
            request.target_user_id,
        )?;

        // `ActivityOptions.makeOpenCrossProfileAppsAnimation()` is applied even when the caller
        // supplied options.  D04 receives the typed result and owns its Window/transition use.
        let mut options = request.options;
        options.present = true;
        options.force_open_cross_profile_apps_animation = true;
        launch_intent.intent.package_name = None;
        launch_intent.intent.component = Some(request.component);
        self.start_activity_via_atms(CrossProfileActivityLaunchRequest {
            caller_application_thread: request.caller_application_thread,
            calling_package: request.calling_package,
            calling_feature_id: request.calling_feature_id,
            intent: launch_intent,
            activity_or_task_token: request.target_task,
            target_user_id: request.target_user_id,
            options,
        })
    }

    pub fn start_activity_as_user_by_intent(
        &self,
        caller: CrossProfileCaller,
        request: CrossProfileStartIntentRequest,
    ) -> Result<(), CrossProfileAppsError> {
        let component = request.intent.component().cloned().ok_or_else(|| {
            CrossProfileAppsError::IllegalArgument(
                "The intent must have a Component set".to_owned(),
            )
        })?;
        self.verify_calling_package(caller, &request.calling_package)?;

        let caller_user_id = caller.user_id();
        // API 34 resolves the target-profile list even for a same-user intent launch; only the
        // subsequent membership denial is conditional on crossing users.
        let allowed =
            self.get_target_user_profiles_unchecked(&request.calling_package, caller_user_id)?;
        if caller_user_id != request.target_user_id && !allowed.contains(&request.target_user_id) {
            return Err(CrossProfileAppsError::Security(format!(
                "{} cannot access unrelated user {}",
                request.calling_package, request.target_user_id
            )));
        }

        let mut launch_intent = request.intent;
        // The Java service copies the Intent and applies the caller package before resolution.
        launch_intent.intent.package_name = Some(request.calling_package.clone());
        if component.package_name() != request.calling_package {
            return Err(CrossProfileAppsError::Security(format!(
                "{} attempts to start an activity in other package - {}",
                request.calling_package,
                component.package_name()
            )));
        }
        if caller_user_id != request.target_user_id
            && !self.has_interact_across_profiles_permission(
                &request.calling_package,
                caller.uid,
                caller.pid,
            )?
        {
            return Err(CrossProfileAppsError::Security(format!(
                "Attempt to launch activity without required {} permission or target user is not in the same profile group.",
                INTERACT_ACROSS_PROFILES
            )));
        }
        self.verify_activity_can_handle_intent(&launch_intent, caller.uid, request.target_user_id)?;

        self.start_activity_via_atms(CrossProfileActivityLaunchRequest {
            caller_application_thread: request.caller_application_thread,
            calling_package: request.calling_package.clone(),
            calling_feature_id: request.calling_feature_id,
            intent: launch_intent,
            activity_or_task_token: request.calling_activity,
            target_user_id: request.target_user_id,
            options: request.options,
        })?;
        // API 34 logs only after ATMS accepted the launch.  A D04-unavailable call therefore
        // fails closed without a false "started" metric.
        self.metrics
            .log_cross_profile_apps_event(CrossProfileAppsMetric::StartActivityByIntent {
                package_name: request.calling_package,
                calling_user_is_managed_profile: self.is_managed_profile(caller_user_id)?,
            });
        Ok(())
    }

    pub fn can_request_interact_across_profiles(
        &self,
        caller: CrossProfileCaller,
        calling_package: &str,
    ) -> Result<bool, CrossProfileAppsError> {
        self.verify_calling_package(caller, calling_package)?;
        self.can_request_interact_across_profiles_unchecked(caller, calling_package)
    }

    pub fn can_interact_across_profiles(
        &self,
        caller: CrossProfileCaller,
        calling_package: &str,
    ) -> Result<bool, CrossProfileAppsError> {
        self.verify_calling_package(caller, calling_package)?;
        let targets = self.get_target_user_profiles_unchecked(calling_package, caller.user_id())?;
        if targets.is_empty() {
            return Ok(false);
        }
        if !self.has_interact_across_profiles_permission(calling_package, caller.uid, caller.pid)? {
            return Ok(false);
        }
        self.profiles_have_interact_across_profiles_permission(calling_package, &targets)
    }

    pub fn set_interact_across_profiles_app_op(
        &self,
        caller: CrossProfileCaller,
        user_id: u32,
        package_name: &str,
        new_mode: CrossProfileAppOpMode,
    ) -> Result<(), CrossProfileAppsError> {
        if !self.is_permission_granted(INTERACT_ACROSS_USERS_FULL, caller.uid)?
            && !self.is_permission_granted(INTERACT_ACROSS_USERS, caller.uid)?
        {
            return Err(CrossProfileAppsError::Security(
                "INTERACT_ACROSS_USERS or INTERACT_ACROSS_USERS_FULL is required to set the app-op for interacting across profiles."
                    .to_owned(),
            ));
        }
        if !self.is_permission_granted(MANAGE_APP_OPS_MODES, caller.uid)?
            && !self.is_permission_granted(CONFIGURE_INTERACT_ACROSS_PROFILES, caller.uid)?
        {
            return Err(CrossProfileAppsError::Security(
                "MANAGE_APP_OPS_MODES or CONFIGURE_INTERACT_ACROSS_PROFILES is required to set the app-op for interacting across profiles."
                    .to_owned(),
            ));
        }
        self.set_interact_across_profiles_app_op_unchecked(caller, package_name, new_mode, user_id)
    }

    pub fn can_configure_interact_across_profiles(
        &self,
        _caller: CrossProfileCaller,
        user_id: u32,
        package_name: &str,
    ) -> Result<bool, CrossProfileAppsError> {
        // API 34 invokes `Context.checkCallingOrSelfPermission(INTERACT_ACROSS_USERS)` when the
        // requested user differs, but intentionally (or historically) ignores its return value.
        // Do not turn that ignored check into a new denial in the Native owner.
        self.can_configure_interact_across_profiles_unchecked(_caller, package_name, user_id)
    }

    pub fn can_user_attempt_to_configure_interact_across_profiles(
        &self,
        _caller: CrossProfileCaller,
        user_id: u32,
        package_name: &str,
    ) -> Result<bool, CrossProfileAppsError> {
        // See `can_configure_interact_across_profiles`: API 34 discards the cross-user check's
        // result here too, so this query retains that exact observable behavior.
        self.can_user_attempt_to_configure_interact_across_profiles_unchecked(package_name, user_id)
    }

    pub fn reset_interact_across_profiles_app_ops(
        &self,
        caller: CrossProfileCaller,
        user_id: u32,
        package_names: &[String],
    ) -> Result<(), CrossProfileAppsError> {
        // API 34 deliberately iterates input order and lets each set operation perform the
        // ordinary permission checks.  In particular, an empty list performs no authorization.
        for package_name in package_names {
            self.reset_interact_across_profiles_app_op(caller, user_id, package_name)?;
        }
        Ok(())
    }

    pub fn clear_interact_across_profiles_app_ops(
        &self,
        caller: CrossProfileCaller,
        user_id: u32,
    ) -> Result<(), CrossProfileAppsError> {
        let default_mode = self
            .app_ops
            .default_interact_across_profiles_mode()
            .map_err(|error| unavailable("AppOps", error))?;
        let packages = self
            .package
            .installed_application_package_names_for_current_caller(caller.uid, caller.user_id())
            .map_err(|error| unavailable("Package", error))?;
        for package_name in packages {
            self.set_interact_across_profiles_app_op(caller, user_id, &package_name, default_mode)?;
        }
        Ok(())
    }

    /// Local `CrossProfileAppsInternal.verifyPackageHasInteractAcrossProfilePermission` edge for
    /// DevicePolicy.  Package retains the name/UID lookup and Permission/AppOps retains the
    /// combined permission decision.
    pub fn verify_package_has_interact_across_profile_permission(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<bool, CrossProfileAppsLocalError> {
        let uid = self
            .package
            .package_uid_for_current_identity(package_name, user_id)
            .map_err(|error| CrossProfileAppsLocalError::Authority(unavailable("Package", error)))?
            .ok_or_else(|| CrossProfileAppsLocalError::PackageNotFound {
                package_name: package_name.to_owned(),
                user_id,
            })?;
        self.verify_uid_has_interact_across_profile_permission(package_name, uid)
            .map_err(CrossProfileAppsLocalError::Authority)
    }

    /// Local `CrossProfileAppsInternal.verifyUidHasInteractAcrossProfilePermission` edge.
    pub fn verify_uid_has_interact_across_profile_permission(
        &self,
        package_name: &str,
        uid: u32,
    ) -> Result<bool, CrossProfileAppsError> {
        self.has_interact_across_profiles_permission(package_name, uid, -1)
    }

    /// Local `CrossProfileAppsInternal.getTargetUserProfiles` edge. This API-34 path does not
    /// retain the outer caller UID for Package visibility: its enclosing clean-identity scope
    /// makes Package evaluate the enabled-package read as system_server.
    pub fn get_target_user_profiles_for_local_caller(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<Vec<u32>, CrossProfileAppsError> {
        self.get_target_user_profiles_unchecked(package_name, user_id)
    }

    /// Local `CrossProfileAppsInternal.setInteractAcrossProfilesAppOp` edge.  It intentionally
    /// skips the Binder permission gate exactly like the Java local service; DevicePolicy owns
    /// the caller authorization before entering this adapter.
    pub fn set_interact_across_profiles_app_op_for_local_caller(
        &self,
        caller: CrossProfileCaller,
        package_name: &str,
        new_mode: CrossProfileAppOpMode,
        user_id: u32,
    ) -> Result<(), CrossProfileAppsError> {
        self.set_interact_across_profiles_app_op_unchecked(caller, package_name, new_mode, user_id)
    }

    /// Semantic local reset edge used by `DevicePolicyManagerInternal.resetOp`.
    ///
    /// `Default` is resolved on each call through the live AppOps authority; DevicePolicy never
    /// has to construct, retain, or infer an AppOps numeric mode.  The result then enters the
    /// same local-caller path as API 34's `CrossProfileAppsInternal`, preserving the caller's
    /// Binder identity, profile fan-out, and per-profile effects.
    pub fn set_interact_across_profiles_app_op_for_local_reset(
        &self,
        caller: CrossProfileCaller,
        package_name: &str,
        reset_mode: CrossProfileAppsLocalAppOpResetMode,
        user_id: u32,
    ) -> Result<(), CrossProfileAppsError> {
        let new_mode = match reset_mode {
            CrossProfileAppsLocalAppOpResetMode::Allowed => CrossProfileAppOpMode::ALLOWED,
            CrossProfileAppsLocalAppOpResetMode::Default => self
                .app_ops
                .default_interact_across_profiles_mode()
                .map_err(|error| unavailable("AppOps", error))?,
        };
        self.set_interact_across_profiles_app_op_for_local_caller(
            caller,
            package_name,
            new_mode,
            user_id,
        )
    }

    fn verify_calling_package(
        &self,
        caller: CrossProfileCaller,
        calling_package: &str,
    ) -> Result<(), CrossProfileAppsError> {
        match self
            .app_ops
            .package_belongs_to_uid(caller.uid, calling_package)
            .map_err(|error| unavailable("AppOps", error))?
        {
            true => Ok(()),
            false => Err(CrossProfileAppsError::Security(format!(
                "Package {calling_package} does not belong to uid {}",
                caller.uid
            ))),
        }
    }

    fn get_target_user_profiles_unchecked(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<Vec<u32>, CrossProfileAppsError> {
        // API 34 clears identity around the whole UserManager/profile + PackageInfo loop. The
        // nested `isPackageEnabled` then reads `getCallingUid()` while already clean, so Package
        // sees system_server rather than the outer app UID for this enabled-package check.
        let _identity = BinderCallingIdentity::clear();
        let profile_ids = self
            .users
            .enabled_profile_ids_including_quiet(user_id)
            .map_err(|error| unavailable("User", error))?;
        let mut targets = Vec::new();
        for profile_id in profile_ids {
            if profile_id == user_id {
                continue;
            }
            if self
                .package
                .package_enabled_after_identity_clear(package_name, profile_id)
                .map_err(|error| unavailable("Package", error))?
            {
                targets.push(profile_id);
            }
        }
        Ok(targets)
    }

    fn verify_activity_can_handle_intent(
        &self,
        launch_intent: &CrossProfileIntent,
        calling_uid: u32,
        user_id: u32,
    ) -> Result<(), CrossProfileAppsError> {
        let _identity = BinderCallingIdentity::clear();
        let activities = self
            .package
            .query_activities_for_original_caller(launch_intent, calling_uid, user_id)
            .map_err(|error| unavailable("Package", error))?;
        if activities.is_empty() {
            Err(CrossProfileAppsError::Security(
                "Activity cannot handle intent".to_owned(),
            ))
        } else {
            Ok(())
        }
    }

    fn verify_activity_can_handle_intent_and_exported(
        &self,
        launch_intent: &CrossProfileIntent,
        component: &ComponentName,
        calling_uid: u32,
        user_id: u32,
    ) -> Result<(), CrossProfileAppsError> {
        let _identity = BinderCallingIdentity::clear();
        let activities = self
            .package
            .query_activities_for_original_caller(launch_intent, calling_uid, user_id)
            .map_err(|error| unavailable("Package", error))?;
        if activities
            .iter()
            .any(|activity| activity.component == *component && activity.exported)
        {
            Ok(())
        } else {
            Err(CrossProfileAppsError::Security(format!(
                "Attempt to launch activity without category Intent.CATEGORY_LAUNCHER or activity is not exported{component}"
            )))
        }
    }

    fn can_request_interact_across_profiles_unchecked(
        &self,
        caller: CrossProfileCaller,
        package_name: &str,
    ) -> Result<bool, CrossProfileAppsError> {
        let profile_ids = self
            .users
            .enabled_profile_ids_including_quiet(caller.user_id())
            .map_err(|error| unavailable("User", error))?;
        if profile_ids.len() < 2 {
            return Ok(false);
        }
        if self.is_profile_owner(package_name, &profile_ids)? {
            return Ok(false);
        }
        self.has_requested_app_op_permission(
            INTERACT_ACROSS_PROFILES,
            package_name,
            caller.user_id(),
        )
    }

    fn has_requested_app_op_permission(
        &self,
        permission: &str,
        package_name: &str,
        user_id: u32,
    ) -> Result<bool, CrossProfileAppsError> {
        let Some(packages) = self
            .package
            .app_op_permission_packages(permission, user_id)
            .map_err(|error| unavailable("Package", error))?
        else {
            // `RemoteException` from AppGlobals.getPackageManager() is caught and reported as
            // false by the Java service.
            return Ok(false);
        };
        Ok(packages.iter().any(|package| package == package_name))
    }

    fn profiles_have_interact_across_profiles_permission(
        &self,
        package_name: &str,
        profiles: &[u32],
    ) -> Result<bool, CrossProfileAppsError> {
        for profile_id in profiles {
            let uid = {
                let _identity = BinderCallingIdentity::clear();
                self.package
                    .package_uid_for_current_identity(package_name, *profile_id)
                    .map_err(|error| unavailable("Package", error))?
            };
            let Some(uid) = uid else {
                return Ok(false);
            };
            if !self.has_interact_across_profiles_permission(package_name, uid, -1)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn has_interact_across_profiles_permission(
        &self,
        package_name: &str,
        uid: u32,
        pid: i32,
    ) -> Result<bool, CrossProfileAppsError> {
        if self.is_permission_granted(INTERACT_ACROSS_USERS_FULL, uid)?
            || self.is_permission_granted(INTERACT_ACROSS_USERS, uid)?
        {
            return Ok(true);
        }
        self.permissions
            .check_interact_across_profiles_preflight(package_name, pid, uid)
            .map_err(|error| unavailable("Permission", error))
    }

    fn is_permission_granted(
        &self,
        permission: &str,
        uid: u32,
    ) -> Result<bool, CrossProfileAppsError> {
        self.permissions
            .check_component_permission(permission, uid)
            .map_err(|error| unavailable("Permission", error))
    }

    fn is_same_profile_group(
        &self,
        caller_user_id: u32,
        target_user_id: u32,
    ) -> Result<bool, CrossProfileAppsError> {
        let _identity = BinderCallingIdentity::clear();
        self.users
            .is_same_profile_group_after_identity_clear(caller_user_id, target_user_id)
            .map_err(|error| unavailable("User", error))
    }

    fn is_managed_profile(&self, user_id: u32) -> Result<bool, CrossProfileAppsError> {
        let _identity = BinderCallingIdentity::clear();
        self.users
            .is_managed_profile_after_identity_clear(user_id)
            .map_err(|error| unavailable("User", error))
    }

    fn is_cross_profile_package_allowlisted(
        &self,
        caller: CrossProfileCaller,
        package_name: &str,
    ) -> Result<bool, CrossProfileAppsError> {
        let _identity = BinderCallingIdentity::clear();
        let packages = self
            .device_policy
            .all_cross_profile_packages_after_identity_clear(caller.user_id())
            .map_err(|error| unavailable("DevicePolicy", error))?;
        Ok(packages.iter().any(|package| package == package_name))
    }

    fn is_cross_profile_package_allowlisted_by_default(
        &self,
        package_name: &str,
    ) -> Result<bool, CrossProfileAppsError> {
        let _identity = BinderCallingIdentity::clear();
        let packages = self
            .device_policy
            .default_cross_profile_packages_after_identity_clear()
            .map_err(|error| unavailable("DevicePolicy", error))?;
        Ok(packages.iter().any(|package| package == package_name))
    }

    fn is_profile_owner(
        &self,
        package_name: &str,
        user_ids: &[u32],
    ) -> Result<bool, CrossProfileAppsError> {
        for user_id in user_ids {
            let owner = {
                let _identity = BinderCallingIdentity::clear();
                self.device_policy
                    .profile_owner_after_identity_clear(*user_id)
                    .map_err(|error| unavailable("DevicePolicy", error))?
            };
            if owner
                .as_ref()
                .map(|owner| owner.package_name() == package_name)
                .unwrap_or(false)
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn can_configure_interact_across_profiles_unchecked(
        &self,
        caller: CrossProfileCaller,
        package_name: &str,
        user_id: u32,
    ) -> Result<bool, CrossProfileAppsError> {
        if !self.can_user_attempt_to_configure_interact_across_profiles_unchecked(
            package_name,
            user_id,
        )? {
            return Ok(false);
        }
        if !self.has_other_profile_with_package_installed(package_name, user_id)? {
            return Ok(false);
        }
        if !self.has_requested_app_op_permission(INTERACT_ACROSS_PROFILES, package_name, user_id)? {
            return Ok(false);
        }
        // Deliberately uses the Binder caller's user rather than `user_id`, matching
        // `isCrossProfilePackageAllowlisted` in API 34.
        self.is_cross_profile_package_allowlisted(caller, package_name)
    }

    fn can_user_attempt_to_configure_interact_across_profiles_unchecked(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<bool, CrossProfileAppsError> {
        let profile_ids = self
            .users
            .profile_ids(user_id, false)
            .map_err(|error| unavailable("User", error))?;
        if profile_ids.len() < 2 {
            return Ok(false);
        }
        if self.is_profile_owner(package_name, &profile_ids)? {
            return Ok(false);
        }
        if !self.has_requested_app_op_permission(INTERACT_ACROSS_PROFILES, package_name, user_id)? {
            return Ok(false);
        }
        Ok(
            !self.is_platform_signed_app_with_non_user_configurable_permission(
                package_name,
                &profile_ids,
            )?,
        )
    }

    fn is_platform_signed_app_with_non_user_configurable_permission(
        &self,
        package_name: &str,
        profile_ids: &[u32],
    ) -> Result<bool, CrossProfileAppsError> {
        Ok(
            !self.is_cross_profile_package_allowlisted_by_default(package_name)?
                && self.is_platform_signed_app_with_automatic_profiles_permission(
                    package_name,
                    profile_ids,
                )?,
        )
    }

    fn is_platform_signed_app_with_automatic_profiles_permission(
        &self,
        package_name: &str,
        profile_ids: &[u32],
    ) -> Result<bool, CrossProfileAppsError> {
        for user_id in profile_ids {
            let uid = self
                .package
                .package_uid_for_current_identity(package_name, *user_id)
                .map_err(|error| unavailable("Package", error))?;
            let Some(uid) = uid else {
                continue;
            };
            if self.is_permission_granted(INTERACT_ACROSS_PROFILES, uid)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn has_other_profile_with_package_installed(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<bool, CrossProfileAppsError> {
        let _identity = BinderCallingIdentity::clear();
        let profile_ids = self
            .users
            .profile_ids(user_id, false)
            .map_err(|error| unavailable("User", error))?;
        for profile_id in profile_ids {
            if profile_id != user_id
                && self
                    .package
                    .package_installed_after_identity_clear(package_name, profile_id)
                    .map_err(|error| unavailable("Package", error))?
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn set_interact_across_profiles_app_op_unchecked(
        &self,
        caller: CrossProfileCaller,
        package_name: &str,
        new_mode: CrossProfileAppOpMode,
        user_id: u32,
    ) -> Result<(), CrossProfileAppsError> {
        if new_mode == CrossProfileAppOpMode::ALLOWED
            && !self.can_configure_interact_across_profiles_unchecked(
                caller,
                package_name,
                user_id,
            )?
        {
            // API 34 logs an error and deliberately returns rather than allowing a race to grant
            // an app that cannot be configured.
            return Ok(());
        }
        let profile_ids = self
            .users
            .profile_ids(user_id, false)
            .map_err(|error| unavailable("User", error))?;
        for profile_id in profile_ids {
            let installed = {
                let _identity = BinderCallingIdentity::clear();
                self.package
                    .package_installed_after_identity_clear(package_name, profile_id)
                    .map_err(|error| unavailable("Package", error))?
            };
            if !installed {
                continue;
            }
            self.set_interact_across_profiles_app_op_for_profile(
                caller,
                package_name,
                new_mode,
                profile_id,
                profile_id == user_id,
            )?;
        }
        Ok(())
    }

    fn set_interact_across_profiles_app_op_for_profile(
        &self,
        caller: CrossProfileCaller,
        package_name: &str,
        new_mode: CrossProfileAppOpMode,
        profile_id: u32,
        log_metrics: bool,
    ) -> Result<(), CrossProfileAppsError> {
        let Some(uid) = self
            .package
            .package_uid_for_current_identity(package_name, profile_id)
            .map_err(|error| unavailable("Package", error))?
        else {
            // API 34 catches NameNotFoundException per profile and continues the remaining
            // profile-group updates.
            return Ok(());
        };
        let current_mode = {
            let _identity = BinderCallingIdentity::clear();
            self.app_ops
                .current_interact_across_profiles_mode_after_identity_clear(uid, package_name)
                .map_err(|error| unavailable("AppOps", error))?
        };
        if current_mode == new_mode {
            return Ok(());
        }

        let had_permission = self.has_interact_across_profiles_permission(package_name, uid, -1)?;
        if self.is_permission_granted(CONFIGURE_INTERACT_ACROSS_PROFILES, caller.uid)? {
            // CONFIGURE_INTERACT_ACROSS_PROFILES is narrower than broad AppOps management, so
            // Java clears identity only on this exact setUidMode path.
            let _identity = BinderCallingIdentity::clear();
            self.app_ops
                .set_interact_across_profiles_uid_mode(uid, new_mode)
                .map_err(|error| unavailable("AppOps", error))?;
        } else {
            self.app_ops
                .set_interact_across_profiles_uid_mode(uid, new_mode)
                .map_err(|error| unavailable("AppOps", error))?;
        }

        self.maybe_kill_uid(package_name, uid, had_permission)?;
        self.send_can_interact_across_profiles_changed_broadcast(package_name, profile_id)?;
        if log_metrics {
            // `maybeLogSetInteractAcrossProfilesAppOp` evaluates the manifest property a second
            // time after broadcast dispatch in the original owner.
            let app_declares_cross_profile = self
                .package
                .app_declares_cross_profile(package_name)
                .map_err(|error| unavailable("Package", error))?;
            self.metrics.log_cross_profile_apps_event(
                CrossProfileAppsMetric::SetInteractAcrossProfilesAppOp {
                    package_name: package_name.to_owned(),
                    new_mode,
                    app_declares_cross_profile,
                },
            );
        }
        Ok(())
    }

    fn maybe_kill_uid(
        &self,
        package_name: &str,
        uid: u32,
        had_permission: bool,
    ) -> Result<(), CrossProfileAppsError> {
        if !had_permission || self.has_interact_across_profiles_permission(package_name, uid, -1)? {
            return Ok(());
        }
        self.activity_manager
            .kill_uid_for_permission_change(uid)
            .map_err(|error| unavailable("ActivityManager", error))
    }

    fn send_can_interact_across_profiles_changed_broadcast(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<(), CrossProfileAppsError> {
        let app_declares_cross_profile = self
            .package
            .app_declares_cross_profile(package_name)
            .map_err(|error| unavailable("Package", error))?;
        let mut intent = Intent::with_action(ACTION_CAN_INTERACT_ACROSS_PROFILES_CHANGED);
        intent.package_name = Some(package_name.to_owned());
        let intent = CrossProfileIntent::new(intent, Vec::new());
        let receivers = self
            .package
            .query_broadcast_receivers_for_current_identity(&intent, user_id)
            .map_err(|error| unavailable("Package", error))?;
        let flags = if app_declares_cross_profile {
            CrossProfileBroadcastFlags {
                registered_only: false,
                include_background: true,
                foreground: true,
            }
        } else {
            CrossProfileBroadcastFlags {
                registered_only: true,
                include_background: false,
                foreground: false,
            }
        };
        // `Context.sendBroadcastAsUser` is called once per resolver result after setting the
        // explicit component. AMS remains the one broadcast authority and owns every recipient's
        // process/death/ordered-delivery mechanics.
        for target in receivers {
            self.activity_manager
                .send_can_interact_across_profiles_changed(CrossProfileAppsChangedBroadcast {
                    package_name: package_name.to_owned(),
                    target,
                    user_id,
                    flags,
                })
                .map_err(|error| unavailable("ActivityManager", error))?;
        }
        Ok(())
    }

    fn reset_interact_across_profiles_app_op(
        &self,
        caller: CrossProfileCaller,
        user_id: u32,
        package_name: &str,
    ) -> Result<(), CrossProfileAppsError> {
        if self.can_configure_interact_across_profiles_unchecked(caller, package_name, user_id)? {
            // API 34 warns and leaves a still-configurable package untouched.
            return Ok(());
        }
        let default_mode = self
            .app_ops
            .default_interact_across_profiles_mode()
            .map_err(|error| unavailable("AppOps", error))?;
        self.set_interact_across_profiles_app_op(caller, user_id, package_name, default_mode)
    }

    fn start_activity_via_atms(
        &self,
        request: CrossProfileActivityLaunchRequest,
    ) -> Result<(), CrossProfileAppsError> {
        let source = match &*self.activity_task_manager_binding()? {
            CrossProfileAppsActivityTaskManagerBinding::UnavailableUntilD04 => {
                return Err(CrossProfileAppsError::IllegalState(
                    "CrossProfileApps activity launch is unavailable until the real D04 ActivityTaskManager authority is attached"
                        .to_owned(),
                ));
            }
            CrossProfileAppsActivityTaskManagerBinding::Attached(source) => Arc::clone(source),
        };
        source
            .start_activity_as_user(request)
            .map_err(|error| unavailable("ActivityTaskManager", error))
    }

    fn activity_task_manager_binding(
        &self,
    ) -> Result<MutexGuard<'_, CrossProfileAppsActivityTaskManagerBinding>, CrossProfileAppsError>
    {
        self.activity_task_manager.lock().map_err(|_| {
            CrossProfileAppsError::IllegalState(
                "CrossProfileApps ActivityTaskManager binding lock is poisoned".to_owned(),
            )
        })
    }
}

fn unavailable(owner: &str, error: String) -> CrossProfileAppsError {
    CrossProfileAppsError::IllegalState(format!("{owner} owner unavailable: {error}"))
}
