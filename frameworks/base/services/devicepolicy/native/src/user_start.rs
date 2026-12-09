// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original DPMS.handleStartUser: live owner queries, immediate cache writes, no file save.
#[cfg(native_services_image)]
use native_framework::native_binder_process;

use super::{lock_state, ActiveAdmin, AuthorityState, DeviceAdminServiceChange,
    DevicePolicyAdminServiceTarget, DevicePolicyAuthority, DevicePolicyCaller, DevicePolicyData,
    DevicePolicyEffect, DevicePolicyError, DevicePolicyPropertyValue, EnforcingAuthority,
    UserId, USER_ALL, USER_NULL, USER_SYSTEM};
use native_binder_process::BinderCallingIdentity;

pub type DevicePolicyUserStartFailure = Box<dyn std::error::Error + Send + Sync>;

/// A UserManager.getUsers/getProfiles record; neither a saved registry nor a profile-ID cache.
pub struct DevicePolicyUserStartUser {
    pub id: UserId,
    pub is_managed_profile: bool,
}

/// Same constructor-retained Context/UserManager/LPU and original enforcement owners.
pub trait DevicePolicyUserStartReceiver: Send + Sync {
    fn policy_engine_for_finance_enabled(&self) -> Result<bool, DevicePolicyUserStartFailure>;
    fn permission_check_enabled(&self) -> Result<bool, DevicePolicyUserStartFailure>;
    fn headless_flag_enabled(&self) -> Result<bool, DevicePolicyUserStartFailure>;
    fn users(&self) -> Result<Vec<DevicePolicyUserStartUser>, DevicePolicyUserStartFailure>;
    fn profiles(&self, user: UserId)
        -> Result<Vec<DevicePolicyUserStartUser>, DevicePolicyUserStartFailure>;
    fn main_user_id(&self) -> Result<Option<UserId>, DevicePolicyUserStartFailure>;
    fn set_maximum_screen_off_timeout(&self, user: UserId, time: i64)
        -> Result<(), DevicePolicyUserStartFailure>;
    /// Raw IPackageManager.getPackageInfo(flags=0). None is the original caught
    /// RemoteException, not a missing package; each original caller supplies its own
    /// catch message and chooses its own fallback/continuation after that catch.
    fn package_installed(&self, package: &str, user: UserId, remote_message: &'static str)
        -> Result<Option<bool>, DevicePolicyUserStartFailure>;
    fn policy_state_changed(&self, user: UserId) -> Result<(), DevicePolicyUserStartFailure>;
    /// The original DPMS.mHandler on its constructor's Looper, not a new Handler/thread.
    fn password_expiration_handler(&self) -> native_handler_runtime::Handler;
    fn current_time_millis(&self) -> i64;
    /// Original setExpirationAlarmCheckLocked's clean-identity getAlarmManager,
    /// getBroadcastAsUser and cancel, followed by set(RTC) only for nonzero time.
    fn update_password_expiration_alarm(&self, user: UserId, alarm_time: i64)
        -> Result<(), DevicePolicyUserStartFailure>;
    /// DPMS's own isManagedProfile helper: UserManager.getUserInfo, null=false. The caller
    /// supplies its original clean identity; this is not UserManager's profile-type PIC API.
    fn is_managed_profile(&self, user: UserId) -> Result<bool, DevicePolicyUserStartFailure>;
    // Public UserManager.getProfileParent, distinct from UserManagerInternal below.
    fn profile_parent_id(&self, user: UserId) -> Result<UserId, DevicePolicyUserStartFailure>;
    fn local_profile_parent_id(&self, user: UserId) -> Result<UserId, DevicePolicyUserStartFailure>;
    fn separate_profile_challenge_enabled(&self, user: UserId)
        -> Result<bool, DevicePolicyUserStartFailure>;
    fn authorize_password_quality_query(&self, user: UserId)
        -> Result<(), DevicePolicyUserStartFailure>;
    fn update_screen_capture_disabled(&self) -> Result<(), DevicePolicyUserStartFailure>;
    fn set_owner_protected_packages(&self, user: UserId, packages: Option<&[String]>)
        -> Result<(), DevicePolicyUserStartFailure>;
    fn set_admin_protected_packages(&self, user: UserId, packages: Option<&[String]>)
        -> Result<(), DevicePolicyUserStartFailure>;
    // This endpoint is queried only after the original managed-profile/DO guard.
    // None denotes the real PreferentialNetworkServiceConfig.DEFAULT list, not a missing owner.
    fn update_network_preferences(&self, user: UserId,
        configs: Option<&[super::DevicePolicyBundle]>)
        -> Result<(), DevicePolicyUserStartFailure>;
    fn update_managed_shortcut_overrides(&self) -> Result<(), DevicePolicyUserStartFailure>;
}

impl DevicePolicyAuthority {
    /// Called by both phase 480 and Lifecycle.onUserStarting on their original calling thread.
    /// Each cross-owner call and cache assignment occurs at its original position, rather than
    /// deferring a whole transaction's effects until after all caches have been written.
    pub fn handle_start_user_with_receiver(&self, caller: DevicePolicyCaller, user: UserId,
        has_feature: bool, receiver: &dyn DevicePolicyUserStartReceiver,
        mut dispatch: impl FnMut(DevicePolicyEffect) -> Result<(), DevicePolicyUserStartFailure>)
        -> Result<(), DevicePolicyUserStartFailure> {
        self.require_internal(caller)?;
        {
            let _monitor = self.monitor.enter();
            self.push_start_screen_capture_locked(user, receiver)?;
            if !receiver.policy_engine_for_finance_enabled()? {
                let (target, protected) = {
                    let state = lock_state(self);
                    let (target, admin) = if state.owners.device_owner.as_ref()
                        .map_or(false, |owner| owner.user_id == user) {
                        (USER_ALL, device_owner_admin(&state))
                    } else { (user, profile_owner_admin(&state, user)) };
                    (target, admin.and_then(|admin| string_list(admin, "protected_packages"))
                        .map(<[String]>::to_vec))
                };
                {
                    let _identity = BinderCallingIdentity::clear();
                    receiver.set_owner_protected_packages(target, protected.as_deref())?;
                }
                receiver.set_admin_protected_packages(target, protected.as_deref())?;
            }
        }
        // pushUserRestrictions samples finance again, and has no effect without a legacy owner.
        if !receiver.policy_engine_for_finance_enabled()? {
            let effect = {
                let state = lock_state(self);
                owner_admin(&state, user).map(|_| super::user_restriction_effect(&state, user))
            };
            if let Some(effect) = effect { dispatch(effect)?; }
        }
        let users = if user == USER_SYSTEM { receiver.users()? } else { receiver.profiles(user)? };
        for info in users {
            let quality = self.password_quality_for_start(info.id, has_feature, receiver)?;
            self.policy_cache.set_password_quality(info.id, quality);
        }
        {
            let state = lock_state(self);
            let policy = state.users.get(&user).ok_or_else(||
                DevicePolicyError::Environment("queried user's policy data is not loaded".to_owned()))?
                .permission_policy;
            self.policy_cache.set_permission_policy(user, policy);
        }
        {
            let state = lock_state(self);
            let admin = if affiliated(&state, user) { device_owner_admin(&state) }
                else { owner_admin(&state, user) };
            let can_grant = admin.map_or(false, |admin|
                boolean(admin, "admin-can-grant-sensors-permissions"));
            self.policy_cache.set_admin_can_grant_sensors_permissions(can_grant);
        }
        // The original list is selected under DPMS's lock, then passed to Connectivity only
        // after the real UserManager.isManagedProfile / DeviceOwner-user short circuit.
        let configurations = {
            let state = lock_state(self);
            match owner_admin(&state, user).and_then(|admin|
                admin.properties.get("preferential_network_service_configs")) {
                None => None,
                Some(DevicePolicyPropertyValue::Bundles(configs)) => Some(configs.clone()),
                _ => return missing("invalid restored preferential network configuration"),
            }
        };
        let managed = {
            let _identity = BinderCallingIdentity::clear();
            receiver.is_managed_profile(user)?
        };
        let device_owner_user = !managed && lock_state(self).owners.device_owner.as_ref()
            .map_or(false, |owner| owner.user_id == user);
        if managed || device_owner_user {
            receiver.update_network_preferences(user, configurations.as_deref())?;
        }
        let is_cope = lock_state(self).owners.profile_owners.get(&user)
            .map_or(false, |owner| owner.organization_owned);
        if is_cope && self.managed_subscriptions_policy()? == 1 {
            receiver.update_managed_shortcut_overrides()?;
        }
        {
            let component = super::owner_component_for_user(&lock_state(self), user);
            if let Some(component) = component {
                dispatch(DevicePolicyEffect::AdminService {
                    change: DeviceAdminServiceChange::Start,
                    target: DevicePolicyAdminServiceTarget::component(component), user_id: user,
                })?;
                dispatch(DevicePolicyEffect::InvalidateAllCaches)?;
            }
        }
        // Keep the original repeated DeviceConfig reads and short-circuit order at the suffix.
        if receiver.permission_check_enabled()? || receiver.policy_engine_for_finance_enabled()? {
            // DevicePolicyEngine.getEnforcingAdminsOnUser reads its own collection under
            // mLock. The controller calls are outside that lock, and must not synthesize
            // admins by merging the independent local/global policy maps.
            let admins = lock_state(self).engine.enforcing_admins.get(&user)
                .cloned().unwrap_or_default();
            for admin in admins {
                if !matches!(&admin.authority, EnforcingAuthority::Enterprise) {
                    dispatch(DevicePolicyEffect::AdminService {
                        change: DeviceAdminServiceChange::Start,
                        target: DevicePolicyAdminServiceTarget::enforcing_admin(&admin), user_id: user,
                    })?;
                }
            }
        }
        Ok(())
    }

