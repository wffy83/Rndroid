// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DPMS.mReceiver's selected User0 boot broadcasts, distinct from SystemService lifecycle.
#[cfg(native_services_image)]
use native_framework::native_binder_process;

use super::{
    lock_state, ActiveAdmin, DevicePolicyAuthority, DevicePolicyCaller, DevicePolicyData,
    DevicePolicyEffect, DevicePolicyPropertyValue, DevicePolicyUserStartFailure,
    DevicePolicyUserStartReceiver, DevicePolicyValue, UserId, USER_NULL, USER_SYSTEM,
};
use native_binder_process::BinderCallingIdentity;
use std::sync::Mutex;

#[cfg(target_os = "android")]
use native_framework::native_log_output as owner_log;
#[cfg(not(target_os = "android"))]
use native_log_output as owner_log;

/// The selected field of the original DeviceStateCacheImpl, separate from PolicyCache.
#[derive(Default)]
pub(super) struct DeviceStateCache {
    provisioned: Mutex<bool>,
}

impl DevicePolicyAuthority {
    /// DeviceStateCacheImpl.isDeviceProvisioned reads the same object updated by getUserData.
    pub fn cached_device_provisioned(&self) -> bool {
        *self
            .state_cache
            .provisioned
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn registered_user_broadcast(
        &self,
        caller: DevicePolicyCaller,
        user: UserId,
        started: bool,
        receiver: &dyn DevicePolicyUserStartReceiver,
        mut dispatch: impl FnMut(DevicePolicyEffect) -> Result<(), DevicePolicyUserStartFailure>,
    ) -> Result<(), DevicePolicyUserStartFailure> {
        self.require_internal(caller)?;
        if started && user == USER_SYSTEM {
            let _monitor = self.monitor.enter();
            let affected = lock_state(self)
                .owners
                .device_owner
                .as_ref()
                .map(|owner| owner.user_id);
            let affected = if let Some(affected) = affected {
                affected
            } else {
                let _identity = BinderCallingIdentity::clear();
                match receiver.main_user_id()? {
                    Some(main) => managed_user(receiver, main)?,
                    None => USER_NULL,
                }
            };
            if affected >= 0 {
                let has_owner = {
                    let state = lock_state(self);
                    state.owners.profile_owners.contains_key(&affected)
                        || state
                            .owners
                            .device_owner
                            .as_ref()
                            .map_or(false, |owner| owner.user_id == affected)
                };
                // getDeviceOrProfileOwnerAdminLocked does not load policy data at all
                // when neither Owners record points at this affected user.
                if has_owner {
                    self.ensure_registered_user_data(affected, receiver, &mut dispatch)?;
                }
                let enabled = super::user_start::owner_admin(&lock_state(self), affected)
                    .and_then(|admin| admin.properties.get("is_network_logging_enabled"))
                    .map_or(false, |property| {
                        matches!(property,
                        DevicePolicyPropertyValue::Bundle(logging)
                        if logging.get("enabled") == Some(&DevicePolicyValue::Boolean(true)))
                    });
                if enabled {
                    return unpaired("DPMS setNetworkLoggingActiveInternal(true)");
                }
            }
        }
        if started {
            self.registered_device_owner_user_command(receiver, &mut dispatch,
                "DPMS sendDeviceOwnerUserCommand(USER_STARTED)")?;
            {
                let _monitor = self.monitor.enter();
                self.maybe_send_registered_admin_enabled(user, receiver, &mut dispatch)?;
                // Original mUserData.remove only invalidates the cache. It does NOT delete
                // the JournaledFile, Owners, engine, or another user's policy record.
                lock_state(self).users.remove(&user);
            }
            self.registered_packages_changed(user, receiver, &mut dispatch)?;
            let profile = managed_user(receiver, user)?;
            if profile >= 0 {
                return unpaired("DPMS updatePersonalAppsSuspension(managed profile)");
            }
            self.ensure_registered_user_data(user, receiver, &mut dispatch)?;
            if !lock_state(self).users[&user].apps_suspended {
                return Ok(());
            }
            owner_log::info(
                owner_log::SYSTEM,
                "DevicePolicyManager",
                &format!("Unsuspending personal apps for user {user}"),
            );
            if receiver.policy_engine_for_finance_enabled()? {
                // getProfileOwnerAdminLocked(USER_NULL) normally returns null, but use
                // Owners' actual record rather than assuming that sentinel has no owner.
                let _monitor = self.monitor.enter();
                let owner = lock_state(self)
                    .owners
                    .profile_owners
                    .get(&profile)
                    .cloned();
                if let Some(owner) = owner {
                    self.ensure_registered_user_data(profile, receiver, &mut dispatch)?;
                    if lock_state(self).users[&profile]
                        .admins
                        .contains_key(&owner.admin)
                    {
                        return unpaired("DPMS PERSONAL_APPS_SUSPENDED engine enforcer");
                    }
                }
            } else {
                return unpaired("PackageManagerInternal.unsuspendForSuspendingPackage(android)");
            }
            let _monitor = self.monitor.enter();
            self.ensure_registered_user_data(user, receiver, &mut dispatch)?;
            lock_state(self)
                .users
                .get_mut(&user)
                .expect("getUserData")
                .apps_suspended = false;
            self.save_registered_settings(user, receiver, &mut dispatch)
        } else {
            {
                let _monitor = self.monitor.enter();
                self.maybe_send_registered_admin_enabled(user, receiver, &mut dispatch)?;
            }
            let managed = {
                let _identity = BinderCallingIdentity::clear();
                receiver.is_managed_profile(user)?
            };
            if managed {
                return unpaired("DPMS unlocked managed-profile suspension/compliance check");
            }
            Ok(())
        }
    }

    pub fn registered_user_switched(&self, caller: DevicePolicyCaller,
        receiver: &dyn DevicePolicyUserStartReceiver,
        mut dispatch: impl FnMut(DevicePolicyEffect) -> Result<(), DevicePolicyUserStartFailure>)
        -> Result<(), DevicePolicyUserStartFailure> {
        self.require_internal(caller)?;
        self.registered_device_owner_user_command(receiver, &mut dispatch,
            "DPMS sendDeviceOwnerUserCommand(USER_SWITCHED)")
    }

    /// Original DPMS.mReceiver ACTION_DATE_CHANGED / ACTION_TIME_CHANGED branch:
    /// updateSystemUpdateFreezePeriodsRecord(true), then updatePersonalAppsSuspension(managedUser).
    pub fn registered_time_or_date_changed(
        &self,
        caller: DevicePolicyCaller,
        receiver: &dyn DevicePolicyUserStartReceiver,
    ) -> Result<(), DevicePolicyUserStartFailure> {
        self.require_internal(caller)?;
        {
            let _monitor = self.monitor.enter();
            let has_freeze_periods = matches!(
                lock_state(self).owners.properties.get("system-update-policy"),
                Some(DevicePolicyPropertyValue::Bundle(policy))
                    if matches!(
                        policy.get("freeze"),
                        Some(DevicePolicyValue::BundleArray(periods)) if !periods.is_empty()
                    )
            );
            if has_freeze_periods {
                return unpaired("DPMS updateSystemUpdateFreezePeriodsRecord(freeze periods)");
            }
        }
        let managed = {
            let _identity = BinderCallingIdentity::clear();
            match receiver.main_user_id()? {
                Some(main) => managed_user(receiver, main)?,
                None => USER_NULL,
            }
        };
        if managed >= 0 {
            return unpaired("DPMS updatePersonalAppsSuspension(managed profile)");
        }
        Ok(())
    }

    fn registered_device_owner_user_command(&self, receiver: &dyn DevicePolicyUserStartReceiver,
        dispatch: &mut impl FnMut(DevicePolicyEffect) -> Result<(), DevicePolicyUserStartFailure>,
        operation: &'static str) -> Result<(), DevicePolicyUserStartFailure> {
        let _monitor = self.monitor.enter();
        let owner = lock_state(self).owners.device_owner.clone();
        if let Some(owner) = owner {
            self.ensure_registered_user_data(owner.user_id, receiver, dispatch)?;
            if lock_state(self).users.get(&owner.user_id)
                .map_or(false, |data| data.admins.contains_key(&owner.admin)) {
                // Positive delivery requires the original action + UserHandle EXTRA_USER
                // and boolean sendAdminCommand contract. Never replace it with a no-op.
                return unpaired(operation);
            }
        }
        Ok(())
    }

    /// Follows calculateHasIncompatibleAccounts; precedes the original mHandler.post.
    pub fn registered_boot_completed_prefix(&self, caller: DevicePolicyCaller, user: UserId)
        -> Result<(), DevicePolicyUserStartFailure> {
        self.require_internal(caller)?;
        let owner_user = lock_state(self).owners.device_owner.as_ref()
            .map_or(USER_NULL, |owner| owner.user_id);
        if user == owner_user {
            return unpaired("DPMS BugreportCollectionManager.checkForPendingBugreportAfterBoot");
        }
        Ok(())
    }

    /// The actual posted handlePasswordExpirationNotification body. Admin selection is
    /// sampled again by getPasswordExpirationLocked, at its original later call point.
    pub fn registered_password_expiration_notification(&self, caller: DevicePolicyCaller,
        user: UserId, receiver: &dyn DevicePolicyUserStartReceiver,
        mut dispatch: impl FnMut(DevicePolicyEffect) -> Result<(), DevicePolicyUserStartFailure>)
        -> Result<(), DevicePolicyUserStartFailure> {
        self.require_internal(caller)?;
        let _monitor = self.monitor.enter();
        let now = receiver.current_time_millis();
        let admins = self.registered_lockscreen_admins(user, receiver, &mut dispatch)?;
        for admin in admins {
            let timeout = long_property(&admin, "password-expiration-timeout");
            let date = long_property(&admin, "password-expiration-date");
            if (admin.permission_based || admin.uses_policies.contains(&6))
                && timeout > 0 && now >= date.wrapping_sub(5 * 86_400_000) && date > 0 {
                return unpaired("DPMS sendAdminCommand(PASSWORD_EXPIRING, EXTRA_USER)");
            }
        }
        let admins = self.registered_lockscreen_admins(user, receiver, &mut dispatch)?;
        let mut expiration = 0;
        for admin in admins {
            let date = long_property(&admin, "password-expiration-date");
            if expiration == 0 || (date != 0 && expiration > date) { expiration = date; }
        }
        let now = receiver.current_time_millis();
        let time_to_expire = expiration.wrapping_sub(now);
        let alarm_time = if expiration == 0 { 0 }
            else if time_to_expire <= 0 { now.wrapping_add(86_400_000) }
            else {
                let interval = time_to_expire % 86_400_000;
                now.wrapping_add(if interval == 0 { 86_400_000 } else { interval })
            };
        let _identity = BinderCallingIdentity::clear();
        receiver.update_password_expiration_alarm(user, alarm_time)
    }

    fn maybe_send_registered_admin_enabled(
        &self,
        user: UserId,
        receiver: &dyn DevicePolicyUserStartReceiver,
        dispatch: &mut impl FnMut(DevicePolicyEffect) -> Result<(), DevicePolicyUserStartFailure>,
    ) -> Result<(), DevicePolicyUserStartFailure> {
        self.ensure_registered_user_data(user, receiver, dispatch)?;
        if lock_state(self).users[&user]
            .properties
            .get("admin-broadcast-pending")
            != Some(&DevicePolicyPropertyValue::Boolean(true))
        {
            return Ok(());
        }
        if super::user_start::profile_owner_admin(&lock_state(self), user).is_some() {
            return unpaired("DPMS sendAdminCommand(DEVICE_ADMIN_ENABLED) boolean result");
        }
        {
            let mut state = lock_state(self);
            let data = state.users.get_mut(&user).expect("getUserData");
            data.properties.remove("initialization-bundle");
            data.properties.insert(
                "admin-broadcast-pending".into(),
                DevicePolicyPropertyValue::Boolean(false),
            );
        }
        self.save_registered_settings(user, receiver, dispatch)
    }

    fn ensure_registered_user_data(
        &self,
        user: UserId,
        receiver: &dyn DevicePolicyUserStartReceiver,
        dispatch: &mut impl FnMut(DevicePolicyEffect) -> Result<(), DevicePolicyUserStartFailure>,
    ) -> Result<(), DevicePolicyUserStartFailure> {
        let _monitor = self.monitor.enter();
        if lock_state(self).users.contains_key(&user) {
            return Ok(());
        }
        lock_state(self).users.insert(
            user,
            DevicePolicyData {
                user_id: user,
                ..DevicePolicyData::default()
            },
        );
        // The default record is published before load, including on an error/reentrant read.
        if let Some(mut data) = self.store.load_registered_user(user)? {
            // Reuse the same findAdmin source as constructor recovery. Do not retain
            // persisted receiver metadata as authority after cache invalidation.
            for component in data.admin_order.clone() {
                match self.identity.resolve_device_admin(user, &component)? {
                    Some(resolved) if super::valid_admin_receiver(&resolved) => {
                        let is_owner =
                            super::is_owner_component(&lock_state(self).owners, user, &component);
                        if let Some(admin) = data.admins.get_mut(&component) {
                            admin.uid = resolved.uid;
                            admin.test_only = resolved.test_only;
                            admin.supports_transfer_ownership =
                                resolved.supports_transfer_ownership;
                            if is_owner {
                                admin.uses_policies = resolved.uses_policies;
                            }
                        }
                    }
                    _ => {
                        data.admins.remove(&component);
                        data.admin_order.retain(|item| item != &component);
                    }
                }
            }
            lock_state(self).users.insert(user, data);
        }
        self.validate_registered_password_owner(user);
        self.update_registered_maximum_time(user, receiver, dispatch)?;
        if !receiver.policy_engine_for_finance_enabled()? {
            return unpaired("DPMS legacy loadSettings lock-task package/features projection");
        }
        if lock_state(self).users[&user].properties.get("statusbar")
            == Some(&DevicePolicyPropertyValue::Boolean(true))
        {
            return unpaired("DPMS loadSettings setStatusBarDisabledInternal(true)");
        }
        if user == USER_SYSTEM {
            let provisioned = lock_state(self).users[&user].user_setup_complete;
            *self
                .state_cache
                .provisioned
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = provisioned;
        }
        Ok(())
    }

    fn update_registered_maximum_time(
        &self,
        user: UserId,
        receiver: &dyn DevicePolicyUserStartReceiver,
        dispatch: &mut impl FnMut(DevicePolicyEffect) -> Result<(), DevicePolicyUserStartFailure>,
    ) -> Result<(), DevicePolicyUserStartFailure> {
        let managed = {
            let _identity = BinderCallingIdentity::clear();
            receiver.is_managed_profile(user)?
        };
        if managed {
            return unpaired("DPMS updateProfileLockTimeoutLocked");
        }
        let _identity = BinderCallingIdentity::clear();
        let parent = receiver.profile_parent_id(user)?;
        let admins = self.registered_lockscreen_admins(parent, receiver, dispatch)?;
        let time = super::keyguard::maximum_time_to_lock(&admins);
        self.ensure_registered_user_data(parent, receiver, dispatch)?;
        {
            let mut state = lock_state(self);
            let data = state.users.get_mut(&parent).expect("getUserDataUnchecked");
            if data.last_maximum_time_to_lock == time {
                return Ok(());
            }
            data.last_maximum_time_to_lock = time;
        }
        if time != i64::MAX {
            return unpaired("DPMS settingsGlobalPutInt(STAY_ON_WHILE_PLUGGED_IN,0)");
        }
        receiver.set_maximum_screen_off_timeout(parent, time)
    }

    fn registered_lockscreen_admins(
        &self,
        user: UserId,
        receiver: &dyn DevicePolicyUserStartReceiver,
        dispatch: &mut impl FnMut(DevicePolicyEffect) -> Result<(), DevicePolicyUserStartFailure>,
    ) -> Result<Vec<ActiveAdmin>, DevicePolicyUserStartFailure> {
        let separate = {
            let _identity = BinderCallingIdentity::clear();
            receiver.separate_profile_challenge_enabled(user)?
        };
        let permission = receiver.permission_check_enabled()?;
        if separate && !permission {
            let _identity = BinderCallingIdentity::clear();
            self.ensure_registered_user_data(user, receiver, dispatch)?;
            let state = lock_state(self);
            return Ok(state.users[&user]
                .admin_order
                .iter()
                .filter_map(|key| state.users[&user].admins.get(key))
                .cloned()
                .collect());
        }
        if separate {
            let _identity = BinderCallingIdentity::clear();
            let _managed = receiver.is_managed_profile(user)?;
        }
        let parent = if separate {
            user
        } else {
            let _identity = BinderCallingIdentity::clear();
            receiver.profile_parent_id(user)?
        };
        let _identity = BinderCallingIdentity::clear();
        let mut result = Vec::new();
        for info in receiver.profiles(parent)? {
            self.ensure_registered_user_data(info.id, receiver, dispatch)?;
            let (admins, permission_admin) = {
                let state = lock_state(self);
                let data = &state.users[&info.id];
                (
                    data.admin_order
                        .iter()
                        .filter_map(|key| data.admins.get(key))
                        .cloned()
                        .collect::<Vec<_>>(),
                    data.permission_based_admin.clone(),
                )
            };
            if info.id == parent {
                result.extend(admins);
                if permission {
                    result.extend(permission_admin);
                }
            } else if info.is_managed_profile {
                for admin in admins {
                    if let Some(parent_admin) = admin.parent.as_deref() {
                        result.push(parent_admin.clone());
                    }
                    if !separate && !receiver.separate_profile_challenge_enabled(info.id)? {
                        result.push(admin);
                    }
                }
                if permission {
                    if let Some(admin) = permission_admin {
                        if !separate && !receiver.separate_profile_challenge_enabled(info.id)? {
                            result.push(admin);
                        }
                    }
                }
            }
        }
        if separate && permission {
            if let Some(admin) = lock_state(self).users[&user].permission_based_admin.clone() {
                result.push(admin);
            }
        }
        Ok(result)
    }

    fn registered_packages_changed(
        &self,
        user: UserId,
        receiver: &dyn DevicePolicyUserStartReceiver,
        dispatch: &mut impl FnMut(DevicePolicyEffect) -> Result<(), DevicePolicyUserStartFailure>,
    ) -> Result<(), DevicePolicyUserStartFailure> {
        self.ensure_registered_user_data(user, receiver, dispatch)?;
        let _monitor = self.monitor.enter();
        let admins = lock_state(self).users[&user].admin_order.clone();
        for component in admins.iter().rev() {
            if receiver
                .package_installed(component.package_name(), user, "Error handling package changes")?
                .is_none()
            {
                continue;
            }
            // The real positive legacy-admin path requires the distinct getReceiverInfo
            // DIRECT_BOOT_AWARE|UNAWARE query and immediate Package/NetworkPolicy effects.
            return unpaired("DPMS handlePackagesChanged active-admin receiver/removal effects");
        }
        let delegates = lock_state(self).users[&user]
            .delegations
            .keys()
            .cloned()
            .collect::<Vec<_>>();
        let mut removed_delegate = false;
        for package in delegates.iter().rev() {
            if receiver.package_installed(package, user, "Error checking isRemovedPackage")? == Some(false) {
                lock_state(self)
                    .users
                    .get_mut(&user)
                    .expect("getUserData")
                    .delegations
                    .remove(package);
                removed_delegate = true;
            }
        }
        // packageName is null: never refresh/restart any owner/admin service.
        if receiver.policy_engine_for_finance_enabled()? || receiver.permission_check_enabled()? {
            let _identity = BinderCallingIdentity::clear();
            let admins = lock_state(self)
                .engine
                .enforcing_admins
                .get(&user)
                .cloned()
                .unwrap_or_default();
            for admin in admins {
                if receiver.package_installed(&admin.package_name, user, "Error handling package changes")? == Some(false) {
                    owner_log::info(owner_log::SYSTEM, "DevicePolicyEngine", &format!(
                        "Admin package {} not found for user {}, removing admin policies",
                        admin.package_name, user));
                    self.remove_registered_engine_policies_for_admin(&admin, receiver, dispatch)?;
                    // Engine.handlePackageChanged returns after its first missing admin. The
                    // enclosing DPMS callback must still persist any earlier delegation removal.
                    break;
                }
            }
        }
        if removed_delegate {
            self.save_registered_settings(user, receiver, dispatch)?;
        }
        Ok(())
    }

    fn validate_registered_password_owner(&self, user: UserId) {
        let mut state = lock_state(self);
        let data = state.users.get_mut(&user).expect("getUserData");
        if data.password_owner >= 0
            && !data
                .admin_order
                .iter()
                .rev()
                .filter_map(|key| data.admins.get(key))
                .any(|admin| admin.uid == data.password_owner as u32)
        {
            owner_log::warning(
                owner_log::SYSTEM,
                "DevicePolicyManager",
                &format!(
                    "Previous password owner {} no longer active; disabling",
                    data.password_owner
                ),
            );
            data.password_owner = -1;
        }
    }

    fn save_registered_settings(
        &self,
        user: UserId,
        receiver: &dyn DevicePolicyUserStartReceiver,
        dispatch: &mut impl FnMut(DevicePolicyEffect) -> Result<(), DevicePolicyUserStartFailure>,
    ) -> Result<(), DevicePolicyUserStartFailure> {
        let data = lock_state(self).users[&user].clone();
        if self.store.save_registered_user(&data)? {
            let _identity = BinderCallingIdentity::clear();
            receiver.policy_state_changed(user)?;
        }
        dispatch(DevicePolicyEffect::InvalidateAllCaches)
    }
}

fn managed_user(
    receiver: &dyn DevicePolicyUserStartReceiver,
    user: UserId,
) -> Result<UserId, DevicePolicyUserStartFailure> {
    for profile in receiver.profiles(user)? {
        if profile.id != user && profile.is_managed_profile {
            return Ok(profile.id);
        }
    }
    Ok(USER_NULL)
}

fn unpaired<T>(operation: &'static str) -> Result<T, DevicePolicyUserStartFailure> {
    // A real selected but unsupported branch is opaque, never a made-up Android Exception.
    Err(Box::new(native_handler_runtime::CallbackFailure::new(
        std::io::Error::new(std::io::ErrorKind::Other, operation),
    )))
}

fn long_property(admin: &ActiveAdmin, name: &str) -> i64 {
    match admin.properties.get(name) {
        Some(DevicePolicyPropertyValue::Long(value)) => *value,
        _ => 0,
    }
}
