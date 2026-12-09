// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/apex/jobscheduler/service/java/com/android/server/alarm/Alarm.java
// Copyright (C) 2020 The Android Open Source Project

//! Alarm delivery policy and rolling histories owned by AlarmManagerService.

use crate::native_alarm::model::{
    user_id, Alarm, FLAG_ALLOW_WHILE_IDLE, FLAG_ALLOW_WHILE_IDLE_COMPAT,
    FLAG_ALLOW_WHILE_IDLE_UNRESTRICTED, FLAG_PRIORITIZE, FLAG_WAKE_FROM_IDLE, POLICY_APP_STANDBY,
    POLICY_BATTERY_SAVER, POLICY_DEVICE_IDLE, POLICY_TARE,
};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

const DAY_MILLIS: i64 = 24 * 60 * 60 * 1000;
const INDEFINITE_DELAY_MILLIS: i64 = 365 * DAY_MILLIS;

#[derive(Clone, Debug)]
/// Validated snapshot of AlarmManager DeviceConfig constants.
pub struct AlarmConstants {
    /// Original immutable EXACT_ALARM_DENY_LIST snapshot, interpreted by Alarm, not AppOps.
    pub exact_alarm_deny_list: BTreeSet<String>,
    /// Original KILL_ON_SCHEDULE_EXACT_ALARM_REVOKED setting.
    pub kill_on_schedule_exact_alarm_revoked: bool,
    /// Monotonic configuration version exposed by `getConfigVersion`.
    pub version: i32,
    /// Minimum non-core trigger distance from now.
    pub min_futurity_millis: i64,
    /// Minimum accepted repeating interval.
    pub min_interval_millis: i64,
    /// Maximum accepted repeating interval.
    pub max_interval_millis: i64,
    /// Minimum enforced inexact-alarm window.
    pub min_window_millis: i64,
    /// Direct-listener completion timeout.
    pub listener_timeout_millis: i64,
    /// Live TIME_TICK_ALLOWED_WHILE_IDLE value read when ClockReceiver schedules each tick.
    pub time_tick_allowed_while_idle: bool,
    /// ALLOW_WHILE_IDLE_WHITELIST_DURATION; copied into each newly created idle-options value.
    /// Non-positive DeviceConfig values disable the temporary allowlist, not alarm delivery.
    pub allow_while_idle_whitelist_duration_millis: i64,
    /// Maximum scheduled alarms retained per non-system UID.
    pub max_alarms_per_uid: usize,
    /// Rolling app-standby quota window.
    pub app_standby_window_millis: i64,
    /// Per-bucket app-standby quotas from Active through Never.
    pub app_standby_quotas: [i32; 5],
    /// App-standby quota for the Restricted bucket.
    pub restricted_quota: usize,
    /// Rolling Restricted-bucket quota window.
    pub restricted_window_millis: i64,
    /// Modern allow-while-idle quota.
    pub allow_while_idle_quota: usize,
    /// Rolling modern allow-while-idle quota window.
    pub allow_while_idle_window_millis: i64,
    /// Compatibility allow-while-idle quota.
    pub allow_while_idle_compat_quota: usize,
    /// Rolling compatibility allow-while-idle quota window.
    pub allow_while_idle_compat_window_millis: i64,
    /// Minimum gap between prioritized alarm deliveries for a UID.
    pub priority_alarm_delay_millis: i64,
    /// Minimum idle-until fuzz before the next wake-from-idle alarm.
    pub min_device_idle_fuzz_millis: i64,
    /// Maximum idle-until fuzz before the next wake-from-idle alarm.
    pub max_device_idle_fuzz_millis: i64,
    /// Delay before exact direct listeners owned by a cached UID are removed.
    pub cached_listener_removal_delay_millis: i64,
    /// Temporary app-standby reserve granted by a quota bump.
    pub temporary_quota_bump: i32,
    /// Whether non-wakeup delivery is deferred while noninteractive.
    pub delay_nonwakeup_while_screen_off: bool,
    /// Whether TARE affordability gates alarm delivery.
    pub tare_enabled: bool,
}

