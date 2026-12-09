// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original NotificationDelegate's selected same-services notification callback contract.
//! This contains no NMS/status-bar state and creates no separate shared artifact.
#[cfg(target_os = "android")]
use native_framework::native_handler_runtime::CallbackFailure;
#[cfg(not(target_os = "android"))]
use native_handler_runtime::CallbackFailure;

/// Original com.android.server.notification.NotificationDelegate interface.
/// Only the currently connected onSetDisabled reader is represented here; other
/// original notification callbacks are not acknowledged by placeholder methods.
pub trait NotificationDelegate: Send + Sync + 'static {
    /// Original status-bar disable update on this same NotificationManagerService.
    fn on_set_disabled(&self, flags: i32) -> Result<(), CallbackFailure>;
}
