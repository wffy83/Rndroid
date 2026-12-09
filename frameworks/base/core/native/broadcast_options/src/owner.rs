// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/BroadcastOptions.java
// Copyright (C) 2015 The Android Open Source Project

//! Original BroadcastOptions used by Alarm, activity management and DropBox.
#[cfg(not(native_framework_libcore))]
extern crate native_bundle_merger;
#[cfg(not(native_framework_libcore))]
extern crate native_component_options;

use crate::native_component_options::State as ComponentOptions;
use crate::native_bundle_merger::BundleMerger;

/// Original toBundle projection: scalar values copied, the merger object retained by reference.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Snapshot {
    /// Original delivery group preference.
    pub delivery_group_policy: i32,
    /// Same merger retained by toBundle, serialized only at the eventual Binder boundary.
    pub delivery_group_extras_merger: Option<BundleMerger>,
    /// Original nullable namespace fragment, not a concatenated group identifier.
    pub delivery_group_matching_namespace: Option<String>,
    /// Original nullable key fragment, independently transported with its namespace.
    pub delivery_group_matching_key: Option<String>,
    /// Original deferral preference.
    pub deferral_policy: i32,
    /// Original manifest target lower bound.
    pub minimum_target_sdk: i32,
    /// Original manifest target upper bound.
    pub maximum_target_sdk: i32,
    /// Original temporary allowlist duration (normalized to zero when inactive).
    pub temporary_allowlist_duration_millis: i64,
    /// Original temporary allowlist type.
    pub temporary_allowlist_type: i32,
    /// Original temporary allowlist reason code.
    pub temporary_allowlist_reason_code: i32,
    /// Original nullable reason, distinct from non-null empty.
    pub temporary_allowlist_reason: Option<String>,
    /// Original alarm source flag; not itself permission to impersonate Alarm.
    pub alarm_broadcast: bool,
    /// Original ComponentOptions nullable BAL value.
    pub background_activity_launch_allowed: Option<bool>,
    /// Original separate permission-based BAL flag.
    pub background_activity_launch_allowed_by_permission: bool,
    /// Original nullable-options projection retains the owner's initial response event ID.
    pub id_for_response_event: i64,
    /// Original BroadcastOptions flag, not the inherited nullable BAL value.
    pub background_activity_starts_allowed: bool,
    /// Original interactive delivery hint, kept in the actual options projection.
    pub interactive: bool,
}

/// Original delivery group policy values.
pub const DELIVERY_GROUP_POLICY_ALL: i32 = 0;
/// Supersede older matching deliveries in the original AMS queue.
pub const DELIVERY_GROUP_POLICY_MOST_RECENT: i32 = 1;
/// Merge extras of matching queued deliveries using the supplied original merger.
pub const DELIVERY_GROUP_POLICY_MERGED: i32 = 2;
/// Explicitly defer until the receiver becomes active.
pub const DEFERRAL_POLICY_UNTIL_ACTIVE: i32 = 2;

/// The original mutable broadcast options and inherited ComponentOptions fields.
pub struct BroadcastOptions {
    component: ComponentOptions,
    delivery_group_policy: i32,
    delivery_group_extras_merger: Option<BundleMerger>,
    delivery_group_namespace: Option<String>,
    delivery_group_key: Option<String>,
    deferral_policy: i32,
    alarm: bool,
    duration: i64,
    allowlist_type: i32,
    reason_code: i32,
    reason: Option<String>,
    id_for_response_event: i64,
    background_activity_starts_allowed: bool,
    interactive: bool,
}

/// Original toBundle IllegalStateException for MERGED without an extras merger.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MissingExtrasMerger;
impl std::fmt::Display for MissingExtrasMerger {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Extras merger cannot be empty when delivery group policy is 'MERGED'")
    }
}
impl std::error::Error for MissingExtrasMerger {}

