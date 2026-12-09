// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/packages/SystemUI/src/com/android/systemui/keyguard/KeyguardViewMediator.java
// Copyright (C) 2014 The Android Open Source Project

//! KeyguardViewMediator's lock state, service entry points and MAIN messages.
use crate::{
    core_startable::{CoreStartable, StartableClass},
    dump_manager::Dumpable,
    keyguard_service_screen_receiver::KeyguardServiceMediator,
    keyguard_unlock_animation::{ExitRunner, ShellExit},
    keyguard_update_monitor::{KeyguardUpdateMonitor, KeyguardUsers, SimState, UserSession, SIM_ABSENT, SIM_NOT_READY, SIM_PERM_DISABLED,
        SIM_PIN_REQUIRED, SIM_PUK_REQUIRED, SIM_READY, SIM_UNKNOWN},
    navigation_mode_controller::{ModeChangedListener, NavigationModeController},
    settings::user_tracker::UserTracker,
};
use binder::{SpIBinder, Strong};
use native_application_abi::SourceBinding;
use native_bundle_object_client::Bundle;
use native_context_sdk::{Context, Error as ContextError, Intent, NativeUserService};
use native_handler_runtime::{
    CallbackFailure, Handler, HandlerError, MessageOptions, ObjectToken, TypedEventDispatcher,
    TypedHandler,
};
use native_keyguard_client::{IKeyguardExitCallback, IKeyguardStateCallback, KeyguardCallFailure};
use native_lock_pattern_utils_constructor::LockPatternUtils;
use native_locksettings_client::{LockSettingsClient, LookupError};
use native_thread_pool_executor_client::{SingleThreadExecutor, Task};
use native_value_animator_client::ValueAnimator;
use native_wm_shell_sysui::keyguard_transition_handler::KeyguardTransitions;
use parking_lot::ReentrantMutex;
use std::{
    cell::RefCell,
    collections::BTreeSet,
    sync::{Arc, Condvar, Mutex, PoisonError, Weak, atomic::{AtomicBool, Ordering}},
};

type Result<T> = std::result::Result<T, CallbackFailure>;
const TAG: &str = "KeyguardViewMediator";
const OFF_BECAUSE_OF_USER: i32 = 2;
const OFF_BECAUSE_OF_TIMEOUT: i32 = 3;
const DONE_DRAWING_TIMEOUT_MS: u64 = 2_000;

/// Original StatusBarKeyguardViewManager and KeyguardStateController facets.
/// The view manager commits transitions on MAIN and reports drawing or exit
/// from its real lifecycle. The mediator does not own a second view tree.
pub trait KeyguardViewController: Send + Sync {
    fn on_user_switching(&self) -> Result<()>;
    fn is_showing(&self) -> bool;
    fn is_keyguard_going_away(&self) -> bool;
    fn show(&self, force_show: bool) -> Result<()>;
    fn reset(&self, hide_bouncer: bool) -> Result<()>;
    fn dismiss_and_collapse(&self) -> Result<()>;
    fn set_occluded(&self, occluded: bool, animate: bool) -> Result<()>;
    fn set_keyguard_going_away_state(&self, going_away: bool) -> Result<()>;
    fn keyguard_going_away_flags(&self) -> Result<i32>;
    fn prepare_keyguard_exit(&self, animate: bool) -> Result<()>;
    fn hide(&self, start_time: i64, duration: i64) -> Result<()>;
    fn on_started_going_to_sleep(&self) -> Result<()>;
    fn on_finished_going_to_sleep(&self) -> Result<()>;
    fn on_started_waking_up(&self) -> Result<()>;
    fn should_animate_screen_off(&self) -> bool;
    fn should_delay_keyguard_show(&self) -> bool;
}

pub struct Dependencies {
    pub(crate) sim: Arc<SimState>,
    pub(crate) keyguard_users: Arc<KeyguardUsers>,
    pub(crate) provisioning: Arc<crate::keyguard_update_monitor::Provisioning>,
    pub(crate) users: Arc<crate::settings::user_tracker_impl::UserTrackerImpl>,
    pub(crate) alarms: crate::keyguard_alarms::KeyguardAlarms,
    pub(crate) power: crate::keyguard_power::KeyguardPower,
    pub(crate) monitor: Arc<KeyguardUpdateMonitor>,
    pub view: Arc<dyn KeyguardViewController>,
    pub(crate) flags: Arc<crate::flags::debug_reads::FeatureFlagsDebug>,
    pub lock_pattern: Arc<LockPatternUtils>,
    pub background: Arc<SingleThreadExecutor>,
    pub status_bar: Arc<KeyguardStatusBar>,
    pub(crate) shell_exit: Arc<KeyguardTransitions>,
}

#[derive(Clone)]
struct StateCallback {
    identity: ObjectToken,
    callback: Option<Strong<dyn IKeyguardStateCallback>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct HideRequest {
    identity: ObjectToken,
    session: UserSession,
    for_dismissal: bool,
}

struct RunningShellExit {
    transition: Arc<ShellExit>,
    animator: ValueAnimator,
}

struct State {
    callbacks: Vec<StateCallback>,
    system_ready: bool,
    boot_completed: bool,
    boot_send_user_present: bool,
    showing: bool,
    aod_showing: bool,
    occluded: bool,
    dozing: bool,
    input_restricted: bool,
    externally_enabled: bool,
    need_to_reshow: bool,
    hiding: Option<HideRequest>,
    shell_exit: Option<RunningShellExit>,
    device_interactive: bool,
    going_to_sleep: bool,
    wake_and_unlocking: bool,
    animating_screen_off: bool,
    power_gesture_intercepted: bool,
    pending_reset: bool,
    pending_lock: bool,
    lock_later: bool,
    delayed_showing_sequence: i32,
    delayed_profile_sequence: i32,
    shutting_down: bool,
    sim_slots_that_required_pin: BTreeSet<i32>,
}

impl State {
    fn new() -> Self {
        Self {
            callbacks: Vec::new(),
            system_ready: false,
            boot_completed: false,
            boot_send_user_present: false,
            showing: false,
            aod_showing: false,
            occluded: false,
            dozing: false,
            input_restricted: false,
            externally_enabled: true,
            need_to_reshow: false,
            hiding: None,
            shell_exit: None,
            device_interactive: false,
            going_to_sleep: false,
            wake_and_unlocking: false,
            animating_screen_off: false,
            power_gesture_intercepted: false,
            pending_reset: false,
            pending_lock: false,
            lock_later: false,
            delayed_showing_sequence: 0,
            delayed_profile_sequence: 0,
            shutting_down: false,
            sim_slots_that_required_pin: BTreeSet::new(),
        }
    }
}

#[derive(Default)]
struct VisibilityWait {
    token: Option<ObjectToken>,
}

enum Message {
    SystemReady,
    Show { force: bool },
    Hide { session: UserSession, for_dismissal: bool },
    Reset { hide_bouncer: bool },
    Dismiss(UserSession),
    UserSwitchReady(UserSession),
    SetOccluded { occluded: bool, animate: bool },
    KeyguardTimeout { options: Option<Bundle> },
    StartedGoingToSleep,
    FinishedGoingToSleep,
    StartedWakingUp,
    KeyguardDoneDrawing { token: ObjectToken },
    StartExitAnimation { start_time: i64, duration: i64 },
    StartShellExit(Arc<ShellExit>),
    CancelShellExit { token: SpIBinder, relock: bool },
    GoingAwayFailed(HideRequest),
}

const MSG_SET_OCCLUDED: i32 = 9;
const MSG_KEYGUARD_TIMEOUT: i32 = 10;

struct Dispatch(Weak<KeyguardViewMediator>);

impl TypedEventDispatcher<Arc<Message>> for Dispatch {
    fn dispatch(&self, message: Arc<Message>) {
        self.try_dispatch(message).expect("KeyguardViewMediator MAIN dispatch failed");
    }