impl Default for AlarmConstants {
    fn default() -> Self {
        Self {
            exact_alarm_deny_list: BTreeSet::new(),
            kill_on_schedule_exact_alarm_revoked: true,
            version: 0,
            min_futurity_millis: 5_000,
            min_interval_millis: 60_000,
            max_interval_millis: 365 * DAY_MILLIS,
            min_window_millis: 10 * 60_000,
            listener_timeout_millis: 5_000,
            time_tick_allowed_while_idle: true,
            allow_while_idle_whitelist_duration_millis: 10_000,
            max_alarms_per_uid: 500,
            app_standby_window_millis: 60 * 60_000,
            app_standby_quotas: [720, 10, 2, 1, 0],
            restricted_quota: 1,
            restricted_window_millis: DAY_MILLIS,
            allow_while_idle_quota: 72,
            allow_while_idle_window_millis: 60 * 60_000,
            allow_while_idle_compat_quota: 7,
            allow_while_idle_compat_window_millis: 60 * 60_000,
            priority_alarm_delay_millis: 9 * 60_000,
            min_device_idle_fuzz_millis: 2 * 60_000,
            max_device_idle_fuzz_millis: 15 * 60_000,
            cached_listener_removal_delay_millis: 10_000,
            temporary_quota_bump: 0,
            delay_nonwakeup_while_screen_off: true,
            tare_enabled: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// App standby bucket supplied live by UsageStats.
pub enum StandbyBucket {
    /// Active bucket.
    Active,
    /// Working-set bucket.
    WorkingSet,
    /// Frequent bucket.
    Frequent,
    /// Rare bucket.
    Rare,
    /// Restricted bucket with its separate quota window.
    Restricted,
    /// Never-used bucket.
    Never,
}

impl StandbyBucket {
    fn quota_index(self) -> usize {
        match self {
            Self::Active => 0,
            Self::WorkingSet => 1,
            Self::Frequent => 2,
            Self::Rare | Self::Restricted => 3,
            Self::Never => 4,
        }
    }
}

#[derive(Clone, Copy, Debug)]
/// Live cross-owner policy facts for one alarm evaluation.
pub struct AlarmPolicyFacts {
    /// AppStateTracker currently restricts the source under battery saver.
    pub battery_saver_restricted: bool,
    /// Current UsageStats standby bucket.
    pub standby_bucket: StandbyBucket,
    /// TARE currently finds this alarm affordable.
    pub tare_affordable: bool,
}

#[derive(Default)]
struct AppWakeupHistory {
    window_millis: i64,
    entries: BTreeMap<(i32, Option<String>), VecDeque<i64>>,
}

impl AppWakeupHistory {
    fn with_window(window_millis: i64) -> Self {
        Self {
            window_millis,
            entries: BTreeMap::new(),
        }
    }

    fn record(&mut self, package: &Option<String>, user: i32, now: i64) {
        let history = self.entries.entry((user, package.clone())).or_default();
        if history.back().map_or(true, |last| *last < now) {
            history.push_back(now);
        }
        while history.len() > 1
            && history
                .front()
                .zip(history.back())
                .map_or(false, |(first, last)| {
                    first.saturating_add(self.window_millis) < *last
                })
        {
            history.pop_front();
        }
    }

    fn count(&self, package: &Option<String>, user: i32) -> usize {
        self.entries
            .get(&(user, package.to_owned()))
            .map_or(0, VecDeque::len)
    }

    fn nth_last(&self, package: &Option<String>, user: i32, n: usize) -> i64 {
        if n == 0 {
            return 0;
        }
        self.entries
            .get(&(user, package.to_owned()))
            .and_then(|history| history.get(history.len().checked_sub(n)?))
            .copied()
            .unwrap_or(0)
    }

    fn remove_user(&mut self, user: i32) {
        self.entries
            .retain(|(entry_user, _), _| *entry_user != user);
    }

    fn remove_package(&mut self, package: &str, user: i32) {
        self.entries.remove(&(user, Some(package.to_owned())));
    }
}

pub(crate) struct PolicyState {
    standby: AppWakeupHistory,
    allow_while_idle: AppWakeupHistory,
    allow_while_idle_compat: AppWakeupHistory,
    last_priority_dispatch: BTreeMap<i32, i64>,
    temporary_quota: BTreeMap<(i32, Option<String>), TemporaryQuota>,
}

struct TemporaryQuota {
    remaining: usize,
    expiration_elapsed: i64,
    last_usage_elapsed: i64,
}

impl PolicyState {
    pub(crate) fn new(constants: &AlarmConstants) -> Self {
        Self {
            standby: AppWakeupHistory::with_window(constants.app_standby_window_millis),
            allow_while_idle: AppWakeupHistory::with_window(
                constants.allow_while_idle_window_millis,
            ),
            allow_while_idle_compat: AppWakeupHistory::with_window(
                constants.allow_while_idle_compat_window_millis,
            ),
            last_priority_dispatch: BTreeMap::new(),
            temporary_quota: BTreeMap::new(),
        }
    }

    pub(crate) fn apply(
        &mut self,
        alarm: &mut Alarm,
        facts: AlarmPolicyFacts,
        constants: &AlarmConstants,
        now_elapsed: i64,
        idle_until_elapsed: Option<i64>,
        app_standby_parole: bool,
    ) {
        self.apply_battery_saver(alarm, facts.battery_saver_restricted, constants, now_elapsed);
        self.apply_device_idle(alarm, constants, now_elapsed, idle_until_elapsed);
        self.apply_standby(alarm, facts.standby_bucket, constants, now_elapsed,
            app_standby_parole);
        let tare_time =
            if !constants.tare_enabled || is_exempt_from_tare(alarm) || facts.tare_affordable {
                now_elapsed
            } else {
                now_elapsed.saturating_add(INDEFINITE_DELAY_MILLIS)
            };
        alarm.set_policy_elapsed(POLICY_TARE, tare_time);
    }

    pub(crate) fn apply_battery_saver(
        &self,
        alarm: &mut Alarm,
        restricted: bool,
        constants: &AlarmConstants,
        now: i64,
    ) {
        // The original calculator returns without changing the policy of an exempt alarm.
        if is_exempt_from_battery_saver(alarm) { return; }
        let policy_time = if !restricted
            || alarm.flags & FLAG_ALLOW_WHILE_IDLE_UNRESTRICTED != 0
        {
            now
        } else if is_allowed_while_idle_restricted(alarm) {
            self.when_allowed_while_idle(alarm, constants, now)
        } else if alarm.flags & FLAG_PRIORITIZE != 0 {
            self.last_priority_dispatch
                .get(&alarm.creator_uid)
                .map_or(now, |last| {
                    last.saturating_add(constants.priority_alarm_delay_millis)
                })
        } else {
            now.saturating_add(INDEFINITE_DELAY_MILLIS)
        };
        alarm.set_policy_elapsed(POLICY_BATTERY_SAVER, policy_time);
    }

    pub(crate) fn apply_device_idle(
        &self,
        alarm: &mut Alarm,
        constants: &AlarmConstants,
        now: i64,
        idle_until_elapsed: Option<i64>,
    ) {
        let Some(idle_until) = idle_until_elapsed else {
            alarm.set_policy_elapsed(POLICY_DEVICE_IDLE, now);
            return;
        };
        let policy_time =
            if alarm.flags & (FLAG_ALLOW_WHILE_IDLE_UNRESTRICTED | FLAG_WAKE_FROM_IDLE) != 0 {
                now
            } else if is_allowed_while_idle_restricted(alarm) {
                self.when_allowed_while_idle(alarm, constants, now)
                    .min(idle_until)
            } else if alarm.flags & FLAG_PRIORITIZE != 0 {
                self.last_priority_dispatch
                    .get(&alarm.creator_uid)
                    .map_or(now, |last| {
                        last.saturating_add(constants.priority_alarm_delay_millis)
                    })
                    .min(idle_until)
            } else {
                idle_until
            };
        alarm.set_policy_elapsed(POLICY_DEVICE_IDLE, policy_time);
    }

    pub(crate) fn apply_standby(
        &mut self,
        alarm: &mut Alarm,
        bucket: StandbyBucket,
        constants: &AlarmConstants,
        now: i64,
        app_standby_parole: bool,
    ) -> bool {
        if constants.tare_enabled || is_exempt_from_app_standby(alarm) || app_standby_parole {
            // Original early return does not clear mUsingReserveQuota.
            return alarm.set_policy_elapsed(POLICY_APP_STANDBY, now);
        }
        self.apply_standby_bucket(alarm, bucket, constants, now)
    }

    pub(crate) fn apply_standby_bucket(&mut self, alarm: &mut Alarm, bucket: StandbyBucket,
        constants: &AlarmConstants, now: i64) -> bool {
        let user = user_id(alarm.creator_uid);
        let count = self.standby.count(&alarm.source_package, user);
        if bucket == StandbyBucket::Restricted {
            if count > 0 {
                let last = self.standby.nth_last(&alarm.source_package, user,
                    constants.restricted_quota);
                if now.wrapping_sub(last) < constants.restricted_window_millis {
                    return alarm.set_policy_elapsed(POLICY_APP_STANDBY,
                        last.wrapping_add(constants.restricted_window_millis));
                }
            }
        } else {
            let quota = constants.app_standby_quotas[bucket.quota_index()];
            if count as i64 >= i64::from(quota) {
                if self.temporary_quota.get(&(user, alarm.source_package.clone()))
                    .map_or(false, |reserve| reserve.remaining > 0 && now <= reserve.expiration_elapsed) {
                    alarm.using_reserve_quota = true;
                    return alarm.set_policy_elapsed(POLICY_APP_STANDBY, now);
                }
                let when = if quota <= 0 { now.wrapping_add(INDEFINITE_DELAY_MILLIS) }
                    else { self.standby.nth_last(&alarm.source_package, user, quota as usize)
                        .wrapping_add(constants.app_standby_window_millis) };
                return alarm.set_policy_elapsed(POLICY_APP_STANDBY, when);
            }
        }
        alarm.using_reserve_quota = false;
        alarm.set_policy_elapsed(POLICY_APP_STANDBY, now)
    }

    fn when_allowed_while_idle(&self, alarm: &Alarm, constants: &AlarmConstants, now: i64) -> i64 {
        let user = user_id(alarm.creator_uid);
        let (history, quota, window) = if alarm.flags & FLAG_ALLOW_WHILE_IDLE != 0 {
            (
                &self.allow_while_idle,
                constants.allow_while_idle_quota,
                constants.allow_while_idle_window_millis,
            )
        } else {
            (
                &self.allow_while_idle_compat,
                constants.allow_while_idle_compat_quota,
                constants.allow_while_idle_compat_window_millis,
            )
        };
        if history.count(&alarm.source_package, user) < quota {
            now
        } else {
            history
                .nth_last(&alarm.source_package, user, quota)
                .saturating_add(window)
        }
    }

    pub(crate) fn record_delivery(&mut self, alarm: &Alarm, now: i64, doze_or_battery_saver: bool) {
        let user = user_id(alarm.creator_uid);
        if doze_or_battery_saver && is_allowed_while_idle_restricted(alarm) {
            if alarm.flags & FLAG_ALLOW_WHILE_IDLE != 0 {
                self.allow_while_idle
                    .record(&alarm.source_package, user, now);
            } else {
                self.allow_while_idle_compat
                    .record(&alarm.source_package, user, now);
            }
        } else if doze_or_battery_saver && alarm.flags & FLAG_PRIORITIZE != 0 {
            self.last_priority_dispatch.insert(alarm.creator_uid, now);
        }
        if !is_exempt_from_app_standby(alarm) {
            if alarm.using_reserve_quota {
                if let Some(reserve) = self
                    .temporary_quota
                    .get_mut(&(user, alarm.source_package.clone()))
                {
                    if now > reserve.last_usage_elapsed
                        && now <= reserve.expiration_elapsed
                        && reserve.remaining > 0
                    {
                        reserve.remaining -= 1;
                        reserve.last_usage_elapsed = now;
                    }
                }
            } else {
                self.standby.record(&alarm.source_package, user, now);
            }
        }
        self.temporary_quota
            .retain(|_, reserve| reserve.expiration_elapsed >= now);
    }

    pub(crate) fn remove_user_priority(&mut self, user: i32) {
        self.last_priority_dispatch.retain(|uid, _| user_id(*uid) != user);
    }

    pub(crate) fn remove_user_histories(&mut self, user: i32) {
        self.standby.remove_user(user);
        self.allow_while_idle.remove_user(user);
        self.allow_while_idle_compat.remove_user(user);
        self.temporary_quota
            .retain(|(entry_user, _), _| *entry_user != user);
    }

    pub(crate) fn remove_uid_priority(&mut self, uid: i32) {
        self.last_priority_dispatch.remove(&uid);
    }

    pub(crate) fn remove_package(&mut self, package: &str, user: i32) {
        self.standby.remove_package(package, user);
        self.allow_while_idle.remove_package(package, user);
        self.allow_while_idle_compat.remove_package(package, user);
        self.temporary_quota.remove(&(user, Some(package.to_owned())));
    }

    pub(crate) fn update_windows(&mut self, constants: &AlarmConstants) {
        self.standby.window_millis = constants.app_standby_window_millis;
        self.allow_while_idle.window_millis = constants.allow_while_idle_window_millis;
        self.allow_while_idle_compat.window_millis =
            constants.allow_while_idle_compat_window_millis;
    }

    pub(crate) fn replenish_temporary_quota(
        &mut self,
        package: &str,
        user: i32,
        quota: usize,
        now: i64,
    ) {
        if quota == 0 {
            return;
        }
        self.temporary_quota.insert(
            (user, Some(package.to_owned())),
            TemporaryQuota {
                remaining: quota,
                expiration_elapsed: now.saturating_add(DAY_MILLIS),
                last_usage_elapsed: 0,
            },
        );
    }
}

pub(crate) fn is_allowed_while_idle_restricted(alarm: &Alarm) -> bool {
    alarm.flags & (FLAG_ALLOW_WHILE_IDLE | FLAG_ALLOW_WHILE_IDLE_COMPAT) != 0
}

pub(crate) fn is_exempt_from_app_standby(alarm: &Alarm) -> bool {
    alarm.is_alarm_clock()
        || crate::native_alarm::model::is_core_uid(alarm.creator_uid)
        || alarm.flags & (FLAG_ALLOW_WHILE_IDLE_UNRESTRICTED | FLAG_ALLOW_WHILE_IDLE) != 0
}

pub(crate) fn is_exempt_from_tare(alarm: &Alarm) -> bool {
    alarm.is_alarm_clock()
        || crate::native_alarm::model::is_core_uid(alarm.creator_uid)
        || alarm.flags & FLAG_ALLOW_WHILE_IDLE_UNRESTRICTED != 0
}

pub(crate) fn is_exempt_from_battery_saver(alarm: &Alarm) -> bool {
    if alarm.is_alarm_clock() || crate::native_alarm::model::is_core_uid(alarm.creator_uid) {
        return true;
    }
    matches!(alarm.operation_kind,
        Some(crate::native_alarm::model::PendingIntentKind::Activity
            | crate::native_alarm::model::PendingIntentKind::ForegroundService))
}
