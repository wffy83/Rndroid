// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Notification.java
// Copyright (C) 2007 The Android Open Source Project

//! Native same-version Binder value for the Notification object. This is not a Java Parcelable
//! compatibility codec; the originating Notification remains the mutable same-process owner.

use super::{BuilderApplicationInfo, Notification, NotificationFields, NotificationLease, ResourceIcon};
use crate::native_audio_attributes::AudioAttributes;
use native_notification_value_aidl::aidl::android::app::nativenotification::NativeNotificationValue::NativeNotificationValue;
use native_notification_value_aidl::aidl::android::app::nativenotification::NativeBuilderApplicationInfoValue::NativeBuilderApplicationInfoValue;
use native_notification_value_aidl::aidl::android::app::nativenotification::NativePendingIntentRef::NativePendingIntentRef;
use crate::native_uri::StringUri;
use std::sync::{Arc, Mutex};

pub use crate::native_notification_sdk::NotificationValueError;

fn builder_info_to_native(info: &BuilderApplicationInfo) -> NativeBuilderApplicationInfoValue {
        NativeBuilderApplicationInfoValue {
            packageName: info.package_name.clone(),
            uid: info.uid,
            targetSdk: info.target_sdk,
            debuggable: info.debuggable,
            createTimestamp: info.create_timestamp,
            packageGeneration: info.package_generation,
            dataDir: info.data_dir.clone(),
            credentialProtectedDataDir: info.credential_protected_data_dir.clone(),
            deviceProtectedDataDir: info.device_protected_data_dir.clone(),
            defaultToDeviceProtectedStorage: info.default_to_device_protected_storage,
            baseResourcePath: info.base_resource_path.clone(),
            splitResourcePaths: info.split_resource_paths.clone(),
            sharedLibraryFiles: info.shared_library_files.clone(),
            overlayPaths: info.overlay_paths.clone(),
            baseConfigurationSplits: info.base_configuration_splits.clone(),
        }
}

fn builder_info_from_native(info: &NativeBuilderApplicationInfoValue) -> BuilderApplicationInfo {
        BuilderApplicationInfo {
            package_name: info.packageName.clone(),
            uid: info.uid,
            target_sdk: info.targetSdk,
            debuggable: info.debuggable,
            create_timestamp: info.createTimestamp,
            package_generation: info.packageGeneration,
            data_dir: info.dataDir.clone(),
            credential_protected_data_dir: info.credentialProtectedDataDir.clone(),
            device_protected_data_dir: info.deviceProtectedDataDir.clone(),
            default_to_device_protected_storage: info.defaultToDeviceProtectedStorage,
            base_resource_path: info.baseResourcePath.clone(),
            split_resource_paths: info.splitResourcePaths.clone(),
            shared_library_files: info.sharedLibraryFiles.clone(),
            overlay_paths: info.overlayPaths.clone(),
            base_configuration_splits: info.baseConfigurationSplits.clone(),
        }
}

