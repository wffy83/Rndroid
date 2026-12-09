// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The one DPMS-owned DevicePolicyCacheImpl, also returned by its LocalService.
#[cfg(target_os = "android")]
use native_framework::native_device_policy_cache;
use super::{DevicePolicyFinanceFlags, UserId, USER_NULL, USER_ALL};
use std::collections::{BTreeMap, HashSet};
use std::sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex, MutexGuard};

struct CacheState {
    legacy_screen_capture_disallowed_user: UserId,
    screen_capture_disallowed_users: HashSet<UserId>,
    password_quality: BTreeMap<UserId, i32>,
    permission_policy: BTreeMap<UserId, i32>,
}

pub struct DevicePolicyCache {
    // Original CacheImpl.mLock protects all of these collections/slots together.
    state: Mutex<CacheState>,
    can_grant_sensors_permissions: AtomicBool,
    finance_flags: Arc<dyn DevicePolicyFinanceFlags>,
}

impl native_device_policy_cache::DevicePolicyCacheReader for DevicePolicyCache {
    fn original_instance(&self) -> &dyn std::any::Any { self }
    fn is_screen_capture_allowed(&self, user: i32)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        self.is_screen_capture_allowed(user)
    }
    fn password_quality(&self, user: i32) -> i32 { self.password_quality(user) }
    fn permission_policy(&self, user: i32) -> i32 { self.permission_policy(user) }
    fn can_admin_grant_sensors_permissions(&self) -> bool {
        self.can_admin_grant_sensors_permissions()
    }
}

impl DevicePolicyCache {
    pub(crate) fn new(finance_flags: Arc<dyn DevicePolicyFinanceFlags>) -> Self {
        Self { state: Mutex::new(CacheState {
            legacy_screen_capture_disallowed_user: USER_NULL,
            screen_capture_disallowed_users: HashSet::new(),
            password_quality: BTreeMap::new(), permission_policy: BTreeMap::new(),
        }), can_grant_sensors_permissions: AtomicBool::new(false), finance_flags }
    }
    fn state(&self) -> MutexGuard<'_, CacheState> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
    pub fn screen_capture_disallowed_user(&self) -> UserId {
        self.state().legacy_screen_capture_disallowed_user
    }
    pub fn is_screen_capture_allowed(&self, user: UserId)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        // Original flag evaluation precedes mLock; no startup snapshot and no
        // external DeviceConfig call across the cache's independent fields guard.
        let policy_engine = self.finance_flags.screen_capture_policy_engine_enabled()?;
        let state = self.state();
        Ok(if policy_engine {
            !state.screen_capture_disallowed_users.contains(&user)
                && !state.screen_capture_disallowed_users.contains(&USER_ALL)
        } else {
            state.legacy_screen_capture_disallowed_user != USER_ALL
                && state.legacy_screen_capture_disallowed_user != user
        })
    }
    /// Original two-argument CacheImpl writer, used by the policy engine enforcer.
    pub fn set_screen_capture_disallowed_user_in_policy_engine(&self,
        user: UserId, disallowed: bool) {
        let mut state = self.state();
        if disallowed { state.screen_capture_disallowed_users.insert(user); }
        else { state.screen_capture_disallowed_users.remove(&user); }
    }
    pub(crate) fn set_screen_capture_disallowed_user(&self, user: UserId) {
        self.state().legacy_screen_capture_disallowed_user = user;
    }
    pub fn password_quality(&self, user: UserId) -> i32 {
        self.state().password_quality.get(&user).copied().unwrap_or(0)
    }
    pub(crate) fn set_password_quality(&self, user: UserId, quality: i32) {
        self.state().password_quality.insert(user, quality);
    }
    pub fn permission_policy(&self, user: UserId) -> i32 {
        self.state().permission_policy.get(&user).copied().unwrap_or(0)
    }
    pub(crate) fn set_permission_policy(&self, user: UserId, policy: i32) {
        self.state().permission_policy.insert(user, policy);
    }
    pub fn can_admin_grant_sensors_permissions(&self) -> bool {
        self.can_grant_sensors_permissions.load(Ordering::SeqCst)
    }
    pub(crate) fn set_admin_can_grant_sensors_permissions(&self, can_grant: bool) {
        self.can_grant_sensors_permissions.store(can_grant, Ordering::SeqCst);
    }
    pub(crate) fn on_user_removed(&self, user: UserId) {
        let mut state = self.state();
        state.password_quality.remove(&user);
        state.permission_policy.remove(&user);
    }
}
