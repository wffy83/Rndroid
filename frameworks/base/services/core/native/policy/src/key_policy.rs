// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PhoneWindowManager's synchronous trusted key decisions on InputReader
//! and InputDispatcher. Application delivery remains in InputDispatcher.
use super::{CallbackFailure, MetricsLogger, PhoneWindowManager, SettingsNamespace};
use native_framework::native_input_event::InputEvent;
use native_framework::native_key_event::KeyEvent;
use native_framework::native_key_interception_info::KeyInterceptionInfo;
use crate::native_statusbar::internal::StatusBarManagerInternal;
use std::sync::{Arc, PoisonError, atomic::Ordering};

const ACTION_DOWN: i32 = 0;
const ACTION_UP: i32 = 1;
const ACTION_PASS_TO_USER: i32 = 1;
const KEYCODE_HOME: i32 = 3;
const KEYCODE_BACK: i32 = 4;
const KEYCODE_ALT_LEFT: i32 = 57;
const KEYCODE_ALT_RIGHT: i32 = 58;
const KEYCODE_TAB: i32 = 61;
const KEYCODE_MENU: i32 = 82;
const KEYCODE_PAGE_UP: i32 = 92;
const KEYCODE_PAGE_DOWN: i32 = 93;
const KEYCODE_APP_SWITCH: i32 = 187;
const KEYCODE_WAKEUP: i32 = 224;
const KEYCODE_SLEEP: i32 = 223;
const KEYCODE_RECENT_APPS: i32 = 312;
const FLAG_WAKE: u32 = 1;
const FLAG_VIRTUAL: u32 = 2;
const FLAG_INJECTED: u32 = 0x0100_0000;
const FLAG_INTERACTIVE: u32 = 0x2000_0000;
const FLAG_VIRTUAL_HARD_KEY: i32 = 0x40;
const FLAG_FALLBACK: i32 = 0x400;
const PENDING_KEY_NULL: i32 = -1;
const INVALID_DISPLAY: i32 = -1;
const WAKE_REASON_WAKE_KEY: i32 = 6;
const META_ALT_ON: i32 = 0x02;
const META_SHIFT_ON: i32 = 0x01;
const META_SHIFT_MASK: i32 = 0xc1;
const META_META_ON: i32 = 0x10000;

// These keys reach PhoneWindowManager's ordinary delivery branch on the phone.
// Navigation and recent-apps keys have their separate before-dispatch handling below.
fn phone_key(code: i32) -> bool {
    matches!(code, KEYCODE_HOME | KEYCODE_BACK | KEYCODE_APP_SWITCH | KEYCODE_RECENT_APPS |
        KEYCODE_ALT_LEFT | KEYCODE_ALT_RIGHT | KEYCODE_TAB | KEYCODE_MENU | KEYCODE_PAGE_UP | KEYCODE_PAGE_DOWN |
        7..=23 | 29..=56 | 59..=60 | 62 | 66..=77 | 111..=117 | 122..=124 | 144..=163)
}

