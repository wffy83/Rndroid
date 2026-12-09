// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! StatusBarKeyguardViewManager controls the existing MAIN-owned Shade window.

use crate::{
    keyguard_primary_bouncer::PrimaryBouncer,
    keyguard_security_model::{KeyguardSecurityModel, SecurityMode},
    keyguard_state_controller::KeyguardStateController,
    keyguard_update_monitor::{KeyguardUsers, UserSession},
    keyguard_view_mediator::KeyguardViewController,
    notification_panel_view::{self, Panel},
    notification_shade_window_controller::NotificationShadeWindowController,
    resources::{KEYGUARD_BOUNCER_CONTAINER, KEYGUARD_HEADER, KEYGUARD_STATUS_VIEW, NOTIFICATION_PANEL},
    shade_expansion_state_manager::{ExpansionChange, ExpansionListener, ShadeExpansionStateManager},
    status_bar_state_controller::{StatusBarStateController, KEYGUARD, SHADE, SHADE_LOCKED},
};
use native_handler_runtime::{CallbackFailure, ObjectToken};
use native_throwable_sdk::{illegal_state_message, null_pointer_failure};
use native_view_client::{MainLocalValue, MainValueFactory, ViewMember};
use std::{cell::{Cell, RefCell}, rc::{Rc, Weak}, sync::{Arc, Weak as ArcWeak}};

const VISIBLE: i32 = 0;
const INVISIBLE: i32 = 4;
const GONE: i32 = 8;
const HIDE_TIMING_CORRECTION_MS: i64 = -48;
const GOING_AWAY_TO_SHADE: i32 = 1;
const GOING_AWAY_WITH_WALLPAPER: i32 = 1 << 2;
const BOUNCER_EXPANSION_HIDDEN: f32 = 1.0;

type Result<T = ()> = std::result::Result<T, CallbackFailure>;

/// Original CentralSurfaces, ActivityStarter and unlock animation callbacks
/// used by StatusBarKeyguardViewManager. They stay on their original MAIN.
pub(crate) trait ViewEffects {
    fn reset_shade(&self, animate: bool) -> Result;
    fn send_keyguard_reset(&self) -> Result;
    fn dismiss_and_collapse(&self) -> Result;
    fn set_insets_animations_disabled(&self, disabled: bool) -> Result;
    fn animate_navigation_bar_content(&self, alpha: f32) -> Result;
    fn on_keyguard_view_state_changed(&self) -> Result;
    fn should_suppress_bouncer_for_shade_tracking(&self) -> bool;
    fn prepare_keyguard_exit(&self, animate: bool) -> Result;
    /// The active scrim/transition delivers its own completion on MAIN, including cancellation.
    fn start_keyguard_fade(&self, start_time: i64, delay: i64, duration: i64,
        finished: Arc<dyn Fn() -> Result + Send + Sync>) -> Result;
}

/// ScreenOffAnimationController queries can be reached from the Binder thread.
pub(crate) trait ScreenOffAnimation: Send + Sync {
    fn should_animate_screen_off(&self) -> bool;
    fn should_delay_keyguard_show(&self) -> bool;
}

pub(crate) enum ViewDependencies {
    Full { effects: Rc<dyn ViewEffects>, screen_off: Arc<dyn ScreenOffAnimation> },
    ShellKeyguard,
}

struct Window {
    controller: Weak<NotificationShadeWindowController>,
    panel: ViewMember<Panel>,
    status: ViewMember,
    header: ViewMember,
    bouncer: ViewMember,
}

impl Window {
    fn new(controller: &Rc<NotificationShadeWindowController>) -> Result<Self> {
        let root = controller.view()?.acquire_on_owner()?;
        let find = |id: u32| root.view().find_view_by_id(id as i32)?.ok_or_else(null_pointer_failure);
        Ok(Self {
            controller: Rc::downgrade(controller),
            panel: notification_panel_view::admit(find(NOTIFICATION_PANEL)?)?.member(),
            status: find(KEYGUARD_STATUS_VIEW)?.into_member(),
            header: find(KEYGUARD_HEADER)?.into_member(),
            bouncer: find(KEYGUARD_BOUNCER_CONTAINER)?.into_member(),
        })
    }

    fn controller(&self) -> Result<Rc<NotificationShadeWindowController>> {
        self.controller.upgrade().ok_or_else(null_pointer_failure)
    }