impl BroadcastOptions {
    /// Original makeBasic factory with an unset inherited BAL value.
    pub fn make_basic() -> Self {
        Self {
            component: ComponentOptions::default(),
            delivery_group_policy: 0,
            delivery_group_extras_merger: None,
            delivery_group_namespace: None,
            delivery_group_key: None,
            deferral_policy: 0,
            alarm: false,
            duration: 0,
            allowlist_type: -1,
            reason_code: 0,
            reason: None,
            id_for_response_event: 0,
            background_activity_starts_allowed: false,
            interactive: false,
        }
    }

    /// Original unchecked policy setter on the same object.
    pub fn set_delivery_group_policy(&mut self, policy: i32) -> &mut Self {
        self.delivery_group_policy = policy;
        self
    }

    /// Retains this same mutable merger, including changes made after this call.
    pub fn set_delivery_group_extras_merger(&mut self, merger: &BundleMerger) -> &mut Self {
        self.delivery_group_extras_merger = Some(merger.clone());
        self
    }

    /// Clears the merger without changing the group policy.
    pub fn clear_delivery_group_extras_merger(&mut self) {
        self.delivery_group_extras_merger = None;
    }

    /// Keeps both matching-key fragments separately, including empty fragments.
    pub fn set_delivery_group_matching_key(&mut self, namespace: &str, key: &str) -> &mut Self {
        self.delivery_group_namespace = Some(namespace.to_owned());
        self.delivery_group_key = Some(key.to_owned());
        self
    }

    /// Clears both matching-key fragments without changing the policy.
    pub fn clear_delivery_group_matching_key(&mut self) {
        self.delivery_group_namespace = None;
        self.delivery_group_key = None;
    }

    /// Original unchecked deferral setter on the same object.
    pub fn set_deferral_policy(&mut self, policy: i32) -> &mut Self {
        self.deferral_policy = policy;
        self
    }

    /// Stores the original alarm flag for the eventual AMS authority check.
    pub fn set_alarm_broadcast(&mut self, alarm: bool) -> &mut Self {
        self.alarm = alarm;
        self
    }

    /// Stores the original explicit nullable-BAL value in ComponentOptions.
    pub fn set_pending_intent_background_activity_launch_allowed(&mut self, allowed: bool) -> &mut Self {
        self.component.set_bal(allowed);
        self
    }

    /// Sets the original separate BroadcastOptions background activity flag.
    pub fn set_background_activity_starts_allowed(&mut self, allowed: bool) {
        self.background_activity_starts_allowed = allowed;
    }

    /// Sets the interactive delivery hint on the original value.
    pub fn set_interactive(&mut self, interactive: bool) -> &mut Self {
        self.interactive = interactive;
        self
    }

    /// Original allowlist setter, including complete reset and nullable reason.
    pub fn set_temporary_app_allowlist(&mut self, duration: i64, kind: i32,
        reason_code: i32, reason: Option<&str>) -> &mut Self {
        self.duration = duration;
        self.allowlist_type = kind;
        self.reason_code = reason_code;
        self.reason = reason.map(str::to_owned);
        if duration <= 0 || kind == -1 {
            self.duration = 0;
            self.allowlist_type = -1;
            self.reason_code = 0;
            self.reason = None;
        }
        self
    }