    fn try_dispatch(&self, message: Arc<Message>) -> Result<()> {
        if let Some(owner) = self.0.upgrade() {
            owner.handle(message.as_ref())?;
        }
        Ok(())
    }
}

/// State and Binder callbacks share the original recursive mediator monitor.
/// No RefCell loan crosses a View, Binder or executor call. H dispatch keeps
/// the actual SystemUI lease through Message recycle. A reenable waiter
/// releases the mediator monitor until the draw callback or its MAIN timeout.
pub struct KeyguardViewMediator {
    same: Weak<KeyguardViewMediator>,
    dependencies: Dependencies,
    context: native_application_client::InwardApplicationContext,
    source: SourceBinding,
    main: TypedHandler<Arc<Message>>,
    state: ReentrantMutex<RefCell<State>>,
    visibility_wait: Mutex<VisibilityWait>,
    visibility_changed: Condvar,
    occluded_message: ObjectToken,
}

impl KeyguardViewMediator {
    pub fn new(dependencies: Dependencies, handler: &Handler,
        context: native_application_client::InwardApplicationContext) -> Arc<Self> {
        let source = context.source_binding().clone();
        Arc::new_cyclic(|same| Self {
            same: same.clone(),
            dependencies,
            context,
            source,
            main: handler.typed(Arc::new(Dispatch(same.clone()))),
            state: ReentrantMutex::new(RefCell::new(State::new())),
            visibility_wait: Mutex::new(VisibilityWait::default()),
            visibility_changed: Condvar::new(),
            occluded_message: ObjectToken::new(),
        })
    }

    fn send(&self, message: Message) -> Result<()> {
        let source = self.source.rooted().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.main.send_message_with_source(Arc::new(message), MessageOptions::default(), &source)
            .map_err(handler_failure)
    }

    fn show_locked(&self, force: bool) -> Result<()> {
        let source = self.source.rooted().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.dependencies.power.acquire_show_wake_lock()?;
        let enqueue = self.main.send_message_at_front_with_source(
            Arc::new(Message::Show { force }), MessageOptions::default(), &source);
        if let Err(error) = enqueue {
            self.dependencies.power.release_show_wake_lock()?;
            return Err(handler_failure(error));
        }
        Ok(())
    }

    fn secure(&self) -> Result<bool> {
        let user = self.dependencies.keyguard_users.selected().user;
        Ok(self.dependencies.lock_pattern.is_secure(user)? || self.dependencies.sim.is_pin_secure())
    }

