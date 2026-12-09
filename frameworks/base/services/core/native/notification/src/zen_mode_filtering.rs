// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/notification/ZenModeFiltering.java
// Copyright (c) 2015, The Android Open Source Project

//! Original `ZenModeFiltering` decision owner. The active ZenModeHelper owns one instance;
//! its Framework messaging utility owns a separate main-Looper observer and per-user cache.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_framework::native_content_settings_client::NativeMessagingSettingsObserverClient;
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_notification_messaging_util::{MessagingError, NotificationMessagingUtil};
use native_framework::native_notification_policy::{
    Policy, ALARMS, CALLS, CONVERSATIONS, EVENTS, MEDIA, MESSAGES, REMINDERS, REPEAT_CALLERS,
    SYSTEM,
};
use native_framework::native_status_bar_notification::StatusBarNotification;
use std::sync::{Arc, Mutex};

const ZEN_OFF: i32 = 0;
const ZEN_PRIORITY: i32 = 1;
const ZEN_NONE: i32 = 2;
const ZEN_ALARMS: i32 = 3;
const CRITICALITY_NORMAL: i32 = 2;
const PRIORITY_MAX: i32 = 2;
const NOTE_ZEN_UPGRADE: i32 = 48;
const ALL_VISUAL_EFFECTS: i32 = (1 << 9) - 1;

/// The original constructor's typed failure, without replacing a Throwable with its text.
#[derive(Debug)]
pub enum FilteringInitError {
    /// Framework `NotificationMessagingUtil` construction or Content registration failed.
    Messaging(MessagingError),
}
impl std::fmt::Display for FilteringInitError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Messaging(error) => error.fmt(out),
        }
    }
}
impl std::error::Error for FilteringInitError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Messaging(error) => Some(error),
        }
    }
}
impl FilteringInitError {
    /// Retain the Framework utility's original Content/Binder/Callback error lease.
    pub fn into_callback_failure(self) -> CallbackFailure {
        match self {
            Self::Messaging(error) => error.into_callback_failure(),
        }
    }
}

/// An original producer failed, or a nonzero-Zen producer has not yet been paired.
#[derive(Debug)]
pub enum FilteringError {
    /// The original Record or Context operation's retained exception/cause.
    Producer(CallbackFailure),
    /// The Framework utility's retained Content, Binder, or Settings exception/cause.
    Messaging(MessagingError),
    /// Original ZenLog class initialization or ring failure, kept as its own producer.
    Log(crate::native_zen_log::ZenLogError),
    /// A real producer is absent; never interpret this as `false` or as successful filtering.
    MissingProducer(&'static str),
}
impl std::fmt::Display for FilteringError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Producer(error) => write!(out, "ZenModeFiltering producer: {error}"),
            Self::Messaging(error) => write!(out, "ZenModeFiltering messaging: {error}"),
            Self::Log(error) => write!(out, "ZenModeFiltering ZenLog: {error}"),
            Self::MissingProducer(name) => {
                write!(out, "ZenModeFiltering producer unavailable: {name}")
            }
        }
    }
}
impl std::error::Error for FilteringError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Producer(error) => Some(error),
            Self::Messaging(error) => Some(error),
            Self::Log(error) => Some(error),
            Self::MissingProducer(_) => None,
        }
    }
}
impl FilteringError {
    /// Preserve original producer leases; an unpaired branch retains its explicit Native
    /// diagnostic instead of acquiring a fabricated Java exception class or success value.
    pub fn into_callback_failure(self) -> CallbackFailure {
        match self {
            Self::Producer(error) => error,
            Self::Messaging(error) => error.into_callback_failure(),
            Self::Log(error) => CallbackFailure::new(error),
            error @ Self::MissingProducer(_) => CallbackFailure::new(error),
        }
    }
}

/// Narrow, lazy view of the same NMS `NotificationRecord`, not a copied record authority.
/// Every method is called at its original decision point under NMS's mNotificationLock.
pub trait FilteringRecord {
    /// The exact StatusBarNotification retained by the record.
    fn sbn(&self) -> Arc<Mutex<StatusBarNotification>>;
    /// CriticalNotificationExtractor result; zero is most critical.
    fn criticality(&self) -> Result<i32, CallbackFailure>;
    /// NotificationRecord.mPackagePriority after ranking extractors.
    fn package_priority(&self) -> Result<i32, CallbackFailure>;
    /// NotificationRecord.mAttributes usage, null only if the original attribute is null.
    fn audio_usage(&self) -> Result<Option<i32>, CallbackFailure>;
    /// Original NotificationRecord.isConversation, including channel and target-SDK rules.
    fn is_conversation(&self) -> Result<bool, CallbackFailure>;
    /// Original `record.getChannel().isImportantConversation()` after isConversation.
    fn channel_is_important_conversation(&self) -> Result<bool, CallbackFailure>;
    /// Original lazy Context TelecomManager.getDefaultPhoneApp producer; a null result is
    /// deliberately not cached by ZenModeFiltering and is queried again on the next call.
    fn default_phone_app(
        &self,
        context: &NativeApplicationContext,
    ) -> Result<Option<native_framework::native_intent::Utf16ComponentName>, CallbackFailure>;
    /// Original Record contact affinity after people validation.
    fn contact_affinity(&self) -> Result<f32, CallbackFailure>;
    /// Original intercepted state, used only for ZenLog's first/change-only trace gate.
    fn intercepted_state(&self) -> (bool, bool);
    /// Original Slog warning for a policy sender source outside ZenModeConfig's three values.
    fn warn_unknown_audience_source(&self, source: i32);
}

