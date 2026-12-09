// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original NMS Record consumers for cancellation, ranking and Assistant adjustment.
//!
//! Record construction and the unconnected post writers are withdrawn, not replaced by a
//! default constructor. The published enqueue ingresses remain explicitly P1 until their
//! original producer path is paired. A Record supplied by that path must preserve its live
//! SBN/Notification and Preferences channel identities.

#[cfg(native_services_image)]
use native_framework::native_system_time;
#[cfg(not(native_services_image))]
use native_system_time_client as native_system_time;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_framework::native_audio_attributes::AudioAttributes;
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_notification::NotificationFields;
use native_framework::native_notification_channel::NotificationChannel;
use native_framework::native_notification_listener_client::{NativeRankingFields, NativeCharSequence,
    NativeSnoozeCriterion, DeferredTypedList, DeferredShortcutInfo};
use crate::native_zen_mode_filtering::FilteringRecord;
use native_notification_value_aidl::aidl::android::app::nativenotification::NativeNotificationStatsValue::NativeNotificationStatsValue;
use native_framework::native_status_bar_notification::StatusBarNotification;
use native_framework::native_uri::StringUri;
use native_framework::native_vibration_effect::VibrationEffect;
use std::sync::{Arc, Mutex};

const USER_LOCKED_IMPORTANCE: i32 = 0x4;

/// Same live Record, with each field guard released before the lazy Telecom Binder query.
/// NMS's original outer monitor is still held, including synchronous reentrant callbacks.
pub(in crate::notification_manager_service) struct RecordFilteringView<'a>(pub(in crate::notification_manager_service) &'a Arc<Mutex<NotificationRecord>>);
impl FilteringRecord for RecordFilteringView<'_> {
    fn sbn(&self) -> Arc<Mutex<native_framework::native_status_bar_notification::StatusBarNotification>> {
        lock(self.0).sbn.clone()
    }
    fn criticality(&self) -> Result<i32, CallbackFailure> {
        FilteringRecord::criticality(&*lock(self.0))
    }
    fn package_priority(&self) -> Result<i32, CallbackFailure> {
        FilteringRecord::package_priority(&*lock(self.0))
    }
    fn audio_usage(&self) -> Result<Option<i32>, CallbackFailure> {
        FilteringRecord::audio_usage(&*lock(self.0))
    }
    fn is_conversation(&self) -> Result<bool, CallbackFailure> {
        FilteringRecord::is_conversation(&*lock(self.0))
    }
    fn channel_is_important_conversation(&self) -> Result<bool, CallbackFailure> {
        FilteringRecord::channel_is_important_conversation(&*lock(self.0))
    }
    fn default_phone_app(
        &self,
        context: &NativeApplicationContext,
    ) -> Result<Option<native_framework::native_intent::Utf16ComponentName>, CallbackFailure> {
        crate::notification_manager_service::notification_record::query_default_phone_app(context)
    }
    fn contact_affinity(&self) -> Result<f32, CallbackFailure> {
        FilteringRecord::contact_affinity(&*lock(self.0))
    }
    fn intercepted_state(&self) -> (bool, bool) {
        FilteringRecord::intercepted_state(&*lock(self.0))
    }
    fn warn_unknown_audience_source(&self, source: i32) {
        FilteringRecord::warn_unknown_audience_source(&*lock(self.0), source)
    }
}

const FLAG_HIGH_PRIORITY: i32 = 0x80;

#[path = "notification_record_construct.rs"]
mod construction;

#[derive(Clone, Copy)]
pub(in crate::notification_manager_service) struct Light {
    #[allow(dead_code)] // Original LED color retained for the live light-driver reader.
    pub(in crate::notification_manager_service) color: i32,
    #[allow(dead_code)] // Original LED on interval retained with the same Light value.
    pub(in crate::notification_manager_service) on_ms: i32,
    #[allow(dead_code)] // Original LED off interval retained with the same Light value.
    pub(in crate::notification_manager_service) off_ms: i32,
}

fn unsupported(name: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, name))
}

/// Transfer the Resources owner's already captured Throwable through NMS's actual catches.
/// A Native diagnostic without that producer lease remains an uncaught Native boundary.
pub(in crate::notification_manager_service) fn resource_failure(mut error: native_framework::native_system_resources_client::ResourceReadError) -> CallbackFailure {
    match error.original.take() {
        Some(original) => native_framework::native_binder_death::failure::status_to_callback_failure(
            binder::Status::new_exception_str(
                if error.not_found { binder::ExceptionCode::ILLEGAL_ARGUMENT } else { binder::ExceptionCode::ILLEGAL_STATE },
                Some(&error.message)).with_local_exception(original)),
        None => CallbackFailure::new(error),
    }
}

