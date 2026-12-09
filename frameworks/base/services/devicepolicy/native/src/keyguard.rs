// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original aggregate, non-parent DPMS keyguard query used by Notification visibility.
#[cfg(native_services_image)]
use native_framework::native_binder_process;

use super::{lock_state, ActiveAdmin, DevicePolicyAuthority, DevicePolicyError,
    DeviceAdminCommand, DevicePolicyCaller, DevicePolicyEffect, DevicePolicyPropertyValue,
    DevicePolicyTransaction, DevicePolicyUserStartFailure, DevicePolicyUserStartReceiver, UserId};
use native_binder_process::BinderCallingIdentity;
use native_handler_runtime::CallbackFailure;

// DevicePolicyManager.PROFILE_KEYGUARD_FEATURES_AFFECT_OWNER: trust/biometrics,
// plus the organization-owned parent camera/notification/shortcut flags.
const PROFILE_AFFECTS_OWNER: i32 = 16 | 32 | 128 | 256 | 2 | 4 | 512;

struct KeyguardAdmin { user: UserId, admin: ActiveAdmin }

fn original(error: DevicePolicyUserStartFailure) -> CallbackFailure {
    match error.downcast::<CallbackFailure>() {
        Ok(failure) => *failure,
        Err(error) => CallbackFailure::from_boxed(error),
    }
}

fn missing_data() -> CallbackFailure {
    CallbackFailure::new(DevicePolicyError::Environment(
        "queried user's recovered DevicePolicyData is not loaded".to_owned()))
}

fn is_managed(receiver: &dyn DevicePolicyUserStartReceiver, user: UserId)
    -> Result<bool, CallbackFailure> {
    let _identity = BinderCallingIdentity::clear();
    receiver.is_managed_profile(user).map_err(original)
}

impl DevicePolicyAuthority {
    /// Original cross-user and BIND_DEVICE_ADMIN checks for credential and keyguard reporting.
    pub fn authorize_keyguard_report(&self, caller: DevicePolicyCaller, user: UserId)
        -> Result<(), DevicePolicyError> {
        if user < 0 { return Err(DevicePolicyError::IllegalArgument("Invalid userId".to_owned())); }
        self.require_cross_user(caller, user)?;
        self.require_permission(caller, "android.permission.BIND_DEVICE_ADMIN")
    }

    /// Records an attempt on the original DevicePolicyData and reports whether the count
    /// reached the wipe threshold. Any wipe dispatch occurs after releasing the DPMS monitor.
    pub fn report_password_attempt(&self, caller: DevicePolicyCaller, user: UserId, success: bool,
        has_feature: bool, receiver: &dyn DevicePolicyUserStartReceiver)
        -> Result<DevicePolicyTransaction<bool>, DevicePolicyUserStartFailure> {
        self.authorize_keyguard_report(caller, user)?;
        let separate = {
            let _identity = BinderCallingIdentity::clear();
            receiver.separate_profile_challenge_enabled(user)?
        };
        if !success && !separate && is_managed(receiver, user)? {
            return Err(DevicePolicyError::Security(format!(
                "You can not report failed password attempt if separate profile challenge is not in place for a managed profile, userId = {user}")).into());
        }

        let _identity = BinderCallingIdentity::clear();
        let _monitor = self.monitor.enter();
        let previous_count = lock_state(self).users.get(&user)
            .map(|data| data.failed_password_attempts).ok_or_else(missing_data)?;
        if success && has_feature && self.password_wipe_required(user, previous_count, receiver)? {
            // A successful attempt cannot clear the already-reached wipe threshold while its
            // original destruction path is unpaired.
            return Err(DevicePolicyError::Environment(
                "DevicePolicy password wipe must complete before clearing the attempt counter".to_owned()).into());
        }
        let edited = {
            let mut fields = lock_state(self);
            let data = fields.users.get_mut(&user).ok_or_else(missing_data)?;
            if success && data.failed_password_attempts == 0 && data.password_owner < 0 {
                return Ok(DevicePolicyTransaction::new(false, Vec::new()));
            }
            if success {
                data.failed_password_attempts = 0;
                data.password_owner = -1;
            } else {
                data.failed_password_attempts = data.failed_password_attempts.saturating_add(1);
            }
            data.clone()
        };
        if self.store.write_user_data(&edited).map_err(|error|
            DevicePolicyError::Environment(format!("DevicePolicy password-attempt settings: {error}")))? {
            receiver.policy_state_changed(user)?;
        }

        let wipe_required = !success && has_feature
            && self.password_wipe_required(user, edited.failed_password_attempts, receiver)?;
        let mut effects = Vec::new();
        if has_feature {
            let profiles = if separate { vec![user] }
                else { receiver.profiles(user)?.into_iter().map(|profile| profile.id).collect() };
            let command = if success { DeviceAdminCommand::PasswordSucceeded { credential_user: user } }
                else { DeviceAdminCommand::PasswordFailed { credential_user: user } };
            const USES_POLICY_WATCH_LOGIN: i32 = 1;
            for profile in profiles {
                let (admins, _) = self.keyguard_admins(profile)?;
                effects.extend(admins.into_iter()
                    .filter(|entry| entry.admin.uses_policies.contains(&USES_POLICY_WATCH_LOGIN))
                    .map(|entry| DevicePolicyEffect::AdminCommand {
                        command: command.clone(), admin: entry.admin.component, user_id: profile,
                        transfer_target: None, transfer_extras: None,
                    }));
            }
        }
        Ok(DevicePolicyTransaction::new(wipe_required, effects))
    }

