// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PowerManagerService.SuspendBlockerImpl. Each original blocker owns its monitor/count;
//! the HAL/suspend authority and Trace engine remain in their existing shared C++ owners.
#[cfg(native_services_image)]
use native_framework::native_system_time;
#[cfg(not(native_services_image))]
use native_system_time_client as native_system_time;

use crate::native_power::NativePowerEffects;
use native_monitor_client::Monitor;
use std::collections::BTreeMap;
use std::ffi::CString;
use std::os::raw::c_char;
use std::sync::{Arc, Mutex};

pub(in crate::native_power) const UNKNOWN_ID: &str = "unknown";
pub(in crate::native_power) const HOLDING_DISPLAY: &str = "holding display";

extern "C" {
    fn native_power_suspend_blocker_trace_begin(name: *const c_char, cookie: i32);
    fn native_power_suspend_blocker_trace_end(cookie: i32);
}

#[derive(Default)]
struct State {
    count: i32,
    open_reference_times: BTreeMap<String, Vec<i64>>,
}

pub(in crate::native_power) struct SuspendBlocker {
    name: &'static str,
    trace_name: CString,
    // String.hashCode is the original runtime Trace cookie, not a source-integrity hash.
    name_hash: i32,
    monitor: Monitor,
    // Short storage borrows only; no Rust borrow/MutexGuard survives native calls or WTF.
    state: Mutex<State>,
    native: Arc<dyn NativePowerEffects>,
}

impl SuspendBlocker {
    pub(in crate::native_power) fn new(name: &'static str, native: Arc<dyn NativePowerEffects>) -> Self {
        Self {
            name,
            trace_name: CString::new(name).expect("Power's fixed suspend-blocker names"),
            name_hash: name.encode_utf16().fold(0i32,
                |hash, unit| hash.wrapping_mul(31).wrapping_add(i32::from(unit))),
            monitor: Monitor::new(),
            state: Mutex::new(State::default()),
            native,
        }
    }

    pub(in crate::native_power) fn acquire(&self, id: &str) -> Result<(), String> {
        let _monitor = self.monitor.enter();
        let first = {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            state.open_reference_times.entry(id.to_owned()).or_default()
                .push(native_system_time::current_time_millis());
            state.count = state.count.wrapping_add(1);
            state.count == 1
        };
        if first {
            unsafe { native_power_suspend_blocker_trace_begin(self.trace_name.as_ptr(), self.name_hash) };
            self.native.acquire_suspend_blocker(self.name)?;
        }
        Ok(())
    }

    pub(in crate::native_power) fn release(&self, id: &str) -> Result<(), String> {
        let _monitor = self.monitor.enter();
        let count = {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            if let Some(times) = state.open_reference_times.get_mut(id) {
                times.pop();
            }
            state.count = state.count.wrapping_sub(1);
            state.count
        };
        match count.cmp(&0) {
            std::cmp::Ordering::Equal => {
                self.native.release_suspend_blocker(self.name)?;
                unsafe { native_power_suspend_blocker_trace_end(self.name_hash) };
            }
            std::cmp::Ordering::Less => {
                // Original new Throwable is captured at the release failure, not reconstructed
                // later in AMS. Reporting may reenter this blocker under its recursive monitor.
                let cause = std::backtrace::Backtrace::force_capture().to_string();
                native_framework::native_log_wtf::wtf(native_framework::native_log_wtf::SYSTEM, "PowerManagerService",
                    &format!("Suspend blocker \"{}\" was released without being acquired!", self.name),
                    Some(&cause));
                self.state.lock().unwrap_or_else(|error| error.into_inner()).count = 0;
            }
            std::cmp::Ordering::Greater => {}
        }
        Ok(())
    }

    fn finalize(&self) -> Result<(), String> {
        let held = self.state.lock().unwrap_or_else(|error| error.into_inner()).count != 0;
        if held {
            native_framework::native_log_wtf::wtf(native_framework::native_log_wtf::SYSTEM, "PowerManagerService",
                &format!("Suspend blocker \"{}\" was finalized without being released!", self.name),
                None);
            self.state.lock().unwrap_or_else(|error| error.into_inner()).count = 0;
            self.native.release_suspend_blocker(self.name)?;
            unsafe { native_power_suspend_blocker_trace_end(self.name_hash) };
        }
        Ok(())
    }
}

impl Drop for SuspendBlocker {
    fn drop(&mut self) {
        // FinalizerDaemon reports, then contains a finalizer's thrown exception. Preserve
        // report/reset/release/trace order without a new daemon or constructor rollback.
        if let Err(error) = self.finalize() {
            native_framework::native_log_output::error(native_framework::native_log_output::MAIN, "System",
                &format!("Uncaught exception thrown by finalizer: {error}"));
        }
    }
}
