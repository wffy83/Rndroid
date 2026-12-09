// Copyright (C) 2013 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! KeyguardService.mBinder, on the same attached Service and injected Mediator.
use crate::{keyguard_lifecycles_dispatcher::KeyguardLifecyclesDispatcher,
    pending_tasks_container::Runnable, screen_on_coordinator::ScreenOnCoordinator};
use binder::{Interface, Strong, ThreadState};
use native_application_abi::{Reference, SourceBinding};
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use native_keyguard_client::{IKeyguardDrawnCallback, IKeyguardExitCallback, IKeyguardService,
    IKeyguardStateCallback, KeyguardCallFailure};
use std::sync::{Arc, Mutex};

const TAG: &str = "KeyguardService";
const PERMISSION: &str = "android.permission.CONTROL_KEYGUARD";
const TRACE_TAG_APP: u64 = 1 << 12;
const DRAW_WAIT: &str = "Waiting for KeyguardDrawnCallback#onDrawn";

/// These are calls on the actual injected KeyguardViewMediator. There is no
/// default implementation, fabricated readiness, or substitute Mediator state.
pub trait KeyguardServiceMediator: Send + Sync {
    fn add_state_monitor_callback(&self, callback: Option<Strong<dyn IKeyguardStateCallback>>)
        -> Result<(), CallbackFailure>;
    fn set_occluded(&self, occluded: bool, animate: bool) -> Result<(), CallbackFailure>;
    fn dismiss_without_callback(&self) -> Result<(), CallbackFailure>;
    fn verify_unlock(&self, callback: Option<Strong<dyn IKeyguardExitCallback>>)
        -> Result<(), CallbackFailure>;
    fn start_keyguard_exit_animation(&self, start: i64, duration: i64) -> Result<(), CallbackFailure>;
    fn on_dreaming_started(&self) -> Result<(), CallbackFailure>;
    fn on_dreaming_stopped(&self) -> Result<(), CallbackFailure>;
    fn set_keyguard_enabled(&self, enabled: bool) -> Result<(), CallbackFailure>;
    fn on_system_ready(&self) -> Result<(), CallbackFailure>;
    fn do_keyguard_timeout(&self, options: Option<native_bundle_object_client::Bundle>)
        -> Result<(), CallbackFailure>;
    fn set_switching_user(&self, switching: bool) -> Result<(), CallbackFailure>;
    fn set_current_user(&self, user_id: i32) -> Result<(), CallbackFailure>;
    fn on_boot_completed(&self) -> Result<(), CallbackFailure>;
    fn on_started_waking_up(&self, reason: i32, camera_gesture: bool)
        -> Result<(), CallbackFailure>;
    fn on_started_going_to_sleep(&self, off_reason: i32) -> Result<(), CallbackFailure>;
    fn on_finished_going_to_sleep(&self, off_reason: i32, camera_gesture: bool)
        -> Result<(), CallbackFailure>;
}

/// Original injected Service fields used by the selected Binder methods. The
/// base is that Service's attached getBaseContext(), not the Application Context
/// substituted for it. Source metadata binds the same published Application.
/// The Framework-issued Binder retains the outside Application lease.
pub struct KeyguardServiceBinder {
    base_context: Context,
    mediator: Arc<dyn KeyguardServiceMediator>,
    lifecycles: Arc<KeyguardLifecyclesDispatcher>,
    coordinator: Arc<ScreenOnCoordinator>,
    source_binding: SourceBinding,
}
impl KeyguardServiceBinder {
    /// Called with the actual injected fields, attached Service base and the
    /// Application source from the same ActivityThread lifecycle request.
    pub(crate) fn from_attached_service(base_context: Context,
        mediator: Arc<dyn KeyguardServiceMediator>,
        lifecycles: Arc<KeyguardLifecyclesDispatcher>,
        coordinator: Arc<ScreenOnCoordinator>,
        source_binding: SourceBinding) -> Self {
        Self { base_context, mediator, lifecycles, coordinator, source_binding }
    }

