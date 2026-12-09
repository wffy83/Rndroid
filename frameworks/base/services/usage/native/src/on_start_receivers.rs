// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! UsageStatsService's original PackageMonitor and two ALL-user onStart receivers.
//!
//! The registration owner supplies one real ActivityThread/Context dispatcher for each. This
//! module preserves the callback predicates that are reached before the remaining response/
//! user-removal state is attached; admitted callbacks fail explicitly at their first missing
//! operation, never report a synthetic success.

#[cfg(target_os = "android")]
use native_framework::native_log_output;

use crate::native_usage_stats_service::UsageStatsService;
use native_framework::native_activity_thread_runtime::{BroadcastDelivery, BroadcastPendingResult,
    NativeBroadcastReceiver, ReceiverCallbackError};
use std::sync::{Arc, Weak};

const ACTION_PACKAGE_REMOVED: &str = "android.intent.action.PACKAGE_REMOVED";
const ACTION_USER_REMOVED: &str = "android.intent.action.USER_REMOVED";
const ACTION_USER_STARTED: &str = "android.intent.action.USER_STARTED";
const ACTION_UID_REMOVED: &str = "android.intent.action.UID_REMOVED";
const USER_NULL: i32 = -10_000;

pub(in crate::native_usage_stats_service) struct UsagePackageMonitorReceiver(Weak<UsageStatsService>);
impl UsagePackageMonitorReceiver {
    pub(in crate::native_usage_stats_service) fn new(owner: &Arc<UsageStatsService>) -> Self {
        Self(Arc::downgrade(owner))
    }
}
impl NativeBroadcastReceiver for UsagePackageMonitorReceiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery,
        _pending: &mut BroadcastPendingResult) -> Result<(), ReceiverCallbackError> {
        // PackageMonitor returns before onBeginPackageChanges if EXTRA_USER_HANDLE is absent.
        let user = delivery.intent.extra_user_handle.unwrap_or(USER_NULL);
        if user == USER_NULL {
            native_log_output::warning(native_log_output::SYSTEM, "PackageMonitor",
                &format!("Intent broadcast does not contain user handle: {}", delivery.intent));
            return Ok(());
        }
        if delivery.intent.action.as_deref() != Some(ACTION_PACKAGE_REMOVED)
            || delivery.intent.extra_replacing.unwrap_or(false) {
            return Ok(()); // No UsageStats override for the other PackageMonitor callbacks.
        }
        let Some(package) = delivery.intent.data.scheme_specific_part.as_deref() else {
            return Ok(()); // PackageMonitor.getPackageName returned null, so no override call.
        };
        let _owner = self.0.upgrade().ok_or_else(||
            ReceiverCallbackError::from("UsageStatsService was released before PackageMonitor callback"))?;
        Err(format!("UsageStats PackageMonitor.onPackageRemoved({package}, user {user}): \
            shouldDeleteObsoleteData/response stats not attached").into())
    }
}

pub(in crate::native_usage_stats_service) struct UserActionsReceiver(Weak<UsageStatsService>);
impl UserActionsReceiver {
    pub(in crate::native_usage_stats_service) fn new(owner: &Arc<UsageStatsService>) -> Self {
        Self(Arc::downgrade(owner))
    }
}
impl NativeBroadcastReceiver for UserActionsReceiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery,
        _pending: &mut BroadcastPendingResult) -> Result<(), ReceiverCallbackError> {
        let user = delivery.intent.extra_user_handle.unwrap_or(-1);
        if user < 0 { return Ok(()); }
        let action = delivery.intent.action.as_deref();
        if action != Some(ACTION_USER_STARTED) && action != Some(ACTION_USER_REMOVED) {
            return Ok(());
        }
        let owner = self.0.upgrade().ok_or_else(||
            ReceiverCallbackError::from("UsageStatsService was released before user callback"))?;
        match action {
            Some(ACTION_USER_STARTED) => owner.app_standby()
                .map_err(|error| ReceiverCallbackError::from(error.to_string()))?
                .post_check_idle_states(user).map_err(ReceiverCallbackError::from),
            Some(ACTION_USER_REMOVED) => {
                owner.post_user_removed(user)
                    .map_err(|error| ReceiverCallbackError::from(error.to_string()))?;
                owner.on_response_user_removed(user)
                    .map_err(|error| ReceiverCallbackError::from(error.to_string()))
            }
            _ => Ok(()),
        }
    }
}

pub(in crate::native_usage_stats_service) struct UidRemovedReceiver(Weak<UsageStatsService>);
impl UidRemovedReceiver {
    pub(in crate::native_usage_stats_service) fn new(owner: &Arc<UsageStatsService>) -> Self {
        Self(Arc::downgrade(owner))
    }
}
impl NativeBroadcastReceiver for UidRemovedReceiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery,
        _pending: &mut BroadcastPendingResult) -> Result<(), ReceiverCallbackError> {
        if delivery.intent.action.as_deref() != Some(ACTION_UID_REMOVED) { return Ok(()); }
        let uid = delivery.intent.extra_uid.unwrap_or(-1);
        if uid == -1 { return Ok(()); }
        let owner = self.0.upgrade().ok_or_else(||
            ReceiverCallbackError::from("UsageStatsService was released before UID callback"))?;
        owner.on_uid_removed(uid)
            .map_err(|error| ReceiverCallbackError::from(error.to_string()))
    }
}