    fn set_keyguard_content_visible(&self, showing: bool) -> Result {
        self.status.with_rooted(|status| status.view().set_visibility(if showing { VISIBLE } else { GONE }))?;
        self.header.with_rooted(|header| header.view().set_visibility(if showing { VISIBLE } else { INVISIBLE }))
    }

    fn set_panel_visible(&self, showing: bool) -> Result {
        self.panel.acquire_on_owner()?.view().set_visibility(if showing { VISIBLE } else { INVISIBLE })
    }

    fn set_bouncer_visible(&self, showing: bool) -> Result {
        self.bouncer.with_rooted(|bouncer| bouncer.view().set_visibility(if showing { VISIBLE } else { INVISIBLE }))
    }
}

struct MainFields {
    window: RefCell<Option<Rc<Window>>>,
    fade: Cell<Option<ObjectToken>>,
    last_expansion: Cell<(f32, bool)>,
    bouncer: Rc<PrimaryBouncer>,
    effects: Option<Rc<dyn ViewEffects>>,
    dismiss_action: RefCell<Option<(UserSession, Arc<crate::concurrency::executor_impl::Runnable>)>>,
}

impl MainFields {
    fn window(&self) -> Result<Rc<Window>> {
        self.window.borrow().clone().ok_or_else(null_pointer_failure)
    }

    fn dismiss_and_collapse(&self) -> Result {
        if let Some(effects) = &self.effects {
            effects.dismiss_and_collapse()
        } else {
            self.bouncer.show(&self.window()?.bouncer, true)
        }
    }

    fn notify_view_state_changed(&self) -> Result {
        self.effects.as_ref().map_or(Ok(()), |effects| effects.on_keyguard_view_state_changed())
    }

    fn suppress_bouncer_for_panel_tracking(&self) -> bool {
        self.effects.as_ref().is_some_and(|effects| effects.should_suppress_bouncer_for_shade_tracking())
    }
}

/// Original window manager for the same KeyguardStateController and Shade view.
/// The fields shared with Binder callers contain no View/Rc access. All edits
/// use the local value issued by the actual SystemUI MAIN.
pub(crate) struct StatusBarKeyguardViewManager {
    same: ArcWeak<Self>,
    main: MainLocalValue<MainFields>,
    state: Arc<KeyguardStateController>,
    status_bar: Arc<StatusBarStateController>,
    expansion: Arc<ShadeExpansionStateManager>,
    expansion_listener: Arc<dyn ExpansionListener>,
    security: Arc<KeyguardSecurityModel>,
    users: Arc<KeyguardUsers>,
    screen_off: Option<Arc<dyn ScreenOffAnimation>>,
}

impl StatusBarKeyguardViewManager {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(values: MainValueFactory, state: Arc<KeyguardStateController>,
        status_bar: Arc<StatusBarStateController>, expansion: Arc<ShadeExpansionStateManager>,
        security: Arc<KeyguardSecurityModel>, users: Arc<KeyguardUsers>,
        bouncer: Rc<PrimaryBouncer>, dependencies: ViewDependencies) -> Result<Arc<Self>> {
        let (effects, screen_off) = match dependencies {
            ViewDependencies::Full { effects, screen_off } => (Some(effects), Some(screen_off)),
            ViewDependencies::ShellKeyguard => (None, None),
        };
        let fields = Rc::new(MainFields { window: RefCell::new(None), fade: Cell::new(None),
            last_expansion: Cell::new((-1.0, false)), bouncer, effects,
            dismiss_action: RefCell::new(None) });
        let main = values.create_typed(fields)?;
        Ok(Arc::new_cyclic(|same| Self { same: same.clone(), main, state, status_bar,
            expansion, expansion_listener: Arc::new(BouncerExpansion(same.clone())), security, users, screen_off }))
    }

    fn with_main<T>(&self, operation: impl FnOnce(&MainFields) -> Result<T>) -> Result<T> {
        self.main.with(operation)
    }

    pub(crate) fn notification_shade_window(&self) -> Result<Rc<NotificationShadeWindowController>> {
        self.with_main(|fields| fields.window()?.controller())
    }

    pub(crate) fn basic_navigation_bar_visible(&self, gestural: bool) -> bool {
        let state = self.state.state();
        let keyguard_visible = state.showing && !state.occluded;
        state.bouncer_showing || ((!keyguard_visible || gestural) && !self.status_bar.is_dozing())
    }

