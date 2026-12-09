// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PhoneWindowManager's per-display Home key state and its PolicyHandler actions.

use super::{CallbackFailure, PhoneWindowManager};
use crate::native_dream_manager_service::internal::DreamManagerInternal;
use native_framework::native_binder_process::BinderCallingIdentity;
use native_framework::native_handler_runtime::CallbackToken;
use native_framework::native_input_event::InputEvent;
use native_framework::native_key_event::KeyEvent;
use native_framework::native_key_interception_info::KeyInterceptionInfo;
use std::sync::{Arc, PoisonError, atomic::Ordering};

const ACTION_DOWN: i32 = 0;
const DEFAULT_DISPLAY: i32 = 0;
const CONSUMED: i64 = -1;
const PASS: i64 = 0;
const DOUBLE_TAP_HOME_NOTHING: i32 = 0;
const DOUBLE_TAP_HOME_RECENT_SYSTEM_UI: i32 = 1;
const LONG_PRESS_HOME_NOTHING: i32 = 0;

pub(super) struct DisplayHomeButtonHandler {
    consumed: bool,
    double_tap_pending: bool,
    timeout: CallbackToken,
}

impl DisplayHomeButtonHandler {
    fn new() -> Self {
        Self { consumed: false, double_tap_pending: false, timeout: CallbackToken::new() }
    }
}

pub(super) enum HomeAction {
    ShortPress(i32),
    DoubleTap(i32),
    DoubleTapTimeout(i32),
}

impl PhoneWindowManager {
    pub(super) fn handle_home_button(&self, event: &KeyEvent,
        focused_window: &impl Fn() -> Option<Arc<KeyInterceptionInfo>>)
        -> Result<Option<i64>, CallbackFailure> {
        let display_id = event.display_id();
        let (long_press, double_tap) = {
            let state = self.init_state.lock().unwrap_or_else(PoisonError::into_inner);
            (state.long_press_on_home_behavior, state.double_tap_on_home_behavior)
        };
        if event.action() != ACTION_DOWN {
            return self.release_home_button(event, display_id, double_tap);
        }
        if let Some(info) = focused_window() {
            const TYPE_KEYGUARD_DIALOG: i32 = 2009;
            const TYPE_SYSTEM_ALERT: i32 = 2003;
            const TYPE_SYSTEM_ERROR: i32 = 2010;
            const TYPE_NOTIFICATION_SHADE: i32 = 2040;
            if info.layout_params_type == TYPE_KEYGUARD_DIALOG
                || (info.layout_params_type == TYPE_NOTIFICATION_SHADE && self.is_keyguard_showing()) {
                return Ok(Some(PASS));
            }
            if matches!(info.layout_params_type, TYPE_SYSTEM_ALERT | TYPE_SYSTEM_ERROR) {
                return Ok(Some(CONSUMED));
            }
        }
        if event.repeat_count() == 0 {
            let pending = {
                let mut handlers = self.home_button_handlers.lock().unwrap_or_else(PoisonError::into_inner);
                let home = handlers.entry(display_id).or_insert_with(DisplayHomeButtonHandler::new);
                std::mem::take(&mut home.double_tap_pending).then_some(home.timeout)
            };
            if let Some(timeout) = pending {
                let handler = self.policy_handler()?;
                handler.handler().remove_callbacks(timeout, None);
                handler.post_home_action(HomeAction::DoubleTap(display_id), 0, None)?;
            } else if display_id == DEFAULT_DISPLAY && double_tap == DOUBLE_TAP_HOME_RECENT_SYSTEM_UI {
                self.preload_recent_apps()?;
            }
        } else if event.is_long_press() && !self.is_keyguard_locked()
            && long_press != LONG_PRESS_HOME_NOTHING {
            return Ok(None);
        }
        Ok(Some(CONSUMED))
    }

    fn release_home_button(&self, event: &KeyEvent, display_id: i32, double_tap: i32)
        -> Result<Option<i64>, CallbackFailure> {
        if display_id == DEFAULT_DISPLAY {
            self.cancel_preload_recent_apps()?;
        }
        let timeout = {
            let mut handlers = self.home_button_handlers.lock().unwrap_or_else(PoisonError::into_inner);
            let home = handlers.entry(display_id).or_insert_with(DisplayHomeButtonHandler::new);
            if std::mem::take(&mut home.consumed) {
                return Ok(Some(CONSUMED));
            }
            home.timeout
        };
        if event.is_canceled() {
            native_framework::native_log_output::info_record(
                native_framework::native_log_output::SYSTEM, "WindowManager",
                "Ignoring HOME; event canceled.");
            return Ok(Some(CONSUMED));
        }
        let handler = self.policy_handler()?;
        match double_tap {
            DOUBLE_TAP_HOME_NOTHING => {
                handler.post_home_action(HomeAction::ShortPress(display_id), 0, None)?;
            }
            DOUBLE_TAP_HOME_RECENT_SYSTEM_UI => {
                handler.handler().remove_callbacks(timeout, None);
                self.home_button_handlers.lock().unwrap_or_else(PoisonError::into_inner)
                    .get_mut(&display_id).expect("DisplayHomeButtonHandler is retained")
                    .double_tap_pending = true;
                let delay = native_framework::native_view_configuration::ViewConfiguration::double_tap_timeout();
                handler.post_home_action(HomeAction::DoubleTapTimeout(display_id), delay as u64,
                    Some(timeout))?;
            }
            _ => return Ok(None),
        }
        Ok(Some(CONSUMED))
    }

