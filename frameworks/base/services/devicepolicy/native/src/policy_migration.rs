// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DPMS phase-550 migration on the original recovered owner state.
//! Permission/role engine records are not legacy DO/PO ActiveAdmin inputs.
#[cfg(native_services_image)]
use native_framework::native_binder_process;

use super::{lock_state, ActiveAdmin, AuthorityState, DevicePolicyAuthority, DevicePolicyError,
    DevicePolicyPropertyValue, UserId, USER_NULL};
use native_binder_process::BinderCallingIdentity;
use std::{io, sync::Arc};

/// The existing owned Rust error boundary, preserving a same CallbackFailure when present.
pub type DevicePolicyMigrationFailure = Box<dyn std::error::Error + Send + Sync>;

/// Real owner reads and exception/log projection, kept outside the persistent data model.
pub trait DevicePolicyMigrationReceiver {
    fn permission_check_enabled(&mut self) -> Result<bool, DevicePolicyMigrationFailure>;
    fn policy_engine_for_finance_enabled(&mut self) -> Result<bool, DevicePolicyMigrationFailure>;
    fn user_ids(&mut self) -> Result<Vec<UserId>, DevicePolicyMigrationFailure>;
    fn started(&mut self);
    fn is_exception(&self, error: &DevicePolicyMigrationFailure) -> bool;
    fn failed(&mut self, error: DevicePolicyMigrationFailure) -> Result<(), DevicePolicyMigrationFailure>;
    fn write_failed(&mut self, owner: &str, error: &io::Error) -> Result<(), DevicePolicyMigrationFailure>;
    fn removal_failed(&mut self, path: &[u16]);
    fn io_failure(&self, error: io::Error) -> DevicePolicyMigrationFailure;
}

impl DevicePolicyAuthority {
    /// Same DPMS-owned cache object, also available for the original LocalService projection.
    pub fn policy_cache(&self) -> Arc<super::DevicePolicyCache> { Arc::clone(&self.policy_cache) }

    pub fn migrate_policies_to_device_policy_engine(
        &self, receiver: &mut impl DevicePolicyMigrationReceiver,
    ) -> Result<bool, DevicePolicyMigrationFailure> {
        // systemReady(550) holds the DPMS lock across shouldMigrate and migrate. Do not
        // clone/commit a candidate or drop this lock around the real getUsers calls.
        // The short Mutex field borrows are not the Android monitor, and must not span
        // cross-owner queries or their possible same-thread DPMS callbacks.
        let _monitor = self.monitor.enter();
        let should_migrate = {
            let _identity = BinderCallingIdentity::clear();
            (receiver.permission_check_enabled()? || receiver.policy_engine_for_finance_enabled()?)
                && !lock_state(self).owners.migrated_to_policy_engine
        };
        if !should_migrate { return Ok(false); }
        let _identity = BinderCallingIdentity::clear();
        receiver.started();
        let result = (|| {
            // This tree's isUnicornFlagEnabled() is literally false (DPMS.java23834).
            // Neither permission-grant queries nor auto-time-zone migration are reached.
            self.migrate_screen_capture_locked(receiver)?;
            migrate_permitted_input_methods_locked(self, receiver)?;
            migrate_account_management_locked(self, receiver)?;
            migrate_user_control_packages_locked(self, receiver)?;
            // Owners.markMigrationToPolicyEngine publishes the in-memory bit first. The
            // DeviceOwner writer independently selects write/delete; neither an IOException
            // catch nor the no-content branch undoes this assignment.
            let owners = {
                let mut state = lock_state(self);
                state.owners.migrated_to_policy_engine = true;
                state.owners.clone()
            };
            self.store.write_migration_marker(&owners, receiver)
        })();
        match result {
            Ok(()) => Ok(true),
            Err(error) if receiver.is_exception(&error) => {
                // DevicePolicyEngine.clearAllPolicies clears/writes only these three maps.
                // It neither rolls back earlier enforcement nor rewrites per-user admins,
                // transfer state, or Owners. A failed clear/log supersedes the caught error.
                let engine = {
                    let mut state = lock_state(self);
                    state.engine = Default::default();
                    state.engine.clone()
                };
                self.store.write_migration_engine(&engine, receiver)?;
                receiver.failed(error)?;
                Ok(false)
            }
            Err(error) => Err(error), // Error, Unknown, and unimplemented Native edge escape.
        }
    }