    pub(crate) fn ime_visible_on_shade(&self) -> Result<bool> {
        const IME: i32 = 1 << 3;
        self.with_main(|fields| {
            let Some(window) = fields.window.borrow().clone() else { return Ok(false); };
            let root = window.controller()?.view()?.acquire_on_owner()?;
            let Some(insets) = native_context_sdk::WindowInsets::from_root_view(root.view())? else { return Ok(false); };
            insets.is_visible(IME).map_err(native_context_sdk::Error::into_callback_failure)
        })
    }

    pub(crate) fn on_back_from_basic_shade(&self) -> Result<bool> {
        let keyguard = self.state.state();
        if !keyguard.showing || keyguard.going_away || keyguard.fading_away || !keyguard.bouncer_showing {
            return Ok(false);
        }
        let mode = self.security.mode(self.users.selected().user)?;
        if !matches!(mode, SecurityMode::SimPin | SecurityMode::SimPuk) {
            self.with_main(|fields| {
                drop(fields.dismiss_action.borrow_mut().take());
                Ok(())
            })?;
            self.reset(true)?;
        }
        Ok(true)
    }

    pub(crate) fn is_exiting(&self) -> bool {
        let keyguard = self.state.state();
        keyguard.going_away || keyguard.fading_away
    }

    /// Binds the existing children after CentralSurfaces attaches the real Shade root.
    pub(crate) fn bind_window(&self, controller: &Rc<NotificationShadeWindowController>) -> Result {
        self.with_main(|fields| {
            if fields.window.borrow().is_some() {
                return Err(illegal_state_message(Some(
                    &"Keyguard already has a Shade window".encode_utf16().collect::<Vec<_>>())));
            }
            let window = Rc::new(Window::new(controller)?);
            notification_panel_view::bind(&window.panel.acquire_on_owner()?, self.same.clone())?;
            fields.window.replace(Some(window));
            let expansion = self.expansion.add_expansion_listener(self.expansion_listener.clone());
            if let Err(failure) = self.on_panel_expansion_changed(expansion) {
                if let Err(cleanup) = self.unbind_window(controller) {
                    native_log_output::warning_record(native_log_output::MAIN, "StatusBarKeyguardViewManager",
                        &format!("Could not unbind Shade after expansion replay failed: {cleanup}"));
                }
                return Err(failure);
            }
            Ok(())
        })
    }

    pub(crate) fn unbind_window(&self, retired: &Rc<NotificationShadeWindowController>) -> Result {
        self.with_main(|fields| {
            let matches = fields.window.borrow().as_ref().is_some_and(|bound|
                bound.controller.ptr_eq(&Rc::downgrade(retired)));
            if !matches { return Ok(()); }
            self.expansion.remove_expansion_listener(&self.expansion_listener);
            drop(fields.dismiss_action.borrow_mut().take());
            fields.last_expansion.set((-1.0, false));
            fields.fade.set(None);
            let reset_input = fields.window()?.panel.acquire_on_owner()
                .and_then(|view| notification_panel_view::bind(&view, ArcWeak::new()));
            // hide may publish visibility synchronously while this window is still bound.
            let hide = fields.bouncer.hide();
            drop(fields.window.borrow_mut().take());
            let fading = self.state.done_fading();
            reset_input.and(hide).and(fading)
        })
    }

    /// Current user for a lockscreen drag. The bouncer can appear while the
    /// panel is tracking, but a second gesture then belongs to its own input.
    pub(crate) fn lockscreen_swipe_session(&self, starting: bool) -> Option<UserSession> {
        let state = self.state.state();
        (state.showing && !state.occluded && !state.going_away && !state.fading_away
            && (!starting || !state.bouncer_showing) && self.status_bar.state() == KEYGUARD
            && !self.status_bar.is_dozing()).then(|| self.users.for_authentication()).flatten()
    }

    pub(crate) fn update_lockscreen_swipe(&self, session: UserSession, fraction: f32, tracking: bool,
        drag_y: f32) -> Result {
        if self.lockscreen_swipe_session(false) != Some(session) { return Ok(()); }
        self.state.notify_dismiss_amount(1.0 - fraction, tracking)?;
        self.expansion.on_panel_expansion_changed(ExpansionChange {
            fraction, expanded: true, tracking, drag_down_px: drag_y,
        })
    }