    fn push_start_screen_capture_locked(&self, user: UserId,
        receiver: &dyn DevicePolicyUserStartReceiver) -> Result<(), DevicePolicyUserStartFailure> {
        if receiver.policy_engine_for_finance_enabled()? { return Ok(()); }
        let parent = if receiver.headless_flag_enabled()? {
            receiver.local_profile_parent_id(user)?
        } else { USER_SYSTEM };
        let mut general = device_owner_admin(&lock_state(self)).cloned();
        if general.is_none() {
            let _identity = BinderCallingIdentity::clear();
            for info in receiver.profiles(parent)? {
                if !info.is_managed_profile { continue; }
                let mut state = lock_state(self);
                let is_cope = state.owners.profile_owners.get(&info.id)
                    .map_or(false, |owner| owner.organization_owned);
                if is_cope {
                    let component = state.owners.profile_owners.get(&info.id)
                        .map(|owner| owner.admin.clone());
                    if let Some(admin) = component.and_then(|component|
                        state.users.get_mut(&info.id)?.admins.get_mut(&component)) {
                        // ActiveAdmin.getParentActiveAdmin creates the original parent
                        // object on first use; a missing parent is not a null policy.
                        let template = super::parent_admin_template(admin);
                        general = Some(admin.parent.get_or_insert_with(||
                            Box::new(template)).as_ref().clone());
                    }
                    // The first qualifying profile is selected even if its admin is null.
                    break;
                }
            }
        }
        let disallowed = if general.as_ref()
            .map_or(false, |admin| boolean(admin, "disable-screen-capture")) {
            USER_ALL
        } else if profile_owner_admin(&lock_state(self), user)
            .map_or(false, |admin| boolean(admin, "disable-screen-capture")) {
            user
        } else {
            let mut state = lock_state(self);
            let data = state.users.get_mut(&user).ok_or_else(||
                DevicePolicyError::Environment("queried user's policy data is not loaded".to_owned()))?;
            let admin = data.permission_based_admin.get_or_insert_with(
                super::persistence::new_permission_based_admin);
            if boolean(admin, "disable-screen-capture") { user } else { USER_NULL }
        };
        if self.policy_cache.screen_capture_disallowed_user() == disallowed { return Ok(()); }
        self.policy_cache.set_screen_capture_disallowed_user(disallowed);
        receiver.update_screen_capture_disabled()
    }