    pub fn on_started_waking_up(&self, reason: i32, camera_gesture: bool)
        -> Result<(), CallbackFailure> {
        self.protected(|source| {
            trace(&format!("onStartedWakingUp pmWakeReason={reason} cameraGestureTriggered={camera_gesture}"));
            begin("KeyguardService.mBinder#onStartedWakingUp");
            self.check_permission()?;
            self.mediator.on_started_waking_up(reason, camera_gesture)?;
            self.lifecycles.started_waking_up(reason, source)?;
            native_trace_client::trace_end(TRACE_TAG_APP);
            Ok(())
        })
    }
    pub fn on_finished_waking_up(&self) -> Result<(), CallbackFailure> {
        self.protected(|source| {
            trace("onFinishedWakingUp");
            begin("KeyguardService.mBinder#onFinishedWakingUp");
            self.check_permission()?;
            self.lifecycles.finished_waking_up(source)?;
            native_trace_client::trace_end(TRACE_TAG_APP);
            Ok(())
        })
    }
    pub fn on_started_going_to_sleep(&self, reason: i32) -> Result<(), CallbackFailure> {
        self.protected(|source| {
            trace(&format!("onStartedGoingToSleep pmSleepReason={reason}"));
            self.check_permission()?;
            self.mediator.on_started_going_to_sleep(off_reason(reason))?;
            self.lifecycles.started_going_to_sleep(reason, source)
        })
    }
    pub fn on_finished_going_to_sleep(&self, reason: i32, camera_gesture: bool)
        -> Result<(), CallbackFailure> {
        self.protected(|source| {
            trace(&format!("onFinishedGoingToSleep pmSleepReason={reason} cameraGestureTriggered={camera_gesture}"));
            self.check_permission()?;
            self.mediator.on_finished_going_to_sleep(off_reason(reason), camera_gesture)?;
            self.lifecycles.finished_going_to_sleep(source)
        })
    }
    pub fn on_screen_turning_on(&self, callback: Option<Strong<dyn IKeyguardDrawnCallback>>)
        -> Result<(), CallbackFailure> {
        self.protected(|source| {
            trace("onScreenTurningOn");
            begin("KeyguardService.mBinder#onScreenTurningOn");
            self.check_permission()?;
            // Message.obj receives its own reference to the real nullable callback.
            // It survives the complete dispatch until original recycle/discard.
            self.lifecycles.screen_turning_on(callback.clone(), source)?;
            // System.identityHashCode is this same constructor-issued callback object,
            // not a Binder handle/cache key or the distinct message's cloned proxy.
            let cookie = callback.as_ref().map_or(0, |callback|
                callback.as_ref() as *const dyn IKeyguardDrawnCallback as *const () as usize as i32);
            native_trace_client::async_trace_begin(TRACE_TAG_APP, Some(DRAW_WAIT), cookie);
            let invoked = Mutex::new(false);
            let on_drawn: Runnable = Arc::new(move || {
                let Some(callback) = &callback else { return Ok(()); };
                let was_invoked = {
                    let mut value = invoked.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    std::mem::replace(&mut *value, true)
                };
                if was_invoked {
                    return warn("KeyguardDrawnCallback#onDrawn() invoked > 1 times");
                }
                // mInvoked is committed before trace/call and remains true on failure.
                native_trace_client::async_trace_end(TRACE_TAG_APP, Some(DRAW_WAIT), cookie);
                match callback.on_drawn() {
                    Ok(()) => Ok(()),
                    Err(failure) if failure.remote_exception => warn_cause(
                        "Exception calling onDrawn():", &failure.failure),
                    Err(failure) => Err(failure.failure),
                }
            });
            // No strong inward Application edge is captured by this Runnable or
            // PendingTasksContainer completion. Coordinator roots BEFORE an actual
            // callback registration or Handler enqueue, not when work is dequeued.
            self.coordinator.on_screen_turning_on(on_drawn, &self.source_binding)?;
            native_trace_client::trace_end(TRACE_TAG_APP);
            Ok(())
        })
    }
    pub fn on_screen_turned_on(&self) -> Result<(), CallbackFailure> {
        self.protected(|source| {
            trace("onScreenTurnedOn");
            begin("KeyguardService.mBinder#onScreenTurnedOn");
            self.check_permission()?;
            self.lifecycles.screen_turned_on(source)?;
            self.coordinator.on_screen_turned_on()?;
            native_trace_client::trace_end(TRACE_TAG_APP);
            Ok(())
        })
    }
    pub fn on_screen_turning_off(&self) -> Result<(), CallbackFailure> {
        self.protected(|source| {
            trace("onScreenTurningOff");
            self.check_permission()?;
            self.lifecycles.screen_turning_off(source)
        })
    }
    pub fn on_screen_turned_off(&self) -> Result<(), CallbackFailure> {
        self.protected(|source| {
            trace("onScreenTurnedOff");
            self.check_permission()?;
            self.lifecycles.screen_turned_off(source)?;
            self.coordinator.on_screen_turned_off();
            Ok(())
        })
    }