    pub(crate) fn finish_lockscreen_swipe(&self, session: UserSession, collapse: bool) -> Result {
        if self.lockscreen_swipe_session(false) != Some(session) { return Ok(()); }
        self.with_main(|fields| {
            let collapse = collapse && !fields.suppress_bouncer_for_panel_tracking();
            self.state.notify_fling_start(collapse)?;
            let settled = (|| {
                if !collapse {
                    return self.update_lockscreen_swipe(session, BOUNCER_EXPANSION_HIDDEN, false, 0.0);
                }
                if self.state.state().security.can_dismiss {
                    // End tracking before the Mediator can re-enter to hide Keyguard.
                    self.update_lockscreen_swipe(session, 0.0, false, 0.0)?;
                    fields.dismiss_and_collapse()
                } else {
                    if !fields.bouncer.is_or_will_be_showing() {
                        fields.bouncer.show(&fields.window()?.bouncer, false)?;
                    }
                    self.update_lockscreen_swipe(session, 0.0, false, 0.0)
                }
            })();
            settled.and(self.state.notify_fling_end())
        })
    }

    fn on_panel_expansion_changed(&self, event: ExpansionChange) -> Result {
        self.with_main(|fields| {
            if fields.window.borrow().is_none() {
                return Ok(());
            }
            let expansion = (event.fraction, event.tracking);
            if fields.last_expansion.replace(expansion) == expansion {
                return Ok(());
            }
            let state = self.state.state();
            let begin = event.tracking && event.fraction != BOUNCER_EXPANSION_HIDDEN
                && state.showing && !state.occluded && !state.going_away && !state.security.can_dismiss
                && !fields.bouncer.is_or_will_be_showing()
                && self.status_bar.state() != SHADE_LOCKED
                && !fields.suppress_bouncer_for_panel_tracking();
            if begin { fields.bouncer.show(&fields.window()?.bouncer, false)?; }
            if fields.bouncer.is_or_will_be_showing() {
                let fraction = if self.state.state().showing { event.fraction } else { BOUNCER_EXPANSION_HIDDEN };
                fields.bouncer.set_panel_expansion(fraction)?;
            }
            Ok(())
        })
    }

    /// Bouncer visibility is published by its actual view lifecycle, after it
    /// attaches or hides the credential input, not by the request to show it.
    pub(crate) fn set_bouncer_showing(&self, showing: bool, needs_input: bool) -> Result {
        self.with_main(|fields| {
            let window = fields.window()?;
            window.set_bouncer_visible(showing)?;
            window.controller()?.update(|state| {
                state.bouncer_showing = showing;
                state.keyguard_needs_input = showing && needs_input;
            })?;
            self.state.notify_bouncer_showing(showing)?;
            fields.notify_view_state_changed()
        })
    }

    fn on_keyguard_faded_away(&self, key: ObjectToken) -> Result {
        self.with_main(|fields| {
            if fields.fade.get() != Some(key) { return Ok(()); }
            fields.fade.set(None);
            fields.window()?.controller()?.update(|state| state.keyguard_fading_away = false)?;
            self.state.done_fading()
        })
    }

    fn run_dismiss_action(&self, fields: &MainFields) -> Result {
        let action = fields.dismiss_action.borrow_mut().take();
        if let Some((session, action)) = action {
            if self.users.for_authentication() == Some(session) {
                action.run()?;
            }
        }
        Ok(())
    }

    fn set_keyguard_panel(&self, window: &Window, show: bool) -> Result {
        let old_state = self.status_bar.state();
        self.status_bar.set_keyguard_requested(show);
        if show {
            if old_state != SHADE_LOCKED { self.status_bar.set_state(KEYGUARD, false)?; }
        } else {
            self.status_bar.set_state(SHADE, false)?;
        }
        window.set_keyguard_content_visible(show)?;
        let shade = window.controller()?;
        if shade.has_basic_keyguard() {
            if show {
                shade.hide_unlocked_shade_content()?;
            }
            shade.set_basic_scrim(show)?;
        }
        if show && old_state == SHADE_LOCKED || !show && self.status_bar.going_to_full_shade() {
            return Ok(());
        }
        // Original instantExpandShade/instantCollapse publishes the same state
        // to the Shade window, NavigationBar and status-bar listeners.
        window.set_panel_visible(show)?;
        shade.set_panel_visible(show)?;
        self.expansion.on_panel_expansion_changed(ExpansionChange {
            fraction: if show { 1.0 } else { 0.0 }, expanded: show, tracking: false, drag_down_px: 0.0,
        })?;
        self.expansion.on_shade_expansion_fully_changed(show)
    }