    fn keyguard_service_enabled(&self) -> Result<bool> {
        let application = self.context.rooted()?;
        let context = native_context_sdk::Context::from(&application);
        let package = context.package_name().encode_utf16().collect::<Vec<_>>();
        let class = crate::keyguard_service::KEYGUARD_SERVICE.encode_utf16().collect::<Vec<_>>();
        let component = native_component_name_sdk::ComponentName::new(Some(&package), Some(&class))?;
        let packages = context.package_manager().map_err(native_context_sdk::Error::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(packages.service_info_enabled(&component, 0)
            .map_err(native_context_sdk::Error::into_callback_failure)?.unwrap_or(true))
    }

    fn should_wait_for_provisioning(&self) -> Result<bool> {
        Ok(!self.dependencies.provisioning.is_device_provisioned() && !self.secure()?)
    }

    fn do_keyguard_locked(&self, options: Option<&Bundle>) -> Result<()> {
        let guard = self.state.lock();
        let user = self.dependencies.keyguard_users.selected().user;
        let externally_enabled = guard.borrow().externally_enabled;
        if !externally_enabled && !is_user_in_lockdown(user)? {
            guard.borrow_mut().need_to_reshow = true;
            return Ok(());
        }
        let (showing, hiding) = {
            let state = guard.borrow();
            (state.showing, state.hiding.is_some())
        };
        if showing && self.dependencies.view.is_showing()
            && self.dependencies.power.is_interactive()? && !hiding {
            return self.send(Message::Reset { hide_bouncer: false });
        }

        let require_sim = !native_system_properties_read_sdk::get_boolean("keyguard.no_require_sim", false)?;
        let absent = self.dependencies.sim.next_subscription(SIM_ABSENT) >= 0;
        let disabled = self.dependencies.sim.next_subscription(SIM_PERM_DISABLED) >= 0;
        let sim_locked_or_missing = self.dependencies.sim.is_pin_secure()
            || ((absent || disabled) && require_sim);
        if !sim_locked_or_missing && self.should_wait_for_provisioning()? {
            return Ok(());
        }
        let force = match options {
            Some(options) => options.get_boolean("force_show", false)?,
            None => false,
        };
        if self.dependencies.lock_pattern.is_lock_screen_disabled(user)?
            && !sim_locked_or_missing && !force {
            return Ok(());
        }
        self.show_locked(force)
    }

    fn handle(&self, message: &Message) -> Result<()> {
        match *message {
            Message::SystemReady => self.handle_system_ready(),
            Message::Show { force } => self.handle_show(force),
            Message::Hide { session, for_dismissal } => self.handle_hide(session, for_dismissal),
            Message::Reset { hide_bouncer } => self.dependencies.view.reset(hide_bouncer),
            Message::Dismiss(session) => {
                let guard = self.state.lock();
                let showing = guard.borrow().showing && self.dependencies.keyguard_users.for_authentication() == Some(session);
                if showing { self.dependencies.view.dismiss_and_collapse()?; }
                Ok(())
            }
            Message::UserSwitchReady(session) => self.on_user_switch_complete(session),
            Message::SetOccluded { occluded, animate } => self.handle_set_occluded(occluded, animate),
            Message::KeyguardTimeout { ref options } => self.do_keyguard_locked(options.as_ref()),
            Message::StartedGoingToSleep => self.dependencies.view.on_started_going_to_sleep(),
            Message::FinishedGoingToSleep => self.dependencies.view.on_finished_going_to_sleep(),
            Message::StartedWakingUp => self.dependencies.view.on_started_waking_up(),
            Message::KeyguardDoneDrawing { token } => self.finish_visibility_wait(Some(token)),
            Message::StartExitAnimation { start_time, duration } => {
                let animation = self.take_shell_exit(None);
                let completed = self.handle_exit(start_time, duration);
                completed.and(Self::finish_shell_exit(animation, true))
            }
            Message::StartShellExit(ref transition) => self.handle_shell_exit(transition.clone()),
            Message::CancelShellExit { ref token, relock } => self.handle_cancel_shell_exit(token, relock),
            Message::GoingAwayFailed(request) => self.abort_hide(request),
        }
    }

    fn handle_system_ready(&self) -> Result<()> {
        {
            let guard = self.state.lock();
            guard.borrow_mut().system_ready = true;
            self.do_keyguard_locked(None)?;
            self.dependencies.monitor.register_mediator_callback(self.same.clone());
            self.dependencies.keyguard_users.bind_mediator(self.same.clone());
            self.dependencies.provisioning.register_mediator(self.same.clone());
            self.adjust_status_bar(false)?;
        }
        self.dependencies.sim.bind_mediator(self.same.clone())?;
        self.maybe_send_user_present()
    }

    fn handle_show(&self, force: bool) -> Result<()> {
        let user = self.dependencies.keyguard_users.selected().user;
        let result: Result<()> = (|| {
            if self.dependencies.lock_pattern.is_secure(user)? {
                crate::keyguard_security_model::device_policy(&self.context)?.report_keyguard_event(user, true)
                    .map_err(ContextError::into_callback_failure)?;
            }
            let guard = self.state.lock();
            if !guard.borrow().system_ready { return Ok(()); }
            let hiding = {
                let mut state = guard.borrow_mut();
                state.wake_and_unlocking = false;
                state.pending_lock = false;
                state.hiding.take().is_some()
            };
            Self::finish_shell_exit(self.take_shell_exit(None), true)?;
            self.set_showing_locked(true, hiding)?;
            self.dependencies.view.show(force)?;
            self.adjust_status_bar(false)?;
            self.dependencies.power.user_activity()?;
            self.dependencies.view.set_keyguard_going_away_state(false)?;
            Ok(())
        })();
        // Once a show attempt leaves this handler, the current attempt no
        // longer needs the original non-refcounted wake lock.
        let release = self.dependencies.power.release_show_wake_lock();
        result.and(release)
    }

    fn handle_hide(&self, session: UserSession, for_dismissal: bool) -> Result<()> {
        let guard = self.state.lock();
        let request = HideRequest { identity: ObjectToken::new(), session, for_dismissal };
        if !self.hide_still_allowed(request) { return Ok(()); }
        let animate = {
            let mut fields = guard.borrow_mut();
            if fields.hiding.is_some() { return Ok(()); }
            fields.hiding = Some(request);
            fields.showing && !fields.occluded
        };
        let scheduled = (|| {
            self.dependencies.view.prepare_keyguard_exit(animate)?;
            if !animate {
                return self.send(Message::StartExitAnimation { start_time: 0, duration: 0 });
            }
            self.dependencies.view.set_keyguard_going_away_state(true)?;
            let flags = self.dependencies.view.keyguard_going_away_flags()?;
            let mediator = self.same.clone();
            self.run_in_background(move || {
                let Some(mediator) = mediator.upgrade() else { return Ok(()); };
                if mediator.state.lock().borrow().hiding != Some(request) { return Ok(()); }
                if !mediator.hide_still_allowed(request) {
                    return mediator.send(Message::GoingAwayFailed(request));
                }
                if let Err(failure) = native_activity_task_manager_sdk::keyguard_going_away(flags) {
                    native_log_output::warning_record(native_log_output::MAIN, TAG,
                        &format!("Keyguard going away failed: {}", failure.failure));
                    mediator.send(Message::GoingAwayFailed(request))?;
                    if !failure.remote_exception { return Err(failure.failure); }
                }
                Ok(())
            })
        })();
        if scheduled.is_err() {
            if let Err(cleanup) = self.abort_hide(request) {
                native_log_output::warning_record(native_log_output::MAIN, TAG,
                    &format!("Keyguard exit cleanup failed: {cleanup}"));
            }
        }
        scheduled
    }

    fn abort_hide(&self, request: HideRequest) -> Result<()> {
        let guard = self.state.lock();
        if guard.borrow().hiding != Some(request) { return Ok(()); }
        guard.borrow_mut().hiding = None;
        let retired = Self::finish_shell_exit(self.take_shell_exit(None), true);
        let view = self.dependencies.view.set_keyguard_going_away_state(false);
        let showing = guard.borrow().showing;
        let restored = self.set_showing_locked(showing, true);
        let reset = self.dependencies.view.reset(true);
        retired.and(view).and(restored).and(reset)
    }

    pub(crate) fn start_shell_exit(&self, transition: Arc<ShellExit>) -> Result<()> {
        self.send(Message::StartShellExit(transition))
    }

    pub(crate) fn cancel_shell_exit(&self, token: SpIBinder, relock: bool) -> Result<()> {
        self.send(Message::CancelShellExit { token, relock })
    }

    pub(crate) fn is_exit_interactive(&self) -> Result<bool> {
        self.dependencies.power.is_interactive()
    }

    pub(crate) fn animating_surface_behind(&self) -> bool {
        self.state.lock().borrow().shell_exit.is_some()
    }

    fn take_shell_exit(&self, token: Option<&SpIBinder>) -> Option<RunningShellExit> {
        let guard = self.state.lock();
        let mut state = guard.borrow_mut();
        if let Some(token) = token {
            if !state.shell_exit.as_ref().is_some_and(|current| current.transition.token == *token) {
                return None;
            }
        }
        state.shell_exit.take()
    }

    fn finish_shell_exit(current: Option<RunningShellExit>, cancel: bool) -> Result<()> {
        let Some(current) = current else { return Ok(()); };
        let cancelled = if cancel { current.animator.cancel() } else { Ok(()) };
        cancelled.and(current.transition.finish())
    }

    fn handle_shell_exit(&self, transition: Arc<ShellExit>) -> Result<()> {
        let guard = self.state.lock();
        let (request, running) = {
            let state = guard.borrow();
            (state.hiding, state.shell_exit.is_some())
        };
        let Some(request) = request else { return transition.finish(); };
        if running { return transition.finish(); }
        if !transition.has_targets() || !self.hide_still_allowed(request) {
            let finished = self.handle_exit(0, 0);
            return finished.and(transition.finish());
        }
        let animator = match transition.animator(self.same.clone()) {
            Ok(animator) => animator,
            Err(failure) => {
                let aborted = self.abort_hide(request);
                let finished = transition.finish();
                if let Err(cleanup) = aborted.and(finished) {
                    native_log_output::warning_record(native_log_output::MAIN, TAG,
                        &format!("Unable to release failed Keyguard animator: {cleanup}"));
                }
                return Err(failure);
            }
        };
        guard.borrow_mut().shell_exit = Some(RunningShellExit { transition: transition.clone(),
            animator: animator.clone() });
        let started = transition.start(&animator, &self.source);
        if started.is_err() {
            if let Err(cleanup) = self.abort_hide(request) {
                native_log_output::warning_record(native_log_output::MAIN, TAG,
                    &format!("Unable to retire failed Keyguard animator: {cleanup}"));
            }
        }
        started
    }

    pub(crate) fn shell_exit_animation_ended(&self, token: &SpIBinder) -> Result<()> {
        let guard = self.state.lock();
        let current = self.take_shell_exit(Some(token));
        if current.is_none() { return Ok(()); }
        let completed = self.handle_exit(0, 0);
        let finished = Self::finish_shell_exit(current, false);
        drop(guard);
        completed.and(finished)
    }

    fn handle_cancel_shell_exit(&self, token: &SpIBinder, relock: bool) -> Result<()> {
        let guard = self.state.lock();
        let current = self.take_shell_exit(Some(token));
        if current.is_none() { return Ok(()); }
        let request = guard.borrow().hiding;
        let result = if relock {
            guard.borrow_mut().pending_lock = true;
            let aborted = request.map_or(Ok(()), |request| self.abort_hide(request));
            aborted.and(self.maybe_handle_pending_lock())
        } else {
            self.handle_exit(0, 0)
        };
        result.and(Self::finish_shell_exit(current, true))
    }

    fn hide_still_allowed(&self, request: HideRequest) -> bool {
        let guard = self.state.lock();
        let state = guard.borrow();
        if request.session != self.dependencies.keyguard_users.selected() { return false; }
        if request.for_dismissal {
            self.dependencies.keyguard_users.for_authentication() == Some(request.session)
                && !state.pending_lock && !state.going_to_sleep
        } else {
            !state.externally_enabled
        }
    }

    pub fn start_keyguard_exit_animation(&self, start_time: i64, duration: i64) -> Result<()> {
        self.send(Message::StartExitAnimation { start_time, duration })
    }

    fn handle_exit(&self, start_time: i64, duration: i64) -> Result<()> {
        let guard = self.state.lock();
        let request = guard.borrow().hiding;
        let Some(request) = request else {
            let showing = guard.borrow().showing;
            return self.set_showing_locked(showing, true);
        };
        if !self.hide_still_allowed(request) {
            return self.abort_hide(request).and(self.maybe_handle_pending_lock());
        }
        {
            let mut fields = guard.borrow_mut();
            fields.hiding = None;
            fields.wake_and_unlocking = false;
        }
        self.set_showing_locked(false, false)?;
        self.dependencies.view.hide(start_time, duration)?;
        self.dependencies.view.set_keyguard_going_away_state(false)?;
        self.adjust_status_bar(false)?;
        self.send_user_present()
    }

    pub(crate) fn user_activity(&self) -> Result<()> {
        self.dependencies.power.user_activity()
    }

    pub(crate) fn keyguard_done(&self, session: UserSession) -> Result<bool> {
        let guard = self.state.lock();
        if self.dependencies.keyguard_users.for_authentication() != Some(session) { return Ok(false); }
        if guard.borrow().going_to_sleep || !guard.borrow().showing { return Ok(false); }
        let user = session.user;
        if self.dependencies.lock_pattern.is_secure(user)? {
            let context = self.context.clone();
            self.run_in_background(move || {
                crate::keyguard_security_model::device_policy(&context)?.report_keyguard_event(user, false)
                    .map_err(ContextError::into_callback_failure)
            })?;
        }
        // Completion, not a successful credential guess, reaches the owner.
        self.send(Message::Hide { session, for_dismissal: true })?;
        Ok(true)
    }

    fn handle_set_occluded(&self, occluded: bool, animate: bool) -> Result<()> {
        let guard = self.state.lock();
        let hiding = guard.borrow().hiding.is_some();
        if hiding && occluded {
            self.start_keyguard_exit_animation(0, 0)?;
        }
        let animate = {
            let mut state = guard.borrow_mut();
            state.power_gesture_intercepted &= occluded;
            if state.occluded == occluded { return Ok(()); }
            state.occluded = occluded;
            animate && state.device_interactive
        };
        self.dependencies.view.set_occluded(occluded, animate)?;
        self.adjust_status_bar(false)
    }

    fn adjust_status_bar(&self, force: bool) -> Result<()> {
        let guard = self.state.lock();
        let (showing, occluded, power_gesture) = {
            let state = guard.borrow();
            (state.showing, state.occluded, state.power_gesture_intercepted)
        };
        let status_bar = &self.dependencies.status_bar;
        if force {
            status_bar.set_flags(0)?;
        }
        let mut flags = 0;
        if showing && !occluded {
            let show_home = native_device_config_read::get_boolean("systemui", "nav_bar_handle_show_over_lockscreen", true)
                .map_err(|error| error.into_callback_failure())?;
            if !show_home || !status_bar.gestural() {
                flags |= 0x0020_0000; // StatusBarManager.DISABLE_HOME
            }
            flags |= 0x0100_0000; // StatusBarManager.DISABLE_RECENT
        }
        if power_gesture && occluded && self.secure()? {
            flags |= 0x0100_0000;
        }
        status_bar.set_flags(flags)
    }

    /// Publishes KeyguardViewMediator's real showing state to WM, Trust and ATMS.
    fn set_showing_locked(&self, showing: bool, force: bool) -> Result<()> {
        let guard = self.state.lock();
        let (aod, notify_showing, notify_atms) = {
            let mut state = guard.borrow_mut();
            let aod = state.dozing && !state.wake_and_unlocking;
            let notify_showing = state.showing != showing || force;
            let notify_atms = notify_showing || state.aod_showing != aod;
            state.showing = showing;
            state.aod_showing = aod;
            (aod, notify_showing, notify_atms)
        };
        if notify_showing {
            self.notify_callbacks("onShowingStateChanged", |callback| callback
                .on_showing_state_changed(showing, self.dependencies.keyguard_users.selected().user))?;
            self.update_input_restricted()?;
            let trust = self.dependencies.monitor.trust().clone();
            self.run_in_background(move || trust.report_keyguard_showing_changed())?;
        }
        if notify_atms {
            self.run_in_background(move || {
                match native_activity_task_manager_sdk::set_lock_screen_shown(showing, aod) {
                    Ok(()) => Ok(()),
                    Err(failure) if failure.remote_exception => Ok(()),
                    Err(failure) => Err(failure.failure),
                }
            })?;
        }
        Ok(())
    }

    fn run_in_background(&self, work: impl Fn() -> Result<()> + Send + Sync + 'static) -> Result<()> {
        let source = self.source.rooted_shared().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let task = Task::from_shared_runnable(&source, work);
        self.dependencies.background.execute(&task).map_err(|error| {
            let message = error.to_string();
            match error.into_callback_failure() {
                Some(error) => error,
                None => CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::BrokenPipe, message)),
            }
        })
    }

