// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DevicePolicy's narrow adapter to D03's existing BroadcastQueue authority.

#[cfg(target_os = "android")]
use native_framework::native_intent;

use crate::native_device_policy_service::profile_broadcast::DevicePolicyProfileBroadcastQueue;
use crate::native_activity_manager_runtime::background_start::BackgroundStartPrivileges;
use crate::native_activity_manager_runtime::broadcast::{
    BroadcastOptions, BroadcastPayload, BroadcastQueueAuthority, BroadcastRequest, BroadcastResult,
    FLAG_RECEIVER_INCLUDE_BACKGROUND,
};
use crate::native_device_policy_state::{
    DevicePolicyError, DevicePolicyOwnerChangedBroadcastConsumer, DevicePolicyOwnerChangedKind,
};
use native_intent::Intent;
use std::sync::Arc;

const ACTION_DEVICE_OWNER_CHANGED: &str = "android.app.action.DEVICE_OWNER_CHANGED";
const ACTION_PROFILE_OWNER_CHANGED: &str = "android.app.action.PROFILE_OWNER_CHANGED";

/// Host-owned readiness for the complete Package/User/Permission/component/app-process delivery
/// path behind the already-created D03 queue.
pub trait DevicePolicyProfileBroadcastDeliveryReadiness: Send + Sync + 'static {
    fn ensure_device_policy_profile_broadcast_delivery_ready(&self) -> Result<(), String>;
}

/// Host-owned readiness for normal registered/manifest owner-changed broadcast delivery.
pub trait DevicePolicyOwnerChangedBroadcastDeliveryReadiness: Send + Sync + 'static {
    fn ensure_device_policy_owner_changed_broadcast_delivery_ready(&self) -> Result<(), String>;
}

/// LocalService-style adapter to the sole AMS BroadcastQueue.
pub struct ActivityManagerDevicePolicyProfileBroadcastQueue {
    broadcasts: Arc<BroadcastQueueAuthority>,
    readiness: Arc<dyn DevicePolicyProfileBroadcastDeliveryReadiness>,
}

impl ActivityManagerDevicePolicyProfileBroadcastQueue {
    /// Wires the one D03 queue during DPMS construction.  API-34 publishes the
    /// `DevicePolicyManagerInternal` local service before later boot phases make every receiver
    /// delivery dependency ready, so construction itself must not manufacture a readiness gate.
    /// The actual enqueue checks the same live D03 readiness at each send.
    pub fn new(
        broadcasts: Arc<BroadcastQueueAuthority>,
        readiness: Arc<dyn DevicePolicyProfileBroadcastDeliveryReadiness>,
    ) -> Self {
        Self {
            broadcasts,
            readiness,
        }
    }
}

impl DevicePolicyProfileBroadcastQueue for ActivityManagerDevicePolicyProfileBroadcastQueue {
    fn ensure_device_policy_profile_broadcast_delivery_ready(&self) -> Result<(), String> {
        self.readiness
            .ensure_device_policy_profile_broadcast_delivery_ready()
    }

    fn enqueue_device_policy_manifest_broadcast(
        &self,
        intent: Intent,
        owner_payload: Vec<u8>,
        user_id: i32,
    ) -> Result<(), String> {
        self.ensure_device_policy_profile_broadcast_delivery_ready()?;
        if intent.component.is_none() {
            return Err("DevicePolicy manifest broadcast is not explicit".to_owned());
        }
        if intent.flags & FLAG_RECEIVER_INCLUDE_BACKGROUND == 0 {
            return Err(
                "DevicePolicy manifest broadcast lacks FLAG_RECEIVER_INCLUDE_BACKGROUND".to_owned(),
            );
        }
        let resolved_type = intent.mime_type.clone();
        self.broadcasts
            .send_broadcast_from_system_server(BroadcastRequest {
                intent,
                payload: BroadcastPayload(owner_payload),
                payload_filter: None,
                resolved_type,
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
            .map_err(|error| format!("DevicePolicy manifest broadcast enqueue failed: {error}"))
    }
}

/// Concrete DPMS handoff to the same AMS BroadcastQueue used by every system-server broadcast.
pub struct ActivityManagerDevicePolicyOwnerChangedBroadcastQueue {
    broadcasts: Arc<BroadcastQueueAuthority>,
    readiness: Arc<dyn DevicePolicyOwnerChangedBroadcastDeliveryReadiness>,
}

impl ActivityManagerDevicePolicyOwnerChangedBroadcastQueue {
    pub fn new(
        broadcasts: Arc<BroadcastQueueAuthority>,
        readiness: Arc<dyn DevicePolicyOwnerChangedBroadcastDeliveryReadiness>,
    ) -> Self {
        Self {
            broadcasts,
            readiness,
        }
    }
}

impl DevicePolicyOwnerChangedBroadcastConsumer
    for ActivityManagerDevicePolicyOwnerChangedBroadcastQueue
{
    fn dispatch_owner_changed(
        &self,
        kind: DevicePolicyOwnerChangedKind,
        user_id: i32,
    ) -> Result<(), DevicePolicyError> {
        if user_id < 0 {
            return Err(DevicePolicyError::IllegalArgument(format!(
                "owner-changed broadcast requires a concrete user; user={user_id}"
            )));
        }
        self.readiness
            .ensure_device_policy_owner_changed_broadcast_delivery_ready()
            .map_err(DevicePolicyError::Environment)?;
        let action = match kind {
            DevicePolicyOwnerChangedKind::DeviceOwner => ACTION_DEVICE_OWNER_CHANGED,
            DevicePolicyOwnerChangedKind::ProfileOwner => ACTION_PROFILE_OWNER_CHANGED,
        };
        let mut intent = Intent::with_action(action);
        intent.add_flags(FLAG_RECEIVER_INCLUDE_BACKGROUND);
        self.broadcasts
            .send_broadcast_from_system_server(BroadcastRequest {
                intent,
                payload: BroadcastPayload(Vec::new()),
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
            .map_err(|error| {
                DevicePolicyError::Environment(format!(
                    "DevicePolicy owner-changed broadcast enqueue failed: {error}"
                ))
            })
    }
}
