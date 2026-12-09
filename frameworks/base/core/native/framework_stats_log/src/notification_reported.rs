// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The reached generated FrameworkStatsLog.write(NOTIFICATION_REPORTED, ...) overload.
//!
//! NotificationRecordLogger owns the report and supplies every argument in generated order.
//! This owner only encodes atom 244 with the existing shared StatsEvent/libstatssocket engine.

use native_stats_event::Builder;

const NOTIFICATION_REPORTED: i32 = 244;
const ANNOTATION_ID_IS_UID: u8 = 1;

/// Borrowed arguments of the API-34 NotificationReported atom. The notification logger owns the
/// prepared values until its one posted-listener Runnable completes and supplies the duration.
pub struct NotificationReportedAtom<'a> {
    /// Posted or updated event ID, 162 or 163 on this entry.
    pub event_id: i32,
    /// Notification owner UID, not Binder's current caller after NMS clears identity.
    pub uid: i32,
    /// Posting package name.
    pub package_name: &'a str,
    /// Nullable SBN InstanceId encoded as zero when absent.
    pub instance_id: i32,
    /// SmallHash of tag hash XOR notification ID.
    pub notification_id_hash: i32,
    /// SmallHash of the original full channel ID.
    pub channel_id_hash: i32,
    /// SmallHash of SBN's effective full group.
    pub group_id_hash: i32,
    /// Group summary's InstanceId, or zero when absent.
    pub group_instance_id: i32,
    /// Notification.isGroupSummary at preparation time.
    pub is_group_summary: bool,
    /// Nullable Notification.category.
    pub category: Option<&'a str>,
    /// Java hash of nonempty EXTRA_TEMPLATE, or zero.
    pub style: i32,
    /// Size of nonempty EXTRA_PEOPLE_LIST, or zero.
    pub num_people: i32,
    /// Original RankingHelper position.
    pub position: i32,
    /// Importance adjusted for a marked important conversation.
    pub importance: i32,
    /// Original buzz/beep/blink bitfield.
    pub alerting: i32,
    /// Record importance explanation code.
    pub importance_source: i32,
    /// Record's initial natural importance.
    pub importance_initial: i32,
    /// Record initial explanation code.
    pub importance_initial_source: i32,
    /// Assistant override importance, including UNSPECIFIED.
    pub importance_asst: i32,
    /// Java hash of the adjustment issuer, or zero.
    pub assistant_hash: i32,
    /// Live assistant ranking score, preserving the original float field type.
    pub assistant_ranking_score: f32,
    /// SBN.isOngoing at preparation time.
    pub is_ongoing: bool,
    /// Whether Notification.FLAG_FOREGROUND_SERVICE is set.
    pub is_foreground_service: bool,
    /// Notification.getTimeoutAfter in milliseconds.
    pub timeout_millis: i64,
    /// Whether Notification.FLAG_NO_DISMISS is set.
    pub is_non_dismissible: bool,
    /// Tracker.finish duration, assigned only after every listener callback in the same Runnable.
    pub post_duration_millis: i64,
}

/// Original generated 26-argument write, including the UID annotation immediately after field 2.
/// FrameworkStatsLog.write and StatsLog.write are void: socket failure is not returned to NMS.
pub fn notification_reported(value: &NotificationReportedAtom<'_>) {
    let mut event = Builder::new_builder();
    event.set_atom_id(NOTIFICATION_REPORTED);
    event
        .write_int(value.event_id)
        .write_int(value.uid)
        .add_bool_annotation(ANNOTATION_ID_IS_UID, true)
        .write_string(Some(value.package_name))
        .write_int(value.instance_id)
        .write_int(value.notification_id_hash)
        .write_int(value.channel_id_hash)
        .write_int(value.group_id_hash)
        .write_int(value.group_instance_id)
        .write_boolean(value.is_group_summary)
        .write_string(value.category)
        .write_int(value.style)
        .write_int(value.num_people)
        .write_int(value.position)
        .write_int(value.importance)
        .write_int(value.alerting)
        .write_int(value.importance_source)
        .write_int(value.importance_initial)
        .write_int(value.importance_initial_source)
        .write_int(value.importance_asst)
        .write_int(value.assistant_hash)
        .write_float(value.assistant_ranking_score)
        .write_boolean(value.is_ongoing)
        .write_boolean(value.is_foreground_service)
        .write_long(value.timeout_millis)
        .write_boolean(value.is_non_dismissible)
        .write_long(value.post_duration_millis);
    event.write();
}