/// Original NMS/Record throw sites retain their actual RuntimeException class/message and
/// captured leaf. This is not a status-code inference or a second Throwable owner.
pub(in crate::notification_manager_service) fn runtime_exception(code: binder::ExceptionCode, class: &'static str,
    message: &str) -> CallbackFailure {
    use native_throwable_print_abi::{leaf, LocalExceptionReadout};
    static READOUT: LocalExceptionReadout = LocalExceptionReadout { print_no_args: None,
        describe: Some(leaf::native_throwable_leaf_describe_utf8),
        print_stack: Some(leaf::native_throwable_leaf_print),
        leaf_view: Some(leaf::native_throwable_leaf_view), root_view: None, get_cause: None,
        java_error: false, thread_death: false, runtime_exception: true,
        unknown_host: false, dead_system: false,
    };
    extern "C" { fn native_stack_trace_capture() -> *mut std::ffi::c_void; }
    let trace = unsafe { native_stack_trace_capture() };
    let value = native_throwable_text_abi::Description::utf8(class, Some(message));
    let original = unsafe { binder::LocalException::from_owned(
        leaf::native_throwable_leaf_create(value, trace),
        (&READOUT as *const LocalExceptionReadout).cast(),
        leaf::native_throwable_leaf_retain, leaf::native_throwable_leaf_release) };
    native_framework::native_binder_death::failure::status_to_callback_failure(
        binder::Status::new_exception_str(code, Some(message)).with_local_exception(original))
}

fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[derive(Clone, Copy)]
pub(in crate::notification_manager_service) enum ImportanceExplanation {
    App,
    User,
    AppPreChannels,
    Assistant,
    System,
}

/// The `NotificationUsageStats.SingleNotificationStats` created by each Record constructor.
/// Timing starts at -1 until the post runnable supplies the actual elapsed-realtime sample;
/// it is not inferred from SBN's wall-clock post time.
pub(in crate::notification_manager_service) struct SingleNotificationStats {
    pub(in crate::notification_manager_service) posttime_elapsed_ms: i64,
    pub(in crate::notification_manager_service) posttime_to_first_click_ms: i64,
    pub(in crate::notification_manager_service) airtime_count: i64,
    pub(in crate::notification_manager_service) posttime_to_first_airtime_ms: i64,
    pub(in crate::notification_manager_service) posttime_to_first_visible_expansion_ms: i64,
    pub(in crate::notification_manager_service) user_expansion_count: i64,
    pub(in crate::notification_manager_service) visible: bool,
    pub(in crate::notification_manager_service) current_airtime_start_elapsed_ms: i64,
    pub(in crate::notification_manager_service) airtime_ms: i64,
    pub(in crate::notification_manager_service) current_airtime_expanded_start_elapsed_ms: i64,
    pub(in crate::notification_manager_service) airtime_expanded_ms: i64,
    pub(in crate::notification_manager_service) _retained_requested_importance: i32,
    pub(in crate::notification_manager_service) _retained_is_noisy: bool,
    pub(in crate::notification_manager_service) natural_importance: i32,
}

/// The distinct `android.service.notification.NotificationStats` object constructed after
/// Record's URI/effect inputs. Its dismissal defaults and interaction bits must travel to the
/// listener on removal; the per-record usage timer above has different fields and ownership.
pub(in crate::notification_manager_service) struct NotificationStatsState {
    seen: bool,
    expanded: bool,
    direct_replied: bool,
    snoozed: bool,
    viewed_settings: bool,
    interacted: bool,
    dismissal_surface: i32,
    dismissal_sentiment: i32,
}

impl Default for NotificationStatsState {
    fn default() -> Self {
        Self {
            seen: false,
            expanded: false,
            direct_replied: false,
            snoozed: false,
            viewed_settings: false,
            interacted: false,
            dismissal_surface: -1, // DISMISSAL_NOT_DISMISSED
            dismissal_sentiment: -1000, // DISMISS_SENTIMENT_UNKNOWN
        }
    }
}

impl NotificationStatsState {
    pub(in crate::notification_manager_service) fn dismissal_surface(&self) -> i32 {
        self.dismissal_surface
    }

    pub(in crate::notification_manager_service) fn set_dismissal_surface(&mut self, surface: i32) {
        self.dismissal_surface = surface;
    }

    pub(in crate::notification_manager_service) fn set_dismissal_sentiment(&mut self, sentiment: i32) {
        self.dismissal_sentiment = sentiment;
    }

    pub(in crate::notification_manager_service) fn native_value(&self) -> NativeNotificationStatsValue {
        NativeNotificationStatsValue {
            seen: self.seen,
            expanded: self.expanded,
            directReplied: self.direct_replied,
            snoozed: self.snoozed,
            viewedSettings: self.viewed_settings,
            interacted: self.interacted,
            dismissalSurface: self.dismissal_surface,
            dismissalSentiment: self.dismissal_sentiment,
        }
    }
}
impl SingleNotificationStats {
    pub(in crate::notification_manager_service) fn update_from(&mut self, old: &Self) {
        self.posttime_elapsed_ms = old.posttime_elapsed_ms;
        self.posttime_to_first_click_ms = old.posttime_to_first_click_ms;
        self.airtime_count = old.airtime_count;
        self.posttime_to_first_airtime_ms = old.posttime_to_first_airtime_ms;
        self.posttime_to_first_visible_expansion_ms = old.posttime_to_first_visible_expansion_ms;
        self.user_expansion_count = old.user_expansion_count;
        self.current_airtime_start_elapsed_ms = old.current_airtime_start_elapsed_ms;
        self.airtime_ms = old.airtime_ms;
        self.current_airtime_expanded_start_elapsed_ms = old.current_airtime_expanded_start_elapsed_ms;
        self.airtime_expanded_ms = old.airtime_expanded_ms;
    }

