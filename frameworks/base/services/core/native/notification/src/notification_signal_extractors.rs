// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The eleven configured `NotificationSignalExtractor` slots of NMS's one RankingHelper.
//! Construction retains original resource queries, Context references and observer owners.
//! Processing reads the same Record/Preferences/Zen objects from the admitted post path.
//! Future payloads fail at their reached getter, not before the constructor or early returns.

use crate::notification_manager_service::notification_usage_stats::NotificationUsageStats;
use crate::notification_manager_service::preferences_helper::PreferencesHelper;
use crate::notification_manager_service::validate_notification_people::ValidateNotificationPeople;
use crate::native_zen_mode_helper::ZenModeHelper;
use native_framework::native_content_settings_client::NativeSettingsIntClient;
use native_framework::native_context_impl::{NativeApplicationContext, NativeContextActivityManager,
    NativeContextDevicePolicyManager};
use native_framework::native_handler_runtime::CallbackFailure;
use std::sync::Arc;
use std::sync::Mutex;
use crate::notification_manager_service::notification_record::NotificationRecord;

use crate::notification_manager_service::resource_ids::service as ids;

fn unsupported(what: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, what))
}

fn from_status(error: binder::Status) -> CallbackFailure {
    native_framework::native_binder_death::failure::status_to_callback_failure(error)
}

pub(in crate::notification_manager_service) struct BubbleExtractor {
    // `initialize` reads Context's cached ActivityManager, then Resources.getSystem boolean.
    _activity_manager: NativeContextActivityManager,
    _retained_supports_bubble: bool,
    // Original NMS injects its actual ShortcutHelper after RankingHelper construction. Only
    // nonnull identity is read before BubbleMetadata's early null return on this PRE_BOOT post;
    // the unpaired nonnull metadata branch cannot treat this opaque handle as a lookup result.
    shortcut_helper: Mutex<Option<Arc<crate::notification_manager_service::shortcut_helper::ShortcutHelper>>>,
}

pub(in crate::notification_manager_service) enum SignalExtractor {
    Channel,
    Adjustment,
    Bubble { _retained_bubble: BubbleExtractor },
    People { _retained_people: ValidateNotificationPeople },
    Priority,
    Zen,
    Importance,
    Intrusiveness,
    Visibility { _retained_device_policy: Option<NativeContextDevicePolicyManager> },
    Badge,
    Critical { _retained_supports_critical: bool },
}