    fn reset_views(&self, fields: &MainFields, hide_bouncer: bool) -> Result {
        let state = self.state.state();
        if !state.showing { return Ok(()); }
        let window = fields.window()?;
        window.panel.acquire_on_owner().and_then(|view| notification_panel_view::reset(&view))?;
        if let Some(effects) = &fields.effects {
            effects.reset_shade(!state.occluded)?;
        }
        let dozing = self.status_bar.is_dozing();
        let fullscreen = matches!(self.security.mode(self.users.selected().user)?, SecurityMode::SimPin | SecurityMode::SimPuk);
        if state.occluded && !dozing {
            self.set_keyguard_panel(&window, false)?;
            if hide_bouncer || fullscreen { fields.bouncer.hide()?; }
        } else if fullscreen && !dozing {
            self.set_keyguard_panel(&window, false)?;
            fields.bouncer.show(&window.bouncer, true)?;
        } else {
            self.set_keyguard_panel(&window, true)?;
            if hide_bouncer { fields.bouncer.hide()?; }
        }
        if let Some(effects) = &fields.effects {
            effects.send_keyguard_reset()?;
        }
        fields.notify_view_state_changed()
    }
}

impl crate::overview_proxy_recents::RecentsKeyguard for StatusBarKeyguardViewManager {
    fn is_showing(&self) -> Result<bool> { Ok(self.state.state().showing) }

    fn execute_runnable_dismissing_keyguard(&self, runnable: Arc<crate::concurrency::executor_impl::Runnable>,
        _dismiss_shade: bool, _after_keyguard_gone: bool, _deferred: bool) -> Result {
        if !self.state.state().showing { return runnable.run(); }
        let Some(session) = self.users.for_authentication() else { return Ok(()); };
        self.with_main(|fields| {
            drop(fields.dismiss_action.replace(Some((session, runnable))));
            if let Err(error) = fields.dismiss_and_collapse() {
                fields.dismiss_action.borrow_mut().take();
                return Err(error);
            }
            Ok(())
        })
    }
}

struct BouncerExpansion(ArcWeak<StatusBarKeyguardViewManager>);

impl ExpansionListener for BouncerExpansion {
    fn on_panel_expansion_changed(&self, event: ExpansionChange) -> Result {
        self.0.upgrade().map_or(Ok(()), |owner| owner.on_panel_expansion_changed(event))
    }
}

impl KeyguardViewController for StatusBarKeyguardViewManager {
    fn on_user_switching(&self) -> Result {
        self.with_main(|fields| {
            let retired = fields.bouncer.hide();
            let panel = fields.window()?.panel.acquire_on_owner().and_then(|view| notification_panel_view::reset(&view));
            retired.and(panel)?;
            self.state.on_security_changed()?;
            self.reset_views(fields, true)
        })
    }

    fn is_showing(&self) -> bool { self.state.state().showing }

    fn is_keyguard_going_away(&self) -> bool { self.state.state().going_away }

    fn show(&self, _force_show: bool) -> Result {
        self.with_main(|fields| {
            let window = fields.window()?;
            fields.fade.set(None);
            self.state.done_fading()?;
            window.controller()?.update(|state| {
                state.keyguard_showing = true;
                state.keyguard_fading_away = false;
                state.keyguard_going_away = false;
            })?;
            self.state.notify_showing(true, self.state.state().occluded)?;
            self.reset_views(fields, true)
        })
    }

    fn reset(&self, hide_bouncer: bool) -> Result {
        self.with_main(|fields| self.reset_views(fields, hide_bouncer))
    }

    fn dismiss_and_collapse(&self) -> Result {
        self.with_main(MainFields::dismiss_and_collapse)
    }

    fn set_occluded(&self, occluded: bool, _animate: bool) -> Result {
        self.with_main(|fields| {
            let previous = self.state.state();
            self.state.notify_showing(previous.showing, occluded)?;
            fields.notify_view_state_changed()?;
            fields.window()?.controller()?.update(|state| state.keyguard_occluded = occluded)?;
            if !self.status_bar.is_dozing() && !self.state.state().going_away {
                self.reset_views(fields, !previous.occluded && occluded)?;
            }
            Ok(())
        })
    }

