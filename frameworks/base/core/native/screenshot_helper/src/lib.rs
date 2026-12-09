// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Framework ScreenshotHelper's constructor-side receiver and original initial state.
//! Screenshot service binding remains a distinct, not-yet-callable consumer path.

use crate::native_activity_thread_runtime::{
    BroadcastDelivery, BroadcastPendingResult, ContextReceiverError, NativeBroadcastReceiver,
    NativeBroadcastReceiverObject, NativeRegisteredReceiver, NativeSystemActivityThread,
    ReceiverCallbackError, ReceiverRegistrationSpec,
};
use native_appops_framework_client::receiver_id_for_object;
use crate::native_context_impl::NativeApplicationContext;
use crate::native_intent::IntentFilter;

const ACTION_USER_SWITCHED: &str = "android.intent.action.USER_SWITCHED";
const RECEIVER_EXPORTED: u32 = 0x2;

struct UserSwitchedReceiver;
impl NativeBroadcastReceiver for UserSwitchedReceiver {
    fn on_receive(
        &mut self,
        delivery: &BroadcastDelivery,
        _pending_result: &mut BroadcastPendingResult,
    ) -> Result<(), ReceiverCallbackError> {
        if delivery.intent.action.as_deref() == Some(ACTION_USER_SWITCHED) {
            // Constructor-created ScreenshotHelper has null mScreenshotConnection.
            // `resetConnection()` therefore performs no unbind or state mutation.
            // A later screenshot consumer must extend this same receiver identity
            // with the actual binding state before exposing takeScreenshot.
        }
        Ok(())
    }
}

/// Retains the same ContextImpl dispatcher/Binder registration for its lifetime.
#[allow(dead_code)] // Actual screenshot binding consumer is not exposed by this constructor batch.
pub struct ScreenshotHelper {
    context: NativeApplicationContext,
    receiver_object: NativeBroadcastReceiverObject,
    registered_receiver: NativeRegisteredReceiver,
}

impl ScreenshotHelper {
    /// `new ScreenshotHelper(mContext)`: Context.registerReceiver uses this
    /// Context's LoadedApk dispatcher, its ActivityThread main Handler, and
    /// `RECEIVER_EXPORTED`, not the WMS DisplayThread Handler.
    pub fn new(
        context: NativeApplicationContext,
        activity_thread: &NativeSystemActivityThread,
    ) -> Result<Self, ContextReceiverError> {
        let receiver_object = NativeBroadcastReceiverObject::new(Box::new(UserSwitchedReceiver));
        let registered_receiver =
            activity_thread.broadcast_receiver_in_context(&context, &receiver_object, None)?;
        let mut filter = IntentFilter::default();
        filter.add_action(ACTION_USER_SWITCHED);
        let receiver_id = receiver_id_for_object(
            "com.android.internal.util.ScreenshotHelper$1",
            receiver_object.identity_hash_code(),
        );
        let _sticky = registered_receiver.register_filter(ReceiverRegistrationSpec {
            filter,
            package_name: context.package_name(),
            feature_id: None,
            receiver_id: Some(receiver_id),
            required_permission: None,
            user_id: context.user_id() as i32,
            flags: RECEIVER_EXPORTED,
        })?;
        Ok(Self {
            context,
            receiver_object,
            registered_receiver,
        })
    }
}