    pub(super) fn run_home_action(self: &Arc<Self>, action: HomeAction) -> Result<(), CallbackFailure> {
        match action {
            HomeAction::ShortPress(display) => self.handle_short_press_on_home(display),
            HomeAction::DoubleTapTimeout(display) => {
                let pending = {
                    let mut states = self.home_button_handlers.lock().unwrap_or_else(PoisonError::into_inner);
                    let state = states.get_mut(&display).expect("active Home timeout has its display handler");
                    std::mem::take(&mut state.double_tap_pending)
                };
                if pending {
                    self.handle_short_press_on_home(display)?;
                }
                Ok(())
            }
            HomeAction::DoubleTap(display) => {
                let double_tap = self.init_state.lock().unwrap_or_else(PoisonError::into_inner)
                    .double_tap_on_home_behavior;
                let mut states = self.home_button_handlers.lock().unwrap_or_else(PoisonError::into_inner);
                let state = states.get_mut(&display).expect("active Home double tap has its display handler");
                if state.consumed {
                    return Ok(());
                }
                if double_tap == DOUBLE_TAP_HOME_RECENT_SYSTEM_UI {
                    state.consumed = true;
                    drop(states);
                    self.toggle_recent_apps()?;
                }
                Ok(())
            }
        }
    }

    fn handle_short_press_on_home(self: &Arc<Self>, display_id: i32) -> Result<(), CallbackFailure> {
        let (hdmi, dream) = {
            let mut state = self.init_state.lock().unwrap_or_else(PoisonError::into_inner);
            if state.dream_manager_internal.is_none() {
                state.dream_manager_internal = DreamManagerInternal::get().map(Arc::new);
            }
            (state.has_feature_hdmi_cec, state.dream_manager_internal.clone())
        };
        if hdmi {
            return Err(home_dependency("Home key HDMI playback control is not paired"));
        }
        if let Some(dream) = dream.filter(|dream| dream.is_dreaming()) {
            return dream.stop_dream(false, "short press on home");
        }

        if self.is_keyguard_showing_and_not_occluded() {
            return Ok(());
        }
        if !self.is_keyguard_occluded() {
            let delegate = self.keyguard_delegate().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if delegate.is_input_restricted() {
                let policy = Arc::clone(self);
                let funcs = self.window_manager_funcs()?;
                return delegate.verify_unlock(move |success| {
                    if success {
                        let _identity = BinderCallingIdentity::clear();
                        policy.start_dock_or_home(display_id, funcs.as_ref())?;
                    }
                    Ok(())
                });
            }
        }

        let funcs = self.window_manager_funcs()?;
        if self.recents_visible.load(Ordering::Relaxed) {
            funcs.stop_app_switches_for_home()?;
            awaken_dreams()?;
            return self.hide_recent_apps_from_policy(false, true);
        }
        self.start_dock_or_home(display_id, funcs.as_ref())
    }

    pub(super) fn start_dock_or_home(&self, display_id: i32, funcs: &dyn super::WindowManagerFuncs)
        -> Result<(), CallbackFailure> {
        funcs.stop_app_switches_for_home()?;
        funcs.close_system_dialogs_for_home_key()?;
        awaken_dreams()?;

        let (automotive, ui_mode, car_dock) = {
            let state = self.init_state.lock().unwrap_or_else(PoisonError::into_inner);
            (state.has_feature_auto, state.ui_mode, state.enable_car_dock_home_capture)
        };
        if !automotive && !self.is_user_setup_complete()? {
            native_framework::native_log_output::info_record(
                native_framework::native_log_output::SYSTEM, "WindowManager",
                "Not going home because user setup is in progress.");
            return Ok(());
        }
        const UI_MODE_TYPE_CAR: i32 = 3;
        const UI_MODE_TYPE_WATCH: i32 = 6;
        const UI_MODE_TYPE_VR_HEADSET: i32 = 7;
        if (ui_mode == UI_MODE_TYPE_CAR && car_dock)
            || matches!(ui_mode, UI_MODE_TYPE_WATCH | UI_MODE_TYPE_VR_HEADSET) {
            return Err(home_dependency("Home key dock activity resolution is not paired"));
        }
        funcs.start_home_on_display_from_key(display_id)
    }

    /// Original WindowManagerPolicy.setRecentsVisibilityLw.
    pub fn set_recents_visibility_lw(&self, visible: bool) {
        self.recents_visible.store(visible, Ordering::Relaxed);
    }
}

fn awaken_dreams() -> Result<(), CallbackFailure> {
    let service = native_framework::native_framework_service_manager::check_service_original("dreams")?;
    if let Some(service) = service {
        match crate::native_dream_manager_service::awaken_from_binder(&service) {
            Ok(()) => {}
            Err(error) if error.remote_exception => {}
            Err(error) => return Err(error.failure),
        }
    }
    Ok(())
}

fn home_dependency(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message))
}
