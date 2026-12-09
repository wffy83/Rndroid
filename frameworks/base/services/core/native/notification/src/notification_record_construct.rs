// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original NotificationRecord construction for the admitted progress notification.
//! Nullable AM/UGM capture, effects, unconditional light resources and real URI visitation
//! remain at their original points. A non-system grant-query branch is still explicitly P1.

#[cfg(target_os = "android")]
use native_framework::native_package_manager_internal_client;

use super::*;
use crate::notification_manager_service::vibrator_helper::VibratorHelper;
use native_package_manager_internal_client::PackageManagerInternal;
use crate::notification_manager_service::resource_ids::record as ids;

const USER_LOCKED_SOUND: i32 = 0x20;
const USER_LOCKED_VIBRATION: i32 = 0x10;
const USER_LOCKED_LIGHTS: i32 = 0x8;
const FLAG_SHOW_LIGHTS: i32 = 0x1;
const FLAG_INSISTENT: i32 = 0x4;

fn original_null(name: &'static str) -> CallbackFailure {
    native_framework::native_binder_death::failure::status_to_callback_failure(binder::Status::new_exception_str(
        binder::ExceptionCode::NULL_POINTER, Some(name)))
}

fn channel_id_is_default(channel: &Arc<Mutex<NotificationChannel>>) -> bool {
    lock(channel).id.as_deref().map_or(false, |id| id.iter().copied().eq("miscellaneous".encode_utf16()))
}

impl SingleNotificationStats {
    fn new() -> Self {
        Self { posttime_elapsed_ms: -1, posttime_to_first_click_ms: -1, airtime_count: 0,
            posttime_to_first_airtime_ms: -1, posttime_to_first_visible_expansion_ms: -1,
            user_expansion_count: 0, visible: false, current_airtime_start_elapsed_ms: -1, airtime_ms: 0,
            current_airtime_expanded_start_elapsed_ms: -1, airtime_expanded_ms: 0,
            _retained_requested_importance: 0, _retained_is_noisy: false, natural_importance: 0 }
    }
}

