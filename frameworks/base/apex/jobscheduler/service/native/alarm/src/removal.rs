// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AlarmManagerService.RemovedAlarm: bounded diagnostic values, never retained deliveries.

use crate::native_alarm::model::{Alarm, AlarmType, ClockSnapshot, POLICY_COUNT};
use std::sync::Arc;

#[derive(Clone, Copy)]
pub(crate) enum RemovalReason {
    Undefined = 0,
    AlarmCancelled = 1,
    ExactPermissionRevoked = 2,
    DataCleared = 3,
    PendingIntentCancelled = 4,
    ListenerBinderDied = 5,
    ListenerCached = 6,
}

/// Original RemovedAlarm/Alarm.Snapshot fields for the owner dump path.
#[derive(Clone, Debug)]
pub struct RemovedAlarm {
    /// Original alarm type.
    pub alarm_type: AlarmType,
    /// Original nullable statsTag, without retaining a PendingIntent or listener.
    pub tag: Option<Arc<str>>,
    /// Policy deadlines copied when the record is removed.
    pub policy_when_elapsed: [i64; POLICY_COUNT],
    /// Elapsed-realtime removal sample.
    pub when_removed_elapsed: i64,
    /// Wall-clock removal sample.
    pub when_removed_rtc: i64,
    /// Original integer removal reason.
    pub reason: i32,
}

impl RemovedAlarm {
    pub(crate) fn new(alarm: &Alarm, reason: RemovalReason, clocks: ClockSnapshot) -> Self {
        Self {
            alarm_type: alarm.alarm_type,
            tag: alarm.stats_tag.clone(),
            policy_when_elapsed: alarm.policy_when_elapsed,
            when_removed_elapsed: clocks.elapsed_realtime_millis,
            when_removed_rtc: clocks.current_time_millis,
            reason: reason as i32,
        }
    }
}