/// Filtering instance retained by the active ZenModeHelper, separate from its Record state.
pub struct ZenModeFiltering {
    context: NativeApplicationContext,
    messaging: Arc<NotificationMessagingUtil>,
    default_phone_package: Mutex<Option<native_framework::native_intent::Utf16ComponentName>>,
}

impl ZenModeFiltering {
    /// Original constructor: retain Context and create/register its own messaging observer.
    /// It does not prefetch Telecom, Contacts, Settings.Secure's SMS value, or a Zen mode.
    pub fn new(
        context: NativeApplicationContext,
        settings: NativeMessagingSettingsObserverClient,
    ) -> Result<Arc<Self>, FilteringInitError> {
        let messaging = NotificationMessagingUtil::new(context.clone(), settings)
            .map_err(FilteringInitError::Messaging)?;
        Ok(Arc::new(Self {
            context,
            messaging,
            default_phone_package: Mutex::new(None),
        }))
    }

    /// Original `shouldIntercept` branch order. Mode zero returns before any Record/Policy
    /// read; nonzero modes retain their lazy producers and never substitute a default value.
    pub fn should_intercept(
        &self,
        zen: i32,
        policy: &Policy,
        record: &dyn FilteringRecord,
    ) -> Result<bool, FilteringError> {
        if zen == ZEN_OFF {
            return Ok(false);
        }
        if record.criticality().map_err(FilteringError::Producer)? < CRITICALITY_NORMAL {
            return self.decision(record, false, "criticalNotification");
        }
        if policy.suppressed_visual_effects & ALL_VISUAL_EFFECTS == ALL_VISUAL_EFFECTS {
            let sbn = record.sbn();
            let sbn = lock(&sbn);
            if sbn.package_name == "android" && sbn.id == NOTE_ZEN_UPGRADE {
                return self.decision(record, false, "systemDndChangedNotification");
            }
        }
        match zen {
            ZEN_NONE => self.decision(record, true, "none"),
            ZEN_ALARMS => {
                if self.is_alarm(record)? {
                    self.decision(record, false, "alarm")
                } else {
                    self.decision(record, true, "alarmsOnly")
                }
            }
            ZEN_PRIORITY => self.priority_intercept(policy, record),
            _ => self.decision(record, false, "unknownZenMode"),
        }
    }

