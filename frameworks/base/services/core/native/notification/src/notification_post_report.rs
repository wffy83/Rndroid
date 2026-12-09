// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original NotificationRecordPair and NotificationReported for the admitted post/update path.
//!
//! A pair retains the actual Records, not an eager NotificationLogRecord snapshot. Update
//! comparisons short-circuit in Java order. Only the accepted report constructor copies its
//! fields, at their original read points, before the one posted-listener Runnable is queued.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::notification_manager_service::notification_channel_logger::NotificationChannelLoggerImpl;
use crate::notification_manager_service::notification_record::{ImportanceExplanation, NotificationRecord};
use crate::notification_manager_service::notification_record_logger::NotificationRecordLoggerImpl;
use native_framework::native_framework_stats_log_notification_reported_client::{notification_reported,
    NotificationReportedAtom};
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_notification::NotificationLease;
use native_framework::native_status_bar_notification::StatusBarNotification;
use std::sync::{Arc, Mutex};

type Record = Arc<Mutex<NotificationRecord>>;

fn read<T>(record: &Record, getter: impl FnOnce(&NotificationRecord) -> T) -> T {
    getter(&record.lock().unwrap_or_else(|error| error.into_inner()))
}

fn sbn(record: &Record) -> Arc<Mutex<StatusBarNotification>> {
    read(record, |record| record.sbn.clone())
}

fn read_sbn<T>(record: &Record, getter: impl FnOnce(&StatusBarNotification) -> T) -> T {
    let source = sbn(record);
    let source = source.lock().unwrap_or_else(|error| error.into_inner());
    getter(&source)
}

fn notification(record: &Record) -> NotificationLease {
    read_sbn(record, |sbn| sbn.notification.clone())
}

fn logging_importance(record: &Record) -> i32 {
    let importance = read(record, |record| record.importance);
    let channel = read(record, |record| record.channel.clone());
    let channel = channel.lock().unwrap_or_else(|error| error.into_inner());
    NotificationChannelLoggerImpl::logging_importance(&channel, importance)
}

fn java_hash(value: &[u16]) -> i32 {
    value.iter().fold(0_i32, |hash, value| hash.wrapping_mul(31)
        .wrapping_add(i32::from(*value)))
}

fn small_hash(value: i32) -> i32 {
    // SmallHash.hash uses Math.floorMod, not Java's signed remainder operator.
    value.rem_euclid(1 << 13)
}

fn explanation(value: ImportanceExplanation) -> i32 {
    match value {
        ImportanceExplanation::App => 1,
        ImportanceExplanation::User => 2,
        ImportanceExplanation::Assistant => 3,
        ImportanceExplanation::System => 4,
        ImportanceExplanation::AppPreChannels => 5,
    }
}

fn should_log(new: Option<&Record>, old: Option<&Record>, alerting: i32) -> bool {
    let Some(new) = new else { return false; };
    let Some(old) = old else { return true; };
    if alerting > 0 { return true; }
    // In particular, an earlier unequal field must not read later fields or extra payloads.
    !(StatusBarNotification::channel_id_log_tag(&sbn(new))
        == StatusBarNotification::channel_id_log_tag(&sbn(old))
        && StatusBarNotification::group_log_tag(&sbn(new))
        == StatusBarNotification::group_log_tag(&sbn(old))
        && notification(new).is_group_summary() == notification(old).is_group_summary()
        && notification(new).category() == notification(old).category()
        && read(new, |record| record.importance) == read(old, |record| record.importance)
        && logging_importance(new) == logging_importance(old)
        && {
            let old_score = read(old, NotificationRecord::ranking_score);
            read(new, |record| record.ranking_score_matches(old_score))
        })
}

/// Original prepared NotificationReported value. Duration is the only later mutable field.
pub(in crate::notification_manager_service) struct NotificationReported {
    event_id: i32,
    uid: i32,
    package_name: String,
    instance_id: i32,
    notification_id_hash: i32,
    channel_id_hash: i32,
    group_id_hash: i32,
    group_instance_id: i32,
    is_group_summary: bool,
    category: Option<String>,
    style: i32,
    num_people: i32,
    position: i32,
    importance: i32,
    alerting: i32,
    importance_source: i32,
    importance_initial: i32,
    importance_initial_source: i32,
    importance_asst: i32,
    assistant_hash: i32,
    assistant_ranking_score: f32,
    is_ongoing: bool,
    is_foreground_service: bool,
    timeout_millis: i64,
    is_non_dismissible: bool,
    // Set only after all prepared listener callbacks return and tracker.finish succeeds.
    pub(in crate::notification_manager_service) post_duration_millis: i64,
}

