// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original NotificationManagerService BinderService's reached transactions.
//!
//! This is a transport view of the one NMS allocation, not a second notification authority.
//! Generated AIDL reads all parcel arguments before invoking these methods. NMS owns the
//! permission, user, identity-clear, worker and state transitions at their original positions.


use binder::{Interface, SpIBinder, ThreadState};
use native_notification_manager_aidl::aidl::android::app::nativenotification::{
    INativeNotificationManager::INativeNotificationManager,
    NativeCondition::NativeCondition,
    NativeNotificationChannel::NativeNotificationChannel,
};
use native_framework::{native_notification::{Notification, NotificationLease},
    native_notification_manager_client::ActiveNotification};
use native_framework::{native_handler_runtime::CallbackFailure, native_intent::Utf16ComponentName,
    native_notification_manager_client::{NotificationInterface, NotificationService}};
use native_notification_value_aidl::aidl::android::app::nativenotification::NativeNotificationValue::NativeNotificationValue;
use native_notification_value_aidl::aidl::android::app::nativenotification::NativeAdjustmentValue::NativeAdjustmentValue;
use std::sync::Arc;

/// The reached BinderService entry bodies on the same NMS instance.
/// The original Parcelable constructors/validators are evaluated before each body's security
/// work; the root consumer performs remaining owner-specific value reconstruction first.
pub(in crate::notification_manager_service) trait NotificationBinderActions: Send + Sync {
    /// Original requestBindListener, before its original Binder identity guard.
    fn request_bind_listener(&self, component: Option<&Utf16ComponentName>)
        -> Result<(), CallbackFailure>;

    /// Original authorized getZenModeConfig body on the same NMS.
    fn zen_mode_config(&self) -> Result<
        native_framework::native_notification_manager_client::ZenModeConfig, CallbackFailure>;
    fn register_listener(&self, listener: Option<SpIBinder>, component: Option<Utf16ComponentName>,
        user: i32) -> Result<(), CallbackFailure>;
    fn unregister_listener(&self, listener: Option<&SpIBinder>, user: i32)
        -> Result<(), CallbackFailure>;
    fn active_notifications(&self, listener: Option<&SpIBinder>, keys: Option<&[Option<Vec<u16>>]>,
        trim: i32) -> Result<Vec<Arc<ActiveNotification>>, CallbackFailure>;
    /// Original enqueue body reads calling UID then PID after the incoming Notification's
    /// first-unmarshal value has been reconstructed by this Binder adapter.
    #[allow(clippy::too_many_arguments)]
    fn enqueue_notification_with_tag(
        &self,
        package: &str,
        op_package: &str,
        tag: Option<&str>,
        id: i32,
        notification: &NotificationLease,
        user_id: i32,
        calling_uid: i32,
        calling_pid: i32,
    ) -> binder::Result<()>;

    /// Original cancel body reads calling UID then PID before cancelNotificationInternal.
    #[allow(clippy::too_many_arguments)]
    fn cancel_notification_with_tag(
        &self,
        package: &str,
        op_package: &str,
        tag: Option<&str>,
        id: i32,
        user_id: i32,
        calling_uid: i32,
        calling_pid: i32,
    ) -> binder::Result<()>;

    /// Original deleteNotificationChannel; root retains permission and later UID reads.
    fn delete_notification_channel(&self, package: &str, channel_id: &str) -> binder::Result<()>;

    /// Original createNotificationChannels; root retains package and task queries.
    fn create_notification_channels(
        &self,
        package: &str,
        channels: &[NativeNotificationChannel],
    ) -> binder::Result<()>;

    /// Original one-way notifyConditions. Token check precedes package check and Worker post.
    fn notify_conditions(
        &self,
        package: Option<&str>,
        provider: Option<&SpIBinder>,
        conditions: Option<&[Option<NativeCondition>]>,
    ) -> binder::Result<()>;

    /// Original synchronous Assistant adjustment; root clears/restores identity around its
    /// notification lock and real Assistant token check, not in this Binder adapter.
    fn apply_enqueued_adjustment_from_assistant(
        &self,
        token: &SpIBinder,
        adjustment: &NativeAdjustmentValue,
    ) -> binder::Result<()>;
}

