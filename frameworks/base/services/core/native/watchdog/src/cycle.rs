// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Watchdog.run's wait-and-classify block, before logWatchog and the final restart decision.
//! No thread is started here and there is no placeholder diagnostic/fatal callback. The final
//! run loop must consume TimeoutReport through the original diagnostic owners before continuing.
use super::{lock, Completion, HandlerChecker, Watchdog};
use native_framework::native_handler_runtime::{uptime_millis, CallbackFailure};
use native_monitor_client::WaitError;
use std::sync::atomic::Ordering;
use std::sync::Arc;

/// Original loop branch after a complete uptime-based observation interval.
pub enum CheckOutcome {
    /// Completed/waiting, or an already reported half timeout; no diagnostic this iteration.
    Continue,
    /// The original same-lock snapshot to be consumed outside mLock by logWatchog/terminal code.
    Timeout(TimeoutReport),
}

/// Original Watchdog.run locals at the diagnostic boundary; these are not another authority.
pub struct TimeoutReport {
    /// True only for the first WAITED_HALF observation since completion/full-timeout handling.
    pub half_watchdog: bool,
    /// Subject generated from the selected original HandlerCheckers under mLock.
    pub subject: String,
    /// Original interesting process list snapshot; initially contains system_server itself.
    pub pids: Vec<i32>,
    /// Original mAllowRestart snapshot for a full timeout; true for the half-timeout branch.
    pub allow_restart: bool,
    // Retain the actual selected checkers through the full-timeout diagnostics boundary.
    blocked_checkers: Vec<Arc<HandlerChecker>>,
}

impl TimeoutReport {
    /// The same selected HandlerChecker objects, not a second classification snapshot.
    pub(in crate::native_watchdog) fn blocked_checkers(&self) -> &[Arc<HandlerChecker>] {
        &self.blocked_checkers
    }
}

impl Watchdog {
    /// One original run-loop wait/classification block. waited_half is the run thread's local
    /// flag, reset after a full-timeout keep-waiting decision by that same loop. This API neither
    /// performs diagnostics nor claims that a full Watchdog thread is available to start.
    pub fn check_cycle(&self, waited_half: &mut bool) -> Result<CheckOutcome, CallbackFailure> {
        let timeout_millis = self.watchdog_timeout_millis.load(Ordering::SeqCst);
        let check_interval = timeout_millis / 2;
        let guard = self.owner_lock.enter();
        let multiplier = native_framework::native_build_time::hw_timeout_multiplier().map_err(CallbackFailure::new)?;
        // Only checker default timeouts receive the hardware multiplier. The observation wait
        // interval remains timeout/2; custom checker timeouts are passed through unchanged.
        self.schedule_checks(timeout_millis.wrapping_mul(i64::from(multiplier)))?;

        // Debug.isDebuggerConnected is the removed VMDebug/JDWP hook (ART VMDebug.cc154),
        // not an Android native-debugger query. Do not add a JDWP stub or substitute TracerPid.
        let start = uptime_millis() as i64;
        let mut remaining = check_interval;
        while remaining > 0 {
            // No Rust storage borrow survives Object.wait's unlock, reentry and reacquisition.
            match guard.wait(remaining, 0) {
                Ok(()) => {}
                Err(WaitError::Interrupted) => {
                    // Interrupted status is already consumed by the shared Monitor. Match the
                    // original Log.wtf (MAIN), then recalculate remaining uptime and keep waiting.
                    let cause = std::backtrace::Backtrace::force_capture().to_string();
                    native_framework::native_log_wtf::wtf(native_framework::native_log_wtf::MAIN, "Watchdog",
                        &WaitError::Interrupted.to_string(), Some(&cause));
                }
                Err(error) => return Err(CallbackFailure::new(error)),
            }
            remaining = check_interval.wrapping_sub((uptime_millis() as i64).wrapping_sub(start));
        }

        let completion = self.evaluate_completion();
        match completion {
            Completion::Completed => {
                *waited_half = false;
                native_framework::native_log_output::info_record(native_framework::native_log_output::SYSTEM, "Watchdog",
                    "COMPLETED waitedHalf=false");
                return Ok(CheckOutcome::Continue);
            }
            Completion::Waiting => return Ok(CheckOutcome::Continue),
            Completion::WaitedHalf if *waited_half => return Ok(CheckOutcome::Continue),
            Completion::WaitedHalf => {
                native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, "Watchdog", "WAITED_HALF");
                *waited_half = true;
            }
            Completion::Overdue => {}
        }
        let half_watchdog = completion == Completion::WaitedHalf;
        // Re-evaluate each checker as AOSP does: time can advance between the maximum-state
        // evaluation and selecting checkers at that state. Do not reuse cached classifications.
        let entries = lock(&self.checkers).clone();
        let blocked_checkers: Vec<_> = entries.into_iter()
            .filter(|entry| entry.checker.completion() == completion).map(|entry| entry.checker).collect();
        let subject = blocked_checkers.iter().map(|checker| checker.describe_blocked_state())
            .collect::<Vec<_>>().join(", ");
        let allow_restart = half_watchdog || *lock(&self.allow_restart);
        let pids = lock(&self.interesting_processes).clone();
        Ok(CheckOutcome::Timeout(TimeoutReport {
            half_watchdog, subject, pids, allow_restart, blocked_checkers,
        }))
    }
}
