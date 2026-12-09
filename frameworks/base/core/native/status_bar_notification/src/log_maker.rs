// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! StatusBarNotification's original getLogMaker implementation, consumed only by NMS.
//! The core SBN value remains independent of this logging dependency; this crate retains
//! that same value and uses the one process-shared Metrics owner through its actual client.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use crate::native_metrics_logger_client::{LogMaker, LogValue};
use crate::native_notification::NotificationLease;
use crate::native_status_bar_notification::StatusBarNotification;
use std::sync::{Arc, Mutex};

#[cfg(not(native_framework_libcore))]
mod log_tag;
#[cfg(native_framework_libcore)]
use crate::native_status_bar_notification::log_tag;

// SBN had no Java monitor across LogMaker operations. Hold its Native storage lock only
// during each original getter, never while addTaggedData may call Log for an oversized tag.
fn read_sbn<T>(sbn: &Arc<Mutex<StatusBarNotification>>,
    read: impl FnOnce(&StatusBarNotification) -> T) -> T {
    read(&sbn.lock().unwrap_or_else(|error| error.into_inner()))
}

fn notification_at_read(sbn: &Arc<Mutex<StatusBarNotification>>) -> NotificationLease {
    read_sbn(sbn, |sbn| sbn.notification.clone())
}

/// Original basic SBN log data. Each getter reads the same live Notification at the
/// original point; no outgoing Parcel, PendingIntent collection or grouping cache is used.
/// This entry preserves reentry between getters without holding SBN's Native storage Mutex
/// across LogMaker's potentially logging addTaggedData calls.
pub fn get_log_maker(sbn: &Arc<Mutex<StatusBarNotification>>) -> Result<LogMaker, CallbackFailure> {
    let mut log = LogMaker::new(0); // MetricsEvent.VIEW_UNKNOWN
    let package = read_sbn(sbn, |sbn| sbn.package_name.clone());
    log.set_package_name(Some(&package));
    let id = read_sbn(sbn, |sbn| sbn.id);
    log.add_tagged_data(796, Some(LogValue::Int32(id))); // NOTIFICATION_ID
    let tag = read_sbn(sbn, |sbn| sbn.tag.clone());
    log.add_tagged_data(797, tag.map(LogValue::Text)); // NOTIFICATION_TAG

    // Original getChannelIdLogTag checks null and then reads getChannelId again.
    let notification = notification_at_read(sbn);
    let channel = if notification.channel_id().is_none() { None } else {
        log_tag::shorten_tag(notification.channel_id().map(|value| value.to_utf16_vec()))
    };
    log.add_tagged_data(857, channel.map(LogValue::Text));

    // SBN.getGroup gives the current override precedence, otherwise Notification.getGroup.
    // Neither cached `grouping` nor cached groupKey is the input to this log tag.
    let (override_group, notification) = read_sbn(sbn, |sbn| {
        (sbn.override_group_key.clone(), sbn.override_group_key.is_none()
            .then(|| sbn.notification.clone()))
    });
    let group = override_group.or_else(|| notification.expect("group getter Notification").group());
    log.add_tagged_data(946, log_tag::shorten_tag(group).map(LogValue::Text));

    let summary = notification_at_read(sbn).is_group_summary();
    log.add_tagged_data(947, Some(LogValue::Int32(i32::from(summary))));
    let category = notification_at_read(sbn).category();
    log.add_tagged_data(1641, category.map(|value| LogValue::Text(value.to_utf16_vec())));

    // Native Notification owns these actual extras fields. Null extras and an absent
    // String/list both omit the corresponding tag; present-unpaired Person payload must
    // fail only at the people read, after the preceding template tag has been evaluated.
    let template = notification_at_read(sbn).extra_template_for_log();
    if let Some(template) = template.filter(|value| !value.is_empty()) {
        log.add_tagged_data(1745, Some(LogValue::Int32(log_tag::java_string_hash(&template))));
    }
    let people = notification_at_read(sbn).people_count_for_log().map_err(CallbackFailure::new)?;
    if let Some(people) = people.filter(|count| *count != 0) {
        log.add_tagged_data(1744, Some(LogValue::Int32(people)));
    }
    Ok(log)
}