impl NotificationRecord {
    /// Actual original constructor. The nullable LocalServices lookups are retained at their
    /// original positions; an absent required PMI is not converted to a default target SDK.
    pub(in crate::notification_manager_service) fn new(
        context: &NativeApplicationContext,
        sbn: StatusBarNotification,
        channel: Arc<Mutex<NotificationChannel>>,
    ) -> Result<Self, CallbackFailure> {
        let target_sdk_version = PackageManagerInternal::get()
            .ok_or_else(|| original_null("PackageManagerInternal"))?
            .get_package_target_sdk_version(&sbn.package_name)?;
        // NotificationRecord stores these original nullable references before reading flags.
        // They are fetched even when this SYSTEM_UID post will not ask UGM for a grant.
        let am = native_framework::native_activity_manager_framework_client::get_service()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        let ugm = crate::native_uri_grants_internal_client::UriGrantsManagerInternal::get();
        let fields = sbn.notification.snapshot();
        let original_flags = fields.flags;
        let post_time = sbn.post_time_millis;
        let ranking_time_ms = Self::ranking_time(fields.when_millis, 0, post_time);
        let sbn = Arc::new(Mutex::new(sbn));
        let pre_channels_notification = channel_id_is_default(&channel) && target_sdk_version < 26;
        let sound = Self::calculate_sound(context, &channel, &fields, pre_channels_notification)?;
        let vibration =
            Self::calculate_vibration(context, &channel, &fields, pre_channels_notification)?;
        let attributes = Self::calculate_attributes(&channel, &fields, pre_channels_notification)?;
        let (importance, requested_importance, importance_explanation) =
            Self::calculate_initial_importance(
                &sbn,
                &channel,
                &fields,
                pre_channels_notification,
                sound.is_some() || vibration.is_some(),
            )?;
        let light = Self::calculate_lights(context, &channel, &fields, pre_channels_notification)?;
        let user_sentiment = if lock(&channel).user_locked_fields & USER_LOCKED_IMPORTANCE != 0 {
            1
        } else {
            0
        };
        let mut usage_stats = SingleNotificationStats::new();
        usage_stats._retained_requested_importance = requested_importance;
        usage_stats._retained_is_noisy = sound.is_some() || vibration.is_some();
        usage_stats.natural_importance = importance;
        let mut record = Self {
            _retained_context: context.clone(),
            _retained_activity_manager: am,
            _retained_uri_grants_manager: ugm,
            sbn,
            channel,
            target_sdk_version,
            original_flags,
            ranking_time_ms,
            creation_time_ms: post_time,
            visible_since_ms: 0,
            update_time_ms: post_time,
            interruption_time_ms: post_time,
            pre_channels_notification,
            sound,
            vibration,
            attributes,
            importance,
            assistant_importance: -1000,
            ranking_score: 0.0,
            adjustment_issuer: None,
            system_importance: -1000,
            importance_fixed: false,
            is_app_importance_locked: false,
            _retained_requested_importance: requested_importance,
            importance_explanation,
            initial_importance_explanation: importance_explanation,
            usage_stats,
            notification_stats: NotificationStatsState::default(),
            light,
            user_sentiment,
            grantable_uris: Vec::new(),
            _retained_pending_log_update: false,
            is_canceled: false,
            is_update: false,
            hidden: false,
            interruptive: false,
            text_changed: false,
            recorded_interruption: false,
            package_allowed_as_conversation: false,
            has_sent_valid_message: false,
            app_demoted_from_conversation: false,
            post_silently: false,
            flag_bubble_removed: false,
            contact_affinity: 0.0,
            recently_intrusive: false,
            last_intrusive_ms: 0,
            package_priority: 0,
            package_visibility: 0,
            intercept: false,
            intercept_set: false,
            suppressed_visual_effects: 0,
            show_badge: false,
            allow_bubble: false,
            people_override: None,
            criticality: 2, // CriticalNotificationExtractor.NORMAL
            authoritative_rank: 0,
            global_sort_key: None,
            last_audibly_alerted_ms: 0,
            snooze_criteria: None,
            system_generated_smart_actions: DeferredTypedList::Null,
            smart_replies: None,
            shortcut_info: DeferredShortcutInfo::Null,
            proposed_importance: -1000,
            sensitive_content: false,
            adjustments: Mutex::new(Vec::new()),
        };
        record.calculate_grantable_uris()?;
        Ok(record)
    }

    pub(super) fn ranking_time(when_millis: i64, previous: i64, post: i64) -> i64 {
        if when_millis != 0 && when_millis <= post {
            when_millis
        } else if previous > 0 {
            previous
        } else {
            post
        }
    }

    fn calculate_sound(
        context: &NativeApplicationContext,
        channel: &Arc<Mutex<NotificationChannel>>,
        notification: &NotificationFields,
        pre_channels: bool,
    ) -> Result<Option<StringUri>, CallbackFailure> {
        let pm = context
            .package_manager()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?
            .ok_or_else(|| original_null("Context PackageManager"))?;
        if pm
            .has_system_feature(Some("android.software.leanback"), 0)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?
        {
            return Ok(None);
        }
        let channel = lock(channel);
        let mut sound = channel.sound.clone();
        if pre_channels && channel.user_locked_fields & USER_LOCKED_SOUND == 0 {
            sound = if notification.defaults & 1 != 0 {
                Some(StringUri::parse(
                    "content://settings/system/notification_sound",
                ))
            } else {
                notification.sound.clone()
            };
        }
        Ok(sound)
    }

    fn calculate_vibration(
        context: &NativeApplicationContext,
        channel: &Arc<Mutex<NotificationChannel>>,
        notification: &NotificationFields,
        pre_channels: bool,
    ) -> Result<Option<VibrationEffect>, CallbackFailure> {
        let helper = VibratorHelper::new(context)?;
        let insistent = notification.flags & FLAG_INSISTENT != 0;
        let default = helper.create_default_vibration(insistent)?;
        let channel = lock(channel);
        let mut vibration = if channel.vibration_enabled {
            match channel.vibration.as_deref() {
                None => default.clone(),
                pattern => VibratorHelper::create_waveform_vibration(pattern, insistent)?,
            }
        } else {
            None
        };
        if pre_channels && channel.user_locked_fields & USER_LOCKED_VIBRATION == 0 {
            vibration = if notification.defaults & 2 != 0 {
                default
            } else {
                VibratorHelper::create_waveform_vibration(
                    notification.vibrate.as_deref(),
                    insistent,
                )?
            };
        }
        Ok(vibration)
    }