impl PhoneWindowManager {
    /// The original pre-boot branch runs through the real PowerManager only.
    fn intercept_key_before_queueing_during_boot(&self, event: &KeyEvent, policy_flags: u32)
        -> Result<Option<i32>, CallbackFailure> {
        const KEYCODE_DPAD_UP: i32 = 19;
        const KEYCODE_DPAD_CENTER: i32 = 23;
        const KEYCODE_POWER: i32 = 26;
        const KEYCODE_TV_POWER: i32 = 177;
        const KEYCODE_ASSIST: i32 = 219;
        const KEYCODE_STYLUS_BUTTON_PRIMARY: i32 = 308;
        const KEYCODE_STYLUS_BUTTON_TAIL: i32 = 311;
        const WAKE_REASON_POWER_BUTTON: i32 = 1;
        if event.action() != ACTION_DOWN {
            return Ok(Some(0));
        }

        let key = event.key_code();
        let power = matches!(key, KEYCODE_POWER | KEYCODE_TV_POWER);
        let (wake_key, power_theater, key_theater, hdmi_cec, wake_to_home_timeout) = {
            let state = self.init_state.lock().unwrap_or_else(PoisonError::into_inner);
            let wake_allowed = match key {
                KEYCODE_DPAD_UP..=KEYCODE_DPAD_CENTER => state.wake_on_dpad_key_press,
                KEYCODE_ASSIST => state.wake_on_assist_key_press,
                KEYCODE_BACK => state.wake_on_back_key_press,
                KEYCODE_STYLUS_BUTTON_PRIMARY..=KEYCODE_STYLUS_BUTTON_TAIL =>
                    state.stylus_buttons_enabled,
                _ => true,
            };
            let wake_key = (policy_flags & FLAG_WAKE != 0 || event.is_wake_key()
                || key == KEYCODE_WAKEUP) && wake_allowed;
            (wake_key, state.allow_theater_mode_wake_from_power_key,
                state.allow_theater_mode_wake_from_key, state.has_feature_hdmi_cec,
                state.wake_up_to_last_state_timeout)
        };
        if !power && !wake_key {
            return Ok(Some(0));
        }
        if hdmi_cec || wake_to_home_timeout > 0 {
            return Ok(None);
        }

        if power {
            self.wake_up(event.down_time_nanos() / 1_000_000, power_theater,
                WAKE_REASON_POWER_BUTTON, "android.policy:POWER")?;
        } else {
            self.wake_up(event.event_time_nanos() / 1_000_000, key_theater,
                WAKE_REASON_WAKE_KEY, "android.policy:KEY")?;
        }
        Ok(Some(0))
    }

    /// Decides whether trusted input passes to the focused window or wakes the device.
    pub fn intercept_key_before_queueing(&self, event: &KeyEvent, policy_flags: u32)
        -> Result<Option<i32>, CallbackFailure> {
        if !self.system_booted.load(Ordering::Relaxed) {
            return self.intercept_key_before_queueing_during_boot(event, policy_flags);
        }

        let code = event.key_code();
        if code == super::KEYCODE_POWER { return self.intercept_power_key(event, policy_flags); }
        if code == KEYCODE_SLEEP {
            self.observe_single_key(event, policy_flags)?;
            return self.intercept_sleep_key(event);
        }
        let down = event.action() == ACTION_DOWN;
        let interactive = policy_flags & FLAG_INTERACTIVE != 0;
        let injected = policy_flags & FLAG_INJECTED != 0;
        let display = event.display_id();
        let mut wake_key = policy_flags & FLAG_WAKE != 0 || event.is_wake_key();
        let (wake_on_back, wake_on_dpad, watch, leanback, long_back, wake_to_home, allow_theater) = {
            let state = self.init_state.lock().unwrap_or_else(PoisonError::into_inner);
            (state.wake_on_back_key_press, state.wake_on_dpad_key_press, state.has_feature_watch, state.has_feature_leanback,
                state.long_press_on_back_behavior, state.wake_up_to_last_state_timeout,
                state.allow_theater_mode_wake_from_key)
        };
        if (!phone_key(code) && code != KEYCODE_WAKEUP)
            || (code == KEYCODE_BACK && (watch || leanback || long_back != 0)) {
            return Ok(None);
        }
        self.observe_single_key(event, policy_flags)?;

        let mut actions;
        if interactive || (injected && !wake_key) {
            actions = ACTION_PASS_TO_USER;
            wake_key = false;
            if interactive {
                let pending = self.pending_wake_key.swap(PENDING_KEY_NULL, Ordering::Relaxed);
                if !down && pending == code {
                    actions = 0;
                }
            }
        } else if self.should_dispatch_input_when_non_interactive(display, code)? {
            actions = ACTION_PASS_TO_USER;
            self.pending_wake_key.store(PENDING_KEY_NULL, Ordering::Relaxed);
        } else {
            actions = 0;
            wake_key &= down && match code {
                KEYCODE_BACK => wake_on_back,
                19..=23 => wake_on_dpad,
                _ => true,
            };
            if wake_key {
                self.pending_wake_key.store(code, Ordering::Relaxed);
            }
        }

        if code == KEYCODE_BACK && !down {
            MetricsLogger::count("key_back_press", 1).map_err(CallbackFailure::new)?;
            if self.autofill_manager_internal.lock().unwrap_or_else(PoisonError::into_inner)
                .is_some() {
                return Ok(None);
            }
            // The default phone has no long-press rule, so Back reaches the
            // focused window, with no synthetic dispatch from Policy.
        } else if code == KEYCODE_WAKEUP {
            actions &= !ACTION_PASS_TO_USER;
            wake_key = true;
        }

        let virtual_hard = event.flags() & FLAG_VIRTUAL_HARD_KEY != 0;
        if down && policy_flags & FLAG_VIRTUAL != 0 && event.repeat_count() == 0
            && (!virtual_hard || self.initial.nav_bar_virtual_key_haptic_feedback_enabled.load(Ordering::Relaxed)) {
            self.perform_system_haptic_feedback(1, false, "Virtual Key - Press")?;
        }
        if wake_key {
            if wake_to_home > 0 {
                return Ok(None);
            }
            self.wake_up(event.event_time_nanos() / 1_000_000, allow_theater,
                WAKE_REASON_WAKE_KEY, "android.policy:KEY")?;
        }
        if actions & ACTION_PASS_TO_USER != 0 && display != INVALID_DISPLAY
            && display != self.initial.top_focused_display_id.load(Ordering::SeqCst) {
            return Ok(None);
        }
        Ok(Some(actions))
    }