    fn protected(&self, call: impl FnOnce(&Reference) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        let source = self.source_binding.rooted().ok_or_else(|| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::InvalidData,
                "NativeBoundary: KeyguardService's original Application source has retired")))?;
        // The real Binder caller retains its outer source until this function
        // RETURNS. Escaping failures acquire an independent resident lease now;
        // foreign error destruction runs before the last root is released.
        call(&source)
    }
    #[inline(never)]
    fn check_permission(&self) -> Result<(), CallbackFailure> {
        // Original SYSTEM_UID bypass precedes Context lookup to avoid SS deadlock.
        if ThreadState::get_calling_uid() == 1000 { return Ok(()); }
        if self.base_context.check_calling_or_self_permission(PERMISSION)
            .map_err(|failure| failure.into_callback_failure())? == 0 { return Ok(()); }
        let mut caller = native_debug_callers::get_callers(1)?;
        // getCallers appends its original separator; getCaller returns just that
        // frame. Reuse its actual Thread capture, never synthesize a class/stack.
        if caller.last() == Some(&u16::from(b' ')) { caller.pop(); }
        let mut message: Vec<u16> = format!("Caller needs permission '{PERMISSION}' to call ")
            .encode_utf16().collect();
        message.extend(caller);
        let tag: Vec<u16> = TAG.encode_utf16().collect();
        native_log_output::warning_nullable(native_log_output::MAIN, Some(&tag), Some(&message))?;
        Err(native_throwable_sdk::security_message(Some(&format!(
            "Access denied to process: {}, must have permission {PERMISSION}",
            ThreadState::get_calling_pid()).encode_utf16().collect::<Vec<_>>())))
    }
}

impl Interface for KeyguardServiceBinder {}

impl KeyguardServiceBinder {
    /// Keep the original trace/permission/call order for the mediated Binder methods.
    fn invoke(
        &self,
        event: &str,
        section: Option<&str>,
        call: impl FnOnce(&dyn KeyguardServiceMediator) -> Result<(), CallbackFailure>,
    ) -> Result<(), KeyguardCallFailure> {
        self.protected(|_| {
            trace(event);
            if let Some(section) = section {
                begin(section);
            }
            self.check_permission()?;
            call(self.mediator.as_ref())?;
            if section.is_some() {
                native_trace_client::trace_end(TRACE_TAG_APP);
            }
            Ok(())
        }).map_err(KeyguardCallFailure::local)
    }
}

impl IKeyguardService for KeyguardServiceBinder {
    fn do_keyguard_timeout(&self, options: Option<native_bundle_object_client::Bundle>)
        -> Result<(), KeyguardCallFailure> {
        self.invoke("doKeyguardTimeout", None, |mediator| mediator.do_keyguard_timeout(options))
    }

    fn verify_unlock(&self, callback: Option<Strong<dyn IKeyguardExitCallback>>)
        -> Result<(), KeyguardCallFailure> {
        self.invoke("verifyUnlock", Some("KeyguardService.mBinder#verifyUnlock"),
            |mediator| mediator.verify_unlock(callback))
    }

    fn start_keyguard_exit_animation(&self, start: i64, duration: i64)
        -> Result<(), KeyguardCallFailure> {
        self.invoke(&format!("startKeyguardExitAnimation startTime={start} fadeoutDuration={duration}"),
            Some("KeyguardService.mBinder#startKeyguardExitAnimation"),
            |mediator| mediator.start_keyguard_exit_animation(start, duration))
    }
    fn add_state_monitor_callback(&self, callback: Option<Strong<dyn IKeyguardStateCallback>>)
        -> Result<(), KeyguardCallFailure> {
        self.invoke("addStateMonitorCallback", None, |mediator|
            mediator.add_state_monitor_callback(callback))
    }

    fn set_occluded(&self, occluded: bool, animate: bool) -> Result<(), KeyguardCallFailure> {
        self.protected(|_| {
            trace(&format!("setOccluded isOccluded={occluded} animate={animate}"));
            native_log_output::debug(native_log_output::MAIN, TAG, &format!("setOccluded({occluded})"));
            begin("KeyguardService.mBinder#setOccluded");
            self.check_permission()?;
            self.mediator.set_occluded(occluded, animate)?;
            native_trace_client::trace_end(TRACE_TAG_APP);
            Ok(())
        }).map_err(KeyguardCallFailure::local)
    }

    fn dismiss_without_callback(&self) -> Result<(), KeyguardCallFailure> {
        self.invoke("dismiss message=null", None, |mediator| mediator.dismiss_without_callback())
    }

    fn on_dreaming_started(&self) -> Result<(), KeyguardCallFailure> {
        self.invoke("onDreamingStarted", None, |mediator| mediator.on_dreaming_started())
    }

