// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/notification/ZenModeEventLogger.java
// Copyright (C) 2023 The Android Open Source Project

//! ZenModeEventLogger's reached update prefix. DND atom/reassignment remains an explicit
//! unadmitted branch: no boot-time OFF state is inferred from an absent writer.
use native_framework::native_context_impl::NativeContextPackageManager;
use native_framework::native_notification_policy::Policy;
use native_framework::native_zen_mode_config::config::ZenModeConfig;

const ZEN_MODE_UNKNOWN: i32 = -1;
const ZEN_MODE_OFF: i32 = 0;
const INVALID_UID: i32 = -1;

/// ZenModeInfo takes independent copies before and after `updateConfigAndZenModeLocked`.
#[derive(Debug)]
pub struct ZenModeInfo {
    zen_mode: i32,
    config: Option<ZenModeConfig>,
    policy: Option<Policy>,
}
impl ZenModeInfo {
    /// Store the original value snapshots, including null config or policy where permitted.
    pub fn new(zen_mode: i32, config: Option<&ZenModeConfig>, policy: Option<&Policy>) -> Self {
        Self { zen_mode, config: config.cloned(), policy: policy.cloned() }
    }
}

struct ZenStateChanges {
    prev: ZenModeInfo,
    new: ZenModeInfo,
    calling_uid: i32,
    from_system_or_system_ui: bool,
}
impl Default for ZenStateChanges {
    fn default() -> Self {
        let unknown = || ZenModeInfo { zen_mode: ZEN_MODE_UNKNOWN, config: None, policy: None };
        Self { prev: unknown(), new: unknown(), calling_uid: INVALID_UID,
            from_system_or_system_ui: false }
    }
}
impl ZenStateChanges {
    fn zen_mode_flipped(&self) -> bool {
        self.prev.zen_mode != self.new.zen_mode
            && (self.prev.zen_mode == ZEN_MODE_OFF || self.new.zen_mode == ZEN_MODE_OFF)
    }

    fn has_policy_diff(&self) -> bool {
        self.prev.policy.is_some() && self.prev.policy != self.new.policy
    }

    fn num_active_rules(config: Option<&ZenModeConfig>) -> usize {
        let Some(config) = config else { return 0; };
        usize::from(config.manual_rule.is_some()) + config.automatic_rules().filter(|(_, rule)|
            rule.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
                .is_automatic_active()).count()
    }

    fn has_rule_count_diff(&self) -> bool {
        Self::num_active_rules(self.prev.config.as_ref())
            != Self::num_active_rules(self.new.config.as_ref())
    }

    // Preserve Java's short circuit: a new OFF mode suppresses even policy/rule comparison,
    // except for an actual ON->OFF flip which is logged before this check.
    fn should_log_changes(&self) -> bool {
        if self.zen_mode_flipped() { return true; }
        if self.new.zen_mode == ZEN_MODE_OFF { return false; }
        self.has_policy_diff() || self.has_rule_count_diff()
    }
}

/// The original branch would next derive ZenModeDiff, possibly reassign the package UID, and
/// write DND_STATE_CHANGED. Until those separate owners are admitted, reaching it must fail
/// visibly; it is not a false `shouldLog` result or a successful no-op.
#[derive(Debug)]
pub struct DndStateChangedNotReady {
    /// Original calling UID supplied before Binder identity was cleared.
    pub calling_uid: i32,
    /// Original source classification supplied by ZenModeHelper's caller.
    pub from_system_or_system_ui: bool,
    /// Original previous Zen mode.
    pub previous_mode: i32,
    /// Original resulting Zen mode.
    pub new_mode: i32,
}
impl std::fmt::Display for DndStateChangedNotReady {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "DND_STATE_CHANGED event producer not admitted ({} -> {}, caller UID {}, system/SystemUI {})",
            self.previous_mode, self.new_mode, self.calling_uid, self.from_system_or_system_ui)
    }
}
impl std::error::Error for DndStateChangedNotReady {}

/// The one original ZenModeEventLogger instance retained by ZenModeHelper.
pub struct ZenModeEventLogger {
    // The original mPm is captured from NMS's Context PackageManager at construction. The
    // current OFF restore does not consult it; a later admitted event branch must use this
    // same instance, not re-fetch a manager after a config change.
    _package_manager: Option<NativeContextPackageManager>,
    changes: ZenStateChanges,
}
impl ZenModeEventLogger {
    /// Construct at NMS.init's original argument-evaluation point.
    pub fn new(package_manager: Option<NativeContextPackageManager>) -> Self {
        Self { _package_manager: package_manager, changes: ZenStateChanges::default() }
    }

    /// The original `maybeLogZenChange` entry. It resets mChangeState after the ordinary
    /// shouldLog=false path; an unimplemented true branch leaves its state live and fails
    /// explicitly instead of silently dropping a required event.
    pub fn maybe_log_zen_change(&mut self, previous: ZenModeInfo, new: ZenModeInfo,
        calling_uid: i32, from_system_or_system_ui: bool)
        -> Result<(), DndStateChangedNotReady> {
        self.changes = ZenStateChanges { prev: previous, new, calling_uid,
            from_system_or_system_ui };
        if self.changes.should_log_changes() {
            return Err(DndStateChangedNotReady {
                calling_uid: self.changes.calling_uid,
                from_system_or_system_ui: self.changes.from_system_or_system_ui,
                previous_mode: self.changes.prev.zen_mode,
                new_mode: self.changes.new.zen_mode,
            });
        }
        self.changes = ZenStateChanges::default();
        Ok(())
    }
}