    /// The original onRemoved calls finish, whose onVisibilityChanged(false) closes the
    /// current airtime and visibly-expanded spans only when a notification was visible.
    pub(in crate::notification_manager_service) fn on_removed(&mut self) {
        let was_visible = self.visible;
        self.visible = false;
        if self.current_airtime_start_elapsed_ms >= 0 {
            let now = native_framework::native_handler_runtime::elapsed_realtime_millis() as i64;
            self.airtime_ms = self.airtime_ms.wrapping_add(now.wrapping_sub(self.current_airtime_start_elapsed_ms));
            self.current_airtime_start_elapsed_ms = -1;
        }
        if was_visible && self.current_airtime_expanded_start_elapsed_ms >= 0 {
            let now = native_framework::native_handler_runtime::elapsed_realtime_millis() as i64;
            self.airtime_expanded_ms = self.airtime_expanded_ms.wrapping_add(now.wrapping_sub(self.current_airtime_expanded_start_elapsed_ms));
            self.current_airtime_expanded_start_elapsed_ms = -1;
        }
    }
}

pub(in crate::notification_manager_service) struct NotificationRecord {
    _retained_context: NativeApplicationContext,
    _retained_activity_manager: Option<binder::SpIBinder>,
    _retained_uri_grants_manager: Option<crate::native_uri_grants_internal_client::UriGrantsManagerInternal>,
    pub(in crate::notification_manager_service) sbn: Arc<Mutex<StatusBarNotification>>,
    pub(in crate::notification_manager_service) channel: Arc<Mutex<NotificationChannel>>,
    pub(in crate::notification_manager_service) target_sdk_version: i32,
    #[allow(dead_code)] // Preserve the original flags snapshot for flag restoration and dump.
    pub(in crate::notification_manager_service) original_flags: i32,
    pub(in crate::notification_manager_service) ranking_time_ms: i64,
    pub(in crate::notification_manager_service) creation_time_ms: i64,
    pub(in crate::notification_manager_service) visible_since_ms: i64,
    pub(in crate::notification_manager_service) update_time_ms: i64,
    pub(in crate::notification_manager_service) interruption_time_ms: i64,
    pub(in crate::notification_manager_service) pre_channels_notification: bool,
    pub(in crate::notification_manager_service) sound: Option<StringUri>,
    pub(in crate::notification_manager_service) vibration: Option<VibrationEffect>,
    pub(in crate::notification_manager_service) attributes: AudioAttributes,
    pub(in crate::notification_manager_service) importance: i32,
    assistant_importance: i32,
    // Java mRankingScore and mAdjustmentIssuer change only while applyAdjustments consumes
    // their corresponding nonempty signals. The admitted empty adjustment changes neither.
    ranking_score: f32,
    adjustment_issuer: Option<Vec<u16>>,
    system_importance: i32,
    importance_fixed: bool,
    is_app_importance_locked: bool,
    pub(in crate::notification_manager_service) _retained_requested_importance: i32,
    pub(in crate::notification_manager_service) importance_explanation: ImportanceExplanation,
    pub(in crate::notification_manager_service) initial_importance_explanation: ImportanceExplanation,
    pub(in crate::notification_manager_service) usage_stats: SingleNotificationStats,
    /// NotificationRecord.mStats is a separate mutable NotificationStats object; it is not
    /// NotificationUsageStats.SingleNotificationStats and survives until listener removal.
    pub(in crate::notification_manager_service) notification_stats: NotificationStatsState,
    pub(in crate::notification_manager_service) light: Option<Light>,
    pub(in crate::notification_manager_service) user_sentiment: i32,
    pub(in crate::notification_manager_service) grantable_uris: Vec<StringUri>,
    pub(in crate::notification_manager_service) _retained_pending_log_update: bool,
    pub(in crate::notification_manager_service) is_canceled: bool,
    pub(in crate::notification_manager_service) is_update: bool,
    pub(in crate::notification_manager_service) interruptive: bool,
    pub(in crate::notification_manager_service) post_silently: bool,
    pub(in crate::notification_manager_service) flag_bubble_removed: bool,
    pub(in crate::notification_manager_service) hidden: bool,
    pub(in crate::notification_manager_service) text_changed: bool,
    pub(in crate::notification_manager_service) recorded_interruption: bool,
    pub(in crate::notification_manager_service) package_allowed_as_conversation: bool,
    pub(in crate::notification_manager_service) has_sent_valid_message: bool,
    pub(in crate::notification_manager_service) app_demoted_from_conversation: bool,
    contact_affinity: f32,
    recently_intrusive: bool,
    last_intrusive_ms: i64,
    package_priority: i32,
    package_visibility: i32,
    intercept: bool,
    intercept_set: bool,
    suppressed_visual_effects: i32,
    show_badge: bool,
    allow_bubble: bool,
    people_override: Option<Vec<Option<Vec<u16>>>>,
    criticality: i32,
    authoritative_rank: i32,
    global_sort_key: Option<Vec<u16>>,
    last_audibly_alerted_ms: i64,
    // These are the original Record fields, not synthetic listener defaults. Unimplemented
    // nonempty adjustment/shortcut producers fail at their mutation ingress instead of
    // fabricating values here. Their original null/-1000 construction is part of the unpaired
    // enqueue producer, not a default constructor in this consumer.
    snooze_criteria: Option<Vec<Option<NativeSnoozeCriterion>>>,
    system_generated_smart_actions: DeferredTypedList,
    smart_replies: Option<Vec<Option<NativeCharSequence>>>,
    shortcut_info: DeferredShortcutInfo,
    proposed_importance: i32,
    sensitive_content: bool,
    /// `NotificationRecord.mAdjustments` has its own monitor, distinct from mNotificationLock.
    /// The reached ExtServices adjustment carries a nonnull but empty Bundle.
    adjustments: Mutex<Vec<RecordAdjustment>>,
}

