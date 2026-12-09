// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original UiModeManagerService configuration calculation under its service monitor.
//! External publication follows WMS snapshot invalidation and the ATMS service call.

use crate::ui_mode::{lock, unfinished, Result, UiModeManagerService};
use binder::{ExceptionCode, Status};
use native_framework::native_activity_task_manager_framework::ActivityTaskManager;
use native_framework::native_handler_runtime::CallbackFailure;
use crate::native_twilight_manager_client::{TwilightListener, TwilightState};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

const MODE_NIGHT_AUTO: i32 = 0;
const MODE_NIGHT_NO: i32 = 1;
const MODE_NIGHT_YES: i32 = 2;
const MODE_NIGHT_CUSTOM: i32 = 3;
const CUSTOM_TYPE_BEDTIME: i32 = 1;
const UI_MODE_NIGHT_NO: i32 = 0x10;
const UI_MODE_NIGHT_YES: i32 = 0x20;

/// The single mTwilightListener object retained across register/unregister calls.
struct ServiceTwilightListener { owner: Arc<UiModeManagerService> }

pub(in crate::ui_mode) fn new_twilight_listener(owner: &Arc<UiModeManagerService>)
    -> Arc<dyn TwilightListener> {
    Arc::new(ServiceTwilightListener { owner: Arc::clone(owner) })
}

impl TwilightListener for ServiceTwilightListener {
    fn on_twilight_state_changed(&self, _state: Option<TwilightState>)
        -> std::result::Result<(), CallbackFailure> {
        let _monitor = self.owner.monitor.enter();
        let state = lock(&self.owner.state);
        if state.night_mode != MODE_NIGHT_AUTO || !state.system_ready { return Ok(()); }
        drop(state);
        // The original listener chooses updateLocked or SCREEN_OFF registration according to
        // PowerManager.isInteractive. Neither may be replaced by direct configuration mutation.
        Err(unfinished("UiMode Twilight callback updateLocked/screen-off path is unfinished"))
    }
}

fn now_utc_millis() -> i64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(elapsed) => elapsed.as_millis() as i64,
        Err(before_epoch) => -(before_epoch.duration().as_millis() as i64),
    }
}

impl UiModeManagerService {
    /// `updateLocked(0, 0)` for the recovered, undocked configuration path. Car and desk
    /// transitions still require their ordered foreground broadcast/result receiver chain.
    pub(in crate::ui_mode) fn update_locked(&self, enable_flags: i32, disable_flags: i32) -> Result<()> {
        let (car_mode, dock_state) = {
            let state = lock(&self.state);
            (state.car_mode_enabled, state.dock_state)
        };
        if car_mode || matches!(dock_state, 1 | 2 | 3 | 4)
            || enable_flags != 0 || disable_flags != 0 {
            return Err(Box::new(unfinished(
                "UiMode car/desk updateLocked ordered broadcast and dock launch are unfinished")));
        }
        // No old or new dock action and no category: the original enters the same
        // sendConfigurationAndStartDreamOrDockAppLocked(null) path.
        lock(&self.state).holding_configuration = false;
        self.update_configuration_locked()?;
        self.apply_configuration_externally_locked()?;
        let resources = *lock(&self.resources).as_ref()
            .ok_or("UiMode startup resources missing")?;
        if resources.dreams_disabled_by_ambient_suppression {
            let power = { lock(&self.boot).power_internal.clone() };
            power.ok_or_else(|| Status::new_exception_str(ExceptionCode::NULL_POINTER,
                Some("UiModeManagerService PowerManagerInternal is null")))?
                .is_ambient_display_suppressed()?;
        }
        let keep_screen_on = {
            let state = lock(&self.state);
            state.charging && ((state.car_mode_enabled && resources.car_dock_keeps_screen_on)
                || (state.current_ui_mode == 0x02 && resources.desk_dock_keeps_screen_on))
        };
        let wake_lock = { lock(&self.boot).wake_lock.clone() };
        let wake_lock = wake_lock.ok_or_else(|| Status::new_exception_str(
            ExceptionCode::NULL_POINTER, Some("UiModeManagerService WakeLock is null")))?;
        if keep_screen_on != wake_lock.is_held() {
            if keep_screen_on { wake_lock.acquire()?; } else { wake_lock.release()?; }
        }
        Ok(())
    }

    fn update_computed_night_mode_locked(&self, activate: bool) -> Result<()> {
        let (mode, override_on, override_off) = {
            let mut state = lock(&self.state);
            state.computed_night_mode = activate;
            (state.night_mode, state.override_night_mode_on, state.override_night_mode_off)
        };
        if mode == MODE_NIGHT_NO || mode == MODE_NIGHT_YES { return Ok(()); }
        if override_on && !activate {
            lock(&self.state).computed_night_mode = true;
            return Ok(());
        }
        if override_off && activate {
            lock(&self.state).computed_night_mode = false;
            return Ok(());
        }
        // updateComputedNightModeLocked makes a second getLastTwilightState call even after
        // updateConfigurationLocked has already queried it. Keep that owner call in place.
        let twilight_has_state = if mode == MODE_NIGHT_AUTO {
            let twilight = { lock(&self.twilight).clone() };
            if let Some(twilight) = twilight {
                twilight.get_last_twilight_state()?.is_some()
            } else { false }
        } else { false };
        if (mode != MODE_NIGHT_AUTO || twilight_has_state) && (override_on || override_off) {
            // resetNightModeOverrideLocked persists through Settings. A local clear here would
            // lose the original setting and change recovery after a system_server restart.
            return Err(Box::new(unfinished(
                "UiMode resetNightModeOverrideLocked Settings persistence is unfinished")));
        }
        Ok(())
    }