    fn priority_intercept(
        &self,
        policy: &Policy,
        record: &dyn FilteringRecord,
    ) -> Result<bool, FilteringError> {
        if record
            .package_priority()
            .map_err(FilteringError::Producer)?
            == PRIORITY_MAX
        {
            return self.decision(record, false, "priorityApp");
        }
        if self.is_alarm(record)? {
            return self.decision(
                record,
                policy.priority_categories & ALARMS == 0,
                if policy.priority_categories & ALARMS == 0 {
                    "!allowAlarms"
                } else {
                    "allowedAlarm"
                },
            );
        }
        if category(record, "event") {
            return self.decision(
                record,
                policy.priority_categories & EVENTS == 0,
                if policy.priority_categories & EVENTS == 0 {
                    "!allowEvents"
                } else {
                    "allowedEvent"
                },
            );
        }
        if category(record, "reminder") {
            return self.decision(
                record,
                policy.priority_categories & REMINDERS == 0,
                if policy.priority_categories & REMINDERS == 0 {
                    "!allowReminders"
                } else {
                    "allowedReminder"
                },
            );
        }
        let usage = record.audio_usage().map_err(FilteringError::Producer)?;
        if matches!(usage, Some(0 | 1 | 12 | 14 | 16)) {
            return self.decision(
                record,
                policy.priority_categories & MEDIA == 0,
                if policy.priority_categories & MEDIA == 0 {
                    "!allowMedia"
                } else {
                    "allowedMedia"
                },
            );
        }
        if usage == Some(13) {
            return self.decision(
                record,
                policy.priority_categories & SYSTEM == 0,
                if policy.priority_categories & SYSTEM == 0 {
                    "!allowSystem"
                } else {
                    "allowedSystem"
                },
            );
        }
        if record.is_conversation().map_err(FilteringError::Producer)?
            && policy.priority_categories & CONVERSATIONS != 0
        {
            if policy.priority_conversation_senders == 1 {
                return self.decision(record, false, "conversationAnyone");
            }
            if policy.priority_conversation_senders == 2
                && record
                    .channel_is_important_conversation()
                    .map_err(FilteringError::Producer)?
            {
                return self.decision(record, false, "conversationMatches");
            }
        }
        // isCall first queries TelecomManager whenever the cached ComponentName is null;
        // category=call is evaluated only after that query, even for non-call notifications.
        if self.is_call(record)? {
            if policy.priority_categories & REPEAT_CALLERS != 0 {
                return Err(FilteringError::MissingProducer("RepeatCallers.isRepeat"));
            }
            if policy.priority_categories & CALLS == 0 {
                return self.decision(record, true, "!allowCalls");
            }
            return self.audience(policy.priority_call_senders, record);
        }
        {
            let sbn = record.sbn();
            if self
                .messaging
                .is_messaging(&lock(&sbn))
                .map_err(FilteringError::Messaging)?
            {
                if policy.priority_categories & MESSAGES == 0 {
                    return self.decision(record, true, "!allowMessages");
                }
                return self.audience(policy.priority_message_senders, record);
            }
        }
        self.decision(record, true, "!priority")
    }

    fn is_alarm(&self, record: &dyn FilteringRecord) -> Result<bool, FilteringError> {
        if category(record, "alarm") {
            return Ok(true);
        }
        Ok(record.audio_usage().map_err(FilteringError::Producer)? == Some(4))
    }

    /// Original call classification, independent of Zen mode: query the default phone app
    /// lazily until a nonnull ComponentName is retained, then compare its package against the
    /// live Record's SBN. Only a nonmatching or null default app reaches the live call-category
    /// check. Producer failures escape at that query rather than becoming a negative match.
    pub fn is_call(&self, record: &dyn FilteringRecord) -> Result<bool, FilteringError> {
        let cached = lock(&self.default_phone_package).clone();
        let default_package = match cached {
            Some(value) => Some(value),
            None => {
                let value = record
                    .default_phone_app(&self.context)
                    .map_err(FilteringError::Producer)?;
                if let Some(ref package) = value {
                    *lock(&self.default_phone_package) = Some(package.clone());
                }
                value
            }
        };
        let sbn = record.sbn();
        let sbn = lock(&sbn);
        let package_units: Vec<u16> = sbn.package_name.to_utf16_vec();
        if default_package.as_ref().map(|component| component.package_utf16())
            == Some(package_units.as_slice()) {
            return Ok(true);
        }
        Ok(sbn.notification.snapshot().category.as_deref() == Some("call"))
    }

    fn audience(&self, source: i32, record: &dyn FilteringRecord) -> Result<bool, FilteringError> {
        let affinity = record
            .contact_affinity()
            .map_err(FilteringError::Producer)?;
        let matches = match source {
            0 => true,
            1 => affinity >= 0.5,
            2 => affinity >= 1.0,
            // Original unknown source warns and allows, without inventing a fourth sender type.
            _ => {
                record.warn_unknown_audience_source(source);
                true
            }
        };
        let reason = if matches {
            format!("affinity={affinity}")
        } else {
            format!("!audienceMatches,affinity={affinity}")
        };
        self.decision(record, !matches, &reason)
    }

    fn decision(
        &self,
        record: &dyn FilteringRecord,
        intercept: bool,
        reason: &str,
    ) -> Result<bool, FilteringError> {
        let (has_been_set, before) = record.intercepted_state();
        if !has_been_set || before != intercept {
            let prefix = if has_been_set { "updated:" } else { "new:" };
            let annotated = format!("{prefix}{reason}");
            let sbn = record.sbn();
            let sbn = lock(&sbn);
            if intercept {
                crate::native_zen_log::trace_intercepted_utf16(sbn.key(), &annotated)
                    .map_err(FilteringError::Log)?;
            } else {
                crate::native_zen_log::trace_not_intercepted_utf16(sbn.key(), &annotated)
                    .map_err(FilteringError::Log)?;
            }
        }
        Ok(intercept)
    }
}

fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn category(record: &dyn FilteringRecord, expected: &str) -> bool {
    let sbn = record.sbn();
    let matches = lock(&sbn).notification.snapshot().category.as_deref() == Some(expected);
    matches
}
