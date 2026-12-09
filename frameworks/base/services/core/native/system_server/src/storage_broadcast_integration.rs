// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Storage's original System Context broadcast call through system ActivityThread and AMS.

use native_framework::native_activity_thread_runtime::{NativeSystemActivityThread, SendBroadcastRequest};
use native_framework::native_intent::Intent;
use crate::native_storage_process::{StorageDiskScanned, StorageInternalBroadcastSource};
use std::sync::Arc;

pub struct StorageBroadcastBridge(pub Arc<NativeSystemActivityThread>);

impl StorageInternalBroadcastSource for StorageBroadcastBridge {
    fn volume_broadcast(&self,
        volume: native_framework::native_storage_listener_client::FrameworkStorageVolumeValue)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        use native_framework::native_handler_runtime::CallbackFailure;
        use native_framework::native_storage_listener_client::volume_broadcast_action;
        let environment = volume.state.as_deref().unwrap_or("");
        native_framework::native_log_output::debug(native_framework::native_log_output::SYSTEM,
            "StorageManagerService", &format!("Volume {:?} broadcasting {environment} to {}",
                volume.id, volume.owner_user_id));
        let Some(action) = volume_broadcast_action(environment) else { return Ok(()); };
        let path = String::from_utf16(volume.path.as_utf16()).map_err(CallbackFailure::new)?;
        let uri = native_framework::native_uri::from_file(&path).map_err(|error|
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, error)))?;
        let mut intent = Intent::with_action(action);
        intent.set_data_uri(Some(uri));
        let payload = volume.broadcast_bundle_payload()?;
        intent.flags = 0x0400_0000 | 0x0100_0000;
        self.0.send_broadcast(SendBroadcastRequest {
            calling_package: "android".to_owned(), calling_feature_id: None,
            intent, owner_payload: payload, resolved_type: None,
            required_permissions: Vec::new(), excluded_permissions: Vec::new(),
            excluded_packages: Vec::new(), app_op: None, options: Default::default(),
            result_to: None, initial_result: Default::default(), ordered: false, sticky: false,
            user_id: volume.owner_user_id, broadcast_allow_list: None,
            timeout_exempt: false, share_identity: false,
        }).map(|_| ()).map_err(|error| {
            use native_framework::native_activity_thread_runtime::BroadcastSendError;
            let (status, remote) = match &error {
                BroadcastSendError::Exception(status) => (status, false),
                BroadcastSendError::RemoteFromSystemServer(status) => (status, true),
                BroadcastSendError::InvalidArgument(_) => return CallbackFailure::new(error),
            };
            let Some(original) =
                native_framework::native_binder_death::failure::uncaught_exception(status)
            else {
                // Keep the SAME Arc<Status> and opaque producer when readout is unavailable.
                return CallbackFailure::new(error);
            };
            // The mature adapter acquired the original LocalException lease; its producer
            // operations and source remain live after this temporary Status carrier retires.
            let failure = unsafe { CallbackFailure::from_uncaught(original) };
            if remote {
                native_framework::native_binder_failure_sdk::rethrow_callback_failure_from_system_server(failure)
            } else { failure }
        })
    }
    fn disk_scanned(&self, event: StorageDiskScanned) -> Result<(), String> {
        let mut intent = Intent::with_action("android.os.storage.action.DISK_SCANNED");
        intent.flags = 0x0400_0000 | 0x0100_0000;
        self.0
            .send_broadcast(SendBroadcastRequest {
                calling_package: "android".to_owned(),
                calling_feature_id: None,
                intent,
                owner_payload: event
                    .encode()
                    .map_err(|error| format!("encoding Storage disk scan: {error}"))?,
                resolved_type: None,
                required_permissions: vec!["android.permission.WRITE_MEDIA_STORAGE".to_owned()],
                excluded_permissions: Vec::new(),
                excluded_packages: Vec::new(),
                app_op: None,
                options: Default::default(),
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
}
