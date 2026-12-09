// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Restrictions' narrow process-local consumer of ActivityManager broadcast delivery.

use native_activity_manager_runtime::background_start::BackgroundStartPrivileges;
use native_activity_manager_runtime::broadcast::{
    BroadcastOptions, BroadcastPayload, BroadcastQueueAuthority, BroadcastRequest, BroadcastResult,
    FLAG_RECEIVER_REGISTERED_ONLY,
};
use native_intent::Intent;
use native_restrictions_broadcast_payload::encode_restrictions_broadcast;
use native_restrictions_state::{
    RestrictionsBroadcast, RestrictionsBroadcastSource, ACTION_APPLICATION_RESTRICTIONS_CHANGED,
    ACTION_PERMISSION_RESPONSE_RECEIVED, ACTION_REQUEST_PERMISSION,
};
use std::sync::Arc;

/// LocalService-style adapter injected by the final system-server host.
///
/// `BroadcastQueueAuthority` is constructed only from the real Package, User, Permission/AppOps,
/// component, process, and application-thread owners.  Its own `mProcessesReady` equivalent
/// controls delayed process delivery, so Restrictions must not add a second global readiness
/// gate or wait for third-party code before the API-34 service is published.  No local fallback
/// queue or synchronous callback is permitted.
pub struct ActivityManagerRestrictionsBroadcastSource {
    broadcasts: Arc<BroadcastQueueAuthority>,
}

impl ActivityManagerRestrictionsBroadcastSource {
    /// Connects Restrictions to the already-constructed ActivityManager broadcast authority.
    ///
    /// The final host attaches this source before DevicePolicy recovery and Restrictions Binder
    /// publication, matching AOSP's earlier ActivityManager construction. Its queue may still be
    /// before `mProcessesReady`; that existing queue, rather than Restrictions, preserves the
    /// later delivery semantics.
    pub fn new(broadcasts: Arc<BroadcastQueueAuthority>) -> Self {
        Self { broadcasts }
    }
}

impl RestrictionsBroadcastSource for ActivityManagerRestrictionsBroadcastSource {
    fn enqueue_restrictions_broadcast(
        &self,
        broadcast: RestrictionsBroadcast,
    ) -> Result<(), String> {
        let payload = encode_restrictions_broadcast(&broadcast)?;
        let (intent, user_id) = match broadcast {
            RestrictionsBroadcast::PermissionRequest {
                provider, user_id, ..
            } => {
                // Keep the explicit provider receiver on AMS's normal exported/receiver-
                // permission path.  In particular, a BIND_DEVICE_ADMIN-protected provider sees
                // the system-server sender; Restrictions must not replace that gate with a
                // local permission check.
                let intent = Intent {
                    action: Some(ACTION_REQUEST_PERMISSION.to_owned()),
                    component: Some(provider),
                    ..Intent::default()
                };
                (intent, user_id)
            }
            RestrictionsBroadcast::PermissionResponse {
                target_package,
                user_id,
                ..
            } => {
                let intent = Intent {
                    action: Some(ACTION_PERMISSION_RESPONSE_RECEIVED.to_owned()),
                    package_name: Some(target_package),
                    ..Intent::default()
                };
                (intent, user_id)
            }
            RestrictionsBroadcast::ApplicationRestrictionsChanged {
                target_package,
                user_id,
            } => {
                // UserManagerService sends this only to dynamically registered receivers after
                // the restriction file/policy mutation has committed.  It intentionally carries
                // no extras and shares the same AMS queue rather than creating an owner thread.
                let intent = Intent {
                    action: Some(ACTION_APPLICATION_RESTRICTIONS_CHANGED.to_owned()),
                    package_name: Some(target_package),
                    flags: FLAG_RECEIVER_REGISTERED_ONLY,
                    ..Intent::default()
                };
                (intent, user_id)
            }
        };
        let user_id = i32::try_from(user_id)
            .map_err(|_| format!("Restrictions broadcast user {user_id} exceeds Android range"))?;
        self.broadcasts
            .send_broadcast_from_system_server(BroadcastRequest {
                intent,
                payload: BroadcastPayload(payload),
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
            .map(|_| ())
            .map_err(|error| format!("Restrictions broadcast enqueue failed: {error}"))
    }
}
