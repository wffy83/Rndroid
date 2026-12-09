// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! UserManagerService's LockPatternUtils.createNewUser/removeUser calls. No credential state
//! or cached LocalService lives here; the Framework performs the original lookup each time.
pub struct NativeUserLockSettingsBridge;
impl super::service::UserLockSettingsEffects for NativeUserLockSettingsBridge {
    fn create_new_user(&self, user: i32, serial: i32) -> Result<(), String> {
        native_framework::native_lock_pattern_utils::create_new_user(user, serial).map_err(|error| error.to_string())
    }
    fn remove_user(&self, user: i32) -> Result<(), String> {
        native_framework::native_lock_pattern_utils::remove_user(user).map_err(|error| error.to_string())
    }
}
