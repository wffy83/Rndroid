// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original six AlarmManagerService options fields and Constants' allowlist update.
use native_framework::native_broadcast_options::BroadcastOptions;
use native_framework::native_activity_options::ActivityOptionsReference;
use native_framework::native_pending_intent_client::PendingIntentOptions;
use crate::native_alarm::{AlarmError, IdleOptions};

pub(crate) struct Options {
    with_fgs: BroadcastOptions,
    with_fgs_alarm_clock: BroadcastOptions,
    without_fgs: BroadcastOptions,
    pub time: BroadcastOptions,
    activity_restrict_bal: ActivityOptionsReference,
    broadcast_restrict_bal: BroadcastOptions,
    // Original Constants.mLastAllowWhileIdleWhitelistDuration, not a config provider cache.
    last_allowlist_duration: i64,
}
fn make_basic_alarm() -> BroadcastOptions {
    let mut options = BroadcastOptions::make_basic();
    options.set_alarm_broadcast(true);
    options
}
impl Options {
    pub fn new() -> Self {
        Self { with_fgs: make_basic_alarm(), with_fgs_alarm_clock: make_basic_alarm(),
            without_fgs: make_basic_alarm(), time: make_basic_alarm(),
            activity_restrict_bal: ActivityOptionsReference::make_basic(),
            broadcast_restrict_bal: make_basic_alarm(), last_allowlist_duration: -1 }
    }
    pub fn restrict_bal_on_start(&mut self) {
        self.with_fgs.set_pending_intent_background_activity_launch_allowed(false);
        self.with_fgs_alarm_clock.set_pending_intent_background_activity_launch_allowed(false);
        self.without_fgs.set_pending_intent_background_activity_launch_allowed(false);
        self.time.set_pending_intent_background_activity_launch_allowed(false);
        self.activity_restrict_bal.set_pending_intent_background_activity_launch_allowed(false);
        self.broadcast_restrict_bal.set_pending_intent_background_activity_launch_allowed(false);
    }
    pub fn update_allowlist_duration(&mut self, duration: i64) {
        if self.last_allowlist_duration == duration { return; }
        self.last_allowlist_duration = duration;
        self.with_fgs.set_temporary_app_allowlist(duration, 0, 302, Some(""));
        self.with_fgs_alarm_clock.set_temporary_app_allowlist(duration, 0, 301, Some(""));
        self.without_fgs.set_temporary_app_allowlist(duration, 1, -1, Some(""));
    }
    pub fn idle_snapshot(&self, selection: IdleOptions) -> Result<PendingIntentOptions, AlarmError> {
        let options = match selection {
            IdleOptions::WithForegroundService => &self.with_fgs,
            IdleOptions::WithForegroundServiceForAlarmClock => &self.with_fgs_alarm_clock,
            IdleOptions::WithoutForegroundService => &self.without_fgs,
        };
        options.snapshot().map(Into::into).map_err(|error| AlarmError::IllegalState(error.to_string()))
    }
    pub fn operation_snapshot(&self, activity: bool) -> Result<PendingIntentOptions, AlarmError> {
        if activity { Ok(self.activity_restrict_bal.snapshot().into()) }
        else { self.broadcast_restrict_bal.snapshot().map(Into::into)
            .map_err(|error| AlarmError::IllegalState(error.to_string())) }
    }
}