    fn update_input_restricted(&self) -> Result<()> {
        let guard = self.state.lock();
        let restricted = {
            let mut state = guard.borrow_mut();
            let current = state.showing || state.need_to_reshow;
            if current == state.input_restricted { return Ok(()); }
            state.input_restricted = current;
            current
        };
        self.notify_callbacks("onDeviceProvisioned", |callback| callback.on_input_restricted_state_changed(restricted))
    }

    fn notify_callbacks(&self, method: &str,
        call: impl Fn(&dyn IKeyguardStateCallback) -> std::result::Result<(), KeyguardCallFailure>) -> Result<()> {
        let guard = self.state.lock();
        let count = guard.borrow().callbacks.len();
        for index in (0..count).rev() {
            let record = guard.borrow().callbacks.get(index).cloned()
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            let callback = record.callback.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if let Err(error) = call(&**callback) {
                if !error.remote_exception { return Err(error.failure); }
                warn_remote(method, &error.failure)?;
                if native_binder_failure_sdk::original_cause_is_dead_object(&error.failure) == Some(true) {
                    let retired = {
                        let mut state = guard.borrow_mut();
                        state.callbacks.iter().position(|slot| slot.identity == record.identity)
                            .map(|index| state.callbacks.remove(index))
                    };
                    drop(retired);
                }
            }
        }
        Ok(())
    }

