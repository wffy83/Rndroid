// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AMS-owned effects consumed by Android 14 CrossProfileApps.
//!
//! CrossProfileApps owns package/profile policy and receiver selection. AMS retains the one
//! ProcessList kill path and the one BroadcastQueue delivery path. This projection joins only
//! those two effects and carries an explicit `activity` publication gate; it creates no queue,
//! thread, process state, or broadcast state of its own.

use crate::native_activity_manager_runtime::background_start::BackgroundStartPrivileges;
use crate::native_activity_manager_runtime::broadcast::{
    BroadcastOptions, BroadcastPayload, BroadcastQueueAuthority, BroadcastRequest, BroadcastResult,
    BroadcastSendDisposition, FLAG_RECEIVER_FOREGROUND, FLAG_RECEIVER_INCLUDE_BACKGROUND,
    FLAG_RECEIVER_REGISTERED_ONLY,
};
use crate::native_activity_manager_runtime::process::ProcessListAuthority;
use native_framework::native_binder_process::BinderCallingIdentity;
use native_framework::native_intent::{ComponentName, Intent};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

const PER_USER_RANGE: u32 = 100_000;
const ACTION_CAN_INTERACT_ACROSS_PROFILES_CHANGED: &str =
    "android.content.pm.action.CAN_INTERACT_ACROSS_PROFILES_CHANGED";
const KILL_APP_REASON_PERMISSIONS_REVOKED: &str = "permissions revoked";

/// Live AMS half of CrossProfileApps' process-kill and changed-broadcast effects.
///
/// Integration adapts this type to CrossProfileApps' consumer-owned trait. The projection is
/// usable only after the host has successfully registered the one `activity` Binder and called
/// [`Self::mark_activity_binder_published`].
#[derive(Clone)]
pub struct ActivityManagerCrossProfileAppsProjection {
    processes: ProcessListAuthority,
    broadcasts: BroadcastQueueAuthority,
    activity_binder_published: Arc<AtomicBool>,
}

impl ActivityManagerCrossProfileAppsProjection {
    pub(crate) fn new(
        processes: ProcessListAuthority,
        broadcasts: BroadcastQueueAuthority,
    ) -> Self {
        Self {
            processes,
            broadcasts,
            activity_binder_published: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Records successful ServiceManager registration of the one `activity` Binder.
    pub fn mark_activity_binder_published(&self) -> Result<(), String> {
        self.activity_binder_published
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map(|_| ())
            .map_err(|_| {
                "ActivityManager activity Binder publication was marked more than once".to_owned()
            })
    }

    /// Fails closed until AMS is observable through its real Binder publication.
    pub fn ensure_cross_profile_apps_activity_manager_ready(&self) -> Result<(), String> {
        if self.activity_binder_published.load(Ordering::Acquire) {
            Ok(())
        } else {
            Err(
                "ActivityManager CrossProfileApps effects are unavailable before activity Binder publication"
                    .to_owned(),
            )
        }
    }

    /// Implements CrossProfileApps' `PermissionManagerService.killUid` effect.
    ///
    /// The full package UID is split exactly as `UserHandle.getAppId/getUserId`, the reason is
    /// API-34's `KILL_APP_REASON_PERMISSIONS_REVOKED`, and identity is cleared only around the
    /// process-local equivalent of `IActivityManager.killUidForPermissionChange`.
    pub fn kill_uid_for_permission_change(&self, uid: u32) -> Result<(), String> {
        self.ensure_cross_profile_apps_activity_manager_ready()?;
        let app_id = uid % PER_USER_RANGE;
        let user_id = i32::try_from(uid / PER_USER_RANGE)
            .map_err(|_| format!("CrossProfileApps UID {uid} has an invalid Android user ID"))?;
        let _identity = BinderCallingIdentity::clear();
        self.processes
            .kill_uid_for_permission_change(app_id, user_id, KILL_APP_REASON_PERMISSIONS_REVOKED)
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    /// Enqueues one explicit `CAN_INTERACT_ACROSS_PROFILES_CHANGED` broadcast.
    ///
    /// CrossProfileApps has already selected the exact receiver. AMS preserves both the package
    /// constraint and component on the Intent, uses its system_server sender identity, and enters
    /// the existing unordered/non-sticky BroadcastQueue on AMS's main Handler.
    pub fn send_can_interact_across_profiles_changed(
        &self,
        package_name: &str,
        component: ComponentName,
        user_id: u32,
        registered_only: bool,
        include_background: bool,
        foreground: bool,
    ) -> Result<BroadcastSendDisposition, String> {
        self.ensure_cross_profile_apps_activity_manager_ready()?;
        if package_name.is_empty() {
            return Err("CrossProfileApps changed broadcast package is empty".to_owned());
        }
        if component.package_name() != package_name {
            return Err(format!(
                "CrossProfileApps changed broadcast component {component} is outside package {package_name}"
            ));
        }
        let user_id = i32::try_from(user_id).map_err(|_| {
            format!("CrossProfileApps changed broadcast user {user_id} exceeds Android range")
        })?;
        let mut flags = 0;
        if registered_only {
            flags |= FLAG_RECEIVER_REGISTERED_ONLY;
        }
        if include_background {
            flags |= FLAG_RECEIVER_INCLUDE_BACKGROUND;
        }
        if foreground {
            flags |= FLAG_RECEIVER_FOREGROUND;
        }
        self.broadcasts
            .send_broadcast_from_system_server(BroadcastRequest {
                intent: Intent {
                    action: Some(ACTION_CAN_INTERACT_ACROSS_PROFILES_CHANGED.to_owned()),
                    component: Some(component),
                    package_name: Some(package_name.to_owned()),
                    flags,
                    ..Intent::default()
                },
                payload: BroadcastPayload::default(),
                payload_filter: None,
                resolved_type: None,
                required_permissions: Vec::new(),
                excluded_permissions: Vec::new(),
                excluded_packages: Vec::new(),
                app_op: None,
                options: BroadcastOptions::default(),
                result_to: None,
                initial_result: BroadcastResult::default(),
                ordered: false,
                sticky: false,
                user_id,
                timeout_exempt: false,
                share_identity: false,
                background_start_privileges: BackgroundStartPrivileges::None,
            })
            .map_err(|error| error.to_string())
    }
}
