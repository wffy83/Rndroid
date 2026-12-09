// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! NMS's original RoleObserver, with RoleManager as the source of default applications.
#[cfg(target_os = "android")]
use native_framework::native_role_client;

use crate::notification_manager_service::preferences_helper::PreferencesHelper;
use native_framework::native_context_impl::{NativeContextRoleManager, NativeContextUserManager};
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerExecutor};
use native_framework::native_package_client::NativePackageClient;
use std::sync::{Arc, Mutex};

const ROLES: [&str; 2] = ["android.app.role.DIALER", "android.app.role.EMERGENCY"];
const BROWSER: &str = "android.app.role.BROWSER";
fn failure(status: binder::Status) -> CallbackFailure {
    native_framework::native_binder_death::failure::status_to_callback_failure(status)
}
fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|error| error.into_inner())
}
fn unique(values: Vec<String>) -> Vec<String> {
    let mut set = Vec::new();
    for value in values { if !set.contains(&value) { set.push(value); } }
    // ArraySet stores String keys by signed Java hash, preserving insertion in collisions.
    set.sort_by_key(|value| value.encode_utf16().fold(0_i32, |hash, unit|
        hash.wrapping_mul(31).wrapping_add(i32::from(unit))));
    set
}

pub(in crate::notification_manager_service) struct RoleObserver {
    roles: NativeContextRoleManager,
    packages: NativePackageClient,
    preferences: Arc<PreferencesHelper>,
    main: Handler,
    approved: Mutex<Vec<(String, Vec<(i32, Vec<String>)>)>>,
    trampoline_uids: Mutex<Vec<i32>>,
}
impl RoleObserver {
    pub(in crate::notification_manager_service) fn new(roles: NativeContextRoleManager, packages: NativePackageClient,
        preferences: Arc<PreferencesHelper>, main: Handler) -> Arc<Self> {
        Arc::new(Self { roles, packages, preferences, main, approved: Mutex::new(Vec::new()),
            trampoline_uids: Mutex::new(Vec::new()) })
    }
    pub(in crate::notification_manager_service) fn init(self: &Arc<Self>, users: &NativeContextUserManager)
        -> Result<(), CallbackFailure> {
        let users = users.user_handles(true).map_err(failure)?;
        *lock(&self.approved) = Vec::new();
        for role in ROLES {
            lock(&self.approved).push((role.to_owned(), Vec::new()));
            for user in &users {
                let holders = unique(self.roles.role_holders_as_user(role, *user).map_err(failure)?);
                let mut additions = Vec::new();
                for package in &holders { additions.push((package.clone(), self.uid(package, *user)?)); }
                lock(&self.approved).last_mut().expect("current original role").1
                    .push((*user, holders));
                self.preferences.update_default_apps(*user, None, Some(&additions))?;
            }
        }
        self.update_browser(&users)?;
        self.roles.add_holders_changed_listener_on_handler(HandlerExecutor::new(&self.main),
            Arc::clone(self) as Arc<dyn native_role_client::RoleHoldersChangedListener>, -1)
            .map_err(failure)
    }
    fn uid(&self, package: &str, user: i32) -> Result<i32, CallbackFailure> {
        match self.packages.package_uid_match_all(package, user) {
            Ok(uid) => Ok(uid),
            Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) => {
                native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM,
                    "NotificationService", &format!("role manager has bad default {package} {user}"));
                Ok(-1)
            }
            Err(error) => Err(failure(error)),
        }
    }
    fn update_browser(&self, users: &[i32]) -> Result<(), CallbackFailure> {
        if !self.main.is_current_thread() {
            return Err(native_throwable_sdk::illegal_state_message(None));
        }
        let mut new = lock(&self.trampoline_uids).iter().copied()
            .filter(|uid| !users.contains(&(uid / 100_000))).collect::<Vec<_>>();
        for user in users {
            for package in self.roles.role_holders_as_user(BROWSER, *user).map_err(failure)? {
                let uid = self.uid(&package, *user)?;
                if uid == -1 {
                    native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM,
                        "NotificationService", &format!("Bad uid (-1) for browser package {package}"));
                } else if !new.contains(&uid) { new.push(uid); }
            }
        }
        new.sort();
        *lock(&self.trampoline_uids) = new;
        Ok(())
    }
    fn changed(&self, role: &str, user: i32) -> Result<(), CallbackFailure> {
        if ROLES.contains(&role) {
            let holders = unique(self.roles.role_holders_as_user(role, user).map_err(failure)?);
            let previous = lock(&self.approved).iter().find(|(name, _)| name == role)
                .and_then(|(_, users)| users.iter().find(|(id, _)| *id == user))
                .map_or_else(Vec::new, |(_, values)| values.clone());
            let remove = previous.iter().filter(|package| !holders.contains(package)).cloned().collect::<Vec<_>>();
            let mut add = Vec::new();
            for package in &holders {
                if !previous.contains(package) { add.push((package.clone(), self.uid(package, user)?)); }
            }
            {
                let mut approved = lock(&self.approved);
                let at = approved.iter().position(|(name, _)| name == role).unwrap_or_else(|| {
                    approved.push((role.to_owned(), Vec::new())); approved.len() - 1
                });
                let values = &mut approved[at].1;
                if let Some((_, old)) = values.iter_mut().find(|(id, _)| *id == user) { *old = holders; }
                else { values.push((user, holders)); }
            }
            self.preferences.update_default_apps(user, Some(&remove), Some(&add))?;
        }
        if role == BROWSER { self.update_browser(&[user])?; }
        Ok(())
    }
}
impl crate::notification_manager_service::service::RoleExemptionLookup for RoleObserver {
    fn is_uid_exempt_from_trampoline_restrictions(&self, uid: i32) -> bool {
        lock(&self.trampoline_uids).contains(&uid)
    }
}
impl native_role_client::RoleHoldersChangedListener for RoleObserver {
    fn on_role_holders_changed(&self, role: &str, user: i32) {
        self.try_on_role_holders_changed(role, user).expect("original RoleObserver callback escaped");
    }
    fn try_on_role_holders_changed(&self, role: &str, user: i32) -> Result<(), CallbackFailure> {
        self.changed(role, user)
    }
}