    pub fn is_showing_and_not_occluded(&self) -> bool {
        let guard = self.state.lock();
        let state = guard.borrow();
        state.showing && !state.occluded
    }

    pub fn is_showing(&self) -> bool {
        self.state.lock().borrow().showing
    }

    pub fn is_input_restricted(&self) -> bool {
        let guard = self.state.lock();
        let state = guard.borrow();
        state.showing || state.need_to_reshow
    }

    pub(crate) fn on_sim_state_changed(&self, slot: i32, previous: i32, current: i32) -> Result<()> {
        let secure = self.dependencies.sim.is_pin_secure();
        self.notify_callbacks("onSimSecureStateChanged",
            |callback| callback.on_sim_secure_state_changed(secure))?;
        let guard = self.state.lock();
        let showing = guard.borrow().showing;
        let show_or_reset = || {
            if showing { self.send(Message::Reset { hide_bouncer: false }) }
            else { self.do_keyguard_locked(None) }
        };
        match current {
            SIM_PIN_REQUIRED | SIM_PUK_REQUIRED => {
                guard.borrow_mut().sim_slots_that_required_pin.insert(slot);
                show_or_reset()
            }
            SIM_PERM_DISABLED => show_or_reset(),
            SIM_UNKNOWN | SIM_NOT_READY | SIM_ABSENT => {
                if current == SIM_ABSENT {
                    guard.borrow_mut().sim_slots_that_required_pin.remove(&slot);
                }
                if self.should_wait_for_provisioning()? {
                    show_or_reset()
                } else if current == SIM_ABSENT && matches!(previous, SIM_PIN_REQUIRED | SIM_PUK_REQUIRED) {
                    self.send(Message::Reset { hide_bouncer: false })
                } else {
                    Ok(())
                }
            }
            SIM_READY if showing && guard.borrow_mut().sim_slots_that_required_pin.remove(&slot) =>
                self.send(Message::Reset { hide_bouncer: false }),
            _ => Ok(()),
        }
    }

    pub(crate) fn on_device_provisioned(&self) -> Result<()> {
        self.send_user_present()
    }

    pub(crate) fn on_user_switching(&self, session: UserSession) -> Result<()> {
        let guard = self.state.lock();
        if self.dependencies.keyguard_users.selected() != session || !guard.borrow().system_ready {
            return Ok(());
        }
        let previous_exit = guard.borrow().hiding.filter(|request| request.session != session);
        if let Some(request) = previous_exit { self.abort_hide(request)?; }
        self.dependencies.view.on_user_switching()?;
        self.adjust_status_bar(false)
    }

    pub(crate) fn on_user_switch_complete(&self, session: UserSession) -> Result<()> {
        let system_ready = self.state.lock().borrow().system_ready;
        if !system_ready || self.dependencies.keyguard_users.for_authentication() != Some(session) {
            return Ok(());
        }
        let user = session.user;
        if self.dependencies.lock_pattern.is_lock_screen_disabled(user)? {
            return self.send(Message::Dismiss(session));
        }
        if user != 0 && !self.dependencies.lock_pattern.is_secure(user)? {
            let record = user_service()?.findUser(user).map_err(user_query_failure)?;
            if record.is_some_and(|info| matches!(info.userType.as_str(),
                "android.os.usertype.full.GUEST" | "android.os.usertype.full.DEMO")) {
                return self.send(Message::Dismiss(session));
            }
        }
        Ok(())
    }

    pub fn on_trust_changed(&self, user: i32) -> Result<()> {
        let _guard = self.state.lock();
        if user != self.dependencies.keyguard_users.selected().user { return Ok(()); }
        let trusted = self.dependencies.monitor.user_has_trust(user);
        self.notify_callbacks("notifyTrustedChangedLocked", |callback| callback.on_trusted_changed(trusted))
    }

    pub fn set_dozing(&self, dozing: bool) -> Result<()> {
        let guard = self.state.lock();
        let showing = {
            let mut state = guard.borrow_mut();
            state.dozing = dozing;
            state.showing
        };
        self.set_showing_locked(showing, false)
    }

    pub fn on_shutdown(&self) {
        self.state.lock().borrow_mut().shutting_down = true;
    }

    fn maybe_send_user_present(&self) -> Result<()> {
        let guard = self.state.lock();
        if !guard.borrow().system_ready { return Ok(()); }
        let user = self.dependencies.keyguard_users.selected().user;
        if self.dependencies.lock_pattern.is_lock_screen_disabled(user)? {
            return self.send_user_present();
        }
        if self.should_wait_for_provisioning()? {
            report_user_present(user)?;
        }
        Ok(())
    }

    fn send_user_present(&self) -> Result<()> {
        let guard = self.state.lock();
        if !guard.borrow().boot_completed {
            guard.borrow_mut().boot_send_user_present = true;
            return Ok(());
        }
        let user = self.dependencies.keyguard_users.selected().user;
        let context = self.context.clone();
        let users = user_service()?;
        self.run_in_background(move || {
            const FLAGS: u32 = 0x2000_0000 // FLAG_RECEIVER_REPLACE_PENDING
                | 0x0400_0000 // FLAG_RECEIVER_REGISTERED_ONLY_BEFORE_BOOT
                | 0x0020_0000; // FLAG_RECEIVER_VISIBLE_TO_INSTANT_APPS
            const DELIVERY_GROUP_POLICY_MOST_RECENT: i32 = 1;
            let application = context.rooted()?;
            let context = Context::from(&application);
            let intent = Intent {
                action: Some("android.intent.action.USER_PRESENT".to_owned()), flags: FLAGS,
                ..Intent::default()
            };
            let profiles = users.getProfileIds(user, false).map_err(user_query_failure)?;
            for profile in profiles {
                context.send_broadcast_as_user(&intent, profile, None,
                    DELIVERY_GROUP_POLICY_MOST_RECENT, true).map_err(ContextError::into_callback_failure)?;
            }
            report_user_present(user)
        })
    }

