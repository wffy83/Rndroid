// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DisplayPowerController2 owns the policy-reporting state and its pending draw callbacks.

use super::{CallbackFailure, Dispatch, DisplayPowerController2, Event, HandlerError,
    MessageOptions, Ordering, Result};
use crate::display_service::display_power_state::DisplayPowerState;
use native_framework::{native_handler_runtime::{ObjectToken, uptime_millis},
    native_log_output, native_system_clock_client,
    native_trace_client};
use crate::native_phone_window_manager::{PhoneWindowManager, ScreenOffListener, ScreenOnListener};
use std::sync::{Arc, Weak};

const STATE_OFF: i32 = 1;
const MSG_SCREEN_ON_UNBLOCKED: i32 = 2;
const MSG_SCREEN_OFF_UNBLOCKED: i32 = 3;
const TRACE_TAG_POWER: u64 = 1 << 17;

#[derive(Clone, Copy)]
pub(super) enum ScreenDirection { On, Off }
impl ScreenDirection {
    fn message(self) -> i32 {
        match self { Self::On => MSG_SCREEN_ON_UNBLOCKED, Self::Off => MSG_SCREEN_OFF_UNBLOCKED }
    }

    fn trace_name(self) -> &'static str {
        match self { Self::On => "Screen on blocked", Self::Off => "Screen off blocked" }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum ReportedScreenState {
    #[default]
    Unreported,
    Off,
    TurningOn,
    On,
    TurningOff,
}

struct PendingUnblock {
    token: ObjectToken,
    started: i64,
}

#[derive(Default)]
pub(super) struct ScreenPolicyState {
    reported: ReportedScreenState,
    pending_on: Option<PendingUnblock>,
    pending_off: Option<PendingUnblock>,
}
impl ScreenPolicyState {
    fn pending(&mut self, direction: ScreenDirection) -> &mut Option<PendingUnblock> {
        match direction { ScreenDirection::On => &mut self.pending_on,
            ScreenDirection::Off => &mut self.pending_off }
    }
}

struct Unblock(Weak<DisplayPowerController2>, ObjectToken);
impl Unblock {
    fn post(&self, direction: ScreenDirection) -> std::result::Result<(), CallbackFailure> {
        let Some(owner) = self.0.upgrade() else { return Ok(()); };
        match owner.handler.typed(Arc::new(Dispatch)).send_at_time(
            Event::ScreenUnblocked(owner.clone(), direction, self.1), uptime_millis(),
            MessageOptions { what: direction.message(), object_token: Some(self.1), ..Default::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
}
impl ScreenOnListener for Unblock {
    fn on_screen_on(&self) -> std::result::Result<(), CallbackFailure> { self.post(ScreenDirection::On) }
}
impl ScreenOffListener for Unblock {
    fn on_screen_off(&self) -> std::result::Result<(), CallbackFailure> { self.post(ScreenDirection::Off) }
}

impl DisplayPowerController2 {
    fn policy(&self) -> std::result::Result<&Arc<PhoneWindowManager>, CallbackFailure> {
        self.construction.get().expect("DPC constructor").policy.as_ref()
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)
    }

    fn report(&self, state: ReportedScreenState) {
        self.screen_policy.lock().unwrap_or_else(std::sync::PoisonError::into_inner).reported = state;
    }

    fn reported(&self) -> ReportedScreenState {
        self.screen_policy.lock().unwrap_or_else(std::sync::PoisonError::into_inner).reported
    }

    fn block(self: &Arc<Self>, direction: ScreenDirection) -> Arc<Unblock> {
        let mut state = self.screen_policy.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let pending = state.pending(direction);
        let token = if let Some(pending) = pending.as_ref() { pending.token } else {
            native_trace_client::async_trace_begin(TRACE_TAG_POWER, Some(direction.trace_name()), 0);
            let token = ObjectToken::new();
            *pending = Some(PendingUnblock { token, started: native_system_clock_client::elapsed_realtime() });
            let message = match direction {
                ScreenDirection::On => "Blocking screen on until initial contents have been drawn.",
                ScreenDirection::Off => "Blocking screen off",
            };
            native_log_output::info(native_log_output::SYSTEM,
                &self.construction.get().expect("DPC constructor").tag, message);
            token
        };
        Arc::new(Unblock(Arc::downgrade(self), token))
    }

    fn unblock(&self, direction: ScreenDirection, token: Option<ObjectToken>) -> bool {
        let retired = {
            let mut state = self.screen_policy.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let pending = state.pending(direction);
            if token.is_some() && pending.as_ref().map(|pending| pending.token) != token { return false; }
            pending.take()
        };
        let Some(retired) = retired else { return false; };
        let delay = native_system_clock_client::elapsed_realtime().wrapping_sub(retired.started);
        let name = match direction { ScreenDirection::On => "on", ScreenDirection::Off => "off" };
        native_log_output::info(native_log_output::SYSTEM,
            &self.construction.get().expect("DPC constructor").tag,
            &format!("Unblocked screen {name} after {delay} ms"));
        native_trace_client::async_trace_end(TRACE_TAG_POWER, Some(direction.trace_name()), 0);
        true
    }

    pub(super) fn finish_screen_unblocks(&self) {
        self.unblock(ScreenDirection::On, None);
        self.unblock(ScreenDirection::Off, None);
    }

    pub(super) fn on_screen_unblocked(self: &Arc<Self>, direction: ScreenDirection,
        token: ObjectToken) -> Result<()> {
        if self.unblock(direction, Some(token)) { self.update_power_state()?; }
        Ok(())
    }

    fn can_light(&self) -> bool {
        self.screen_policy.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pending_on.is_none()
    }

    /// Applies the original policy handshake around this controller's physical state change.
    pub(super) fn update_screen_state(self: &Arc<Self>, power: &Arc<DisplayPowerState>,
        state: i32) -> Result<()> {
        use ReportedScreenState::*;
        if self.display_id != 0 && !self.tail.get().expect("DPC constructor").boot_completed.load(Ordering::SeqCst) {
            return Ok(());
        }
        let policy = self.policy()?;
        let is_off = state == STATE_OFF;
        let caused_by_proximity = self.proximity.get().expect("proximity constructor")
            .screen_off_because_of_proximity();
        if (power.state() != state || self.reported() == Unreported) && is_off && !caused_by_proximity {
            if matches!(self.reported(), On | Unreported) {
                self.report(TurningOff);
                let listener = self.block(ScreenDirection::Off);
                policy.screen_turning_off(self.display_id, listener)?;
                self.unblock(ScreenDirection::Off, None);
            } else if self.screen_policy.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .pending_off.is_some() {
                return Ok(());
            }
        }
        if power.state() != state {
            crate::display_service::power_trace::counter("ScreenState", state);
            power.set_state(state)?;
            self.note_screen_state(state)?;
        }
        if is_off {
            if !caused_by_proximity { power.set_color_fade_level(0.0)?; }
            if self.reported() != Off && !caused_by_proximity {
                self.report(Off);
                self.unblock(ScreenDirection::On, None);
                policy.screen_turned_off(self.display_id, self.in_transition.load(Ordering::SeqCst))?;
            }
        } else {
            if self.reported() == TurningOff {
                self.unblock(ScreenDirection::Off, None);
                policy.screen_turned_off(self.display_id, self.in_transition.load(Ordering::SeqCst))?;
                self.report(Off);
            }
            if matches!(self.reported(), Off | Unreported) {
                self.report(TurningOn);
                let listener = if power.color_fade_level() == 0.0 {
                    Some(self.block(ScreenDirection::On) as Arc<dyn ScreenOnListener>)
                } else {
                    self.unblock(ScreenDirection::On, None);
                    None
                };
                policy.screen_turning_on(self.display_id, listener)?;
            }
            if self.can_light() { power.set_color_fade_level(1.0)?; }
        }
        Ok(())
    }

    pub(super) fn report_screen_on_when_ready(&self) -> Result<bool> {
        if !self.can_light() { return Ok(false); }
        if self.reported() != ReportedScreenState::TurningOn { return Ok(true); }
        let policy = self.policy()?;
        self.report(ReportedScreenState::On);
        policy.screen_turned_on(self.display_id)?;
        Ok(true)
    }
}
