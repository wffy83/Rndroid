// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! PhoneWindowManager's power and sleep key policy for the phone display.

use super::single_key_gesture_detector::{Gesture, RuleTiming, SingleKeyAction, SingleKeyGestureDetector};
use super::{CallbackFailure, PhoneWindowManager};
use native_framework::native_binder_death::failure::status_to_callback_failure;
use native_framework::native_handler_runtime::uptime_millis;
use native_framework::native_input_event::InputEvent;
use native_framework::native_key_event::KeyEvent;
use std::sync::{Arc, PoisonError, atomic::Ordering};

const ACTION_DOWN: i32 = 0;
const FLAG_FALLBACK: i32 = 0x400;
const FLAG_INTERACTIVE: u32 = 0x2000_0000;
const FLAG_NO_DOZE: i32 = 1;
const WAKE_FROM_POWER_BUTTON: i32 = 1;
const SLEEP_FROM_POWER_BUTTON: i32 = 4;
const SLEEP_FROM_SLEEP_BUTTON: i32 = 6;
const WAKE_REASON_GESTURE: i32 = 4;
const WAKE_REASON_LIFT: i32 = 16;
const WAKE_REASON_BIOMETRIC: i32 = 17;
const LONG_PRESS_POWER_ASSISTANT: i32 = 5;

fn missing(message: &str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message.to_owned()))
}

impl PhoneWindowManager {
    pub(super) fn single_key_rule_timing(&self, action: SingleKeyAction)
        -> Result<RuleTiming, CallbackFailure> {
        let state = self.init_state.lock().unwrap_or_else(PoisonError::into_inner);
        let timing = match action {
            SingleKeyAction::Power => {
                let long_press = state.long_press_on_power_behavior;
                let max_presses = if state.triple_press_on_power_behavior != 0 { 3 }
                    else if state.double_press_on_power_behavior != 0 { 2 } else { 1 };
                let long_timeout = if long_press == LONG_PRESS_POWER_ASSISTANT {
                    state.long_press_on_power_assistant_timeout_ms
                } else { SingleKeyGestureDetector::default_long_press_timeout() };
                RuleTiming { long_press: (long_press != 0).then_some(long_timeout),
                    very_long_press: (state.very_long_press_on_power_behavior != 0)
                        .then(SingleKeyGestureDetector::default_very_long_press_timeout), max_presses }
            }
            SingleKeyAction::Back => RuleTiming {
                long_press: (state.long_press_on_back_behavior != 0)
                    .then(SingleKeyGestureDetector::default_long_press_timeout),
                very_long_press: None, max_presses: 1,
            },
            SingleKeyAction::StemPrimary => return Err(missing("Wearable stem-primary gesture effects are unpaired")),
        };
        Ok(timing)
    }

    fn power_internal(&self) -> Result<crate::native_power::PowerManagerInternal, CallbackFailure> {
        self.init_state.lock().unwrap_or_else(PoisonError::into_inner).power_manager_internal.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    pub(super) fn observe_single_key(&self, event: &KeyEvent, policy_flags: u32)
        -> Result<(), CallbackFailure> {
        if event.flags() & FLAG_FALLBACK != 0 { return Ok(()); }
        let detector = self.init_state.lock().unwrap_or_else(PoisonError::into_inner)
            .single_key_gesture_detector.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let interactive = policy_flags & FLAG_INTERACTIVE != 0 && self.default_policy()?.is_awake();
        let mut detector = detector.lock().unwrap_or_else(PoisonError::into_inner);
        if self.power_key_handled.load(Ordering::Relaxed) && event.key_code() == super::KEYCODE_POWER {
            if detector.is_intercepting(super::KEYCODE_POWER) { detector.reset(); }
        } else {
            detector.intercept(event, interactive, self)?;
        }
        Ok(())
    }

    pub(super) fn intercept_power_key(&self, event: &KeyEvent, policy_flags: u32)
        -> Result<Option<i32>, CallbackFailure> {
        let (wake_lock, hdmi, wake_to_home) = {
            let state = self.init_state.lock().unwrap_or_else(PoisonError::into_inner);
            (state.power_key_wake_lock.clone(), state.has_feature_hdmi_cec,
                state.wake_up_to_last_state_timeout)
        };
        let wake_lock = wake_lock.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let interactive = policy_flags & FLAG_INTERACTIVE != 0 && self.default_policy()?.is_awake();
        if event.action() != ACTION_DOWN {
            let observed = self.observe_single_key(event, policy_flags);
            self.power_key_handled.store(false, Ordering::Relaxed);
            let release = if wake_lock.is_held() { wake_lock.release().map_err(status_to_callback_failure) }
                else { Ok(()) };
            return observed.and(release).map(|()| Some(0));
        }
        if !interactive && (hdmi || wake_to_home > 0) { return Ok(None); }

        self.observe_single_key(event, policy_flags)?;
        if !wake_lock.is_held() {
            wake_lock.acquire().map_err(status_to_callback_failure)?;
        }
        let result = (|| {
            self.window_manager_funcs()?.on_power_key_down(interactive)?;
            if self.power_internal()?.intercept_power_key_down()? {
                self.power_key_handled.store(true, Ordering::Relaxed);
                return self.observe_single_key(event, policy_flags);
            }
            if !interactive && !self.power_key_handled.load(Ordering::Relaxed) {
                self.wake_from_power_key(event.down_time_nanos() / 1_000_000)?;
            }
            Ok(())
        })();
        if let Err(failure) = result {
            self.power_key_handled.store(false, Ordering::Relaxed);
            if let Err(release) = wake_lock.release() {
                native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM,
                    "WindowManager", &format!("Power key WakeLock release failed: {release}"));
            }
            return Err(failure);
        }
        Ok(Some(0))
    }