/// The original Adjustment object kept until `applyAdjustments` drains the record list.
/// A nonnull empty signals Bundle is not interchangeable with a null Bundle.
pub(in crate::notification_manager_service) struct AssistantAdjustment {
    pub(in crate::notification_manager_service) _retained_package_name: String,
    pub(in crate::notification_manager_service) key: Vec<u16>,
    pub(in crate::notification_manager_service) signal_keys: Option<Vec<String>>,
    pub(in crate::notification_manager_service) _retained_explanation: Option<Vec<u16>>,
    pub(in crate::notification_manager_service) user_id: i32,
    pub(in crate::notification_manager_service) _retained_issuer: Option<String>,
}

enum RecordAdjustment {
    Assistant(Arc<AssistantAdjustment>),
    AutoGroup(Option<Vec<u16>>),
}

/// Values retained across RankingHelper.extractSignals for one posted Record.
pub(super) struct ExtractorData {
    position: usize,
    visibility: i32,
    show_badge: bool,
    allow_bubble: bool,
    is_bubble: bool,
    channel: Arc<Mutex<NotificationChannel>>,
    group_key: Vec<u16>,
    people: Option<Vec<Option<Vec<u16>>>>,
    snooze_criteria: Option<Vec<Option<NativeSnoozeCriterion>>>,
    user_sentiment: i32,
    suppressed_visual_effects: i32,
    smart_actions: DeferredTypedList,
    smart_replies: Option<Vec<Option<NativeCharSequence>>>,
    importance: i32,
    ranking_score: f32,
    is_conversation: bool,
    proposed_importance: i32,
    sensitive_content: bool,
}

impl ExtractorData {
    pub(super) fn capture(record: &NotificationRecord, position: usize)
        -> Result<(Vec<u16>, Self), CallbackFailure> {
        let is_conversation = FilteringRecord::is_conversation(record)?;
        let sbn = lock(&record.sbn);
        Ok((sbn.key().to_vec(), Self {
            position,
            visibility: record.package_visibility,
            show_badge: record.show_badge,
            allow_bubble: record.allow_bubble,
            is_bubble: sbn.notification.flags() & 0x1000 != 0,
            channel: record.channel.clone(),
            group_key: sbn.group_key().to_vec(),
            people: record.people_override.clone(),
            snooze_criteria: record.snooze_criteria.clone(),
            user_sentiment: record.user_sentiment,
            suppressed_visual_effects: record.suppressed_visual_effects,
            smart_actions: record.system_generated_smart_actions,
            smart_replies: record.smart_replies.clone(),
            importance: record.importance,
            ranking_score: record.ranking_score,
            is_conversation,
            proposed_importance: record.proposed_importance,
            sensitive_content: record.sensitive_content,
        }))
    }

    fn common_changed(&self, record: &NotificationRecord) -> bool {
        (!Arc::ptr_eq(&self.channel, &record.channel)
            && *lock(&self.channel) != *lock(&record.channel))
            || self.group_key != lock(&record.sbn).group_key()
            || self.people != record.people_override
            || self.snooze_criteria != record.snooze_criteria
            || self.user_sentiment != record.user_sentiment
    }

    fn adjustment_changed(&self, record: &NotificationRecord) -> bool {
        self.smart_actions != record.system_generated_smart_actions
            || self.smart_replies != record.smart_replies
            || self.importance != record.importance
    }

    pub(super) fn ranking_changed(&self, record: &NotificationRecord, position: usize) -> bool {
        self.position != position
            || self.visibility != record.package_visibility
            || self.show_badge != record.show_badge
            || self.allow_bubble != record.allow_bubble
            || self.is_bubble != (lock(&record.sbn).notification.flags() & 0x1000 != 0)
            || self.common_changed(record)
            || self.suppressed_visual_effects != record.suppressed_visual_effects
            || self.adjustment_changed(record)
            || self.proposed_importance != record.proposed_importance
            || self.sensitive_content != record.sensitive_content
    }

    pub(super) fn logging_changed(&self, record: &NotificationRecord, position: usize)
        -> Result<bool, CallbackFailure> {
        Ok(self.position != position
            || self.common_changed(record)
            || self.adjustment_changed(record)
            || !record.ranking_score_matches(self.ranking_score)
            || self.is_conversation != FilteringRecord::is_conversation(record)?
            || self.proposed_importance != record.proposed_importance
            || self.sensitive_content != record.sensitive_content)
    }
}

impl NotificationRecord {
    pub(in crate::notification_manager_service) fn can_bubble(&self) -> bool { self.allow_bubble }
    pub(in crate::notification_manager_service) fn set_allow_bubble(&mut self, value: bool) { self.allow_bubble = value; }
    pub(in crate::notification_manager_service) fn set_shortcut_info(&mut self, value: DeferredShortcutInfo) { self.shortcut_info = value; }