struct NotificationBinderService {
    owner: Arc<dyn NotificationBinderActions>,
}

impl Interface for NotificationBinderService {}

impl NotificationService for NotificationBinderService {
    fn as_generated(&self) -> &(dyn INativeNotificationManager + 'static) { self }
    fn request_bind_listener(&self, component: Option<&Utf16ComponentName>)
        -> Result<(), CallbackFailure> {
        self.owner.request_bind_listener(component)
    }
    fn zen_mode_config(&self) -> Result<
        native_framework::native_notification_manager_client::ZenModeConfig, CallbackFailure> {
        self.owner.zen_mode_config()
    }
    fn register_listener(&self, listener: Option<SpIBinder>, component: Option<Utf16ComponentName>,
        user: i32) -> Result<(), CallbackFailure> {
        self.owner.register_listener(listener, component, user)
    }
    fn unregister_listener(&self, listener: Option<&SpIBinder>, user: i32)
        -> Result<(), CallbackFailure> {
        self.owner.unregister_listener(listener, user)
    }
    fn active_notifications(&self, listener: Option<&SpIBinder>, keys: Option<&[Option<Vec<u16>>]>,
        trim: i32) -> Result<Vec<Arc<ActiveNotification>>, CallbackFailure> {
        self.owner.active_notifications(listener, keys, trim)
    }
}

impl INativeNotificationManager for NotificationBinderService {
    fn r#enqueueNotificationWithTag(
        &self,
        package: &str,
        op_package: &str,
        tag: Option<&str>,
        id: i32,
        notification: &NativeNotificationValue,
        user_id: i32,
    ) -> binder::Result<()> {
        // Generated AIDL has read all transaction arguments before this method. The original
        // Notification CREATOR then reconstructs its mutable object before the service body
        // samples Binder caller identity; never run a Builder or regenerate defaults here.
        let notification = Notification::from_native_value(notification)
            .map_err(|error| error.into_binder_status())?;
        let lease = notification.lease();
        let calling_uid = ThreadState::get_calling_uid() as i32;
        let calling_pid = ThreadState::get_calling_pid();
        self.owner.enqueue_notification_with_tag(
            package,
            op_package,
            tag,
            id,
            &lease,
            user_id,
            calling_uid,
            calling_pid,
        )
    }

    fn r#cancelNotificationWithTag(
        &self,
        package: &str,
        op_package: &str,
        tag: Option<&str>,
        id: i32,
        user_id: i32,
    ) -> binder::Result<()> {
        let calling_uid = ThreadState::get_calling_uid() as i32;
        let calling_pid = ThreadState::get_calling_pid();
        self.owner.cancel_notification_with_tag(
            package,
            op_package,
            tag,
            id,
            user_id,
            calling_uid,
            calling_pid,
        )
    }

    fn r#deleteNotificationChannel(&self, package: &str, channel_id: &str) -> binder::Result<()> {
        self.owner.delete_notification_channel(package, channel_id)
    }

    fn r#createNotificationChannels(
        &self,
        package: &str,
        channels: &[NativeNotificationChannel],
    ) -> binder::Result<()> {
        self.owner.create_notification_channels(package, channels)
    }

    fn r#notifyConditions(
        &self,
        package: Option<&str>,
        provider: Option<&SpIBinder>,
        conditions: Option<&[Option<NativeCondition>]>,
    ) -> binder::Result<()> {
        self.owner.notify_conditions(package, provider, conditions)
    }

    fn r#applyEnqueuedAdjustmentFromAssistant(
        &self,
        token: &SpIBinder,
        adjustment: &NativeAdjustmentValue,
    ) -> binder::Result<()> {
        self.owner
            .apply_enqueued_adjustment_from_assistant(token, adjustment)
    }
}

/// Wraps NMS's retained Arc immediately before its original `notification` publication.
/// The Frame Stub retains the unchanged generated six slots and flags as well as
/// requestBindListener's canonical Parcelable receiver, on this same Binder.
pub(in crate::notification_manager_service) fn new(
    owner: Arc<dyn NotificationBinderActions>,
) -> NotificationInterface {
    native_framework::native_notification_manager_client::new_stub(
        Arc::new(NotificationBinderService { owner }))
}
