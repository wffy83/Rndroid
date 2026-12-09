// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! WMS's original DPM-broadcast/Policy enable decision and two shared UserTokenWatchers.
//! Public disable/reenable and user-switch ingress, including the original LockTaskToken
//! capability, remain with their existing WMS/ATMS owners rather than fabricated class facts.

#[cfg(native_services_image)]
use crate::native_user_manager_internal as native_user_manager_internal_client;
use native_framework::native_handler_runtime::{CallbackFailure, Handler};
use native_monitor_client::Monitor;
use crate::native_phone_window_manager::PhoneWindowManager;
use native_user_manager_internal_client::UserManagerInternal;
use crate::native_user_token_watcher::{UserTokenWatcher, UserTokenWatcherCallback};
use std::sync::{Arc, Mutex};

const USER_SYSTEM: i32 = 0;
const TAG: &str = "WindowManager";

struct Injector {
    // Retained by create for the original disable/reenable profile-parent query. Its public
    // ingress has not been migrated; absence must not be replaced with a guessed user ID.
    #[allow(dead_code)]
    user_manager: Option<UserManagerInternal>,
    policy: Arc<PhoneWindowManager>,
}

impl Injector {
    /// Original create().dpmRequiresPassword reads DevicePolicyCache.getInstance each time.
    /// Only the genuine absence of DPMI selects EmptyDevicePolicyCache's zero default.
    fn dpm_requires_password(&self, user: i32) -> Result<bool, CallbackFailure> {
        let cache = native_framework::native_local_services::device_policy_cache()
            .map_err(CallbackFailure::new)?;
        Ok(cache.map_or(false, |cache| cache.password_quality(user) != 0))
    }
}

impl UserTokenWatcherCallback for KeyguardDisableHandler {
    fn acquired(&self, user_id: i32) -> Result<(), CallbackFailure> {
        self.update_keyguard_enabled(user_id)
    }

    fn released(&self, user_id: i32) -> Result<(), CallbackFailure> {
        self.update_keyguard_enabled(user_id)
    }
}

/// WMS's one KeyguardDisableHandler, with its own original object monitor.
pub(in crate::window_manager) struct KeyguardDisableHandler {
    monitor: Monitor,
    current_user: Mutex<i32>,
    injector: Injector,
    app_token_watcher: Arc<UserTokenWatcher>,
    system_token_watcher: Arc<UserTokenWatcher>,
}

impl KeyguardDisableHandler {
    /// `create` first fetches UserManagerInternal, then allocates the two distinct watchers
    /// in constructor-body order. A missing LocalService remains null until its first use.
    pub(in crate::window_manager) fn create(policy: Arc<PhoneWindowManager>, handler: &Handler) -> Arc<Self> {
        let user_manager = UserManagerInternal::get();
        Arc::new_cyclic(|self_weak: &std::sync::Weak<Self>| {
            let monitor = Monitor::new();
            let current_user = Mutex::new(USER_SYSTEM);
            let injector = Injector {
                user_manager,
                policy,
            };
            let app_source = self_weak.clone();
            let app_token_watcher = UserTokenWatcher::new(move || app_source.upgrade()
                .map(|owner| owner as Arc<dyn UserTokenWatcherCallback>), handler.clone(), TAG.to_string());
            let system_source = self_weak.clone();
            let system_token_watcher = UserTokenWatcher::new(move || system_source.upgrade()
                .map(|owner| owner as Arc<dyn UserTokenWatcherCallback>), handler.clone(), TAG.to_string());
            Self {
                monitor,
                current_user,
                injector,
                app_token_watcher,
                system_token_watcher,
            }
        })
    }

    /// Original object monitor/user filter. The Policy query remains unconditional after DPM,
    /// and enableKeyguard runs even when the calculated value equals the previous value.
    pub(in crate::window_manager) fn update_keyguard_enabled(&self, user_id: i32) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        let current_user = *self.current_user.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if current_user != user_id && user_id != -1 {
            return Ok(());
        }
        let dpm_requires_password = self.injector.dpm_requires_password(current_user)?;
        let secure = self.injector.policy.is_keyguard_secure(current_user)?;
        let enabled = should_keyguard_be_enabled(dpm_requires_password, secure,
            || self.app_token_watcher.is_acquired(current_user),
            || self.system_token_watcher.is_acquired(current_user));
        self.injector.policy.enable_keyguard(enabled)
    }
}

fn should_keyguard_be_enabled(dpm_requires_password: bool, secure: bool,
    app_acquired: impl FnOnce() -> bool, system_acquired: impl FnOnce() -> bool) -> bool {
    !((!dpm_requires_password && !secure && app_acquired())
        || (!dpm_requires_password && system_acquired()))
}

#[cfg(test)]
mod tests {
    use super::should_keyguard_be_enabled;
    // Original KeyguardDisableHandlerTest app/system password/security cases. These exercise
    // only the decision: they do not fabricate the unported LockTaskToken or WMS ingress.
    #[test]
    fn starts_enabled_and_allowed_app_can_disable() {
        assert!(should_keyguard_be_enabled(false, false, || false, || false));
        assert!(!should_keyguard_be_enabled(false, false, || true, || panic!("app already disables")));
    }
    #[test]
    fn secure_keyguard_blocks_app_but_allows_existing_system_watcher() {
        assert!(should_keyguard_be_enabled(false, true, || panic!("secure app watcher is not queried"), || false));
        assert!(!should_keyguard_be_enabled(false, true, || panic!("secure app watcher is not queried"), || true));
    }
    #[test]
    fn dpm_password_blocks_both_watchers() {
        assert!(should_keyguard_be_enabled(true, false,
            || panic!("DPM blocks app"), || panic!("DPM blocks system")));
        assert!(should_keyguard_be_enabled(true, true,
            || panic!("DPM blocks app"), || panic!("DPM blocks system")));
    }
}