    fn on_dreaming_stopped(&self) -> Result<(), KeyguardCallFailure> {
        self.invoke("onDreamingStopped", None, |mediator| mediator.on_dreaming_stopped())
    }

    fn on_started_going_to_sleep(&self, reason: i32) -> Result<(), KeyguardCallFailure> {
        Self::on_started_going_to_sleep(self, reason).map_err(KeyguardCallFailure::local)
    }

    fn on_finished_going_to_sleep(&self, reason: i32, camera_gesture: bool)
        -> Result<(), KeyguardCallFailure> {
        Self::on_finished_going_to_sleep(self, reason, camera_gesture).map_err(KeyguardCallFailure::local)
    }

    fn on_started_waking_up(&self, reason: i32, camera_gesture: bool) -> Result<(), KeyguardCallFailure> {
        Self::on_started_waking_up(self, reason, camera_gesture).map_err(KeyguardCallFailure::local)
    }

    fn on_finished_waking_up(&self) -> Result<(), KeyguardCallFailure> {
        Self::on_finished_waking_up(self).map_err(KeyguardCallFailure::local)
    }

    fn on_screen_turning_on(&self, callback: Option<Strong<dyn IKeyguardDrawnCallback>>)
        -> Result<(), KeyguardCallFailure> {
        Self::on_screen_turning_on(self, callback).map_err(KeyguardCallFailure::local)
    }

    fn on_screen_turned_on(&self) -> Result<(), KeyguardCallFailure> {
        Self::on_screen_turned_on(self).map_err(KeyguardCallFailure::local)
    }

    fn on_screen_turning_off(&self) -> Result<(), KeyguardCallFailure> {
        Self::on_screen_turning_off(self).map_err(KeyguardCallFailure::local)
    }

    fn on_screen_turned_off(&self) -> Result<(), KeyguardCallFailure> {
        Self::on_screen_turned_off(self).map_err(KeyguardCallFailure::local)
    }

    fn set_keyguard_enabled(&self, enabled: bool) -> Result<(), KeyguardCallFailure> {
        self.invoke(&format!("setKeyguardEnabled enabled{enabled}"), None, |mediator|
            mediator.set_keyguard_enabled(enabled))
    }

    fn on_system_ready(&self) -> Result<(), KeyguardCallFailure> {
        self.invoke("onSystemReady", Some("KeyguardService.mBinder#onSystemReady"),
            |mediator| mediator.on_system_ready())
    }

    fn set_switching_user(&self, switching: bool) -> Result<(), KeyguardCallFailure> {
        self.invoke(&format!("setSwitchingUser switching={switching}"), None,
            |mediator| mediator.set_switching_user(switching))
    }

    fn set_current_user(&self, user: i32) -> Result<(), KeyguardCallFailure> {
        self.invoke(&format!("setCurrentUser userId={user}"), None, |mediator|
            mediator.set_current_user(user))
    }

    fn on_boot_completed(&self) -> Result<(), KeyguardCallFailure> {
        self.invoke("onBootCompleted", None, |mediator| mediator.on_boot_completed())
    }
}
fn begin(name: &str) { native_trace_client::trace_begin(TRACE_TAG_APP, Some(name)); }
fn trace(name: &str) {
    native_trace_client::async_trace_for_track_end(TRACE_TAG_APP, Some("IKeyguardService"), 0);
    native_trace_client::async_trace_for_track_begin(TRACE_TAG_APP, Some("IKeyguardService"), Some(name), 0);
}
fn off_reason(reason: i32) -> i32 {
    // Original WindowManagerPolicyConstants.translateSleepReasonToOffReason.
    match reason { 1 => 1, 2 | 9 => 3, _ => 2 }
}
fn warn(message: &str) -> Result<(), CallbackFailure> {
    native_log_output::warning_nullable(native_log_output::MAIN,
        Some(&TAG.encode_utf16().collect::<Vec<_>>()),
        Some(&message.encode_utf16().collect::<Vec<_>>())).map(|_| ())
}
fn warn_cause(message: &str, failure: &CallbackFailure) -> Result<(), CallbackFailure> {
    let readout = native_throwable_sdk::failure_throwable(failure).ok_or_else(|| failure.clone())?;
    // failure owns the same readout/cause and its code lease until this call returns.
    native_log_output::write_failure_throwable(native_log_output::MAIN, 5, &TAG.encode_utf16().collect::<Vec<_>>(), &message.encode_utf16().collect::<Vec<_>>(), &readout).map(|_| ())
}
