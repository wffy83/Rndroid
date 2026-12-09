// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! User's two API-34 Context registrations through the existing system ActivityThread/AMS.

use native_framework::native_activity_thread_runtime::{
    BroadcastDelivery, BroadcastPendingResult, NativeBroadcastReceiver, NativeRegisteredReceiver,
    NativeSystemActivityThread, ReceiverRegistrationSpec,
};
use native_framework::native_handler_runtime::Handler;
use native_framework::native_intent::IntentFilter;
use crate::native_user_service::{
    UserSystemReadyReceiverCallbacks, UserSystemReadyReceiverRegistration,
    UserSystemReadyReceiverSource, ACTION_DISABLE_QUIET_MODE_AFTER_UNLOCK,
    ACTION_USER_CONFIGURATION_CHANGED,
};
use std::sync::Arc;

pub struct UserSystemReadyReceiverBridge {
    activity_thread: Arc<NativeSystemActivityThread>,
}

impl UserSystemReadyReceiverBridge {
    pub fn new(activity_thread: Arc<NativeSystemActivityThread>) -> Self {
        Self { activity_thread }
    }

    fn register_one(
        &self,
        action: &'static str,
        callbacks: Arc<dyn UserSystemReadyReceiverCallbacks>,
        handler: &Handler,
    ) -> Result<NativeRegisteredReceiver, String> {
        let mut filter = IntentFilter::default();
        filter.add_action(action);
        let (receiver, _sticky) = self.activity_thread.register_receiver_on_handler(
            Box::new(UserReceiver { action, callbacks }),
            ReceiverRegistrationSpec {
                filter,
                package_name: "android".to_owned(),
                feature_id: None,
                receiver_id: None,
                required_permission: None,
                user_id: 0,
                flags: 0,
            },
            handler,
        ).map_err(|error| error.to_string())?;
        // UMS ignores registerReceiver's returned Intent. Any actual initial sticky delivery
        // remains owned by AMS/ReceiverDispatcher; do not synthesize a second callback here.
        Ok(receiver)
    }
}

struct UserReceiver {
    action: &'static str,
    callbacks: Arc<dyn UserSystemReadyReceiverCallbacks>,
}

impl NativeBroadcastReceiver for UserReceiver {
    fn on_receive(
        &mut self,
        delivery: &BroadcastDelivery,
        _pending_result: &mut BroadcastPendingResult,
    ) -> std::result::Result<(), native_framework::native_activity_thread_runtime::ReceiverCallbackError> {
        if delivery.intent.action.as_deref() != Some(self.action) {
            return Ok(());
        }
        if self.action == ACTION_DISABLE_QUIET_MODE_AFTER_UNLOCK {
            self.callbacks
                .disable_quiet_mode_after_unlock(&delivery.owner_payload).map_err(Into::into)
        } else {
            self.callbacks.configuration_changed().map_err(Into::into)
        }
    }
}

struct UserReceiverRegistrations {
    quiet_mode: NativeRegisteredReceiver,
    configuration: NativeRegisteredReceiver,
}

impl Drop for UserReceiverRegistrations {
    fn drop(&mut self) {
        for receiver in [&self.configuration, &self.quiet_mode] {
            if let Err(error) = receiver.unregister() {
                log::error!("User systemReady receiver release failed: {error}");
            }
        }
    }
}

impl UserSystemReadyReceiverSource for UserSystemReadyReceiverBridge {
    fn register(
        &self,
        callbacks: Arc<dyn UserSystemReadyReceiverCallbacks>,
        main_handler: &Handler,
    ) -> Result<Box<dyn UserSystemReadyReceiverRegistration>, String> {
        let quiet_mode = self.register_one(
            ACTION_DISABLE_QUIET_MODE_AFTER_UNLOCK,
            callbacks.clone(),
            main_handler,
        )?;
        let configuration =
            match self.register_one(ACTION_USER_CONFIGURATION_CHANGED, callbacks, main_handler) {
                Ok(receiver) => receiver,
                Err(error) => {
                    quiet_mode.unregister().map_err(|release| {
                        format!("{error}; User quiet-mode receiver rollback failed: {release}")
                    })?;
                    return Err(error);
                }
            };
        Ok(Box::new(UserReceiverRegistrations {
            quiet_mode,
            configuration,
        }))
    }
}