    fn wake_from_power_key(&self, when: i64) -> Result<(), CallbackFailure> {
        let allow_theater = self.init_state.lock().unwrap_or_else(PoisonError::into_inner)
            .allow_theater_mode_wake_from_power_key;
        self.wake_up(when, allow_theater, WAKE_FROM_POWER_BUTTON, "android.policy:POWER").map(|_| ())
    }

    pub(super) fn run_single_key_gesture(self: &Arc<Self>, action: SingleKeyAction, gesture: Gesture,
        down_time: i64, began_from_non_interactive: bool) -> Result<(), CallbackFailure> {
        match (action, gesture) {
            (SingleKeyAction::Power, Gesture::Press(count)) => self.power_press(down_time, count, began_from_non_interactive),
            (SingleKeyAction::Power, Gesture::LongPress) => {
                let (configured, allow_non_interactive) = {
                    let state = self.init_state.lock().unwrap_or_else(PoisonError::into_inner);
                    (state.long_press_on_power_behavior, state.support_long_press_power_when_non_interactive)
                };
                if configured == 0 || (began_from_non_interactive && !allow_non_interactive) { return Ok(()); }
                self.deferred_long_power_action()
            }
            (SingleKeyAction::Power, Gesture::VeryLongPress) => self.deferred_long_power_action(),
            _ => Err(missing("Configured single-key gesture has no paired Policy effect")),
        }
    }

    fn deferred_long_power_action(&self) -> Result<(), CallbackFailure> {
        // Power menu, assistant, and hardware shutdown gestures are outside the basic UI profile.
        let basic = native_framework::native_system_properties::get_boolean(
            "ro.boot.native_systemui_validation", false).map_err(CallbackFailure::new)?;
        if basic { return Ok(()); }
        Err(missing("Configured long power-key action has no paired Policy effect"))
    }

    fn power_press(self: &Arc<Self>, when: i64, count: i32, began_from_non_interactive: bool)
        -> Result<(), CallbackFailure> {
        let display = self.default_policy()?;
        if display.is_screen_on_early() && !display.is_screen_on_fully() { return Ok(()); }
        let interactive = display.is_awake();
        let (short, multiple) = {
            let state = self.init_state.lock().unwrap_or_else(PoisonError::into_inner);
            let multiple = match count { 2 => state.double_press_on_power_behavior,
                3 => state.triple_press_on_power_behavior, _ => 0 };
            (state.short_press_on_power_behavior, multiple)
        };
        if count != 1 {
            if multiple == 0 { return Ok(()); }
            return Err(missing("Configured multiple-press power action requires its original consumer"));
        }
        if !interactive || began_from_non_interactive { return Ok(()); }
        match short {
            0 => Ok(()),
            1 => self.sleep_from_power_key(when, 0).map(|_| ()),
            2 => self.sleep_from_power_key(when, FLAG_NO_DOZE).map(|_| ()),
            3 => {
                if self.sleep_from_power_key(when, FLAG_NO_DOZE)? {
                    self.run_home_action(super::home_key::HomeAction::ShortPress(0))?;
                }
                Ok(())
            }
            4 => self.short_power_go_home(),
            5 if !self.dismiss_ime_on_back_key_pressed.load(Ordering::SeqCst) => self.short_power_go_home(),
            6 => {
                let keyguard = self.keyguard_delegate().filter(|delegate| delegate.has_keyguard());
                let secure = match keyguard { Some(delegate) => delegate.is_secure_for_current_user()?,
                    None => false };
                if !secure || self.is_keyguard_locked() {
                    self.sleep_from_power_key(when, 0).map(|_| ())
                } else {
                    self.lock_now(None)
                }
            }
            _ => Err(missing("Configured short power-key action requires its original consumer")),
        }
    }

    fn short_power_go_home(&self) -> Result<(), CallbackFailure> {
        let funcs = self.window_manager_funcs()?;
        self.start_dock_or_home(0, funcs.as_ref())
    }

    fn sleep_from_power_key(&self, when: i64, flags: i32) -> Result<bool, CallbackFailure> {
        let wake = self.power_internal()?.get_last_wakeup()?;
        let suppression = self.init_state.lock().unwrap_or_else(PoisonError::into_inner)
            .power_button_suppression_delay_millis;
        if suppression > 0 && matches!(wake.wake_reason, WAKE_REASON_GESTURE | WAKE_REASON_LIFT | WAKE_REASON_BIOMETRIC)
            && (uptime_millis() as i64) < wake.wake_time_millis.wrapping_add(i64::from(suppression)) {
            return Ok(false);
        }
        self.sleep_default_display(when, SLEEP_FROM_POWER_BUTTON, flags)?;
        Ok(true)
    }

    pub(super) fn sleep_default_display(&self, when: i64, reason: i32, flags: i32) -> Result<(), CallbackFailure> {
        let power = self.init_state.lock().unwrap_or_else(PoisonError::into_inner).power_manager.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.requested_or_sleeping_default_display.store(true, Ordering::SeqCst);
        power.go_to_sleep(when, reason, flags).map_err(status_to_callback_failure)
    }

    pub(super) fn intercept_sleep_key(&self, event: &KeyEvent) -> Result<Option<i32>, CallbackFailure> {
        let sleep_behavior = self.init_state.lock().unwrap_or_else(PoisonError::into_inner)
            .short_press_on_sleep_behavior;
        if event.action() == ACTION_DOWN {
            if sleep_behavior == 1 { self.short_power_go_home()?; }
        } else if !event.is_canceled() && matches!(sleep_behavior, 0 | 1) {
            self.sleep_default_display(event.event_time_nanos() / 1_000_000, SLEEP_FROM_SLEEP_BUTTON, 0)?;
        }
        Ok(Some(0))
    }
}
