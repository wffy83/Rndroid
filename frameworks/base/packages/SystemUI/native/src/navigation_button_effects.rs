// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Per-display KeyButtonView effects, using the original Framework managers
//! and the owning NavigationBar's actual Recents/IME/accessibility listeners.
use crate::{command_queue::CommandQueue, key_button_view::ButtonEffects, navigation_bar::layout_ids as ids};
use native_audio_manager_client::AudioManagerReference;
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use native_metrics_logger_sdk::MetricsLogger;
use native_motion_event_client::BorrowedMotionEvent;
use native_ui_event_logger_sdk::UiEventLogger;
use native_view_client::View;
use std::{rc::Rc, sync::Arc};

const ACTION_DOWN: i32 = 0;
const ACTION_UP: i32 = 1;
const ACTION_CANCEL: i32 = 3;
const FLAG_CANCELED: i32 = 0x20;
const FLAG_LONG_PRESS: i32 = 0x80;
const FLAG_CANCELED_LONG_PRESS: i32 = 0x100;
const TYPE_ACTION: i32 = 4;
const ACTION_NAV_BUTTON_EVENT: i32 = 931;
const FIELD_NAV_ACTION: i32 = 933;
const FIELD_FLAGS: i32 = 932;
const IME_SWITCHER_BUTTON_TAP: i32 = 923;

/// Original click listeners and feedback used by these KeyButtonViews.
/// The implementation keeps each platform call on its actual service owner.
pub(crate) trait NavigationButtonCallbacks {
    fn start_toggle_recents_latency(&self) -> Result<(), CallbackFailure>;
    fn awaken_dreams(&self) -> Result<(), CallbackFailure>;
    fn show_ime_picker(&self, show_auxiliary: bool, display: i32) -> Result<(), CallbackFailure>;
    fn on_accessibility_click(&self, display: i32) -> Result<(), CallbackFailure>;
    fn abort_delayed_ripple(&self, view: &View) -> Result<(), CallbackFailure>;
}

pub(crate) struct NavigationButtonEffects {
    audio: Option<AudioManagerReference>,
    metrics: MetricsLogger,
    events: UiEventLogger,
    command: Arc<CommandQueue>,
    overview_selected: bool,
    callbacks: Option<Rc<dyn NavigationButtonCallbacks>>,
    display: i32,
}

impl NavigationButtonEffects {
    pub(crate) unsafe fn new(context: &Context, display: i32, metrics: MetricsLogger,
        events: UiEventLogger, command: Arc<CommandQueue>, overview_selected: bool,
        callbacks: Option<Rc<dyn NavigationButtonCallbacks>>)
        -> Result<Rc<Self>, CallbackFailure> {
        // The explicit SystemUI boot profile defers the independent AudioService.
        let defer_audio = native_system_properties_read_sdk::get_boolean(
            "ro.boot.native_core_diagnostic_ams_ready", false)?
            && native_system_properties_read_sdk::get_boolean("ro.boot.native_systemui_validation", false)?;
        let audio = (!defer_audio).then(|| unsafe { AudioManagerReference::from_context(context.as_abi()) });
        Ok(Rc::new(Self { audio, metrics, events, command, overview_selected, callbacks, display }))
    }

    fn recents_touch(&self, view: &View, event: BorrowedMotionEvent<'_>) -> Result<(), CallbackFailure> {
        match event.action()? & 0xff {
            ACTION_DOWN => self.command.preload_recent_apps(),
            ACTION_CANCEL => self.command.cancel_preload_recent_apps(),
            ACTION_UP if !view.is_pressed()? => self.command.cancel_preload_recent_apps(),
            _ => Ok(()),
        }
    }
}

impl ButtonEffects for NavigationButtonEffects {
    fn play_sound_effect(&self, effect: i32) -> Result<(), CallbackFailure> {
        if let Some(audio) = &self.audio {
            audio.play_sound_effect(effect, native_activity_manager_user_sdk::current_user_id()?)?;
        }
        Ok(())
    }

    fn perform_haptic_feedback(&self, view: &View, effect: i32) -> Result<(), CallbackFailure> {
        view.perform_haptic_feedback(effect, 0).map(|_| ())
    }

    fn abort_delayed_ripple(&self, view: &View) -> Result<(), CallbackFailure> {
        self.callbacks.as_ref().map_or(Ok(()), |callbacks| callbacks.abort_delayed_ripple(view))
    }

    fn log_key_event(&self, code: i32, action: i32, flags: i32, long_clicked: bool)
        -> Result<(), CallbackFailure> {
        self.metrics.write_integer_tags(ACTION_NAV_BUTTON_EVENT, TYPE_ACTION, code,
            &[[FIELD_NAV_ACTION, action], [FIELD_FLAGS, flags]])?;
        let long_press = flags & FLAG_LONG_PRESS != 0;
        if (action == ACTION_UP && long_clicked) || (action == ACTION_DOWN && !long_press)
            || flags & (FLAG_CANCELED | FLAG_CANCELED_LONG_PRESS) != 0 {
            return Ok(());
        }
        let event = match (code, long_press) {
            (3, false) => 533,
            (4, false) => 534,
            (187, false) => 535,
            (3, true) => 536,
            (4, true) => 537,
            (187, true) => 538,
            _ => return Ok(()),
        };
        self.events.log_id(event);
        Ok(())
    }

    fn on_click(&self, view: &View) -> Result<bool, CallbackFailure> {
        let id = view.id()? as u32;
        if id == ids::RECENTS_BUTTON && self.overview_selected {
            if let Some(callbacks) = &self.callbacks {
                callbacks.start_toggle_recents_latency()?;
                callbacks.awaken_dreams()?;
            }
            self.command.toggle_recent_apps()?;
            return Ok(true);
        }
        let Some(callbacks) = &self.callbacks else { return Ok(false); };
        match id {
            ids::IME_BUTTON => {
                callbacks.show_ime_picker(true, self.display)?;
                self.events.log_id(IME_SWITCHER_BUTTON_TAP);
            }
            ids::ACCESSIBILITY_BUTTON => callbacks.on_accessibility_click(self.display)?,
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn on_touch(&self, view: &View, event: BorrowedMotionEvent<'_>) -> Result<(), CallbackFailure> {
        if self.overview_selected && view.id()? as u32 == ids::RECENTS_BUTTON {
            self.recents_touch(view, event)?;
        }
        Ok(())
    }
}
