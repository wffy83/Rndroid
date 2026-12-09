// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DropBox's original Context.sendBroadcastAsUser call. No receiver, permission or queue authority.
use native_framework::native_activity_thread_runtime::{NativeSystemActivityThread, SendBroadcastRequest};
use native_framework::native_dropbox_broadcast_payload::{EntryAdded, ACTION_ENTRY_ADDED};
use native_framework::native_intent::Intent;

use super::DropBoxBroadcast;

pub(super) fn send_entry_added_to_all_users_with_read_logs(
    activity_thread: &NativeSystemActivityThread,
    broadcast: DropBoxBroadcast,
) -> Result<(), String> {
    let mut intent = Intent::with_action(ACTION_ENTRY_ADDED);
    if broadcast.registered_only {
        intent.flags |= 0x4000_0000;
    }
    activity_thread
        .send_broadcast(SendBroadcastRequest {
            calling_package: "android".to_owned(),
            calling_feature_id: None,
            intent,
            owner_payload: EntryAdded::new(
                &broadcast.tag,
                broadcast.timestamp_millis,
                broadcast.dropped_count,
            )
            .encode()?,
            resolved_type: None,
            required_permissions: vec!["android.permission.READ_LOGS".to_owned()],
            excluded_permissions: Vec::new(),
            excluded_packages: Vec::new(),
            app_op: None,
            options: broadcast.options.map(Into::into).unwrap_or_default(),
            result_to: None,
            initial_result: Default::default(),
            ordered: false,
            sticky: false,
            user_id: -1,
            broadcast_allow_list: None,
            timeout_exempt: false,
            share_identity: false,
        })
        .map(|_| ())
        .map_err(|error| error.to_string())
}