    fn password_wipe_required(&self, user: UserId, count: i32,
        receiver: &dyn DevicePolicyUserStartReceiver) -> Result<bool, CallbackFailure> {
        if count <= 0 { return Ok(false); }
        let admins = self.lockscreen_keyguard_admins(user, receiver)?;
        Ok(admins.iter().any(|entry| matches!(
            entry.admin.properties.get("max-failed-password-wipe"),
            Some(DevicePolicyPropertyValue::Integer(limit)) if *limit > 0 && count >= *limit
        )))
    }

    /// Original isSecondaryLockscreenEnabled reads the recovered user's policy data.
    pub fn is_secondary_lockscreen_enabled(&self, user: UserId)
        -> Result<bool, CallbackFailure> {
        let _monitor = self.monitor.enter();
        lock_state(self).users.get(&user)
            .map(|data| data.secondary_lockscreen_enabled).ok_or_else(missing_data)
    }

    /// Original aggregate and non-parent getMaximumTimeToLock after the feature check.
    pub fn maximum_time_to_lock_for_user(&self, user: UserId, receiver: &dyn DevicePolicyUserStartReceiver)
        -> Result<i64, CallbackFailure> {
        receiver.authorize_password_quality_query(user).map_err(original)?;
        let _monitor = self.monitor.enter();
        let admins = self.lockscreen_keyguard_admins(user, receiver)?;
        let maximum = maximum_time_to_lock(admins.iter().map(|entry| &entry.admin));
        Ok(if maximum == i64::MAX { 0 } else { maximum })
    }

    /// `getKeyguardDisabledFeatures(null, user, false)` on the original restored authority.
    /// Feature-off is handled by the Binder entry before obtaining this receiver. No policy
    /// mutation, save, lifecycle gate, cache snapshot or synthesized empty user is introduced.
    pub fn keyguard_disabled_features_for_user(&self, user: UserId,
        receiver: &dyn DevicePolicyUserStartReceiver) -> Result<i32, CallbackFailure> {
        // Same original nonnegative and full-cross-user checks as the password-quality query.
        receiver.authorize_password_quality_query(user).map_err(original)?;
        let _monitor = self.monitor.enter();
        let _identity = BinderCallingIdentity::clear();
        let admins = if is_managed(receiver, user)? {
            self.keyguard_admins(user)?.0
        } else {
            self.lockscreen_keyguard_admins(user, receiver)?
        };
        let mut features = 0;
        for entry in admins {
            let requested_user = entry.user == user;
            if requested_user || !is_managed(receiver, entry.user)? {
                features |= disabled_features(&entry.admin);
            } else {
                features |= disabled_features(&entry.admin) & PROFILE_AFFECTS_OWNER;
            }
        }
        Ok(features)
    }