    pub(in crate::notification_manager_service) fn set_interruptive(record: &Arc<Mutex<Self>>, interruptive: bool)
        -> Result<(), CallbackFailure> {
        lock(record).interruptive = interruptive;
        let now = native_system_time::current_time_millis();
        {
            let mut record = lock(record);
            if interruptive { record.interruption_time_ms = now; }
        }
        if interruptive {
            let mut log = Self::item_log_maker(record)?;
            let duration = now.wrapping_sub(lock(record).interruption_time_ms) as i32;
            log.set_category(1501).set_type(1).add_tagged_data(1500,
                Some(native_framework::native_metrics_logger_client::LogValue::Int32(duration)));
            let original = |error| unsafe { CallbackFailure::from_uncaught(
                native_framework::native_metrics_logger_client::into_uncaught(error)) };
            native_framework::native_metrics_logger_client::MetricsLogger::action(&mut log).map_err(original)?;
            let duration = now.wrapping_sub(lock(record).interruption_time_ms) as i32;
            native_framework::native_metrics_logger_client::MetricsLogger::histogram("note_interruptive", duration)
                .map_err(original)?;
        }
        Ok(())
    }

    pub(in crate::notification_manager_service) fn set_audibly_alerted(&mut self, alerted: bool) {
        self.last_audibly_alerted_ms = if alerted { native_system_time::current_time_millis() }
            else { -1 };
    }
    pub(in crate::notification_manager_service) fn set_app_importance_locked(&mut self, locked: bool) {
        self.is_app_importance_locked = locked;
        if lock(&self.channel).user_locked_fields & USER_LOCKED_IMPORTANCE != 0 || locked {
            self.user_sentiment = 1;
        }
    }
    pub(in crate::notification_manager_service) fn is_app_importance_locked(&self) -> bool {
        self.is_app_importance_locked
    }
    pub(in crate::notification_manager_service) fn set_importance_fixed(&mut self, fixed: bool) { self.importance_fixed = fixed; }
    pub(in crate::notification_manager_service) fn set_package_priority(&mut self, priority: i32) { self.package_priority = priority; }
    pub(in crate::notification_manager_service) fn set_package_visibility(&mut self, visibility: i32) { self.package_visibility = visibility; }
    pub(in crate::notification_manager_service) fn set_show_badge(&mut self, badge: bool) { self.show_badge = badge; }
    pub(in crate::notification_manager_service) fn intercepted(&self) -> bool { self.intercept }
    pub(in crate::notification_manager_service) fn suppressed_visual_effects(&self) -> i32 { self.suppressed_visual_effects }
    pub(in crate::notification_manager_service) fn set_intercepted(&mut self, intercepted: bool, effects: i32) {
        self.intercept = intercepted;
        self.intercept_set = true;
        self.suppressed_visual_effects = effects;
    }
    pub(in crate::notification_manager_service) fn set_criticality(&mut self, criticality: i32) { self.criticality = criticality; }
    pub(in crate::notification_manager_service) fn set_recently_intrusive(&mut self, intrusive: bool, now: i64) {
        self.recently_intrusive = intrusive;
        if intrusive { self.last_intrusive_ms = now; }
    }

    pub(in crate::notification_manager_service) fn copy_ranking_information(&mut self, previous: &Self) {
        self.contact_affinity = previous.contact_affinity;
        self.recently_intrusive = previous.recently_intrusive;
        self.package_priority = previous.package_priority;
        self.package_visibility = previous.package_visibility;
        self.intercept = previous.intercept;
        self.hidden = previous.hidden;
        let notification = lock(&self.sbn).notification.clone();
        self.ranking_time_ms = Self::ranking_time(notification.snapshot().when_millis,
            previous.ranking_time_ms, lock(&self.sbn).post_time_millis);
        self.creation_time_ms = previous.creation_time_ms;
        self.visible_since_ms = previous.visible_since_ms;
        let override_group = lock(&previous.sbn).override_group_key.clone();
        if override_group.is_some() && !lock(&self.sbn).is_app_group() {
            lock(&self.sbn).set_override_group_key(override_group);
        }
    }

    pub(in crate::notification_manager_service) fn update_channel(&mut self, channel: Option<Arc<Mutex<NotificationChannel>>>)
        -> Result<(), CallbackFailure> {
        if let Some(channel) = channel {
            self.channel = channel;
            self.calculate_importance()?;
            if lock(&self.channel).user_locked_fields & USER_LOCKED_IMPORTANCE != 0
                || self.is_app_importance_locked { self.user_sentiment = 1; }
        }
        Ok(())
    }
    pub(in crate::notification_manager_service) fn ranking_score(&self) -> f32 { self.ranking_score }
    pub(in crate::notification_manager_service) fn contact_affinity(&self) -> f32 { self.contact_affinity }
    pub(in crate::notification_manager_service) fn package_priority(&self) -> i32 { self.package_priority }

    pub(in crate::notification_manager_service) fn ranking_score_matches(&self, score: f32) -> bool {
        // Original float subtraction precedes promotion to Math.abs(double) comparison.
        f64::from((self.ranking_score - score).abs()) < 0.0001
    }

    pub(in crate::notification_manager_service) fn assistant_importance(&self) -> i32 { self.assistant_importance }

    pub(in crate::notification_manager_service) fn adjustment_issuer(&self) -> Option<&[u16]> {
        self.adjustment_issuer.as_deref()
    }

    pub(in crate::notification_manager_service) fn people_override(&self) -> Option<&[Option<Vec<u16>>]> {
        self.people_override.as_deref()
    }