impl SignalExtractor {
    pub(in crate::notification_manager_service) fn set_shortcut_helper(&self, helper: &Arc<crate::notification_manager_service::shortcut_helper::ShortcutHelper>) {
        if let Self::Bubble { _retained_bubble: bubble } = self {
            *bubble.shortcut_helper.lock().unwrap_or_else(|error| error.into_inner()) = Some(helper.clone());
        }
    }
    pub(in crate::notification_manager_service) fn process(&self, record: &Arc<Mutex<NotificationRecord>>,
        preferences: &PreferencesHelper, zen: &ZenModeHelper) -> Result<(), CallbackFailure> {
        fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
            value.lock().unwrap_or_else(|error| error.into_inner())
        }
        let source = lock(record).sbn.clone();
        let notification = lock(&source).notification.clone();
        match self {
            Self::Channel => {
                let package = lock(&source).package_name.clone();
                let uid = lock(&source).uid;
                let channel_id = lock(&lock(record).channel).id.clone();
                // Conversation lookup falls back to its actual parent channel only when the
                // shortcut is null. A known present shortcut is not a fabricated null value.
                if notification.snapshot().shortcut_id.is_some() {
                    return Err(unsupported("NotificationChannelExtractor conversation lookup is unpaired"));
                }
                let channel_id = channel_id.map(|value| String::from_utf16(&value))
                    .transpose().map_err(CallbackFailure::new)?;
                let channel = preferences.get_notification_channel(&package, uid,
                    channel_id.as_deref(), false).map_err(CallbackFailure::from_boxed)?;
                lock(record).update_channel(channel)?;
            }
            Self::Adjustment => lock(record).apply_adjustments()?,
            Self::Bubble { _retained_bubble: bubble } => {
                // Original injected ShortcutHelper is null until its actual phase-500 writer.
                if lock(&bubble.shortcut_helper).is_none() { return Ok(()); }
                let fields = notification.snapshot();
                if fields.bubble_metadata_present {
                    return Err(unsupported("BubbleExtractor nonempty BubbleMetadata remains unpaired"));
                }
                // Absent metadata makes canPresentAsBubble false before ActivityManager,
                // conversation and shortcut reads. The two preference queries still occur.
                let (package, uid, user) = { let source = lock(&source);
                    (source.package_name.clone(), source.uid, source.user_id) };
                let _user_enabled = preferences.bubbles_enabled_for_user(user)?;
                let _app_preference = preferences.bubble_preference(&package, uid)
                    .map_err(CallbackFailure::from_boxed)?;
                lock(record).set_allow_bubble(false);
                notification.set_flags(fields.flags & !0x1000);
            }
            Self::People { _retained_people: people } => people.process(record)?,
            Self::Priority => {
                let bypass = lock(&lock(record).channel).bypass_dnd;
                lock(record).set_package_priority(if bypass { 2 } else { 0 });
            }
            Self::Zen => {
                let intercepted = zen.should_intercept(&crate::notification_manager_service::notification_record::RecordFilteringView(record))?;
                let effects = if intercepted { zen.consolidated_policy().suppressed_visual_effects }
                    else { 0 };
                lock(record).set_intercepted(intercepted, effects);
            }
            Self::Importance => lock(record).calculate_importance()?,
            Self::Intrusiveness => {
                let now = crate::notification_manager_service::service::wall_time_millis();
                let (freshness, importance) = {
                    let record = lock(record); (record.freshness_ms(now), record.importance)
                };
                if freshness < 10_000 && importance >= 3 {
                    let sound = lock(record).sound.clone();
                    if sound.as_ref().map_or(false, |sound| !sound.as_utf16().is_empty()) {
                        lock(record).set_recently_intrusive(true, crate::notification_manager_service::service::wall_time_millis());
                    }
                    if lock(record).vibration.is_some() {
                        lock(record).set_recently_intrusive(true, crate::notification_manager_service::service::wall_time_millis());
                    }
                    if notification.snapshot().full_screen_intent.is_some() {
                        lock(record).set_recently_intrusive(true, crate::notification_manager_service::service::wall_time_millis());
                    }
                }
                if lock(record).is_recently_intrusive() {
                    return Err(unsupported("Intrusiveness actual 10000ms RankingReconsideration is unpaired"));
                }
            }
            Self::Visibility { _retained_device_policy: dpm } => {
                let user = lock(&source).user_id;
                if user == -1 {
                    let visibility = lock(&lock(record).channel).lockscreen_visibility;
                    lock(record).set_package_visibility(visibility);
                    return Ok(());
                }
                // Java evaluates each independent preference/DPM/channel declaration even
                // if an earlier Boolean is false. Do not combine or snapshot the two queries.
                let user_can_show = preferences.can_show_notifications_on_lockscreen(user);
                let dpm = match dpm {
                    None => return Err(crate::notification_manager_service::notification_record::runtime_exception(
                        binder::ExceptionCode::NULL_POINTER, "java.lang.NullPointerException",
                        "DevicePolicyManager")),
                    Some(dpm) => dpm,
                };
                let dpm_can_show = dpm.keyguard_disabled_features(user)? & 4 == 0;
                let channel_can_show = lock(&lock(record).channel).lockscreen_visibility != -1;
                if !user_can_show || !dpm_can_show || !channel_can_show {
                    lock(record).set_package_visibility(-1);
                } else {
                    let user_can_show_contents =
                        preferences.can_show_private_notifications_on_lock_screen(user);
                    let dpm_can_show_contents = dpm.keyguard_disabled_features(user)? & 8 == 0;
                    let channel_can_show_contents =
                        lock(&lock(record).channel).lockscreen_visibility != 0;
                    lock(record).set_package_visibility(
                        if !user_can_show_contents || !dpm_can_show_contents
                            || !channel_can_show_contents { 0 } else { -1000 });
                }
            }
            Self::Badge => {
                let user_wants = preferences.badging_enabled(lock(&source).user_id)?;
                let package = lock(&source).package_name.clone();
                let uid = lock(&source).uid;
                let app_can_show = preferences.can_show_badge(&package, uid)
                    .map_err(CallbackFailure::from_boxed)?;
                let show = user_wants && app_can_show && lock(&lock(record).channel).show_badge;
                lock(record).set_show_badge(show);
                let (intercepted, effects) = {
                    let record = lock(record); (record.intercepted(), record.suppressed_visual_effects())
                };
                if intercepted && effects & 64 != 0 {
                    lock(record).set_show_badge(false);
                }
                if notification.snapshot().bubble_metadata_present {
                    return Err(unsupported("BadgeExtractor BubbleMetadata.isNotificationSuppressed value is unpaired"));
                }
                if preferences.media_notification_filtering_enabled() {
                    let fields = notification.snapshot();
                    if fields.media_style || fields.has_media_session {
                        lock(record).set_show_badge(false);
                    }
                }
            }
            Self::Critical { _retained_supports_critical: supports } => {
                if !supports { return Ok(()); }
                let criticality = match notification.category().as_deref() {
                    Some("car_emergency") => 0, Some("car_warning") => 1, _ => 2,
                };
                lock(record).set_criticality(criticality);
            }
        }
        Ok(())
    }
    /// Original configured class lookup. Java class loading/reflective instantiation are VM
    /// shape; recognized extractors retain their own original initialization side effects.
    /// An unknown class leaves its array slot null after the original warning.
    pub(in crate::notification_manager_service) fn initialize(
        class_name: &str,
        context: &NativeApplicationContext,
        settings: &NativeSettingsIntClient,
        _preferences: &Arc<PreferencesHelper>,
        _zen: &Arc<ZenModeHelper>,
        _usage: &Arc<NotificationUsageStats>,
    ) -> Result<Option<Self>, CallbackFailure> {
        let simple = class_name.rsplit('.').next().unwrap_or(class_name);
        let extractor = match simple {
            "NotificationChannelExtractor" => Self::Channel,
            "NotificationAdjustmentExtractor" => Self::Adjustment,
            "BubbleExtractor" => {
                let activity_manager = context.activity_manager().map_err(from_status)?;
                let _retained_supports_bubble = native_framework::native_system_resources_client::system_boolean_classified(
                    ids::CONFIG_SUPPORTSBUBBLE,
                )
                .map_err(crate::notification_manager_service::notification_record::resource_failure)?;
                Self::Bubble { _retained_bubble: BubbleExtractor {
                    _activity_manager: activity_manager,
                    _retained_supports_bubble,
                    shortcut_helper: Mutex::new(None),
                } }
            }
            "ValidateNotificationPeople" => {
                Self::People { _retained_people: ValidateNotificationPeople::new(
                    context.clone(), settings, _usage.clone())? }
            }
            "PriorityExtractor" => Self::Priority,
            "ZenModeExtractor" => Self::Zen,
            "ImportanceExtractor" => Self::Importance,
            "NotificationIntrusivenessExtractor" => Self::Intrusiveness,
            "VisibilityExtractor" => Self::Visibility {
                _retained_device_policy: context.device_policy_manager().map_err(from_status)?,
            },
            "BadgeExtractor" => Self::Badge,
            "CriticalNotificationExtractor" => {
                let pm = context
                    .package_manager()
                    .map_err(from_status)?
                    .ok_or_else(|| {
                        crate::notification_manager_service::notification_record::runtime_exception(binder::ExceptionCode::NULL_POINTER,
                            "java.lang.NullPointerException", "CriticalNotificationExtractor PackageManager")
                    })?;
                let _retained_supports_critical = pm
                    .has_system_feature(Some("android.hardware.type.automotive"), 0)
                    .map_err(from_status)?;
                Self::Critical { _retained_supports_critical }
            }
            _ => {
                native_framework::native_log_output::warning(
                    native_framework::native_log_output::SYSTEM,
                    "RankingHelper",
                    &format!("Couldn't find extractor {class_name}."),
                );
                return Ok(None);
            }
        };
        Ok(Some(extractor))
    }

}