    fn schedule_delayed_lock(&self, timeout: i64) -> Result<()> {
        let guard = self.state.lock();
        let (sequence, profiles) = {
            let state = guard.borrow();
            (state.delayed_showing_sequence, state.delayed_profile_sequence)
        };
        let when = native_system_clock_client::elapsed_realtime().wrapping_add(timeout);
        self.dependencies.alarms.schedule_keyguard(sequence, when)?;
        for profile in self.separately_secured_profiles()? {
            let profile = profile?;
            let timeout = self.dependencies.alarms.lock_timeout(profile)?;
            if timeout == 0 {
                self.lock_child_profiles()?;
            } else {
                let when = native_system_clock_client::elapsed_realtime().wrapping_add(timeout);
                self.dependencies.alarms.schedule_profile(profile, profiles, when)?;
            }
        }
        Ok(())
    }

    fn separately_secured_profiles(&self) -> Result<impl Iterator<Item = Result<i32>> + '_> {
        // Snapshot the same UserTracker list. LockSettings is queried in order,
        // without carrying its user tracker lock into the service call.
        const FLAG_DISABLED: i32 = 0x40;
        let profiles = self.dependencies.users.user_profiles()?;
        Ok((0..profiles.len()).filter_map(move |index| {
            let profile = &profiles[index];
            if profile.flags & FLAG_DISABLED != 0 {
                return None;
            }
            match self.dependencies.lock_pattern.is_separate_profile_challenge_enabled(profile.id) {
                Ok(true) => Some(Ok(profile.id)),
                Ok(false) => None,
                Err(error) => Some(Err(error)),
            }
        }))
    }

    fn lock_child_profiles(&self) -> Result<()> {
        for profile in self.separately_secured_profiles()? {
            self.dependencies.monitor.trust().lock_profile(profile?)?;
        }
        Ok(())
    }

    pub fn delayed_lock(&self, sequence: i32) -> Result<()> {
        let guard = self.state.lock();
        let current = guard.borrow().delayed_showing_sequence;
        if sequence == current {
            self.do_keyguard_locked(None)?;
        }
        Ok(())
    }

    pub fn delayed_lock_profile(&self, user: i32, sequence: i32) -> Result<()> {
        let guard = self.state.lock();
        let current = guard.borrow().delayed_profile_sequence;
        if sequence == current && user != 0 {
            self.dependencies.monitor.trust().lock_profile(user)?;
        }
        Ok(())
    }

    pub fn maybe_handle_pending_lock(&self) -> Result<()> {
        let guard = self.state.lock();
        let pending = guard.borrow().pending_lock;
        if pending && !self.dependencies.view.should_delay_keyguard_show()
            && !self.dependencies.view.is_keyguard_going_away() {
            self.do_keyguard_locked(None)?;
            guard.borrow_mut().pending_lock = false;
        }
        Ok(())
    }

    fn wait_until_visible(&self, token: ObjectToken) {
        let mut wait = lock(&self.visibility_wait);
        while wait.token == Some(token) {
            wait = self.visibility_changed.wait(wait).unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn finish_visibility_wait(&self, expected: Option<ObjectToken>) -> Result<()> {
        let _guard = self.state.lock();
        let token = {
            let mut wait = lock(&self.visibility_wait);
            if expected.is_some() && expected != wait.token {
                return Ok(());
            }
            let token = wait.token.take();
            self.visibility_changed.notify_all();
            token
        };
        if let Some(token) = token {
            self.main.handler().remove_callbacks_and_messages(Some(token)).map_err(handler_failure)?;
        }
        Ok(())
    }

    /// The view mediator callback reaches this only after the real draw.
    pub fn keyguard_done_drawing(&self) -> Result<()> {
        self.finish_visibility_wait(None)
    }
}

fn lock_settings() -> Result<LockSettingsClient> {
    LockSettingsClient::get_service().map_err(LookupError::into_callback_failure)?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)
}

fn user_service() -> Result<Strong<dyn NativeUserService>> {
    native_framework_service_manager_client::get_service("user")
        .map_err(CallbackFailure::new)?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?
        .into_interface::<dyn NativeUserService>()
        .map_err(|error| native_binder_death::failure::status_to_callback_failure(error.into()))
}

fn user_query_failure(error: binder::Status) -> CallbackFailure {
    let error = if native_binder_death::is_remote_aidl_exception_status(&error) {
        native_binder_death::remote_exception::rethrow_from_system_server(error)
    } else {
        error
    };
    native_binder_death::failure::status_to_callback_failure(error)
}

pub(crate) fn strong_auth_flags(user: i32) -> Result<i32> {
    lock_settings()?.get_strong_auth_for_user(user)
        .map_err(native_binder_death::failure::status_to_callback_failure)
}

fn is_user_in_lockdown(user: i32) -> Result<bool> {
    const REQUIRED_AFTER_USER_LOCKDOWN: i32 = 0x20;
    Ok(strong_auth_flags(user)? & REQUIRED_AFTER_USER_LOCKDOWN != 0)
}

fn report_user_present(user: i32) -> Result<()> {
    match lock_settings()?.user_present(user) {
        Ok(()) => Ok(()),
        Err(error) if native_binder_death::is_remote_aidl_exception_status(&error) => {
            native_log_output::error(native_log_output::MAIN, "LockPatternUtils",
                &format!("Error while reporting user present: {error}"));
            Ok(())
        }
        Err(error) => Err(native_binder_death::failure::status_to_callback_failure(error)),
    }
}

impl Dumpable for KeyguardViewMediator {}
impl CoreStartable for KeyguardViewMediator {
    fn class_identity(&self) -> StartableClass {
        StartableClass { name: STARTABLE_NAME, simple_name: TAG }
    }

    fn start(&self) -> Result<()> {
        let guard = self.state.lock();
        self.dependencies.power.setup_show_wake_lock()?;
        let result = (|| {
            self.dependencies.alarms.setup(self.same.clone())?;
            let user = self.dependencies.status_bar.user.user_id()?;
            self.dependencies.keyguard_users.set_current_user(user);
            let initial_showing = self.keyguard_service_enabled()?
                && !self.should_wait_for_provisioning()?
                && !self.dependencies.lock_pattern.is_lock_screen_disabled(self.dependencies.keyguard_users.selected().user)?;
            self.set_showing_locked(initial_showing, true)?;
            self.dependencies.shell_exit.register_exit(Arc::new(ExitRunner(self.same.clone())))?;
            let interactive = self.dependencies.power.is_interactive()?;
            guard.borrow_mut().device_interactive = interactive;
            Ok(())
        })();
        if result.is_err() {
            if let Err(cleanup) = self.dependencies.alarms.teardown() {
                native_log_output::warning(native_log_output::MAIN, TAG,
                    &format!("Failed to release Keyguard receiver registration: {cleanup}"));
            }
        }
        result
    }
}