    pub(in crate::notification_manager_service) fn set_contact_affinity(&mut self, affinity: f32) { self.contact_affinity = affinity; }
    /// Listener filtering evaluates the Record's type before consulting user/profile access.
    /// The reached PRE_BOOT Builder supplies a complete, non-Messaging style. Unknown style
    /// producers cannot be treated as an ordinary alerting/silent notification.
    pub(in crate::notification_manager_service) fn notification_type(&self) -> Result<i32, CallbackFailure> {
        let fields = lock(&self.sbn).notification.snapshot();
        if !fields.style_complete {
            return Err(unsupported("NotificationRecord conversation style producer"));
        }
        if fields.messaging_style {
            return Err(unsupported("NotificationRecord MessagingStyle conversation inputs"));
        }
        const IMPORTANCE_DEFAULT: i32 = 3;
        const FLAG_FILTER_TYPE_ALERTING: i32 = 2;
        const FLAG_FILTER_TYPE_SILENT: i32 = 4;
        Ok(if self.importance >= IMPORTANCE_DEFAULT {
            FLAG_FILTER_TYPE_ALERTING
        } else {
            FLAG_FILTER_TYPE_SILENT
        })
    }

    /// NMS `Ranking.populate` reads this same mutable Record after the caller's real removals.
    /// Do not substitute an empty Ranking when another posted Record remains visible.
    pub(in crate::notification_manager_service) fn ranking_fields(&self, rank: i32)
        -> Result<NativeRankingFields, CallbackFailure> {
        let is_conversation = FilteringRecord::is_conversation(self)?;
        let sbn = lock(&self.sbn);
        let flags = sbn.notification.flags();
        let explanation = match self.importance_explanation {
            ImportanceExplanation::App | ImportanceExplanation::AppPreChannels => "app",
            ImportanceExplanation::User => "user",
            ImportanceExplanation::Assistant => "asst",
            ImportanceExplanation::System => "system",
        };
        Ok(NativeRankingFields {
            key: sbn.key().to_vec(), rank, matches_interruption_filter: !self.intercept,
            visibility_override: self.package_visibility,
            suppressed_visual_effects: self.suppressed_visual_effects,
            importance: self.importance,
            importance_explanation: Some(NativeCharSequence::Plain(explanation.to_utf16_vec())),
            override_group_key: sbn.override_group_key.clone(),
            channel: Some(native_framework::native_notification_channel::as_sdk(self.channel.clone())),
            override_people: self.people_override.clone(), snooze_criteria: self.snooze_criteria.clone(),
            show_badge: self.show_badge, user_sentiment: self.user_sentiment, hidden: self.hidden,
            last_audibly_alerted_ms: self.last_audibly_alerted_ms,
            noisy: self.sound.is_some() || self.vibration.is_some(),
            smart_actions: self.system_generated_smart_actions, smart_replies: self.smart_replies.clone(),
            can_bubble: self.allow_bubble, is_text_changed: self.text_changed, is_conversation,
            shortcut_info: self.shortcut_info,
            ranking_adjustment: if self.ranking_score == 0.0 { 0 } else if self.ranking_score > 0.0 { 1 } else { -1 },
            is_bubble: flags & 0x1000 != 0, proposed_importance: self.proposed_importance,
            sensitive_content: self.sensitive_content,
        })
    }

    pub(in crate::notification_manager_service) fn lifespan_ms(&self, now: i64) -> i32 { now.wrapping_sub(self.creation_time_ms) as i32 }
    pub(in crate::notification_manager_service) fn freshness_ms(&self, now: i64) -> i32 { now.wrapping_sub(self.update_time_ms) as i32 }
    pub(in crate::notification_manager_service) fn exposure_ms(&self, now: i64) -> i32 {
        if self.visible_since_ms == 0 { 0 } else { now.wrapping_sub(self.visible_since_ms) as i32 }
    }

    /// Original getItemLogMaker samples its own wall clock, distinct from the EventLog sample.
    pub(in crate::notification_manager_service) fn item_log_maker(record: &Arc<Mutex<Self>>) -> Result<native_framework::native_metrics_logger_client::LogMaker, CallbackFailure> {
        use native_framework::native_metrics_logger_client::LogValue;
        let now = native_system_time::current_time_millis();
        // Each SBN getter remains a live read at its original point. In particular, a huge
        // tag's Log output precedes group/Notification reads, with no added value mutex held.
        let sbn = lock(record).sbn.clone();
        let mut lm = native_framework::native_status_bar_notification_log_maker::get_log_maker(&sbn)?;
        let code = |value| match value {
            ImportanceExplanation::App => 1, ImportanceExplanation::User => 2,
            ImportanceExplanation::Assistant => 3, ImportanceExplanation::System => 4,
            ImportanceExplanation::AppPreChannels => 5,
        };
        let tags = {
            let r = lock(record);
            let mut tags = vec![(858, r.importance), (793, r.lifespan_ms(now)),
                (795, r.freshness_ms(now)), (794, r.exposure_ms(now)),
                (1500, now.wrapping_sub(r.interruption_time_ms) as i32),
                (1688, code(r.importance_explanation))];
            if matches!(r.importance_explanation, ImportanceExplanation::Assistant | ImportanceExplanation::System)
                && r.usage_stats.natural_importance != -1000 {
                tags.push((1690, code(r.initial_importance_explanation)));
                tags.push((1689, r.usage_stats.natural_importance));
            }
            if r.assistant_importance != -1000 { tags.push((1691, r.assistant_importance)); }
            if let Some(issuer) = &r.adjustment_issuer {
                tags.push((1742, issuer.iter().fold(0_i32, |hash, unit|
                    hash.wrapping_mul(31).wrapping_add(i32::from(*unit)))));
            }
            tags
        };
        for (tag, value) in tags { lm.add_tagged_data(tag, Some(LogValue::Int32(value))); }
        lm.set_category(128);
        Ok(lm)
    }

