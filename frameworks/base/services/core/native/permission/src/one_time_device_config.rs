// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/pm/permission/Permission.java
// Copyright (C) 2006 The Android Open Source Project

//! Permission's API-34 projection of the shared Settings/ConfigInfrastructure read client.
//!
//! `OneTimePermissionUserManager` uses one DeviceConfig property and does not register a change
//! listener. This adapter owns no authority, value cache, listener, executor or thread. It only
//! translates Android's `DeviceConfig.getLong` transport behavior while the shared client owns
//! Binder discovery, death bookkeeping and reconnection.

use binder::{ExceptionCode, StatusCode};
use crate::native_permission_one_time_runtime::one_time::OneTimeDeviceConfigReader;
use native_settings_client::NativeDeviceConfigClient;

/// Live one-time-permission DeviceConfig reader backed by the process-shared Settings client.
pub struct NativePermissionOneTimeDeviceConfigReader {
    client: NativeDeviceConfigClient,
}

impl NativePermissionOneTimeDeviceConfigReader {
    /// Wraps the existing process-shared client used by other system-server consumers.
    pub fn new(client: NativeDeviceConfigClient) -> Self {
        Self { client }
    }
}

impl OneTimeDeviceConfigReader for NativePermissionOneTimeDeviceConfigReader {
    fn get_long(&self, namespace: &str, key: &str, default_value: i64) -> Result<i64, String> {
        project_get_long(
            self.client.get_long(namespace, key, default_value),
            default_value,
        )
    }
}

fn project_get_long(
    result: std::result::Result<i64, binder::Status>,
    default_value: i64,
) -> Result<i64, String> {
    match result {
        Ok(value) => Ok(value),
        // API-34 Settings.NameValueCache converts RemoteException to a null result after its
        // provider call/query paths, and DeviceConfig.getLong then returns defaultValue. A
        // DEAD_OBJECT call is not replayed: NativeDeviceConfigClient drops that connection so
        // the next independent request resolves the restarted service.
        Err(status)
            if status.exception_code() == ExceptionCode::TRANSACTION_FAILED
                && status.transaction_error() != StatusCode::PERMISSION_DENIED =>
        {
            Ok(default_value)
        }
        // SecurityException and owner-side IllegalState/IllegalArgument failures are runtime
        // exceptions in the Java path, not DeviceConfig's missing/malformed-value default.
        Err(status) => Err(status.get_description()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use binder::Status;

    #[test]
    fn remote_transport_failures_use_device_config_default() {
        assert_eq!(
            project_get_long(Err(StatusCode::DEAD_OBJECT.into()), 5_000),
            Ok(5_000)
        );
        assert_eq!(
            project_get_long(Err(StatusCode::NAME_NOT_FOUND.into()), 5_000),
            Ok(5_000)
        );
        assert_eq!(
            project_get_long(Err(StatusCode::FAILED_TRANSACTION.into()), 5_000),
            Ok(5_000)
        );
    }

    #[test]
    fn service_runtime_exceptions_are_not_swallowed() {
        let security = Status::new_exception_str(ExceptionCode::SECURITY, Some("denied"));
        assert!(project_get_long(Err(security), 5_000)
            .unwrap_err()
            .contains("denied"));

        let illegal_state =
            Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some("owner failed"));
        assert!(project_get_long(Err(illegal_state), 5_000)
            .unwrap_err()
            .contains("owner failed"));

        assert!(project_get_long(Err(StatusCode::PERMISSION_DENIED.into()), 5_000).is_err());
    }
}
