// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Notification.java
// Copyright (C) 2007 The Android Open Source Project

//! Same-Notification field reads needed by the progress post, usage and history consumers.
//!
//! These getters reuse the existing synchronous lease visitor. They do not marshal outgoing
//! values or create allPendingIntents. A known presence bit is not a replacement for its value.

use super::{description::read, BuilderApplicationInfo, NotificationLease, ResourceIcon};

/// A reached field has no paired value producer, rather than a guessed null/default result.
#[derive(Debug)]
pub enum NotificationPostReadError {
    /// A present Builder ApplicationInfo extra lacks its original resource-package fields.
    BuilderApplicationInfoUnavailable,
    /// The extras key set required by NotificationUsageStats.countApiUse is not represented.
    ExtrasUsageUnavailable,
    /// A reached RemoteViews/style producer has no original undecorated-view classification.
    UndecoratedRemoteViewUnavailable,
    /// A people-list/legacy extra is present but its nullable typed payload is not paired.
    PeoplePayloadUnavailable,
}

impl std::fmt::Display for NotificationPostReadError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str(match self {
            Self::BuilderApplicationInfoUnavailable => "Notification Builder ApplicationInfo value is unpaired",
            Self::ExtrasUsageUnavailable => "Notification extras usage key set is unpaired",
            Self::UndecoratedRemoteViewUnavailable => "Notification undecorated RemoteViews value is unpaired",
            Self::PeoplePayloadUnavailable => "Notification people extra payload is unpaired",
        })
    }
}

impl std::error::Error for NotificationPostReadError {}

impl NotificationLease {
    /// Original grouping suppression, read from this same live notification at alert time.
    pub fn suppresses_alerting_due_to_grouping(&self) -> bool {
        if self.is_group_summary() && read(self, |view| view.group_alert_behavior == 2) {
            return true;
        }
        read(self, |view| view.group_key.present && view.flags & 0x200 == 0)
            && read(self, |view| view.group_alert_behavior == 1)
    }
    /// Original nullable actions array presence, including a nonnull empty array.
    pub fn has_actions_array(&self) -> bool { read(self, |view| view.action_count_present) }

    /// Original visibility field, independent of channel lockscreen overrides.
    pub fn visibility(&self) -> i32 { read(self, |view| view.visibility) }

    /// Original Notification defaults bitfield at this consumer's read point.
    pub fn defaults(&self) -> i32 { read(self, |view| view.defaults) }

    /// Original nullable legacy sound, not the Record's selected channel sound.
    pub fn has_legacy_sound(&self) -> bool { read(self, |view| view.sound.present) }

    /// Original nullable vibration array, including an empty but nonnull array.
    pub fn has_legacy_vibration(&self) -> bool { read(self, |view| view.vibrate_present) }
    /// Original getTimeoutAfter, evaluated on the same object at the consumer's read point.
    pub fn timeout_after(&self) -> i64 {
        read(self, |view| view.timeout_millis)
    }

    /// The reached resource small Icon's complete immutable value, or its actual null value.
    pub fn small_icon(&self) -> Option<ResourceIcon> {
        read(self, |view| unsafe { view.small_icon_package.owned()
            .map(|package| ResourceIcon { package, resource_id: view.small_icon_resource }) })
    }

    /// Original nullable EXTRA_TITLE value at the actual history/API-use read point.
    pub fn content_title(&self) -> Option<Vec<u16>> {
        read(self, |view| unsafe { view.content_title.owned() })
    }

    /// Original extra inspected by recoverBuilder, after NMS's real fixNotification writer.
    /// Presence without an actual ApplicationInfo payload is not treated as absent.
    pub fn builder_application_info(&self)
        -> Result<Option<BuilderApplicationInfo>, NotificationPostReadError> {
        read(self, |view| unsafe {
            if !view.builder_application_info_present { return Ok(None); }
            view.builder_application_info.as_ref().map(|info| Some(info.owned()))
                .ok_or(NotificationPostReadError::BuilderApplicationInfoUnavailable)
        })
    }

    /// Original extras.keySet membership at countApiUse, not a null/empty guess for an unknown
    /// Bundle. The corresponding text values are still read separately when their keys exist.
    pub fn extras_usage_keys(&self) -> Result<i32, NotificationPostReadError> {
        read(self, |view| {
            if view.extras_usage_complete { Ok(view.extras_usage_keys) }
            else { Err(NotificationPostReadError::ExtrasUsageUnavailable) }
        })
    }

    /// Original hasUndecoratedRemoteView classification from the paired View/style producer.
    pub fn has_undecorated_remote_view(&self) -> Result<bool, NotificationPostReadError> {
        read(self, |view| {
            if view.undecorated_remote_view_known { Ok(view.undecorated_remote_view) }
            else { Err(NotificationPostReadError::UndecoratedRemoteViewUnavailable) }
        })
    }

    /// Original getExtraPeople's empty result only when both real extra keys are absent.
    /// A presence marker alone cannot determine whether its typed payload is null or empty.
    pub fn require_absent_people_extras(&self) -> Result<(), NotificationPostReadError> {
        read(self, |view| {
            if view.extra_people_list_present || view.extra_people_present {
                Err(NotificationPostReadError::PeoplePayloadUnavailable)
            } else {
                Ok(())
            }
        })
    }
}