    /// Computes mCurUiMode and mConfiguration.uiMode at the original phase-500 call site.
    /// The caller already owns mLock; no extra data Mutex is held over another owner call.
    pub(in crate::ui_mode) fn update_configuration_locked(&self) -> Result<()> {
        let resources = { *lock(&self.resources).as_ref().ok_or("UiMode startup resources missing")? };
        let (night_mode, custom_type, computed, dock_state, car_mode, vr_headset) = {
            let state = lock(&self.state);
            (state.night_mode, state.night_mode_custom_type, state.computed_night_mode,
                state.dock_state, state.car_mode_enabled, state.vr_headset)
        };
        let mut ui_mode = resources.default_ui_mode_type;
        if resources.ui_mode_locked {
            // The original lock preserves the resource default type.
        } else if resources.television {
            ui_mode = 0x04;
        } else if resources.watch {
            ui_mode = 0x06;
        } else if car_mode {
            ui_mode = 0x03;
        } else if matches!(dock_state, 1 | 3 | 4) {
            ui_mode = 0x02;
        } else if vr_headset {
            ui_mode = 0x07;
        }

        if night_mode == MODE_NIGHT_NO || night_mode == MODE_NIGHT_YES {
            self.update_computed_night_mode_locked(night_mode == MODE_NIGHT_YES)?;
        }
        let twilight = { lock(&self.twilight).clone() };
        let listener: Arc<dyn TwilightListener> = {
            lock(&self.twilight_listener).as_ref().expect("UiMode Twilight listener initialized")
                .clone()
        };
        if night_mode == MODE_NIGHT_AUTO {
            let mut activate = computed;
            if let Some(twilight) = twilight.as_ref() {
                twilight.register_listener(Arc::clone(&listener), self.handler.clone())?;
                if let Some(state) = twilight.get_last_twilight_state()? {
                    let now = now_utc_millis();
                    activate = now >= state.sunset_time_millis && now < state.sunrise_time_millis;
                }
            }
            self.update_computed_night_mode_locked(activate)?;
        } else if let Some(twilight) = twilight.as_ref() {
            twilight.unregister_listener(&listener)?;
        }

        if night_mode == MODE_NIGHT_CUSTOM {
            if custom_type == CUSTOM_TYPE_BEDTIME {
                // The original field defaults false; the first Binder bedtime request changes it.
                self.update_computed_night_mode_locked(false)?;
            } else {
                return Err(Box::new(unfinished(
                    "UiMode custom-night time-change receiver and RTC alarm are unfinished")));
            }
        }
        // unregisterTimeChangeEvent catches IllegalArgumentException when no time receiver
        // was registered. No CUSTOM schedule has been admitted yet, so there is none to remove.
        let mut state = lock(&self.state);
        if state.power_save && !state.car_mode_enabled && !resources.car {
            ui_mode = (ui_mode & !UI_MODE_NIGHT_NO) | UI_MODE_NIGHT_YES;
        } else if state.computed_night_mode {
            ui_mode = (ui_mode | UI_MODE_NIGHT_YES) & !UI_MODE_NIGHT_NO;
        } else {
            ui_mode = (ui_mode | UI_MODE_NIGHT_NO) & !UI_MODE_NIGHT_YES;
        }
        state.current_ui_mode = ui_mode;
        if !state.holding_configuration && (!state.wait_for_screen_off || state.power_save) {
            state.configuration.ui_mode = ui_mode;
        }
        Ok(())
    }

    /// Original mSetUiMode advance, WMS snapshot clear, then synchronous ATMS configuration.
    pub(in crate::ui_mode) fn apply_configuration_externally_locked(&self) -> Result<()> {
        {
            let mut state = lock(&self.state);
            let mode = state.configuration.ui_mode;
            if state.set_ui_mode == mode { return Ok(()); }
            state.set_ui_mode = mode;
        }
        let window_manager = { lock(&self.boot).window_manager.clone() };
        window_manager.ok_or_else(|| Status::new_exception_str(ExceptionCode::NULL_POINTER,
            Some("UiModeManagerService WindowManagerInternal is null")))?
            .clear_snapshot_cache()?;
        let activity_task_manager = ActivityTaskManager::get_service()?
            .ok_or_else(|| Status::new_exception_str(ExceptionCode::NULL_POINTER,
                Some("ActivityTaskManager.getService() returned null")))?;
        let result = {
            // The Binder-local ATMS method mutates this exact mConfiguration object through
            // Settings.System.clearConfiguration before propagating the global configuration.
            let mut state = lock(&self.state);
            activity_task_manager.update_configuration(&mut state.configuration)
        };
        match result {
            Ok(_) => Ok(()),
            Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) => {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "UiModeManagerService",
                    &format!("Failure communicating with activity manager: {error}"));
                Ok(())
            }
            Err(error) if error.exception_code() == ExceptionCode::SECURITY => {
                native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "UiModeManagerService",
                    &format!("Activity does not have the: {error}"));
                Ok(())
            }
            Err(error) => Err(Box::new(error)),
        }
    }
}
