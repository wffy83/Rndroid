// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ATMS's original launch power reasons and H.END_POWER_MODE_UNKNOWN_VISIBILITY_MSG.

use crate::native_activity_task_manager::ActivityTaskManagerAuthority;
use native_framework::native_handler_runtime::{CallbackFailure, HandlerError,
    MessageOptions, TypedEventDispatcher};
use std::sync::Arc;

const END_UNKNOWN_VISIBILITY: i32 = 3;
const UNKNOWN_VISIBILITY_REASON: i32 = 4;
const PROCESS_STATE_TOP_SLEEPING: i32 = 12;

struct LaunchPowerDispatcher;

impl TypedEventDispatcher<Arc<ActivityTaskManagerAuthority>> for LaunchPowerDispatcher {
    fn dispatch(&self, service: Arc<ActivityTaskManagerAuthority>) {
        self.try_dispatch(service).expect("ATMS launch-power Handler callback failed");
    }

    fn try_dispatch(&self, service: Arc<ActivityTaskManagerAuthority>)
        -> Result<(), CallbackFailure> {
        let _global = service.global_lock.monitor.enter();
        service.lock_state().map_err(CallbackFailure::new)?
            .retain_power_mode_and_top_process_state = false;
        service.end_launch_power_mode(UNKNOWN_VISIBILITY_REASON)?;
        let (top, state) = {
            let owner = service.lock_state().map_err(CallbackFailure::new)?;
            (owner.top_app.clone(), owner.top_process_state)
        };
        if let Some(top) = top.filter(|_| state == PROCESS_STATE_TOP_SLEEPING) {
            top.update_process_info(false, false, true, false)?;
        }
        Ok(())
    }
}

impl ActivityTaskManagerAuthority {
    /// Original startLaunchPowerMode. The caller holds the same ATMS global monitor.
    pub fn start_launch_power_mode(self: &Arc<Self>, reason: i32) -> Result<(), CallbackFailure> {
        let power = self.lock_state().map_err(CallbackFailure::new)?
            .power_manager_internal.clone();
        if let Some(power) = power { power.set_power_mode(5, true)?; } // Mode.LAUNCH
        let retained = {
            let mut state = self.lock_state().map_err(CallbackFailure::new)?;
            state.launch_power_mode_reasons |= reason;
            state.retain_power_mode_and_top_process_state
        };
        if reason & UNKNOWN_VISIBILITY_REASON != 0 {
            if retained { self.task_handler.remove_messages(END_UNKNOWN_VISIBILITY); }
            self.lock_state().map_err(CallbackFailure::new)?
                .retain_power_mode_and_top_process_state = true;
            // typed() projects this same mH; it does not allocate a new Handler/queue.
            let options = MessageOptions { what: END_UNKNOWN_VISIBILITY,
                ..MessageOptions::default() };
            match self.task_handler.typed(Arc::new(LaunchPowerDispatcher))
                .send_delayed(Arc::clone(self), 1_000, options) {
                Ok(()) | Err(HandlerError::QueueClosed) => (),
                Err(error) => return Err(CallbackFailure::new(error)),
            }
            native_framework::native_log_output::debug_record(
                native_framework::native_log_output::SYSTEM, "ActivityTaskManager",
                "Temporarily retain top process state for launching app");
        }
        Ok(())
    }

    /// Original endLaunchPowerMode; every display query is evaluated before the final test.
    pub fn end_launch_power_mode(&self, reason: i32) -> Result<(), CallbackFailure> {
        let remaining = {
            let mut state = self.lock_state().map_err(CallbackFailure::new)?;
            if state.launch_power_mode_reasons == 0 { return Ok(()); }
            state.launch_power_mode_reasons &= !reason;
            state.launch_power_mode_reasons
        };
        if remaining & UNKNOWN_VISIBILITY_REASON != 0 {
            let root = self.lock_state().map_err(CallbackFailure::new)?
                .root_window_container.clone()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if root.all_unknown_app_visibilities_resolved()? {
                {
                    let mut state = self.lock_state().map_err(CallbackFailure::new)?;
                    state.launch_power_mode_reasons &= !UNKNOWN_VISIBILITY_REASON;
                    state.retain_power_mode_and_top_process_state = false;
                }
                self.task_handler.remove_messages(END_UNKNOWN_VISIBILITY);
            }
        }
        let (reasons, power) = {
            let state = self.lock_state().map_err(CallbackFailure::new)?;
            (state.launch_power_mode_reasons, state.power_manager_internal.clone())
        };
        if reasons == 0 {
            if let Some(power) = power { power.set_power_mode(5, false)?; }
        }
        Ok(())
    }

}