    /// Original toBundle fields, retaining the same merger only for MERGED.
    pub fn snapshot(&self) -> Result<Snapshot, MissingExtrasMerger> {
        let merger = if self.delivery_group_policy == DELIVERY_GROUP_POLICY_MERGED {
            Some(self.delivery_group_extras_merger.as_ref().ok_or(MissingExtrasMerger)?.clone())
        } else {
            None
        };
        Ok(Snapshot {
            delivery_group_policy: self.delivery_group_policy,
            delivery_group_extras_merger: merger,
            delivery_group_matching_namespace: self.delivery_group_namespace.clone(),
            delivery_group_matching_key: self.delivery_group_key.clone(),
            deferral_policy: self.deferral_policy,
            minimum_target_sdk: 0,
            maximum_target_sdk: 10000,
            temporary_allowlist_duration_millis: self.duration,
            temporary_allowlist_type: self.allowlist_type,
            temporary_allowlist_reason_code: self.reason_code,
            temporary_allowlist_reason: self.reason.clone(),
            alarm_broadcast: self.alarm,
            background_activity_launch_allowed: self.component.bal_allowed(),
            background_activity_launch_allowed_by_permission: self.component.bal_allowed_by_permission,
            id_for_response_event: self.id_for_response_event,
            background_activity_starts_allowed: self.background_activity_starts_allowed,
            interactive: self.interactive,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native_bundle_merger::{merge, MergeError, Scalar,
        STRATEGY_NUMBER_INCREMENT_FIRST_AND_ADD};

    #[test]
    fn merger_identity_survives_snapshot_and_rules_are_copied_at_parcel_boundary() {
        let mut options = BroadcastOptions::make_basic();
        options.set_delivery_group_policy(DELIVERY_GROUP_POLICY_MERGED);
        assert_eq!(options.snapshot(), Err(MissingExtrasMerger));

        let merger = BundleMerger::new();
        options.set_delivery_group_extras_merger(&merger);
        let captured = options.snapshot().unwrap().delivery_group_extras_merger.unwrap();
        // "Ea" and "FB" have the same Java String hash.
        let ea: Vec<u16> = "Ea".encode_utf16().collect();
        let fb: Vec<u16> = "FB".encode_utf16().collect();
        merger.set_merge_strategy(&fb, 1);
        merger.set_merge_strategy(&ea, 2);
        merger.set_merge_strategy(&fb, 3);
        assert_eq!(captured, merger);
        assert_eq!(captured.snapshot().overrides, [(fb, 3), (ea, 2)]);
        let copied = BundleMerger::from_wire(&captured.to_wire().unwrap()).unwrap();
        assert_ne!(copied, merger);
        assert_eq!(copied.snapshot(), merger.snapshot());

        options.clear_delivery_group_extras_merger();
        assert_eq!(options.snapshot(), Err(MissingExtrasMerger));
        merger.set_default_merge_strategy(4);
        assert_eq!(captured.get_merge_strategy(&[]), 4);
        assert_eq!(copied.get_merge_strategy(&[]), 0);
    }

    #[test]
    fn allowlist_clear_and_explicit_bal_keep_original_defaults() {
        let mut options = BroadcastOptions::make_basic();
        assert_eq!(options.snapshot().unwrap().background_activity_launch_allowed, None);
        options.set_pending_intent_background_activity_launch_allowed(false)
            .set_temporary_app_allowlist(10, 0, 301, Some(""));
        let active = options.snapshot().unwrap();
        assert_eq!(active.background_activity_launch_allowed, Some(false));
        assert_eq!(active.temporary_allowlist_reason.as_deref(), Some(""));
        options.set_temporary_app_allowlist(10, -1, 302, Some("stale"));
        let cleared = options.snapshot().unwrap();
        assert_eq!(cleared.temporary_allowlist_duration_millis, 0);
        assert_eq!(cleared.temporary_allowlist_type, -1);
        assert_eq!(cleared.temporary_allowlist_reason_code, 0);
        assert_eq!(cleared.temporary_allowlist_reason, None);
    }

    #[test]
    fn merge_preserves_null_type_errors_and_numeric_overflow() {
        use Scalar::{Int, Long, Null};
        assert_eq!(merge(-1, &Null, &Int(7)), Ok(Int(7)));
        assert_eq!(merge(-1, &Int(7), &Long(7)), Err(MergeError::InconsistentTypes));
        assert_eq!(merge(-1, &Int(7), &Int(8)), Err(MergeError::UnsupportedStrategy));
        let add = STRATEGY_NUMBER_INCREMENT_FIRST_AND_ADD;
        assert_eq!(merge(add, &Int(i32::MAX), &Int(0)), Ok(Int(i32::MIN)));
        assert_eq!(merge(add, &Long(i64::MAX), &Long(0)), Ok(Long(i64::MIN)));
    }
}
