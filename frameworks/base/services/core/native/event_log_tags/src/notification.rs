// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Reached generated com.android.server.EventLogTags notification methods.

use native_framework::native_event_log_client::{write_event_array, write_event_string, EventItem};

/// Original notification_autogrouped / notification_unautogrouped EventLog entries.
pub fn write_notification_group_change(key: &[u16], grouped: bool) {
    let tag = if grouped { 27533 } else { 275534 };
    let _ = write_event_string(tag, Some(key));
}

/// Original notification_adjusted entry for Adjustment.KEY_GROUP_KEY.
pub fn write_notification_group_adjustment(key: &[u16], group: Option<&[u16]>) {
    let fields = [EventItem::StringUtf16(key), EventItem::String("key_group_key"),
        group.map_or(EventItem::Null, EventItem::StringUtf16)];
    let _ = write_event_array(27535, Some(&fields));
}

/// Original generated notification_enqueue (2750), including nullable UTF-16 tag and the
/// description evaluated by its caller. The eight-field generated method has this arity.
#[allow(clippy::too_many_arguments)]
pub fn write_notification_enqueue(uid: i32, pid: i32, package: &str, id: i32,
    tag: Option<&[u16]>, user: i32, notification: &[u16], status: i32) {
    let fields = [EventItem::Int32(uid), EventItem::Int32(pid), EventItem::String(package),
        EventItem::Int32(id), tag.map_or(EventItem::Null, EventItem::StringUtf16),
        EventItem::Int32(user), EventItem::StringUtf16(notification), EventItem::Int32(status)];
    let _ = write_event_array(2750, Some(&fields));
}

/// Original notification_cancel_all tag 2752 and its eight ordered fields. Nullable strings
/// keep EventLog's original NULL item encoding. The generated Java method ignores write status.
#[allow(clippy::too_many_arguments)]
pub fn write_notification_cancel_all(uid: i32, pid: i32, package: Option<&str>, user: i32,
    required_flags: i32, forbidden_flags: i32, reason: i32, listener: Option<&str>) {
    let fields = [
        EventItem::Int32(uid),
        EventItem::Int32(pid),
        package.map_or(EventItem::Null, EventItem::String),
        EventItem::Int32(user),
        EventItem::Int32(required_flags),
        EventItem::Int32(forbidden_flags),
        EventItem::Int32(reason),
        listener.map_or(EventItem::Null, EventItem::String),
    ];
    let _ = write_event_array(2752, Some(&fields));
}

/// Original notification_canceled tag 27530. The key retains its full UTF-16 value domain.
#[allow(clippy::too_many_arguments)]
pub fn write_notification_canceled(key: &[u16], reason: i32, lifespan: i32, freshness: i32,
    exposure: i32, rank: i32, count: i32, listener: Option<&str>) {
    let fields = [
        EventItem::StringUtf16(key),
        EventItem::Int32(reason),
        EventItem::Int32(lifespan),
        EventItem::Int32(freshness),
        EventItem::Int32(exposure),
        EventItem::Int32(rank),
        EventItem::Int32(count),
        listener.map_or(EventItem::Null, EventItem::String),
    ];
    let _ = write_event_array(27530, Some(&fields));
}

/// Original notification_cancel tag 2751, also used for each matched group child.
/// Flags and identifiers retain their original signed int bit patterns and field order.
#[allow(clippy::too_many_arguments)]
pub fn write_notification_cancel(uid: i32, pid: i32, package: Option<&str>, id: i32,
    tag: Option<&[u16]>, user: i32, required_flags: i32, forbidden_flags: i32, reason: i32,
    listener: Option<&str>) {
    let fields = [
        EventItem::Int32(uid),
        EventItem::Int32(pid),
        package.map_or(EventItem::Null, EventItem::String),
        EventItem::Int32(id),
        tag.map_or(EventItem::Null, EventItem::StringUtf16),
        EventItem::Int32(user),
        EventItem::Int32(required_flags),
        EventItem::Int32(forbidden_flags),
        EventItem::Int32(reason),
        listener.map_or(EventItem::Null, EventItem::String),
    ];
    let _ = write_event_array(2751, Some(&fields));
}
