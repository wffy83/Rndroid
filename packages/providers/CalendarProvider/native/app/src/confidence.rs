// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! CalendarConfidenceChecker over its original Context, same preferences and clocks.
use crate::error::Result;
use native_context_sdk::Context;
use native_monitor_client::Monitor;
use native_shared_preferences_client::NativeSharedPreferences;

pub(crate) struct CalendarConfidenceChecker {
    context: Context,
    monitor: Monitor,
    preferences: NativeSharedPreferences,
}
impl CalendarConfidenceChecker {
    pub(crate) fn new(context: Context) -> Result<Self> {
        let monitor = Monitor::new();
        let preferences = context.get_shared_preferences_named("sanity")?;
        Ok(Self { context, monitor, preferences })
    }
    fn boot_count(&self) -> Result<i64> {
        // Original getContentResolver receiver is evaluated for each getBootCount.
        let resolver = self.context.content_resolver().map_err(|error| error.into_callback_failure())?;
        Ok(native_settings_app_sdk::global_long(&resolver.resolver_client(), "boot_count", 0)?)
    }
    fn user_unlock_time(&self) -> Result<i64> {
        let manager = self.context.user_manager().map_err(|error| error.into_callback_failure())?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // start is read even though DEBUG=false in the original class.
        let _start = manager.user_start_realtime().map_err(|error| error.into_callback_failure())?;
        Ok(manager.user_unlock_realtime().map_err(|error| error.into_callback_failure())?)
    }
    /// The caller supplies the SAME original CalendarAlarmManager group entry.
    /// It may explicitly defer that group only under the approved core diagnostic.
    pub(crate) fn check_last_check_time(&self,
        check_next_alarm: impl FnOnce() -> Result<()>) -> Result<bool> {
        let _monitor = self.monitor.enter();
        let last_boot = self.preferences.get_long("last_check_boot_count", -1)?;
        let last_check = self.preferences.get_long("last_check_realtime", -1)?;
        let last_wtf = self.preferences.get_long("last_wtf_realtime", 0)?;
        let now_boot = self.boot_count()?;
        let now = native_system_clock_client::elapsed_realtime();
        let unlocked = self.user_unlock_time()?;
        if last_boot != now_boot {
            if unlocked == 0 || now.wrapping_sub(unlocked) <= 15 * 60 * 1000 {
                return Ok(true);
            }
        } else if now.wrapping_sub(last_wtf) <= 60 * 60 * 1000
            || now.wrapping_sub(last_check) <= (24 * 60 - 15) * 60 * 1000 {
            return Ok(true);
        }
        native_log_wtf::wtf_message(native_log_wtf::SYSTEM, "CalendarConfidenceChecker",
            &format!("Last check time {last_check} was too old. now={now} (boot count={last_boot}/{now_boot})"))
            .map_err(|error| error.into_callback_failure())?;
        let editor = self.preferences.edit()?;
        editor.put_long("last_check_realtime", 0)?;
        editor.put_long("last_wtf_realtime", now)?;
        editor.put_long("last_check_boot_count", self.boot_count()?)?;
        editor.apply()?;
        check_next_alarm()?;
        Ok(false)
    }
}