pub(crate) const STARTABLE_NAME: &str = "com.android.systemui.keyguard.KeyguardViewMediator";

impl KeyguardServiceMediator for KeyguardViewMediator {
    fn add_state_monitor_callback(&self, callback: Option<Strong<dyn IKeyguardStateCallback>>) -> Result<()> {
        let guard = self.state.lock();
        guard.borrow_mut().callbacks.push(StateCallback {
            identity: ObjectToken::new(), callback: callback.clone(),
        });
        let callback = callback.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let reply = (|| {
            callback.on_sim_secure_state_changed(self.dependencies.sim.is_pin_secure())?;
            let showing = guard.borrow().showing;
            callback.on_showing_state_changed(showing, self.dependencies.keyguard_users.selected().user)?;
            let restricted = guard.borrow().input_restricted;
            callback.on_input_restricted_state_changed(restricted)?;
            callback.on_trusted_changed(self.dependencies.monitor.user_has_trust(
                self.dependencies.keyguard_users.selected().user))
        })();
        match reply {
            Ok(()) => Ok(()),
            Err(error) if error.remote_exception => warn_remote("IKeyguardStateCallback", &error.failure),
            Err(error) => Err(error.failure),
        }
    }

    fn set_occluded(&self, occluded: bool, animate: bool) -> Result<()> {
        let source = self.source.rooted().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // The slot token replaces the original SET_OCCLUDED what-selector on H.
        let token = self.occluded_message;
        self.main.handler().remove_callbacks_and_messages(Some(token)).map_err(handler_failure)?;
        self.main.send_message_with_source(Arc::new(Message::SetOccluded { occluded, animate }),
            MessageOptions { what: MSG_SET_OCCLUDED, object_token: Some(token), ..Default::default() },
            &source).map_err(handler_failure)
    }

    fn dismiss_without_callback(&self) -> Result<()> {
        match self.dependencies.keyguard_users.for_authentication() {
            Some(session) => self.send(Message::Dismiss(session)),
            None => Ok(()),
        }
    }

    fn verify_unlock(&self, callback: Option<Strong<dyn IKeyguardExitCallback>>) -> Result<()> {
        let guard = self.state.lock();
        let success = if self.should_wait_for_provisioning()? {
            false
        } else if guard.borrow().externally_enabled {
            native_log_output::warning_nullable(native_log_output::MAIN,
                Some(&TAG.encode_utf16().collect::<Vec<_>>()),
                Some(&"verifyUnlock called when not externally disabled".encode_utf16().collect::<Vec<_>>()))?;
            false
        } else if self.secure()? {
            false
        } else {
            {
                let mut state = guard.borrow_mut();
                state.externally_enabled = true;
                state.need_to_reshow = false;
            }
            self.update_input_restricted()?;
            true
        };
        let callback = callback.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        match callback.on_keyguard_exit_result(success) {
            Ok(()) => Ok(()),
            Err(error) if error.remote_exception => {
                warn_remote(&format!("onKeyguardExitResult({success})"), &error.failure)
            }
            Err(error) => Err(error.failure),
        }
    }

    fn start_keyguard_exit_animation(&self, start: i64, duration: i64) -> Result<()> {
        KeyguardViewMediator::start_keyguard_exit_animation(self, start, duration)
    }

    fn on_dreaming_started(&self) -> Result<()> {
        let guard = self.state.lock();
        let always_lock = self.dependencies.flags.is_enabled(
            crate::flags::debug_reads::LOCKSCREEN_WITHOUT_SECURE_LOCK_WHEN_DREAMING)?;
        let user = self.dependencies.keyguard_users.selected().user;
        if guard.borrow().device_interactive && (always_lock || self.dependencies.lock_pattern.is_secure(user)?) {
            let timeout = self.dependencies.alarms.lock_timeout(user)?;
            if timeout == 0 { self.do_keyguard_locked(None)?; }
            else { self.schedule_delayed_lock(timeout)?; }
        }
        Ok(())
    }

    fn on_dreaming_stopped(&self) -> Result<()> {
        let guard = self.state.lock();
        let mut state = guard.borrow_mut();
        if state.device_interactive {
            state.delayed_showing_sequence = state.delayed_showing_sequence.wrapping_add(1);
        }
        Ok(())
    }

    fn set_keyguard_enabled(&self, enabled: bool) -> Result<()> {
        let token = {
            let guard = self.state.lock();
            let (showing, need_to_reshow) = {
                let mut state = guard.borrow_mut();
                state.externally_enabled = enabled;
                (state.showing, state.need_to_reshow)
            };
            if !enabled && showing {
                guard.borrow_mut().need_to_reshow = true;
                self.update_input_restricted()?;
                return self.send(Message::Hide {
                    session: self.dependencies.keyguard_users.selected(), for_dismissal: false,
                });
            }
            if !enabled || !need_to_reshow { return Ok(()); }
            guard.borrow_mut().need_to_reshow = false;
            self.update_input_restricted()?;
            self.show_locked(false)?;
            let token = ObjectToken::new();
            let source = self.source.rooted().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            lock(&self.visibility_wait).token = Some(token);
            if let Err(failure) = self.main.send_message_delayed_with_source(
                Arc::new(Message::KeyguardDoneDrawing { token }), DONE_DRAWING_TIMEOUT_MS,
                MessageOptions { object_token: Some(token), ..Default::default() }, &source) {
                self.finish_visibility_wait(Some(token))?;
                return Err(handler_failure(failure));
            }
            token
        };
        self.wait_until_visible(token);
        Ok(())
    }

    fn on_system_ready(&self) -> Result<()> {
        self.send(Message::SystemReady)
    }