    /// `cancelNotificationLocked` records OTHER only when the notification has not already
    /// supplied a user-dismissal surface; an earlier shade/peek dismissal must survive.
    pub(in crate::notification_manager_service) fn mark_cancel_dismissal_surface(&mut self) {
        if self.notification_stats.dismissal_surface() == -1 {
            self.notification_stats.set_dismissal_surface(0);
        }
    }

    fn calculate_initial_importance(
        sbn: &Arc<Mutex<StatusBarNotification>>,
        channel: &Arc<Mutex<NotificationChannel>>,
        notification: &NotificationFields,
        pre_channels: bool,
        noisy: bool,
    ) -> Result<(i32, i32, ImportanceExplanation), CallbackFailure> {
        let channel = lock(channel);
        let importance = channel.importance;
        let user_set = channel.user_locked_fields & USER_LOCKED_IMPORTANCE != 0;
        let explanation = if user_set {
            ImportanceExplanation::User
        } else {
            ImportanceExplanation::App
        };
        let priority = if notification.flags & FLAG_HIGH_PRIORITY != 0 {
            2
        } else {
            notification.priority
        };
        let priority = priority.clamp(-2, 2);
        lock(sbn).notification.set_priority(priority);
        let mut requested = match priority {
            -2 => 1,
            -1 => 2,
            1 | 2 => 4,
            _ => 3,
        };
        // SingleNotificationStats.requestedImportance is sampled before the legacy
        // noisy/full-screen overrides that choose the final pre-channel importance.
        let stats_requested = requested;
        if pre_channels && (importance == -1000 || !user_set) {
            if !noisy && requested > 2 {
                requested = 2;
            }
            if noisy && requested < 3 {
                requested = 3;
            }
            if notification.full_screen_intent.is_some() {
                requested = 4;
            }
            return Ok((
                requested,
                stats_requested,
                ImportanceExplanation::AppPreChannels,
            ));
        }
        Ok((importance, stats_requested, explanation))
    }

    /// Called only after NMS checked the Assistant token under mNotificationLock. The reached
    /// ExtServices value is `new Bundle()` with zero keys; later typed signal producers must be
    /// paired before this method accepts nonempty signals rather than silently ignoring them.
    pub(in crate::notification_manager_service) fn apply_empty_assistant_adjustment(
        &mut self,
        adjustment: Arc<AssistantAdjustment>,
    ) -> Result<(), CallbackFailure> {
        Self::check_empty_adjustment(&adjustment)?;
        // Original applyAdjustment: setDefusable, iterate/remove disallowed keys, then add.
        // For a nonnull empty Bundle both loops have zero iterations, but the Adjustment is
        // still appended and consumed by applyAdjustments, rather than skipped at ingress.
        lock(&self.adjustments).push(RecordAdjustment::Assistant(adjustment));
        self.apply_adjustments()?;
        self.calculate_importance()
    }

    /// Posted-record branch of `applyAdjustmentsFromAssistant`: record the same Adjustment,
    /// defer its application to the RankingHandler sort and mark logging pending. The empty
    /// Bundle does not make that asynchronous sort optional.
    pub(in crate::notification_manager_service) fn queue_empty_assistant_adjustment(
        &mut self,
        adjustment: Arc<AssistantAdjustment>,
    ) -> Result<(), CallbackFailure> {
        Self::check_empty_adjustment(&adjustment)?;
        lock(&self.adjustments).push(RecordAdjustment::Assistant(adjustment));
        self._retained_pending_log_update = true;
        Ok(())
    }

    pub(in crate::notification_manager_service) fn queue_auto_group_adjustment(&mut self, group: Option<Vec<u16>>) {
        lock(&self.adjustments).push(RecordAdjustment::AutoGroup(group));
        self._retained_pending_log_update = true;
    }

    fn check_empty_adjustment(adjustment: &AssistantAdjustment) -> Result<(), CallbackFailure> {
        match adjustment.signal_keys.as_ref() {
            Some(keys) if keys.is_empty() => Ok(()),
            Some(_) => Err(unsupported("nonempty Assistant Adjustment signals")),
            None => Err(unsupported("null Assistant Adjustment signals")),
        }
    }

    pub(in crate::notification_manager_service) fn apply_adjustments(&mut self) -> Result<(), CallbackFailure> {
        let mut pending = lock(&self.adjustments);
        for adjustment in pending.iter() {
            match adjustment {
                RecordAdjustment::Assistant(adjustment) => Self::check_empty_adjustment(adjustment)?,
                RecordAdjustment::AutoGroup(group) => {
                    let mut sbn = lock(&self.sbn);
                    sbn.set_override_group_key(group.clone());
                    crate::native_server_notification_event_log::write_notification_group_adjustment(
                        sbn.key(), group.as_deref());
                }
            }
        }
        pending.clear();
        Ok(())
    }