    fn password_quality_for_start(&self, user: UserId, has_feature: bool,
        receiver: &dyn DevicePolicyUserStartReceiver) -> Result<i32, DevicePolicyUserStartFailure> {
        if !has_feature { return Ok(0); }
        receiver.authorize_password_quality_query(user)?;
        let _monitor = self.monitor.enter();
        let separate = {
            let _identity = BinderCallingIdentity::clear();
            receiver.separate_profile_challenge_enabled(user)?
        };
        let include_permission = receiver.permission_check_enabled()?;
        if separate && !include_permission {
            let state = lock_state(self);
            let data = state.users.get(&user).ok_or_else(||
                DevicePolicyError::Environment("queried user's policy data is not loaded".to_owned()))?;
            return Ok(admin_quality(data, false));
        }
        if separate && include_permission {
            // Preserve this tree's affected-user helper: the managed-profile test is performed,
            // followed by its unconditional user-and-managed-profiles collection.
            let _is_managed = {
                let _identity = BinderCallingIdentity::clear();
                receiver.is_managed_profile(user)?
            };
            let mut quality = self.group_quality(user, include_permission, false, receiver)?;
            if let Some(admin) = lock_state(self).users.get(&user).and_then(|data| data.permission_based_admin.as_ref()) {
                quality = quality.max(quality_of(admin));
            }
            return Ok(quality);
        }
        let parent = {
            let _identity = BinderCallingIdentity::clear();
            receiver.profile_parent_id(user)?
        };
        self.group_quality(parent, include_permission, true, receiver)
    }
}

impl DevicePolicyAuthority {
    fn group_quality(&self, user: UserId, include_permission: bool,
        include_unified: bool, receiver: &dyn DevicePolicyUserStartReceiver)
        -> Result<i32, DevicePolicyUserStartFailure> {
        let _identity = BinderCallingIdentity::clear();
        let mut quality = 0;
        for info in receiver.profiles(user)? {
            // Original getUserDataUnchecked picks this user's policy before its predicate.
            // These value reads have no foreign Drop/callback; the monitor remains held by
            // password_quality_for_start while the Rust field borrow is released.
            let (normal, permission) = {
                let state = lock_state(self);
                let data = state.users.get(&info.id).ok_or_else(||
                    DevicePolicyError::Environment("queried user's policy data is not loaded".to_owned()))?;
                (data.admin_order.iter().filter_map(|component| data.admins.get(component))
                    .cloned().collect::<Vec<_>>(), data.permission_based_admin.clone())
            };
            if info.id == user {
                for admin in &normal { quality = quality.max(quality_of(admin)); }
                if include_permission {
                    if let Some(admin) = permission.as_ref() { quality = quality.max(quality_of(admin)); }
                }
            } else if info.is_managed_profile {
                for admin in &normal {
                    if let Some(parent) = admin.parent.as_deref() {
                        quality = quality.max(quality_of(parent));
                    }
                    // The original predicate is evaluated once per actual normal admin,
                    // never because merely an empty profile record was returned.
                    if include_unified && !receiver.separate_profile_challenge_enabled(info.id)? {
                        quality = quality.max(quality_of(admin));
                    }
                }
                if include_permission {
                    if let Some(admin) = permission.as_ref() {
                        if include_unified && !receiver.separate_profile_challenge_enabled(info.id)? {
                            quality = quality.max(quality_of(admin));
                        }
                    }
                }
            }
        }
        Ok(quality)
    }
}

fn admin_quality(data: &DevicePolicyData, include_permission: bool) -> i32 {
    let mut quality = data.admin_order.iter().filter_map(|component| data.admins.get(component))
        .map(quality_of).max().unwrap_or(0);
    if include_permission {
        if let Some(admin) = data.permission_based_admin.as_ref() { quality = quality.max(quality_of(admin)); }
    }
    quality
}
fn quality_of(admin: &ActiveAdmin) -> i32 {
    match admin.properties.get("password-quality") {
        Some(DevicePolicyPropertyValue::Integer(value)) => *value, _ => 0,
    }
}
fn boolean(admin: &ActiveAdmin, name: &str) -> bool {
    admin.properties.get(name) == Some(&DevicePolicyPropertyValue::Boolean(true))
}
fn string_list<'a>(admin: &'a ActiveAdmin, name: &str) -> Option<&'a [String]> {
    match admin.properties.get(name) {
        Some(DevicePolicyPropertyValue::Strings(Some(values))) => Some(values), _ => None,
    }
}
pub(super) fn profile_owner_admin(state: &AuthorityState, user: UserId) -> Option<&ActiveAdmin> {
    let owner = state.owners.profile_owners.get(&user)?;
    state.users.get(&user)?.admins.get(&owner.admin)
}
fn device_owner_admin(state: &AuthorityState) -> Option<&ActiveAdmin> {
    let owner = state.owners.device_owner.as_ref()?;
    state.users.get(&owner.user_id)?.admins.get(&owner.admin)
}
pub(super) fn owner_admin(state: &AuthorityState, user: UserId) -> Option<&ActiveAdmin> {
    // getDeviceOrProfileOwnerAdminLocked selects the PO ActiveAdmin first, not merely its
    // OwnerData. A null PO admin still tries a DO on the same user.
    profile_owner_admin(state, user).or_else(|| {
        if state.owners.device_owner.as_ref().map_or(false, |owner| owner.user_id == user) {
            device_owner_admin(state)
        } else { None }
    })
}
fn affiliated(state: &AuthorityState, user: UserId) -> bool {
    let Some(owner) = state.owners.device_owner.as_ref() else { return false; };
    if user == USER_SYSTEM || user == owner.user_id { return true; }
    if !state.owners.profile_owners.contains_key(&user) { return false; }
    match (state.users.get(&user), state.users.get(&USER_SYSTEM)) {
        (Some(user), Some(system)) => user.affiliation_ids.iter().any(|id| system.affiliation_ids.contains(id)),
        _ => false,
    }
}
fn missing<T>(message: &str) -> Result<T, DevicePolicyUserStartFailure> {
    Err(DevicePolicyError::Environment(message.to_owned()).into())
}