    fn set_keyguard_going_away_state(&self, going_away: bool) -> Result {
        self.with_main(|fields| {
            fields.window()?.controller()?.update(|state| state.keyguard_going_away = going_away)?;
            self.state.notify_going_away(going_away)
        })
    }

    fn keyguard_going_away_flags(&self) -> Result<i32> {
        self.with_main(|fields| {
            let shade = self.status_bar.leave_open_on_keyguard_hide();
            let wallpaper = fields.window()?.controller()?.is_showing_wallpaper()?;
            Ok(if shade { GOING_AWAY_TO_SHADE } else { 0 }
                | if wallpaper { GOING_AWAY_WITH_WALLPAPER } else { 0 })
        })
    }

    fn prepare_keyguard_exit(&self, animate: bool) -> Result {
        self.with_main(|fields| fields.effects.as_ref()
            .map_or(Ok(()), |effects| effects.prepare_keyguard_exit(animate)))
    }

    fn hide(&self, start_time: i64, duration: i64) -> Result {
        self.with_main(|fields| {
            let window = fields.window()?;
            let controller = window.controller()?;
            self.state.notify_showing(false, self.state.state().occluded)?;
            let delay = start_time.wrapping_add(HIDE_TIMING_CORRECTION_MS)
                .wrapping_sub(native_system_clock_client::uptime_millis() as i64).max(0);
            self.state.notify_fading_away(delay, duration)?;
            fields.bouncer.hide()?;
            self.set_keyguard_panel(&window, false)?;
            let staying = self.status_bar.going_to_full_shade();
            controller.update(|state| {
                state.keyguard_showing = false;
                state.keyguard_going_away = false;
                state.keyguard_fading_away = !staying;
            })?;
            if staying {
                fields.fade.set(None);
                self.state.done_fading()?;
            } else {
                let key = ObjectToken::new();
                fields.fade.set(Some(key));
                let result = if let Some(effects) = &fields.effects {
                    let owner = self.same.clone();
                    effects.start_keyguard_fade(start_time, delay, duration, Arc::new(move || {
                        owner.upgrade().map_or(Ok(()), |owner| owner.on_keyguard_faded_away(key))
                    }))
                } else {
                    // The Shell runner has already played or cancelled the
                    // transition before asking this window to leave Keyguard.
                    self.on_keyguard_faded_away(key)
                };
                if let Err(failure) = result {
                    if let Err(cleanup) = self.on_keyguard_faded_away(key) {
                        native_log_output::warning_record(native_log_output::MAIN, "StatusBarKeyguardViewManager",
                            &format!("Could not clear the failed unlock fade: {cleanup}"));
                    }
                    return Err(failure);
                }
            }
            fields.notify_view_state_changed().and(self.run_dismiss_action(fields))
        })
    }

    fn on_started_going_to_sleep(&self) -> Result {
        self.with_main(|fields| {
            if let Some(effects) = &fields.effects {
                effects.set_insets_animations_disabled(true)?;
                effects.animate_navigation_bar_content(0.0)?;
            }
            Ok(())
        })
    }

    fn on_finished_going_to_sleep(&self) -> Result {
        self.with_main(|fields| {
            drop(fields.dismiss_action.borrow_mut().take());
            // InputDispatcher may cancel the touch only after the window has
            // lost focus. Retire that drag on the screen lifecycle as well.
            let reset = match fields.window.borrow().clone() {
                Some(window) => window.panel.acquire_on_owner().and_then(|view| notification_panel_view::reset(&view)),
                None => Ok(()),
            };
            let restore = match self.lockscreen_swipe_session(false) {
                Some(session) => self.update_lockscreen_swipe(session, BOUNCER_EXPANSION_HIDDEN, false, 0.0),
                None => Ok(()),
            };
            reset.and(restore).and(fields.bouncer.hide())
        })
    }

    fn on_started_waking_up(&self) -> Result {
        self.with_main(|fields| {
            if let Some(effects) = &fields.effects {
                effects.set_insets_animations_disabled(false)?;
                effects.animate_navigation_bar_content(1.0)?;
            }
            Ok(())
        })
    }

    fn should_animate_screen_off(&self) -> bool {
        self.screen_off.as_ref().is_some_and(|animation| animation.should_animate_screen_off())
    }

    fn should_delay_keyguard_show(&self) -> bool {
        self.screen_off.as_ref().is_some_and(|animation| animation.should_delay_keyguard_show())
    }
}