    fn calculate_attributes(
        channel: &Arc<Mutex<NotificationChannel>>,
        notification: &NotificationFields,
        pre_channels: bool,
    ) -> Result<AudioAttributes, CallbackFailure> {
        let channel = lock(channel);
        let mut attributes = channel
            .audio_attributes
            .clone()
            .unwrap_or_else(AudioAttributes::notification_default);
        if pre_channels && channel.user_locked_fields & USER_LOCKED_SOUND == 0 {
            if let Some(original) = notification.audio_attributes.as_ref() {
                attributes = original.clone();
            } else if (0..10).contains(&notification.audio_stream_type) {
                return Err(unsupported(
                    "AudioAttributes.setInternalLegacyStreamType producer",
                ));
            } else if notification.audio_stream_type != -1 {
                native_framework::native_log_output::warning(
                    native_framework::native_log_output::SYSTEM,
                    "NotificationRecord",
                    &format!("Invalid stream type: {}", notification.audio_stream_type),
                );
            }
        }
        Ok(attributes)
    }

    fn calculate_lights(
        context: &NativeApplicationContext,
        channel: &Arc<Mutex<NotificationChannel>>,
        notification: &NotificationFields,
        pre_channels: bool,
    ) -> Result<Option<Light>, CallbackFailure> {
        let color = context
            .context_color(ids::CONFIG_DEFAULTNOTIFICATIONCOLOR)
            .map_err(resource_failure)? as i32;
        let on_ms = context
            .context_integer_classified(ids::CONFIG_DEFAULTNOTIFICATIONLEDON)
            .map_err(resource_failure)?;
        let off_ms = context
            .context_integer_classified(ids::CONFIG_DEFAULTNOTIFICATIONLEDOFF)
            .map_err(resource_failure)?;
        let channel = lock(channel);
        let channel_color = if channel.light_color != 0 {
            channel.light_color
        } else {
            color
        };
        let mut light = channel.lights.then_some(Light {
            color: channel_color,
            on_ms,
            off_ms,
        });
        if pre_channels && channel.user_locked_fields & USER_LOCKED_LIGHTS == 0 {
            light = if notification.flags & FLAG_SHOW_LIGHTS != 0 {
                Some(if notification.defaults & 4 != 0 {
                    Light {
                        color,
                        on_ms,
                        off_ms,
                    }
                } else {
                    Light {
                        color: notification.led_argb,
                        on_ms: notification.led_on_ms,
                        off_ms: notification.led_off_ms,
                    }
                })
            } else {
                None
            };
        }
        Ok(light)
    }

    fn calculate_grantable_uris(&mut self) -> Result<(), CallbackFailure> {
        let notification = lock(&self.sbn).notification.clone();
        match notification.visit_uris(|uri| self.visit_grantable_uri(uri)) {
            Ok(()) => (),
            Err(native_framework::native_notification::NotificationVisitError::Consumer(error)) => return Err(error),
            Err(native_framework::native_notification::NotificationVisitError::Unpaired(error)) =>
                return Err(CallbackFailure::new(error)),
        }
        if notification.channel_id().is_some() {
            let sound = lock(&self.channel).sound.clone();
            self.visit_grantable_uri(sound.as_ref())?;
        }
        Ok(())
    }

    fn visit_grantable_uri(&mut self, uri: Option<&StringUri>) -> Result<(), CallbackFailure> {
        let Some(uri) = uri else { return Ok(()); };
        if !uri.scheme().map_or(false, |scheme| scheme.iter().copied().eq("content".encode_utf16())) {
            return Ok(());
        }
        if lock(&self.sbn).uid == 1000 { return Ok(()); }
        // The captured original UGM reference was obtained before the flags/effect reads.
        // A future non-system caller reaches its real grant query here, never a fake grant.
        Err(unsupported("NotificationRecord non-system checkGrantUriPermission consumer is unpaired"))
    }
}