    fn do_keyguard_timeout(&self, options: Option<Bundle>) -> Result<()> {
        // Matches Handler.removeMessages(KEYGUARD_TIMEOUT). The newly accepted
        // Message owns the incoming Bundle and the source until MAIN retires it.
        self.main.handler().remove_messages(MSG_KEYGUARD_TIMEOUT);
        let source = self.source.rooted().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        match self.main.send_message_at_front_with_source(Arc::new(Message::KeyguardTimeout { options }),
            MessageOptions { what: MSG_KEYGUARD_TIMEOUT, ..Default::default() }, &source) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(handler_failure(error)),
        }
    }

    fn set_switching_user(&self, switching: bool) -> Result<()> {
        let (ready, retired) = {
            let guard = self.state.lock();
            let ready = self.dependencies.keyguard_users.on_window_manager_switching(switching);
            let selected = self.dependencies.keyguard_users.selected();
            let retired = guard.borrow().hiding.filter(|request| request.session != selected);
            (ready, retired)
        };
        if let Some(request) = retired { self.send(Message::GoingAwayFailed(request))?; }
        if let Some(session) = ready { self.send(Message::UserSwitchReady(session))?; }
        Ok(())
    }

    fn set_current_user(&self, user: i32) -> Result<()> {
        let guard = self.state.lock();
        self.dependencies.keyguard_users.set_current_user(user);
        let selected = self.dependencies.keyguard_users.selected();
        let request = guard.borrow().hiding.filter(|request| request.session != selected);
        if let Some(request) = request {
            self.send(Message::GoingAwayFailed(request))?;
        }
        self.on_trust_changed(user)
    }

    fn on_boot_completed(&self) -> Result<()> {
        let guard = self.state.lock();
        guard.borrow_mut().boot_completed = true;
        self.adjust_status_bar(true)?;
        let send_user_present = guard.borrow().boot_send_user_present;
        if send_user_present { self.send_user_present()?; }
        Ok(())
    }

    fn on_started_going_to_sleep(&self, reason: i32) -> Result<()> {
        {
            let guard = self.state.lock();
            {
                let mut state = guard.borrow_mut();
                state.device_interactive = false;
                state.power_gesture_intercepted = false;
                state.going_to_sleep = true;
            }
            let user = self.dependencies.keyguard_users.selected().user;
            let lock_immediately = self.dependencies.lock_pattern.power_button_instantly_locks(user)?
                || !self.dependencies.lock_pattern.is_secure(user)?;
            let timeout = self.dependencies.alarms.lock_timeout(user)?;
            guard.borrow_mut().lock_later = false;
            let showing = guard.borrow().showing;
            if showing && !self.dependencies.view.is_keyguard_going_away() {
                guard.borrow_mut().pending_reset = true;
            } else if (reason == OFF_BECAUSE_OF_TIMEOUT && timeout > 0)
                || (reason == OFF_BECAUSE_OF_USER && !lock_immediately) {
                self.schedule_delayed_lock(timeout)?;
                guard.borrow_mut().lock_later = true;
            } else if !self.dependencies.lock_pattern.is_lock_screen_disabled(user)? {
                guard.borrow_mut().pending_lock = true;
            }
        }
        self.send(Message::StartedGoingToSleep)
    }

    fn on_finished_going_to_sleep(&self, _reason: i32, camera_gesture: bool) -> Result<()> {
        {
            let guard = self.state.lock();
            let animate = self.dependencies.view.should_animate_screen_off();
            {
                let mut state = guard.borrow_mut();
                state.device_interactive = false;
                state.going_to_sleep = false;
                state.wake_and_unlocking = false;
                state.animating_screen_off = animate;
            }
            self.send(Message::FinishedGoingToSleep)?;
            if camera_gesture {
                self.dependencies.power.wake_for_camera()?;
                let mut state = guard.borrow_mut();
                state.pending_lock = false;
                state.pending_reset = false;
                state.power_gesture_intercepted = true;
            }
            let reset = guard.borrow().pending_reset;
            if reset {
                self.send(Message::Reset { hide_bouncer: true })?;
                guard.borrow_mut().pending_reset = false;
            }
            self.maybe_handle_pending_lock()?;
            let lock_later = guard.borrow().lock_later;
            if !lock_later && !camera_gesture {
                self.lock_child_profiles()?;
            }
        }
        Ok(())
    }

    fn on_started_waking_up(&self, _reason: i32, camera_gesture: bool) -> Result<()> {
        {
            let guard = self.state.lock();
            guard.borrow_mut().device_interactive = true;
            let should_lock = {
                let state = guard.borrow();
                state.pending_lock && !camera_gesture && !state.wake_and_unlocking
            };
            if should_lock { self.do_keyguard_locked(None)?; }
            {
                let mut state = guard.borrow_mut();
                state.animating_screen_off = false;
                state.delayed_showing_sequence = state.delayed_showing_sequence.wrapping_add(1);
                state.delayed_profile_sequence = state.delayed_profile_sequence.wrapping_add(1);
                if camera_gesture { state.power_gesture_intercepted = true; }
            }
            self.send(Message::StartedWakingUp)?;
        }
        self.maybe_send_user_present()
    }
}

fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

fn warn_remote(method: &str, failure: &CallbackFailure) -> Result<()> {
    let tag: Vec<u16> = TAG.encode_utf16().collect();
    let message: Vec<u16> = format!("Failed to call {method}").encode_utf16().collect();
    let thrown = native_throwable_sdk::failure_throwable(failure).ok_or_else(|| failure.clone())?;
    native_log_output::write_failure_throwable(native_log_output::MAIN, 5, &tag, &message, &thrown).map(|_| ())
}

fn handler_failure(error: HandlerError) -> CallbackFailure {
    match error {
        HandlerError::CallbackFailed(failure) => failure,
        other => CallbackFailure::new(other),
    }
}

/// Original KeyguardViewMediator disable token plus its NavigationModeController
/// listener. The token is supplied unchanged to StatusBarManagerService.
pub struct KeyguardStatusBar {
    service: SpIBinder,
    token: SpIBinder,
    package: Vec<u16>,
    user: Arc<dyn UserTracker>,
    navigation: Arc<NavigationModeController>,
    mode_listener: Mutex<Option<Arc<dyn ModeChangedListener>>>,
    gestural_mode: AtomicBool,
}

struct NavigationListener(Weak<KeyguardStatusBar>);

impl ModeChangedListener for NavigationListener {
    fn on_navigation_mode_changed(&self, mode: i32) -> Result<()> {
        if let Some(owner) = self.0.upgrade() {
            owner.gestural_mode.store(mode == 2, Ordering::Release);
        }
        Ok(())
    }
}

impl KeyguardStatusBar {
    pub fn new(service: SpIBinder, package: &str, user: Arc<dyn UserTracker>,
        navigation: Arc<NavigationModeController>) -> Result<Arc<Self>> {
        let owner = Arc::new(Self {
            service,
            token: native_binder_constructor_sdk::new_plain_token()?,
            package: package.encode_utf16().collect(),
            user,
            navigation,
            mode_listener: Mutex::new(None),
            gestural_mode: AtomicBool::new(false),
        });
        let listener: Arc<dyn ModeChangedListener> = Arc::new(NavigationListener(Arc::downgrade(&owner)));
        let mode = owner.navigation.add_listener(listener.clone())?;
        *lock(&owner.mode_listener) = Some(listener);
        owner.gestural_mode.store(mode == 2, Ordering::Release);
        Ok(owner)
    }

    fn gestural(&self) -> bool {
        self.gestural_mode.load(Ordering::Acquire)
    }

    fn set_flags(&self, flags: i32) -> Result<()> {
        let user = self.user.user_id()?;
        match native_status_bar_icon_sdk::registration::disable_for_user(
            &self.service, flags, Some(&self.token), Some(&self.package), user,
        ) {
            Ok(()) => Ok(()),
            Err(error) if error.remote_exception => {
                let message = format!("Failed to set keyguard status bar flags: {flags}");
                native_log_output::debug(native_log_output::MAIN, TAG, &message);
                Ok(())
            }
            Err(error) => Err(error.failure),
        }
    }
}

impl Drop for KeyguardStatusBar {
    fn drop(&mut self) {
        let listener = lock(&self.mode_listener).take();
        if let Some(listener) = listener {
            self.navigation.remove_listener(&listener);
        }
    }
}
