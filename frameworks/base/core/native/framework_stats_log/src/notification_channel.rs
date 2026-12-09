// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Reached FrameworkStatsLog NotificationChannelModified and UiEventReported atoms.
//!
//! The generated FrameworkStatsLog overloads write through the existing shared StatsEvent
//! encoder. Socket delivery is void at both original call sites.

use native_stats_event::Builder;

const NOTIFICATION_CHANNEL_MODIFIED: i32 = 246;
const UI_EVENT_REPORTED: i32 = 90;
const ANNOTATION_ID_IS_UID: u8 = 1;

/// The ten fields of the original NotificationChannelModified atom, in wire order.
pub struct NotificationChannelModified<'a> {
    /// NotificationChannelEvent ID.
    pub event_id: i32,
    /// Channel owner's UID.
    pub uid: i32,
    /// Channel owner's package name.
    pub package_name: &'a str,
    /// SmallHash of the channel or group ID.
    pub channel_id_hash: i32,
    /// Logging importance before the mutation.
    pub old_importance: i32,
    /// Logging importance after the mutation.
    pub importance: i32,
    /// Whether the channel has a nonempty conversation ID.
    pub is_conversation: bool,
    /// SmallHash of the conversation ID.
    pub conversation_id_hash: i32,
    /// Whether the conversation was demoted.
    pub is_conversation_demoted: bool,
    /// Whether the conversation is important.
    pub is_conversation_priority: bool,
}

/// `FrameworkStatsLog.write(NOTIFICATION_CHANNEL_MODIFIED, ...)`.
pub fn notification_channel_modified(fields: &NotificationChannelModified<'_>) {
    let mut event = Builder::new_builder();
    event.set_atom_id(NOTIFICATION_CHANNEL_MODIFIED);
    event
        .write_int(fields.event_id)
        .write_int(fields.uid)
        .add_bool_annotation(ANNOTATION_ID_IS_UID, true)
        .write_string(Some(fields.package_name))
        .write_int(fields.channel_id_hash)
        .write_int(fields.old_importance)
        .write_int(fields.importance)
        .write_boolean(fields.is_conversation)
        .write_int(fields.conversation_id_hash)
        .write_boolean(fields.is_conversation_demoted)
        .write_boolean(fields.is_conversation_priority);
    event.write();
}

/// `FrameworkStatsLog.write(UI_EVENT_REPORTED, eventId, uid, package, instanceId)`.
/// The UiEventLogger owner applies the positive event-ID gate before calling this overload.
pub fn ui_event_reported(event_id: i32, uid: i32, package_name: &str, instance_id: i32) {
    ui_event_reported_nullable(event_id, uid, Some(package_name), instance_id);
}

/// Same generated overload with its original nullable package; null reaches the shared encoder.
pub fn ui_event_reported_nullable(event_id: i32, uid: i32, package_name: Option<&str>, instance_id: i32) {
    let mut event = Builder::new_builder();
    event.set_atom_id(UI_EVENT_REPORTED);
    event
        .write_int(event_id)
        .write_int(uid)
        .add_bool_annotation(ANNOTATION_ID_IS_UID, true)
        .write_string(package_name)
        .write_int(instance_id);
    event.write();
}