    fn migrate_screen_capture_locked(&self,
        receiver: &mut impl DevicePolicyMigrationReceiver) -> Result<(), DevicePolicyMigrationFailure> {
        let _identity = BinderCallingIdentity::clear();
        if self.policy_cache.screen_capture_disallowed_user() == USER_NULL { return Ok(()); }
        // Non-default legacy cache production/enforcement is not supplied by this matched
        // boot path. Keep it a Native failure, not an Exception that clears policy data.
        let has_general_owner = {
            let state = lock_state(self);
            state.owners.device_owner.is_some()
                || state.owners.profile_owners.values().any(|owner| owner.organization_owned)
        };
        if has_general_owner {
            return missing_policy("screenCaptureDisabled");
        }
        for user in receiver.user_ids()? {
            let state = lock_state(self);
            let Some(owner) = state.owners.profile_owners.get(&user) else { continue; };
            let Some(admin) = state.users.get(&user).and_then(|data| data.admins.get(&owner.admin))
                else { continue; };
            if admin.properties.get("disable-screen-capture")
                == Some(&DevicePolicyPropertyValue::Boolean(true)) {
                return missing_policy("screenCaptureDisabled");
            }
        }
        Ok(())
    }
}

fn owner_admin(state: &AuthorityState, user: UserId) -> Option<&ActiveAdmin> {
    // getProfileOwnerOrDeviceOwnerLocked prefers the PO component, including its null-admin
    // outcome. Permission-based admins and role-enforcing admins are a different authority.
    let owner = state.owners.profile_owners.get(&user)
        .or_else(|| state.owners.device_owner.as_ref().filter(|owner| owner.user_id == user))?;
    state.users.get(&user)?.admins.get(&owner.admin)
}

fn string_list<'a>(admin: &'a ActiveAdmin, name: &str) -> Option<&'a [String]> {
    match admin.properties.get(name) {
        Some(DevicePolicyPropertyValue::Strings(Some(values))) => Some(values.as_slice()),
        _ => None,
    }
}

fn migrate_permitted_input_methods_locked(authority: &DevicePolicyAuthority,
    receiver: &mut impl DevicePolicyMigrationReceiver) -> Result<(), DevicePolicyMigrationFailure> {
    let _identity = BinderCallingIdentity::clear();
    for user in receiver.user_ids()? {
        let state = lock_state(authority);
        let Some(admin) = owner_admin(&state, user) else { continue; };
        if string_list(admin, "permitted-imes").is_some()
            || admin.parent.as_deref().and_then(|admin| string_list(admin, "permitted-imes")).is_some() {
            // Even an empty non-null list is a policy, not the absent-input branch.
            return missing_policy("permittedInputMethods");
        }
    }
    Ok(())
}

fn migrate_account_management_locked(authority: &DevicePolicyAuthority,
    receiver: &mut impl DevicePolicyMigrationReceiver) -> Result<(), DevicePolicyMigrationFailure> {
    let _identity = BinderCallingIdentity::clear();
    for user in receiver.user_ids()? {
        let state = lock_state(authority);
        let Some(admin) = owner_admin(&state, user) else { continue; };
        if string_list(admin, "disable-account-management").map_or(false, |values| !values.is_empty())
            || admin.parent.as_deref().and_then(|admin| string_list(admin,
                "disable-account-management")).map_or(false, |values| !values.is_empty()) {
            return missing_policy("accountManagementDisabled");
        }
    }
    Ok(())
}

fn migrate_user_control_packages_locked(authority: &DevicePolicyAuthority,
    receiver: &mut impl DevicePolicyMigrationReceiver) -> Result<(), DevicePolicyMigrationFailure> {
    let _identity = BinderCallingIdentity::clear();
    for user in receiver.user_ids()? {
        let state = lock_state(authority);
        let Some(admin) = owner_admin(&state, user) else { continue; };
        if string_list(admin, "protected_packages").is_some() {
            return missing_policy("userControlDisabledPackages");
        }
    }
    Ok(())
}

fn missing_policy<T>(policy: &str) -> Result<T, DevicePolicyMigrationFailure> {
    Err(DevicePolicyError::Environment(format!(
        "legacy {policy} migration requires its actual synchronous policy-enforcement receiver")).into())
}