impl NotificationLease {
    /// Snapshot this same object at the outgoing Binder call boundary. The original first
    /// marshal side effect records represented PendingIntent targets before the value leaves.
    pub fn to_native_value(&self) -> Result<NativeNotificationValue, NotificationValueError> {
        let before = self.snapshot();
        if before.small_icon.as_ref().map_or(false, |icon| {
            icon.package.is_empty() || icon.resource_id == 0
        }) {
            return Err(NotificationValueError::InvalidResourceIcon);
        }
        // The original contentIntent is written before extras/actions; preserve its retained
        // allPendingIntents side effect even if an as-yet-unpaired later payload fails.
        self.prepare_marshal();
        let fields = self.snapshot();
        if fields.large_icon.is_none() && fields.legacy_large_icon_present {
            return Err(NotificationValueError::LegacyLargeIconPayloadUnavailable);
        }
        if fields.small_icon.is_none() && fields.legacy_icon != 0 {
            return Err(NotificationValueError::LegacySmallIconPayloadUnavailable);
        }
        if fields.action_count.map_or(false, |count| count > 0) {
            return Err(NotificationValueError::ActionPayloadUnavailable);
        }
        if fields.media_style || fields.has_media_session {
            return Err(NotificationValueError::MediaPayloadUnavailable);
        }
        if fields.bubble_metadata_present {
            return Err(NotificationValueError::BubblePayloadUnavailable);
        }
        if fields.extra_people_list_present || fields.extra_people_present {
            return Err(NotificationValueError::PeoplePayloadUnavailable);
        }
        if fields.builder_application_info_present && fields.builder_application_info.is_none() {
            return Err(NotificationValueError::BuilderApplicationInfoUnavailable);
        }
        if !fields.builder_application_info_present && fields.builder_application_info.is_some() {
            return Err(NotificationValueError::InconsistentBuilderApplicationInfo);
        }
        let (small_icon_package, small_icon_resource_id) =
            fields.small_icon.as_ref().map_or((None, 0), |icon| {
                (Some(icon.package.clone()), icon.resource_id)
            });
        let audio = fields.audio_attributes.as_ref();
        let (large_icon_package, large_icon_resource_id) = fields.large_icon.as_ref()
            .map_or((None, 0), |icon| (Some(icon.package.clone()), icon.resource_id));
        Ok(NativeNotificationValue {
            channelId: fields.channel_id,
            hasSmallResourceIcon: fields.small_icon.is_some(),
            smallIconPackage: small_icon_package,
            smallIconResourceId: small_icon_resource_id,
            hasLargeResourceIcon: fields.large_icon.is_some(),
            largeIconPackage: large_icon_package,
            largeIconResourceId: large_icon_resource_id,
            whenMillis: fields.when_millis,
            creationTimeMillis: fields.creation_time_millis,
            flags: fields.flags,
            defaults: fields.defaults,
            soundUri: fields.sound.map(|sound| sound.as_utf16().to_vec()),
            hasAudioAttributes: audio.is_some(),
            audioUsage: audio.map_or(0, AudioAttributes::usage),
            audioContentType: audio.map_or(0, AudioAttributes::content_type),
            audioSource: audio.map_or(0, AudioAttributes::source),
            audioRawFlags: audio.map_or(0, AudioAttributes::raw_flags),
            audioStreamType: fields.audio_stream_type,
            vibrate: fields.vibrate,
            ledArgb: fields.led_argb,
            ledOnMs: fields.led_on_ms,
            ledOffMs: fields.led_off_ms,
            priority: fields.priority,
            ticker: fields.ticker,
            color: fields.color,
            undecoratedRemoteViewKnown: fields.undecorated_remote_view.is_some(),
            undecoratedRemoteView: fields.undecorated_remote_view.unwrap_or(false),
            remoteViewsComplete: fields.remote_views_complete,
            contentViewPresent: fields.content_view_present,
            bigContentViewPresent: fields.big_content_view_present,
            headsUpContentViewPresent: fields.heads_up_content_view_present,
            publicVersionPresent: fields.public_version_present,
            styleComplete: fields.style_complete,
            messagingStyle: fields.messaging_style,
            extraTemplatePresent: fields.extra_template_present,
            extraTemplate: fields.extra_template,
            bubbleMetadataPresent: fields.bubble_metadata_present,
            extraPeopleListPresent: fields.extra_people_list_present,
            extraPeoplePresent: fields.extra_people_present,
            contentTitle: fields.content_title,
            contentTitleBig: fields.content_title_big,
            contentText: fields.content_text,
            extrasUsageComplete: fields.extras_usage_complete,
            extrasUsageKeys: fields.extras_usage_keys,
            extrasFixupComplete: fields.extras_fixup_complete,
            allowDuringSetupPresent: fields.allow_during_setup.is_some(),
            allowDuringSetupValue: fields.allow_during_setup.unwrap_or(false),
            colorizedPresent: fields.colorized.is_some(),
            colorizedValue: fields.colorized.unwrap_or(false),
            substituteAppNamePresent: fields.substitute_app_name_present,
            substituteAppName: fields.substitute_app_name,
            contentIntent: fields.content_intent,
            allowlistToken: fields.allowlist_token,
            fullScreenIntent: fields.full_screen_intent,
            allPendingIntents: fields.all_pending_intents.map(|binders| {
                binders
                    .into_iter()
                    .map(|target| {
                        target.map(|target| NativePendingIntentRef {
                            target: Some(target),
                        })
                    })
                    .collect()
            }),
            visibility: fields.visibility,
            progressMax: fields.progress_max,
            progress: fields.progress,
            progressIndeterminate: fields.progress_indeterminate,
            progressPresent: fields.progress_present,
            progressMaxPresent: fields.progress_max_present,
            builderPackage: fields.builder_package,
            builderTargetSdk: fields.builder_target_sdk,
            builderApplicationInfoPresent: fields.builder_application_info_present,
            builderApplicationInfo: fields
                .builder_application_info
                .as_ref()
                .map(builder_info_to_native),
            fgsDeferBehavior: fields.fgs_defer_behavior,
            category: fields.category,
            groupKey: fields.group_key,
            sortKey: fields.sort_key,
            shortcutId: fields.shortcut_id,
            timeoutMillis: fields.timeout_millis,
            groupAlertBehavior: fields.group_alert_behavior,
            allowSystemGeneratedContextualActions: fields.allow_system_generated_contextual_actions,
            hasActionArray: fields.action_count.is_some(),
            actionCount: i32::try_from(fields.action_count.unwrap_or(0))
                .map_err(|_| NotificationValueError::InvalidActionCount)?,
            mediaStyle: fields.media_style,
            hasMediaSession: fields.has_media_session,
            reducedImagesPresent: fields.reduced_images.is_some(),
            reducedImagesValue: fields.reduced_images.unwrap_or(false),
            extraBigText: fields.extra_big_text,
            extraSummaryTextPresent: fields.extra_summary_text_present,
            extraSummaryText: fields.extra_summary_text,
            contentTitleBigPresent: fields.content_title_big_present,
        })
    }
}