    fn keyguard_admins(&self, user: UserId)
        -> Result<(Vec<KeyguardAdmin>, Option<KeyguardAdmin>), CallbackFailure> {
        let data = {
            let state = lock_state(self);
            state.users.get(&user).map(|data| (
                data.admin_order.iter().filter_map(|name| data.admins.get(name)).map(|admin|
                    KeyguardAdmin { user: (admin.uid / super::PER_USER_RANGE) as UserId,
                        admin: admin.clone() }).collect(),
                // Permission-based ActiveAdmin has no app UID: original getUserHandle
                // uses its containing DevicePolicyData user, never the raw UID slot.
                data.permission_based_admin.as_ref().map(|admin|
                    KeyguardAdmin { user, admin: admin.clone() })))
        };
        data.ok_or_else(missing_data)
    }

    fn lockscreen_keyguard_admins(&self, user: UserId,
        receiver: &dyn DevicePolicyUserStartReceiver) -> Result<Vec<KeyguardAdmin>, CallbackFailure> {
        let separate = {
            let _identity = BinderCallingIdentity::clear();
            receiver.separate_profile_challenge_enabled(user).map_err(original)?
        };
        let include_permission = receiver.permission_check_enabled().map_err(original)?;
        if separate && !include_permission {
            return self.keyguard_admins(user).map(|admins| admins.0);
        }
        if separate {
            // Preserve this source tree's affected-user helper: the managed-profile test
            // occurs before its unconditional user-and-managed-profile collection.
            is_managed(receiver, user)?;
            let mut admins = self.keyguard_group(user, false, true, receiver)?;
            if let Some(permission) = self.keyguard_admins(user)?.1 { admins.push(permission); }
            return Ok(admins);
        }
        let parent = {
            let _identity = BinderCallingIdentity::clear();
            receiver.profile_parent_id(user).map_err(original)?
        };
        self.keyguard_group(parent, true, include_permission, receiver)
    }

    fn keyguard_group(&self, user: UserId, include_unified: bool, include_permission: bool,
        receiver: &dyn DevicePolicyUserStartReceiver) -> Result<Vec<KeyguardAdmin>, CallbackFailure> {
        let _identity = BinderCallingIdentity::clear();
        let mut selected = Vec::new();
        for info in receiver.profiles(user).map_err(original)? {
            // Original getUserDataUnchecked precedes the profile predicate. The original
            // monitor remains held; no Rust field loan is carried into UM/LPU calls.
            let (admins, permission) = self.keyguard_admins(info.id)?;
            if info.id == user {
                selected.extend(admins);
                if include_permission { selected.extend(permission); }
            } else if info.is_managed_profile {
                for entry in admins {
                    if let Some(parent) = entry.admin.parent.as_deref() {
                        selected.push(KeyguardAdmin { user: entry.user, admin: parent.clone() });
                    }
                    if include_unified && !receiver.separate_profile_challenge_enabled(info.id)
                        .map_err(original)? { selected.push(entry); }
                }
                if include_permission {
                    if let Some(permission) = permission {
                        if include_unified && !receiver.separate_profile_challenge_enabled(info.id)
                            .map_err(original)? { selected.push(permission); }
                    }
                }
            }
        }
        Ok(selected)
    }
}

fn disabled_features(admin: &ActiveAdmin) -> i32 {
    match admin.properties.get("disable-keyguard-features") {
        Some(DevicePolicyPropertyValue::Integer(value)) => *value,
        _ => 0,
    }
}

/// Same positive minimum for the Keyguard getter and the DPMS PowerManager update.
pub(crate) fn maximum_time_to_lock<'a>(admins: impl IntoIterator<Item = &'a ActiveAdmin>) -> i64 {
    admins.into_iter().filter_map(|admin| match admin.properties.get("max-time-to-unlock") {
        Some(DevicePolicyPropertyValue::Long(value)) if *value > 0 => Some(*value),
        _ => None,
    }).min().unwrap_or(i64::MAX)
}
