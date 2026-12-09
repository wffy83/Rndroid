// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! NotificationChannelLoggerImpl's stateless channel/group/app event mapping.
//!
//! PreferencesHelper owns the live channel and group values. The generated FrameworkStatsLog
//! owner writes atoms; this NMS class only selects the original event and arguments.

use native_framework::native_framework_stats_log_notification_client::{
    notification_channel_modified, NotificationChannelModified,
};
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_notification_channel::NotificationChannel;
use native_framework::native_ui_event_logger::UiEventLoggerImpl;

const IMPORTANCE_HIGH: i32 = 4;
const IMPORTANCE_IMPORTANT_CONVERSATION: i32 = 5;
const SMALL_HASH_MODULUS: i32 = 1 << 13;

/// Original UiEvent values used by NotificationChannelLogger, not a new event registry.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::notification_manager_service) enum NotificationChannelEvent {
    ChannelCreated = 219,
    ChannelUpdated = 220,
    ChannelUpdatedByUser = 221,
    ChannelDeleted = 222,
    ConversationCreated = 272,
    ConversationDeleted = 274,
}

fn small_hash(value: Option<&[u16]>) -> i32 {
    let java_hash = value.map_or(0_i32, |units| {
        units.iter().fold(0_i32, |hash, unit| {
            hash.wrapping_mul(31).wrapping_add(i32::from(*unit))
        })
    });
    // SmallHash.hash(int) uses Math.floorMod, including Integer.MIN_VALUE.
    java_hash.rem_euclid(SMALL_HASH_MODULUS)
}

/// Original logger retains its one stateless UiEventLoggerImpl instance.
pub(in crate::notification_manager_service) struct NotificationChannelLoggerImpl {
    _retained_ui_event_logger: UiEventLoggerImpl,
}

impl NotificationChannelLoggerImpl {
    pub(in crate::notification_manager_service) fn new() -> Self {
        Self {
            _retained_ui_event_logger: UiEventLoggerImpl::new(),
        }
    }

    /// The interface's getLoggingImportance(channel, importance), including its distinct
    /// non-null conversation-ID check (not NotificationChannel.isConversation's nonempty test).
    pub(in crate::notification_manager_service) fn logging_importance(channel: &NotificationChannel, importance: i32) -> i32 {
        if channel.conversation_id.is_none() || importance < IMPORTANCE_HIGH {
            importance
        } else if channel.important_conversation {
            IMPORTANCE_IMPORTANT_CONVERSATION
        } else {
            importance
        }
    }

    pub(in crate::notification_manager_service) fn log_deleted(
        &self,
        channel: &NotificationChannel,
        uid: i32,
        pkg: &str,
    ) -> Result<(), CallbackFailure> {
        let event = if channel.conversation_id.is_some() {
            NotificationChannelEvent::ConversationDeleted
        } else {
            NotificationChannelEvent::ChannelDeleted
        };
        self.log_notification_channel(
            event,
            channel,
            uid,
            pkg,
            Self::logging_importance(channel, channel.importance),
            0,
        )
    }

    pub(in crate::notification_manager_service) fn log_created(&self, channel: &NotificationChannel, uid: i32, pkg: &str)
        -> Result<(), CallbackFailure> {
        let event = if channel.conversation_id.is_some() {
            NotificationChannelEvent::ConversationCreated
        } else { NotificationChannelEvent::ChannelCreated };
        self.log_notification_channel(event, channel, uid, pkg, 0,
            Self::logging_importance(channel, channel.importance))
    }

    pub(in crate::notification_manager_service) fn log_modified(&self, channel: &NotificationChannel, uid: i32, pkg: &str,
        previous_importance: i32, by_user: bool) -> Result<(), CallbackFailure> {
        let event = if by_user { NotificationChannelEvent::ChannelUpdatedByUser }
            else { NotificationChannelEvent::ChannelUpdated };
        self.log_notification_channel(event, channel, uid, pkg, previous_importance,
            Self::logging_importance(channel, channel.importance))
    }

    /// The low-level original method reads the live channel fields at this call, under the
    /// PreferencesHelper package monitor held by its actual caller.
    pub(in crate::notification_manager_service) fn log_notification_channel(
        &self,
        event: NotificationChannelEvent,
        channel: &NotificationChannel,
        uid: i32,
        pkg: &str,
        old_importance: i32,
        new_importance: i32,
    ) -> Result<(), CallbackFailure> {
        notification_channel_modified(&NotificationChannelModified {
            event_id: event as i32,
            uid,
            package_name: pkg,
            channel_id_hash: small_hash(channel.id.as_deref()),
            old_importance,
            importance: new_importance,
            is_conversation: channel
                .conversation_id
                .as_ref()
                .map_or(false, |id| !id.is_empty()),
            conversation_id_hash: small_hash(channel.conversation_id.as_deref()),
            is_conversation_demoted: channel.demoted,
            is_conversation_priority: channel.important_conversation,
        });
        // FrameworkStatsLog.write is void; failed stats socket delivery is not a new NMS
        // exception or a reason to roll back the Preferences mutation.
        Ok(())
    }

}
