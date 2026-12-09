// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original constructor correction, unchecked state changes and their statistics continuation.
//! Permission/authentication/call-state guards belong to the public setter, not this internal
//! path used by restoration and newly imposed UserManager restrictions.
use super::{Result, SensorPrivacyService};
use native_framework::native_handler_runtime::{HandlerError, HandlerExecutor, elapsed_realtime_millis};
use crate::native_sensor_privacy_state::Key;
use crate::native_user_client::{UserRestrictionSet, UserRestrictionsListener};
use std::sync::Arc;

const SOFTWARE: i32 = 1;
const MICROPHONE: i32 = 1;
const CAMERA: i32 = 2;
const OTHER: i32 = 5;

// The same platform atom/transport as FrameworkStatsLog.write, not an owner-local logger.
extern "C" { fn native_sensor_privacy_toggle_stats(source: i32, sensor: i32, enabled: bool,
    minutes: i64, shutdown: bool); }

fn log_toggle(source: i32, sensor: i32, enabled: bool, last_change: i64, shutdown: bool) {
    // Java long subtraction wraps; integer division truncates toward zero before Math.max.
    let minutes = (elapsed_realtime_millis() as i64).wrapping_sub(last_change) / 60_000;
    unsafe { native_sensor_privacy_toggle_stats(source, sensor, enabled, minutes.max(0), shutdown); }
}

impl SensorPrivacyService {
    pub(super) fn correct_state_if_needed(self: &Arc<Self>) -> Result<()> {
        self.state.for_each_state(|key, state| {
            if key.toggle_type != SOFTWARE { return Ok(()); }
            // Original checks support even when the saved state is disabled.
            if !self.supports_sensor_toggle(SOFTWARE, key.sensor)? && state.enabled() {
                self.set_toggle_unchecked(key, OTHER, false)?;
            }
            Ok(())
        })
    }

    pub(super) fn set_toggle_unchecked(self: &Arc<Self>, key: Key, source: i32,
        enabled: bool) -> Result<()> {
        self.state.atomic(|| {
            let previous = self.state.get_state(key).last_change;
            let owner = self.clone();
            self.state.set_state(key, enabled, &self.listeners.handler(), move |changed| {
                if changed && key.user_id == owner.users.profile_parent_id(key.user_id)? {
                    // Original callback then sends a SECOND message on the same Handler;
                    // never emit the atom inline in the state callback or on another executor.
                    let handler = owner.listeners.handler();
                    let result = HandlerExecutor::new(&handler).execute_fallible(move || {
                        let _owner = owner; // Original queued method reference retains this.
                        log_toggle(source, key.sensor, enabled, previous, false);
                        Ok(())
                    });
                    match result {
                        Ok(()) | Err(HandlerError::QueueClosed) => {}, // sendMessage(false) is ignored.
                        Err(error) => return Err(error.into()),
                    }
                }
                Ok(())
            })
        })
    }

    /// Called by the original ACTION_SHUTDOWN receiver on its Context/main Handler. No state
    /// mutation, persistence, user filtering or asynchronous reordering is added here.
    pub fn log_shutdown_state(&self) -> Result<()> {
        self.state.for_each_state(|key, state| {
            log_toggle(OTHER, key.sensor, state.enabled(), state.last_change, true);
            Ok(())
        })
    }

    /// Original constructor position is AFTER both receiver registrations and AppOps watchers.
    /// This does not finish the constructor: the two state listeners must be attached next.
    pub fn register_user_restrictions_listener(self: &Arc<Self>) {
        self.users.add_user_restrictions_listener(Arc::new(Restrictions(self.clone())));
    }
}

struct Restrictions(Arc<SensorPrivacyService>);
impl UserRestrictionsListener for Restrictions {
    fn on_user_restrictions_changed(&self, user_id: i32, current: &UserRestrictionSet,
        previous: &UserRestrictionSet) -> std::result::Result<(), String> {
        // Original ordering is camera then microphone, and only false -> true resets a toggle.
        for (restriction, sensor) in [("disallow_camera_toggle", CAMERA),
            ("disallow_microphone_toggle", MICROPHONE)] {
            if !previous.contains(restriction) && current.contains(restriction) {
                self.0.set_toggle_unchecked(Key { toggle_type: SOFTWARE, user_id, sensor }, OTHER, false)
                    .map_err(|error| error.to_string())?;
            }
        }
        Ok(())
    }
}