    fn status_bar_manager_internal(&self) -> Option<StatusBarManagerInternal> {
        let mut service = self.status_bar_manager_internal.lock().unwrap_or_else(PoisonError::into_inner);
        if service.is_none() {
            *service = crate::native_statusbar::internal::get();
        }
        service.clone()
    }

    pub(super) fn preload_recent_apps(&self) -> Result<(), CallbackFailure> {
        self.preloaded_recent_apps.store(true, Ordering::Relaxed);
        if let Some(status_bar) = self.status_bar_manager_internal() {
            status_bar.preload_recent_apps()?;
        }
        Ok(())
    }

    pub(super) fn cancel_preload_recent_apps(&self) -> Result<(), CallbackFailure> {
        if self.preloaded_recent_apps.swap(false, Ordering::Relaxed) {
            if let Some(status_bar) = self.status_bar_manager_internal() {
                status_bar.cancel_preload_recent_apps()?;
            }
        }
        Ok(())
    }

    pub(super) fn show_recent_apps_from_policy(&self, from_alt_tab: bool)
        -> Result<(), CallbackFailure> {
        self.preloaded_recent_apps.store(false, Ordering::Relaxed);
        if let Some(status_bar) = self.status_bar_manager_internal() {
            status_bar.show_recent_apps(from_alt_tab)?;
        }
        Ok(())
    }

    pub(super) fn toggle_recent_apps(&self) -> Result<(), CallbackFailure> {
        self.preloaded_recent_apps.store(false, Ordering::Relaxed);
        if let Some(status_bar) = self.status_bar_manager_internal() {
            status_bar.toggle_recent_apps()?;
        }
        Ok(())
    }

    pub(super) fn hide_recent_apps_from_policy(&self, from_alt_tab: bool, from_home: bool)
        -> Result<(), CallbackFailure> {
        self.preloaded_recent_apps.store(false, Ordering::Relaxed);
        if let Some(status_bar) = self.status_bar_manager_internal() {
            status_bar.hide_recent_apps(from_alt_tab, from_home)?;
        }
        Ok(())
    }

