// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Constructor-reached AutomaticOnOffKeepaliveTracker, including its real daily stats alarm.
//! Live socket keepalive producers remain on their original later Binder/Handler edge.

use crate::keepalive_resources::KeepaliveResourceError;
use crate::keepalive_stats_tracker::{KeepaliveStatsError, KeepaliveStatsTracker};
use crate::keepalive_tracker::KeepaliveTracker;
use binder::SpIBinder;
use native_context_sdk::Error as Status;
use native_alarm_listener_sdk::OnAlarmListener;
use native_context_sdk::{Context as NativeApplicationContext, AlarmManager as NativeContextAlarmManager};
use native_handler_runtime::{elapsed_realtime_millis, CallbackFailure, Handler};
use std::error::Error;
use std::fmt;
use std::sync::Arc;

const TAG: &str = "AutomaticOnOffKeepaliveTracker";
const ELAPSED_REALTIME_WAKEUP: i32 = 2;
const METRICS_COLLECTION_DURATION_MS: i64 = 86_400_000;

/// Errors retain the original constructor slot, before any later CS field is published.
#[derive(Debug)]
pub enum AutomaticKeepaliveError {
    /// The second original Context.NETD_SERVICE query failed.
    Netd(CallbackFailure),
    /// KeepaliveTracker's first resource and TCP controller construction failed.
    Keepalive(KeepaliveResourceError),
    /// Context.getSystemService(AlarmManager.class) failed or returned null.
    AlarmManager(Status),
    /// KeepaliveStatsTracker's subscription/receiver/BackgroundThread setup failed.
    Stats(KeepaliveStatsError),
    /// The original daily AlarmManager.set call failed after all preceding side effects.
    AlarmSet(Status),
}

impl fmt::Display for AutomaticKeepaliveError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Netd(error) => write!(out, "automatic keepalive netd: {error}"),
            Self::Keepalive(error) => write!(out, "automatic KeepaliveTracker: {error}"),
            Self::AlarmManager(error) => write!(out, "automatic AlarmManager: {error}"),
            Self::Stats(error) => write!(out, "automatic KeepaliveStatsTracker: {error}"),
            Self::AlarmSet(error) => write!(out, "automatic daily AlarmManager.set: {error}"),
        }
    }
}
impl Error for AutomaticKeepaliveError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Netd(error) => Some(error),
            Self::Keepalive(error) => Some(error),
            Self::AlarmManager(error) | Self::AlarmSet(error) => Some(error),
            Self::Stats(error) => Some(error),
        }
    }
}

struct DailyAlarmState {
    alarm: NativeContextAlarmManager,
    handler: Handler,
    stats: KeepaliveStatsTracker,
    base: i64,
}

/// The same Context, netd, KeepaliveTracker and daily alarm callback captured by the original
/// constructor. `mAutomaticOnOffKeepalives` starts empty; no live socket is invented here.
pub struct AutomaticOnOffKeepaliveTracker {
    #[allow(dead_code)] // Used by original socket/permission consumers after registration.
    context: NativeApplicationContext,
    #[allow(dead_code)] // Separate Context.NETD_SERVICE lookup from CS's mNetd.
    netd: Option<SpIBinder>,
    keepalive: KeepaliveTracker,
    #[allow(dead_code)] // Alarm callback retains this state through the shared listener wrapper.
    daily_alarm: Arc<DailyAlarmState>,
}

impl AutomaticOnOffKeepaliveTracker {
    /// Executes the original constructor order through the first 24-hour wakeup alarm.
    pub fn new(
        context: NativeApplicationContext,
        handler: Handler,
    ) -> Result<Self, AutomaticKeepaliveError> {
        let netd = context
            .netd_service()
            .map_err(|error| AutomaticKeepaliveError::Netd(error.into_callback_failure()))?;
        let keepalive = KeepaliveTracker::new(context.clone(), handler.clone())
            .map_err(AutomaticKeepaliveError::Keepalive)?;
        let alarm = context
            .alarm_manager()
            .map_err(AutomaticKeepaliveError::AlarmManager)?;
        let stats = KeepaliveStatsTracker::new(context.clone(), handler.clone())
            .map_err(AutomaticKeepaliveError::Stats)?;
        // Java evaluates elapsedRealtime and mMetricsWriteTimeBase only after the stats
        // receiver/listener setup. A null manager throws at the following set, not earlier.
        let time = elapsed_realtime_millis() as i64;
        let base = time % METRICS_COLLECTION_DURATION_MS;
        let alarm = alarm.ok_or_else(|| {
            AutomaticKeepaliveError::AlarmManager(Status::Original(
                native_context_sdk::null_pointer_failure()))
        })?;
        let daily_alarm = Arc::new(DailyAlarmState {
            alarm,
            handler,
            stats,
            base,
        });
        schedule(daily_alarm.clone(), base + METRICS_COLLECTION_DURATION_MS)
            .map_err(AutomaticKeepaliveError::AlarmSet)?;
        Ok(Self {
            context,
            netd,
            keepalive,
            daily_alarm,
        })
    }

    /// Same KeepaliveTracker resource authority retained by the automatic tracker.
    pub fn keepalive_tracker(&self) -> &KeepaliveTracker {
        &self.keepalive
    }
}

fn schedule(state: Arc<DailyAlarmState>, trigger: i64) -> Result<(), Status> {
    let callback_state = state.clone();
    // Each `this::writeMetricsAndRescheduleAlarm` expression is a new listener object. The
    // shared Alarm owner retains that object's identity until callback completion.
    let listener = OnAlarmListener::new(move || {
        callback_state.stats.write_and_reset_metrics()?;
        let time = elapsed_realtime_millis() as i64;
        let next = callback_state.base
            + (time - time % METRICS_COLLECTION_DURATION_MS)
            + METRICS_COLLECTION_DURATION_MS;
        schedule(callback_state.clone(), next).map_err(Status::into_callback_failure)
    });
    state.alarm.set_listener_legacy(
        ELAPSED_REALTIME_WAKEUP,
        trigger,
        Some(TAG),
        &listener,
        Some(&state.handler),
    )
}