impl NotificationRecordLoggerImpl {
    /// Original pair comparison followed by the actual report constructor; no pre-comparison
    /// style/Person-list read or first-marshal PendingIntent collection is added.
    pub(in crate::notification_manager_service) fn prepare_to_log_notification_posted(&self, new: Option<&Record>,
        old: Option<&Record>, position: i32, alerting: i32, group_id: Option<i32>)
        -> Result<Option<NotificationReported>, CallbackFailure> {
        if !should_log(new, old, alerting) { return Ok(None); }
        let new = new.expect("shouldLogReported nonnull Record");
        let event_id = if old.is_some() { 163 } else { 162 };
        Ok(Some(Self::notification_report(new, event_id, position, alerting, group_id)?))
    }

    pub(super) fn log_notification_adjusted(&self, record: &Record, position: i32,
        group_id: Option<i32>) -> Result<(), CallbackFailure> {
        const NOTIFICATION_ADJUSTED: i32 = 908;
        self.log_notification_posted(Self::notification_report(
            record, NOTIFICATION_ADJUSTED, position, 0, group_id)?);
        Ok(())
    }

    fn notification_report(new: &Record, event_id: i32, position: i32, alerting: i32,
        group_id: Option<i32>) -> Result<NotificationReported, CallbackFailure> {
        let uid = read_sbn(new, |sbn| sbn.uid);
        let package_name = read_sbn(new, |sbn| sbn.package_name.clone());
        let instance_id = read_sbn(new, |sbn| sbn.instance_id()).unwrap_or(0);
        let tag_hash = read_sbn(new, |sbn| sbn.tag.as_deref().map_or(0, java_hash));
        let notification_id_hash = small_hash(tag_hash ^ read_sbn(new, |sbn| sbn.id));
        let channel_id_hash = small_hash(notification(new).channel_id()
            .map_or(0, |value| java_hash(&value.to_utf16_vec())));
        let group_id_hash = small_hash(StatusBarNotification::group(&sbn(new))
            .as_deref().map_or(0, java_hash));
        let group_instance_id = group_id.unwrap_or(0);
        let is_group_summary = notification(new).is_group_summary();
        let category = notification(new).category();
        let style = notification(new).extra_template_for_log().as_deref()
            .filter(|value| !value.is_empty()).map_or(0, java_hash);
        // Present unpaired Person payload fails only here, after every preceding field read.
        let num_people = notification(new).people_count_for_log()
            .map_err(CallbackFailure::new)?.unwrap_or(0);
        let importance = logging_importance(new);
        let importance_source = explanation(read(new, |record| record.importance_explanation));
        let importance_initial = read(new, |record| record.usage_stats.natural_importance);
        let importance_initial_source = explanation(read(new,
            |record| record.initial_importance_explanation));
        let importance_asst = read(new, NotificationRecord::assistant_importance);
        let assistant_hash = read(new, |record| record.adjustment_issuer().map_or(0, java_hash));
        let assistant_ranking_score = read(new, NotificationRecord::ranking_score);
        let is_ongoing = notification(new).flags() & 0x2 != 0;
        let is_foreground_service = notification(new).flags() & 0x40 != 0;
        let timeout_millis = notification(new).timeout_after();
        let is_non_dismissible = notification(new).flags() & 0x2000 != 0;
        Ok(NotificationReported {
            event_id, uid, package_name, instance_id, notification_id_hash, channel_id_hash,
            group_id_hash, group_instance_id, is_group_summary, category, style, num_people,
            position, importance, alerting, importance_source, importance_initial,
            importance_initial_source, importance_asst, assistant_hash, assistant_ranking_score,
            is_ongoing, is_foreground_service, timeout_millis, is_non_dismissible,
            post_duration_millis: 0,
        })
    }

    /// Original void atom write from the same listener Runnable, after its tracker duration
    /// assignment. This is not a UiEventReported write and does not keep Record locks alive.
    pub(in crate::notification_manager_service) fn log_notification_posted(&self, report: NotificationReported) {
        notification_reported(&NotificationReportedAtom {
            event_id: report.event_id, uid: report.uid, package_name: &report.package_name,
            instance_id: report.instance_id, notification_id_hash: report.notification_id_hash,
            channel_id_hash: report.channel_id_hash, group_id_hash: report.group_id_hash,
            group_instance_id: report.group_instance_id, is_group_summary: report.is_group_summary,
            category: report.category.as_deref(), style: report.style, num_people: report.num_people,
            position: report.position, importance: report.importance, alerting: report.alerting,
            importance_source: report.importance_source, importance_initial: report.importance_initial,
            importance_initial_source: report.importance_initial_source, importance_asst: report.importance_asst,
            assistant_hash: report.assistant_hash, assistant_ranking_score: report.assistant_ranking_score,
            is_ongoing: report.is_ongoing, is_foreground_service: report.is_foreground_service,
            timeout_millis: report.timeout_millis, is_non_dismissible: report.is_non_dismissible,
            post_duration_millis: report.post_duration_millis,
        });
    }
}
