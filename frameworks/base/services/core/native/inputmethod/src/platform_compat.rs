// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ImePlatformCompatUtils's per-instance direct platform_compat connection.
#[cfg(target_os = "android")]
use native_framework::{native_binder_death, native_compat_changes, native_handler_runtime};
use native_handler_runtime::CallbackFailure;

pub(super) struct ImePlatformCompatUtils {
    // Original retained member/initial state; its subsequent consumer remains unpaired.
    #[allow(dead_code)]
    platform: Option<native_compat_changes::PlatformCompatConnection>,
}
impl ImePlatformCompatUtils {
    pub(super) fn new() -> Result<Self, CallbackFailure> {
        Ok(Self { platform: native_compat_changes::PlatformCompatConnection::from_service_manager()
            .map_err(native_binder_failure_sdk::status_to_callback_failure)? })
    }

    // Original non-startup consumer is not selected by this registration/selection prefix.
    #[allow(dead_code)]
    pub(super) fn is_change_enabled_by_uid(&self, change: i64, uid: i32)
        -> Result<bool, CallbackFailure> {
        let platform = self.platform.as_ref()
            .ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
        match platform.is_change_enabled_by_uid(change, uid) {
            Ok(value) => Ok(value),
            Err(error) if native_binder_death::is_remote_aidl_exception_status(&error) => Ok(false),
            Err(error) => Err(native_binder_failure_sdk::status_to_callback_failure(error)),
        }
    }
}