impl Notification {
    /// Recreate one mutable Notification object in the receiving Native process, retaining the
    /// exact PendingIntent Binder identities and null-vs-empty allPendingIntents state.
    pub fn from_native_value(
        value: &NativeNotificationValue,
    ) -> Result<Self, NotificationValueError> {
        let small_icon = if value.hasSmallResourceIcon {
            let package = value
                .smallIconPackage
                .clone()
                .filter(|package| !package.is_empty())
                .ok_or(NotificationValueError::InvalidResourceIcon)?;
            if value.smallIconResourceId == 0 {
                return Err(NotificationValueError::InvalidResourceIcon);
            }
            Some(ResourceIcon {
                package,
                resource_id: value.smallIconResourceId,
            })
        } else {
            if value.smallIconPackage.is_some() || value.smallIconResourceId != 0 {
                return Err(NotificationValueError::InvalidResourceIcon);
            }
            None
        };
        let action_count = if value.hasActionArray {
            if value.actionCount < 0 {
                return Err(NotificationValueError::InvalidActionCount);
            }
            if value.actionCount > 0 {
                return Err(NotificationValueError::ActionPayloadUnavailable);
            }
            Some(0)
        } else {
            if value.actionCount != 0 {
                return Err(NotificationValueError::InvalidActionCount);
            }
            None
        };
        if value.mediaStyle || value.hasMediaSession {
            return Err(NotificationValueError::MediaPayloadUnavailable);
        }
        if value.bubbleMetadataPresent {
            return Err(NotificationValueError::BubblePayloadUnavailable);
        }
        if value.extraPeopleListPresent || value.extraPeoplePresent {
            return Err(NotificationValueError::PeoplePayloadUnavailable);
        }
        if value.builderApplicationInfoPresent != value.builderApplicationInfo.is_some() {
            return Err(NotificationValueError::InconsistentBuilderApplicationInfo);
        }
        if value.builderApplicationInfo.as_ref().map_or(false, |info| {
            info.packageName != value.builderPackage || info.targetSdk != value.builderTargetSdk
        }) {
            return Err(NotificationValueError::InconsistentBuilderApplicationInfo);
        }
        let audio_attributes = value
            .hasAudioAttributes
            .then(|| {
                AudioAttributes::from_raw_reached(
                    value.audioUsage,
                    value.audioContentType,
                    value.audioSource,
                    value.audioRawFlags,
                )
                .map_err(NotificationValueError::Audio)
            })
            .transpose()?;
        let all_pending_intents = value
            .allPendingIntents
            .as_ref()
            .map(|values| {
                values
                    .iter()
                    .map(|entry| match entry {
                        None => Ok(None),
                        Some(entry) => entry
                            .target
                            .clone()
                            .map(Some)
                            .ok_or(NotificationValueError::MissingPendingIntentTarget),
                    })
                    .collect::<Result<Vec<_>, NotificationValueError>>()
            })
            .transpose()?;
        Ok(Self(Arc::new(Mutex::new(NotificationFields {
            channel_id: value.channelId.clone(),
            small_icon,
            // Original readFromParcel reconstructs icon from the resource mSmallIcon.
            legacy_icon: if value.hasSmallResourceIcon { value.smallIconResourceId } else { 0 },
            large_icon: if value.hasLargeResourceIcon {
                Some(ResourceIcon { package: value.largeIconPackage.clone()
                    .filter(|package| !package.is_empty()).ok_or(NotificationValueError::InvalidResourceIcon)?,
                    resource_id: if value.largeIconResourceId != 0 { value.largeIconResourceId }
                        else { return Err(NotificationValueError::InvalidResourceIcon); } })
            } else {
                if value.largeIconPackage.is_some() || value.largeIconResourceId != 0 {
                    return Err(NotificationValueError::InvalidResourceIcon);
                }
                None
            },
            // Notification Parcel carries mLargeIcon, not the legacy Bitmap field itself.
            legacy_large_icon_present: false,
            // Original Notification.writeToParcel does not write mUsesStandardHeader.
            uses_standard_header: false,
            when_millis: value.whenMillis,
            creation_time_millis: value.creationTimeMillis,
            flags: value.flags,
            defaults: value.defaults,
            sound: value.soundUri.clone().map(StringUri::parse_utf16),
            audio_attributes,
            audio_stream_type: value.audioStreamType,
            vibrate: value.vibrate.clone(),
            led_argb: value.ledArgb,
            led_on_ms: value.ledOnMs,
            led_off_ms: value.ledOffMs,
            priority: value.priority,
            ticker: value.ticker.clone(),
            color: value.color,
            undecorated_remote_view: value
                .undecoratedRemoteViewKnown
                .then_some(value.undecoratedRemoteView),
            remote_views_complete: value.remoteViewsComplete,
            content_view_present: value.contentViewPresent,
            big_content_view_present: value.bigContentViewPresent,
            heads_up_content_view_present: value.headsUpContentViewPresent,
            public_version_present: value.publicVersionPresent,
            style_complete: value.styleComplete,
            messaging_style: value.messagingStyle,
            extra_template_present: value.extraTemplatePresent,
            extra_template: value.extraTemplate.clone(),
            bubble_metadata_present: value.bubbleMetadataPresent,
            extra_people_list_present: value.extraPeopleListPresent,
            extra_people_present: value.extraPeoplePresent,
            content_title: value.contentTitle.clone(),
            content_title_big: value.contentTitleBig.clone(),
            content_text: value.contentText.clone(),
            extras_usage_complete: value.extrasUsageComplete,
            extras_usage_keys: value.extrasUsageKeys,
            extras_fixup_complete: value.extrasFixupComplete,
            allow_during_setup: value
                .allowDuringSetupPresent
                .then_some(value.allowDuringSetupValue),
            colorized: value.colorizedPresent.then_some(value.colorizedValue),
            substitute_app_name_present: value.substituteAppNamePresent,
            substitute_app_name: value.substituteAppName.clone(),
            content_intent: value.contentIntent.clone(),
            // Notification.readFromParcelImpl replaces a null field with the receiving
            // process's static processAllowlistToken before PendingIntent unmarshalling.
            allowlist_token: value
                .allowlistToken
                .clone()
                .or_else(super::process_allowlist_token),
            full_screen_intent: value.fullScreenIntent.clone(),
            all_pending_intents,
            visibility: value.visibility,
            progress_max: value.progressMax,
            progress: value.progress,
            progress_indeterminate: value.progressIndeterminate,
            progress_present: value.progressPresent,
            progress_max_present: value.progressMaxPresent,
            builder_package: value.builderPackage.clone(),
            builder_target_sdk: value.builderTargetSdk,
            builder_application_info_present: value.builderApplicationInfoPresent,
            builder_application_info: value
                .builderApplicationInfo
                .as_ref()
                .map(builder_info_from_native),
            fgs_defer_behavior: value.fgsDeferBehavior,
            category: value.category.clone(),
            group_key: value.groupKey.clone(),
            sort_key: value.sortKey.clone(),
            shortcut_id: value.shortcutId.clone(),
            timeout_millis: value.timeoutMillis,
            group_alert_behavior: value.groupAlertBehavior,
            allow_system_generated_contextual_actions: value.allowSystemGeneratedContextualActions,
            action_count,
            media_style: value.mediaStyle,
            has_media_session: value.hasMediaSession,
            reduced_images: value.reducedImagesPresent.then_some(value.reducedImagesValue),
            extra_big_text: value.extraBigText.clone(),
            extra_summary_text_present: value.extraSummaryTextPresent,
            extra_summary_text: value.extraSummaryText.clone(),
            content_title_big_present: value.contentTitleBigPresent,
        }))))
    }
}