    /// Original current-user setup gate for navigation and DisplayPolicy's hidden-nav panic.
    pub fn is_user_setup_complete(&self) -> Result<bool, CallbackFailure> {
        const USER_CURRENT: i32 = -2;
        let (observer, leanback, automotive) = {
            let state = self.init_state.lock().unwrap_or_else(PoisonError::into_inner);
            (state.settings_observer.clone(), state.has_feature_leanback, state.has_feature_auto)
        };
        let observer = observer.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let settings = observer.settings();
        let read = |name| settings.int_for_user_original(SettingsNamespace::Secure, name, 0,
            USER_CURRENT);
        let mut complete = read("user_setup_complete")? != 0;
        if leanback {
            complete &= read("tv_user_setup_complete")? != 0;
        } else if automotive {
            complete &= read("android.car.SETUP_WIZARD_IN_PROGRESS")? == 0;
        }
        Ok(complete)
    }

    /// The return value is the delay in Java's original milliseconds.
    pub fn intercept_key_before_dispatching(&self,
        focused_window: &impl Fn() -> Option<Arc<KeyInterceptionInfo>>,
        event: &KeyEvent, _policy_flags: u32) -> Result<Option<i64>, CallbackFailure> {
        const CONSUMED: i64 = -1;
        const PASS: i64 = 0;
        let code = event.key_code();
        let modifiers = event.modifiers();
        let down = event.action() == ACTION_DOWN;
        let initial_down = down && event.repeat_count() == 0;
        match code {
            KEYCODE_RECENT_APPS => {
                if initial_down {
                    self.show_recent_apps_from_policy(false)?;
                }
                Ok(Some(CONSUMED))
            }
            KEYCODE_APP_SWITCH => {
                if !self.is_keyguard_locked() {
                    if initial_down {
                        self.preload_recent_apps()?;
                    } else if !down {
                        self.toggle_recent_apps()?;
                    }
                }
                Ok(Some(CONSUMED))
            }
            KEYCODE_HOME => self.handle_home_button(event, focused_window),
            KEYCODE_MENU => {
                if initial_down && event.meta_state() & META_SHIFT_ON != 0 {
                    let context = {
                        let state = self.init_state.lock().unwrap_or_else(PoisonError::into_inner);
                        if state.enable_shift_menu_bug_reports {
                            Some(state.context.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?)
                        } else { None }
                    };
                    if let Some(context) = context {
                        let intent = native_framework::native_intent::Intent {
                            action: Some("android.intent.action.BUG_REPORT".to_owned()),
                            ..Default::default()
                        };
                        const USER_CURRENT: i32 = -2;
                        context.send_ordered_broadcast_as_user_no_result(intent, USER_CURRENT, None, 0)?;
                        return Ok(Some(CONSUMED));
                    }
                }
                Ok(Some(if modifiers & META_META_ON != 0 { CONSUMED } else { PASS }))
            }
            // Original HOME keyboard shortcuts share the same per-display handler.
            36 | 66 if modifiers & META_META_ON != 0 =>
                self.handle_home_button(event, focused_window),
            KEYCODE_TAB => {
                if modifiers & META_META_ON != 0 {
                    if down && !self.is_keyguard_locked() && self.is_user_setup_complete()? {
                        self.show_recent_apps_from_policy(false)?;
                    }
                    return Ok(Some(CONSUMED));
                }
                if initial_down && self.recent_apps_held_modifiers.load(Ordering::Relaxed) == 0
                    && !self.is_keyguard_locked() && self.is_user_setup_complete()? {
                    let shiftless = modifiers & !META_SHIFT_MASK;
                    if KeyEvent::meta_state_has_modifiers(shiftless, META_ALT_ON)? {
                        self.recent_apps_held_modifiers.store(shiftless, Ordering::Relaxed);
                        self.show_recent_apps_from_policy(true)?;
                        return Ok(Some(CONSUMED));
                    }
                }
                Ok(Some(PASS))
            }
            KEYCODE_ALT_LEFT | KEYCODE_ALT_RIGHT if !down => {
                let held = self.recent_apps_held_modifiers.load(Ordering::Relaxed);
                if held != 0 && modifiers & held == 0 {
                    self.recent_apps_held_modifiers.store(0, Ordering::Relaxed);
                    self.hide_recent_apps_from_policy(true, false)?;
                    return Ok(Some(CONSUMED));
                }
                Ok((modifiers & META_META_ON == 0).then_some(PASS))
            }
            _ if modifiers & META_META_ON != 0 => Ok(None),
            _ if phone_key(code) => Ok(Some(PASS)),
            _ => Ok(None),
        }
    }