    pub(in crate::notification_manager_service) fn calculate_importance(&mut self) -> Result<(), CallbackFailure> {
        let fields = lock(&self.sbn).notification.snapshot();
        let (initial_importance, requested, mut explanation) = Self::calculate_initial_importance(
            &self.sbn,
            &self.channel,
            &fields,
            self.pre_channels_notification,
            self.sound.is_some() || self.vibration.is_some(),
        )?;
        let initial_explanation = explanation;
        let mut importance = initial_importance;
        let user_set = lock(&self.channel).user_locked_fields & USER_LOCKED_IMPORTANCE != 0;
        if !user_set && self.assistant_importance != -1000 && !self.importance_fixed {
            importance = self.assistant_importance;
            explanation = ImportanceExplanation::Assistant;
        }
        if self.system_importance != -1000 {
            importance = self.system_importance;
            explanation = ImportanceExplanation::System;
        }
        self.initial_importance_explanation = initial_explanation;
        self.importance = importance;
        self._retained_requested_importance = requested;
        self.importance_explanation = explanation;
        self.usage_stats._retained_requested_importance = requested;
        self.usage_stats._retained_is_noisy = self.sound.is_some() || self.vibration.is_some();
        self.usage_stats.natural_importance = initial_importance;
        Ok(())
    }

    pub(in crate::notification_manager_service) fn is_recently_intrusive(&self) -> bool {
        self.recently_intrusive
    }

    pub(in crate::notification_manager_service) fn criticality(&self) -> i32 {
        self.criticality
    }

    pub(in crate::notification_manager_service) fn set_authoritative_rank(&mut self, rank: i32) {
        self.authoritative_rank = rank;
    }

    pub(in crate::notification_manager_service) fn authoritative_rank(&self) -> i32 {
        self.authoritative_rank
    }

    pub(in crate::notification_manager_service) fn set_global_sort_key(&mut self, key: Option<Vec<u16>>) {
        self.global_sort_key = key;
    }

    pub(in crate::notification_manager_service) fn global_sort_key(&self) -> Option<&[u16]> {
        self.global_sort_key.as_deref()
    }

    pub(in crate::notification_manager_service) fn is_group_summary(&self) -> bool {
        let fields = lock(&self.sbn).notification.snapshot();
        fields.group_key.is_some() && fields.flags & 0x200 != 0
    }

    pub(in crate::notification_manager_service) fn sort_key(&self) -> Option<Vec<u16>> {
        lock(&self.sbn).notification.snapshot().sort_key
    }

    pub(in crate::notification_manager_service) fn group_key(&self) -> Vec<u16> {
        lock(&self.sbn).group_key().to_vec()
    }

}

/// ZenModeFiltering reads the same live Record under NMS's notification lock. The OFF decision
/// short-circuits before any of these getters; a reached unpaired non-OFF producer stays an
/// explicit error rather than a default that changes DND behavior.
impl FilteringRecord for NotificationRecord {
    fn sbn(&self) -> Arc<Mutex<StatusBarNotification>> {
        self.sbn.clone()
    }

    fn criticality(&self) -> Result<i32, CallbackFailure> {
        Ok(self.criticality)
    }

    fn package_priority(&self) -> Result<i32, CallbackFailure> {
        Ok(self.package_priority)
    }

    fn audio_usage(&self) -> Result<Option<i32>, CallbackFailure> {
        Ok(Some(self.attributes.usage()))
    }

    fn is_conversation(&self) -> Result<bool, CallbackFailure> {
        if lock(&self.channel).demoted || self.app_demoted_from_conversation {
            return Ok(false);
        }
        let fields = lock(&self.sbn).notification.snapshot();
        if !fields.style_complete {
            return Err(unsupported("NotificationRecord conversation style producer"));
        }
        if !fields.messaging_style {
            return Ok(self.package_allowed_as_conversation && self.target_sdk_version < 30
                && fields.category.as_deref() == Some("msg"));
        }
        Err(unsupported("NotificationRecord MessagingStyle conversation inputs"))
    }

    fn channel_is_important_conversation(&self) -> Result<bool, CallbackFailure> {
        Ok(lock(&self.channel).important_conversation)
    }

    fn default_phone_app(
        &self,
        context: &NativeApplicationContext,
    ) -> Result<Option<native_framework::native_intent::Utf16ComponentName>, CallbackFailure> {
        query_default_phone_app(context)
    }

    fn contact_affinity(&self) -> Result<f32, CallbackFailure> {
        Ok(self.contact_affinity)
    }

    fn intercepted_state(&self) -> (bool, bool) {
        (self.intercept_set, self.intercept)
    }

    fn warn_unknown_audience_source(&self, source: i32) {
        native_framework::native_log_output::warning(
            native_framework::native_log_output::SYSTEM,
            "ZenModeFiltering",
            &format!("Encountered unknown source: {source}"),
        );
    }
}

pub(in crate::notification_manager_service) fn query_default_phone_app(context: &NativeApplicationContext)
    -> Result<Option<native_framework::native_intent::Utf16ComponentName>, CallbackFailure> {
    match context.telecom_manager()
        .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)? {
        Some(manager) => manager.get_default_phone_app(),
        None => Ok(None),
    }
}