    /// None preserves the existing incomplete-policy boundary; Some(None)
    /// is the original successful decision with no replacement event.
    pub fn dispatch_unhandled_key(&self,
        focused_window: &impl Fn() -> Option<Arc<KeyInterceptionInfo>>,
        event: &KeyEvent, policy_flags: u32)
        -> Result<Option<Option<Arc<KeyEvent>>>, CallbackFailure> {
        if has_policy_unhandled_shortcut(event)? {
            return Ok(None);
        }
        if event.flags() & FLAG_FALLBACK != 0 {
            return Ok(Some(None));
        }

        let device = native_framework::native_input_manager_global::device_for_key_character_map(
            event.device_id())?.ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("Could not load key character map for device {}", event.device_id()))))?;
        let code = event.key_code();
        let initial_down = event.action() == ACTION_DOWN && event.repeat_count() == 0;
        let action = if initial_down {
            device.fallback_key(code, event.meta_state())
        } else {
            self.fallback_actions.lock().unwrap_or_else(PoisonError::into_inner)
                .get(&code).copied()
        };
        let Some((fallback_code, fallback_meta)) = action else {
            return Ok(Some(None));
        };
        let fallback = event.obtain_fallback(fallback_code, fallback_meta);
        let replacement = match self.intercept_fallback(focused_window, &fallback, policy_flags) {
            Ok(Some(true)) => Some(fallback),
            decision => {
                let recycled = fallback.recycle();
                let Some(_) = decision? else { return Ok(None); };
                recycled?;
                None
            }
        };
        {
            let mut actions = self.fallback_actions.lock().unwrap_or_else(PoisonError::into_inner);
            if initial_down {
                actions.insert(code, (fallback_code, fallback_meta));
            } else if event.action() == ACTION_UP {
                actions.remove(&code);
            }
        }
        Ok(Some(replacement))
    }

    fn intercept_fallback(&self, focused_window: &impl Fn() -> Option<Arc<KeyInterceptionInfo>>,
        event: &KeyEvent, policy_flags: u32) -> Result<Option<bool>, CallbackFailure> {
        let Some(actions) = self.intercept_key_before_queueing(event, policy_flags)? else {
            return Ok(None);
        };
        if actions & ACTION_PASS_TO_USER == 0 {
            return Ok(Some(false));
        }
        let Some(delay) = self.intercept_key_before_dispatching(focused_window, event, policy_flags)? else {
            return Ok(None);
        };
        if delay == 0 && has_policy_unhandled_shortcut(event)? {
            return Ok(None);
        }
        Ok(Some(delay == 0))
    }
}

fn has_policy_unhandled_shortcut(event: &KeyEvent) -> Result<bool, CallbackFailure> {
    const KEYCODE_SPACE: i32 = 62;
    const KEYCODE_Z: i32 = 54;
    const KEYCODE_SYSRQ: i32 = 120;
    const KEYCODE_ESCAPE: i32 = 111;
    const META_CTRL_ON: i32 = 0x1000;
    let down = event.action() == ACTION_DOWN;
    match event.key_code() {
        KEYCODE_ESCAPE | KEYCODE_SYSRQ => Ok(true),
        KEYCODE_SPACE if down && event.repeat_count() == 0 =>
            KeyEvent::meta_state_has_modifiers(
                event.modifiers() & !META_SHIFT_MASK, META_CTRL_ON),
        KEYCODE_Z if down => event.has_modifiers(META_CTRL_ON | META_ALT_ON),
        _ => Ok(false),
    }
}
