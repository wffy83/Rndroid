// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! NavigationBar's per-display startup, live CommandQueue callbacks and teardown.
use crate::{
    command_queue::{CommandCallback, CommandQueue},
    concurrency::executor_impl::{ExecutionToken, ExecutorImpl, Runnable},
    edge_back_gesture_handler::EdgeBackGestureHandler,
    keyguard_state_controller::{self, KeyguardStateController},
    nav_bar_helper::DisplayEvent,
    navigation_bar_transitions::{self, NavigationBarTransitions},
    navigation_bar::{EdgeInsets, NavigationBarWindow},
    navigation_bar_view::{self, ButtonState, HINT_BACK_ALT, HINT_IME_SHOWN, HINT_IME_SWITCHER},
    navigation_button_effects::{NavigationButtonCallbacks, NavigationButtonEffects},
    navigation_dead_zone::DeadZoneController,
    navigation_mode_controller::{ModeChangedListener, NavigationModeController},
    overview_proxy_service::{Listener as OverviewListener, OverviewProxyService},
    settings::user_tracker_impl::UserTrackerImpl,
};
use binder::SpIBinder;
use native_application_client::InwardApplicationContext;
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use native_metrics_logger_sdk::MetricsLogger;
use native_status_bar_icon_sdk::registration::RegisterStatusBarResult;
use native_throwable_sdk::null_pointer_failure;
use native_ui_event_logger_sdk::UiEventLogger;
use native_view_client::{MainLocalBinding, MainLocalValue, MainValueFactory};
use std::{cell::{Cell, RefCell}, rc::{Rc, Weak}, sync::Arc};

/// Original per-display binding to NavBarHelper, EdgeBackGestureHandler and
/// StatusBarKeyguardViewManager. All queries read their owners' live state.
pub(crate) trait NavigationBarPolicy {
    fn edge_insets(&self) -> Result<EdgeInsets, CallbackFailure>;
    fn keyguard_nav_bar_visible(&self) -> Result<bool, CallbackFailure>;
    fn is_ime_shown(&self, visibility: i32) -> Result<bool, CallbackFailure>;
    fn ime_can_render_nav_buttons(&self) -> Result<bool, CallbackFailure>;
    fn shade_fully_expanded_and_not_collapsing(&self) -> Result<bool, CallbackFailure>;
    fn device_interactive(&self) -> Result<bool, CallbackFailure>;
}

pub(crate) struct DisplayBindings {
    pub display: i32,
    pub default_display: i32,
    /// The actual display-specific Context returned by createDisplayContext.
    /// The default display shares the original SystemUI Application Context.
    pub context: Option<Context>,
    pub policy: Rc<dyn NavigationBarPolicy>,
    pub buttons: Option<Rc<dyn NavigationButtonCallbacks>>,
    pub main: Arc<ExecutorImpl>,
}

struct Fields {
    display: i32,
    default_display: i32,
    window: Rc<NavigationBarWindow>,
    modes: Arc<NavigationModeController>,
    overview: Option<Arc<OverviewProxyService>>,
    policy: Rc<dyn NavigationBarPolicy>,
    edge_back: Arc<EdgeBackGestureHandler>,
    buttons: Rc<Cell<ButtonState>>,
    background: Arc<ExecutorImpl>,
    main: Arc<ExecutorImpl>,
    transitions: Rc<NavigationBarTransitions>,
    auto_dim: RefCell<Option<std::sync::Weak<ExecutionToken>>>,
    appearance: Cell<i32>,
    behavior: Cell<i32>,
    window_state: Cell<i32>,
    sys_ui_state: Arc<crate::sys_ui_state::SysUiState>,
    status_bar_state: Arc<crate::status_bar_state_controller::StatusBarStateController>,
    transient_shown: Cell<bool>,
    show_swipe_up: Cell<bool>,
}

// The touch handler's Window backedge stays weak. The NavigationBar's inward
// Fields retain the one original window; neither Frame nor DeadZone owns it.
struct DeadZoneEffects {
    window: Weak<NavigationBarWindow>,
    state: Rc<Cell<ButtonState>>,
    policy: Rc<dyn NavigationBarPolicy>,
    overview: Option<Arc<OverviewProxyService>>,
    callbacks: Arc<Callbacks>,
}

impl DeadZoneEffects {
    fn slippery(&self) -> Result<bool, CallbackFailure> {
        is_slippery(self.overview.as_deref(), self.state.get(), &*self.policy)
    }
}

impl DeadZoneController for DeadZoneEffects {
    fn touch_auto_dim(&self, _display: i32) -> Result<(), CallbackFailure> {
        self.callbacks.touch_auto_dim()
    }

    fn set_slippery(&self, enabled: bool) -> Result<(), CallbackFailure> {
        let window = self.window.upgrade().ok_or_else(null_pointer_failure)?;
        window.set_slippery(enabled)
    }

    fn update_slippery(&self) -> Result<(), CallbackFailure> {
        self.set_slippery(self.slippery()?)
    }
}

impl Fields {
    fn edge_insets(&self) -> Result<EdgeInsets, CallbackFailure> {
        Ok(self.edge_back.insets(self.policy.edge_insets()?))
    }

    unsafe fn update_edge_back(&self) -> Result<(), CallbackFailure> {
        let user = self.modes.current_user_context()?;
        let gestural = self.modes.interaction_mode()? == crate::navigation_bar_inflater_view::GESTURAL_MODE;
        self.window.with_display_context(|display| unsafe { self.edge_back.update(gestural, display, &user) })
    }

    fn dead_zone_effects(&self, callbacks: Arc<Callbacks>) -> DeadZoneEffects {
        DeadZoneEffects {
            window: Rc::downgrade(&self.window),
            state: self.buttons.clone(),
            policy: self.policy.clone(),
            overview: self.overview.clone(), callbacks,
        }
    }

    unsafe fn transition_mode(&self) -> Result<(), CallbackFailure> {
        use crate::phone_status_bar_transitions::Mode;
        const APPEARANCE_LIGHT_NAVIGATION_BARS: i32 = 1 << 4;
        let appearance = self.appearance.get();
        let mode = navigation_bar_transitions::transition_mode(self.transient_shown.get(), appearance);
        let animate = self.policy.device_interactive()? && self.window_state.get() != WINDOW_STATE_HIDDEN;
        self.transitions.transition_to(mode, animate)?;
        let light_background = matches!(mode, Mode::Transparent | Mode::LightsOutTransparent)
            && appearance & APPEARANCE_LIGHT_NAVIGATION_BARS != 0;
        navigation_bar_view::set_dark_intensity(&self.window.view()?,
            if light_background { 1.0 } else { 0.0 })
    }

    fn publish_navigation_state(&self) -> Result<(), CallbackFailure> {
        // Original QuickStepContract bits, on the same SysUiState also used by Overview.
        const NAV_BAR_HIDDEN: i32 = 1 << 1;
        const ALLOW_GESTURE_IGNORING_BAR_VISIBILITY: i32 = 1 << 17;
        const IME_SHOWING: i32 = 1 << 18;
        const IME_SWITCHER_SHOWING: i32 = 1 << 20;
        let hints = self.buttons.get().hints;
        self.sys_ui_state.set_flag(NAV_BAR_HIDDEN, self.window_state.get() != WINDOW_STATE_SHOWING)
            .set_flag(IME_SHOWING, hints & HINT_BACK_ALT != 0)
            .set_flag(IME_SWITCHER_SHOWING, hints & HINT_IME_SWITCHER != 0)
            .set_flag(ALLOW_GESTURE_IGNORING_BAR_VISIBILITY,
                self.behavior.get() != BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE)
            .commit_update(self.display)
    }

    fn publish_disable_state(&self) -> Result<(), CallbackFailure> {
        const OVERVIEW_DISABLED: i32 = 1 << 7;
        const HOME_DISABLED: i32 = 1 << 8;
        const SEARCH_DISABLED: i32 = 1 << 10;
        let disabled = self.buttons.get().disabled;
        self.sys_ui_state.set_flag(OVERVIEW_DISABLED, disabled & 0x0100_0000 != 0)
            .set_flag(HOME_DISABLED, disabled & 0x0020_0000 != 0)
            .set_flag(SEARCH_DISABLED, disabled & 0x0200_0000 != 0)
            .commit_update(self.display)
    }

    fn set_auto_dim(&self, requested: bool) -> Result<(), CallbackFailure> {
        let mode = navigation_bar_view::nav_mode(&self.window.view()?)?;
        self.transitions.set_auto_dim(requested, self.display, self.default_display, mode)
    }

    fn cancel_auto_dim(&self) -> Result<(), CallbackFailure> {
        let previous = self.auto_dim.borrow_mut().take().and_then(|token| token.upgrade());
        previous.map_or(Ok(()), |token| token.run())
    }

    fn apply_current(&self) -> Result<(), CallbackFailure> {
        let mut state = self.buttons.get();
        state.overview_enabled = self.overview.as_ref().is_some_and(|overview| overview.enabled());
        state.ime_draws_nav_bar = self.modes.ime_draws_ime_nav_bar()?;
        state.ime_can_render_buttons = self.policy.ime_can_render_nav_buttons()?;
        state.handling_gestures = self.edge_insets()?.handling_gestures;
        navigation_bar_view::apply_button_state(&self.window.view()?, state)?;
        self.window.set_slippery(is_slippery(self.overview.as_deref(), self.buttons.get(), &*self.policy)?)
    }

    fn refresh_layout(&self) -> Result<(), CallbackFailure> {
        let show_swipe_up = self.overview.as_ref().is_some_and(|overview| overview.should_show_swipe_up_ui());
        if self.show_swipe_up.replace(show_swipe_up) != show_swipe_up {
            self.background.execute(Runnable::new(move || {
                let service = native_window_manager_service_sdk::get_window_manager_service()?
                    .ok_or_else(null_pointer_failure)?;
                match service.set_nav_bar_virtual_key_haptic_feedback_enabled(!show_swipe_up) {
                    Err(failure) if native_binder_failure_sdk::is_remote_callback_failure(&failure) => {
                        native_log_output::warning_record(native_log_output::MAIN, "NavigationBarView",
                            "Failed to update navigation bar virtual key haptics.");
                        Ok(())
                    }
                    result => result,
                }
            }))?;
        }
        navigation_bar_view::update_layout(&self.window.view()?)?;
        self.apply_current()
    }

    unsafe fn set_ime_window_status(&self, visibility: i32, disposition: i32, switcher: bool)
        -> Result<(), CallbackFailure> {
        let shown = self.policy.is_ime_shown(visibility)?;
        let mut state = self.buttons.get();
        let next = navigation_hints(state.hints, disposition, shown, switcher && shown);
        if next == state.hints {
            return Ok(());
        }
        state.hints = next;
        self.buttons.set(state);
        self.apply_current()?;
        unsafe { self.transition_mode() }?;
        self.publish_navigation_state()
    }
}

const WINDOW_NAVIGATION_BAR: i32 = 2;
const WINDOW_STATE_SHOWING: i32 = 0;
const WINDOW_STATE_HIDDEN: i32 = 2;
const BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE: i32 = 2;

fn is_slippery(overview: Option<&OverviewProxyService>, state: ButtonState, policy: &dyn NavigationBarPolicy)
    -> Result<bool, CallbackFailure> {
    const DISABLE_RECENTS: i32 = 0x0100_0000;
    let quickstep = overview.is_some_and(OverviewProxyService::should_show_swipe_up_ui)
        && state.disabled & DISABLE_RECENTS == 0;
    Ok(!quickstep || policy.shade_fully_expanded_and_not_collapsing()?)
}

fn navigation_hints(hints: i32, disposition: i32, shown: bool, switcher: bool) -> i32 {
    let mut next = hints;
    match disposition {
        0..=2 => assign_hint(&mut next, HINT_BACK_ALT, shown),
        3 => next &= !HINT_BACK_ALT,
        _ => (),
    }
    assign_hint(&mut next, HINT_IME_SHOWN, shown);
    assign_hint(&mut next, HINT_IME_SWITCHER, switcher);
    next
}

fn assign_hint(hints: &mut i32, flag: i32, value: bool) {
    if value {
        *hints |= flag;
    } else {
        *hints &= !flag;
    }
}

struct Callbacks {
    // Existing Framework MAIN carrier. Binder/handler callbacks promote the
    // same active local owner for one call, then release it before returning.
    owner: MainLocalBinding<Fields>,
    display: i32,
    active: std::sync::atomic::AtomicBool,
}

impl Callbacks {
    fn call(&self, body: impl FnOnce(&Fields) -> Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
        if !self.active.load(std::sync::atomic::Ordering::Acquire) { return Ok(()); }
        self.owner.with(body)
    }

    fn set_transient(&self, display: i32, types: i32, shown: bool) -> Result<(), CallbackFailure> {
        const NAVIGATION_BARS: i32 = 2;
        if display != self.display || types & NAVIGATION_BARS == 0 {
            return Ok(());
        }
        self.call(|fields| {
            if fields.transient_shown.replace(shown) != shown {
                fields.edge_back.set_transient(shown);
                unsafe { fields.transition_mode()?; }
            }
            Ok(())
        })
    }

    fn touch_auto_dim(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        self.call(|fields| {
            fields.set_auto_dim(false)?;
            fields.cancel_auto_dim()?;
            if fields.status_bar_state.state() == crate::status_bar_state_controller::SHADE {
                let callbacks = self.clone();
                let runnable = Runnable::new(move || {
                    if !callbacks.active.load(std::sync::atomic::Ordering::Acquire) {
                        return Ok(());
                    }
                    callbacks.call(|fields| {
                        fields.auto_dim.borrow_mut().take();
                        fields.set_auto_dim(true)
                    })
                });
                let token = fields.main.execute_delayed(runnable, 2250)?;
                fields.auto_dim.replace(Some(Arc::downgrade(&token)));
            }
            Ok(())
        })
    }

    fn refresh_keyguard_visibility(&self) -> Result<(), CallbackFailure> {
        self.call(|fields| fields.window.set_keyguard_visibility(fields.policy.keyguard_nav_bar_visible()?))
    }
}

impl CommandCallback for Callbacks {
    fn disable(&self, display: i32, disabled1: i32, _disabled2: i32, _animate: bool)
        -> Result<(), CallbackFailure> {
        if display != self.display { return Ok(()); }
        self.call(|fields| {
            let mut state = fields.buttons.get();
            if state.disabled == disabled1 {
                return Ok(());
            }
            state.disabled = disabled1;
            fields.buttons.set(state);
            fields.apply_current()?;
            fields.publish_disable_state()
        })
    }

    fn on_system_bar_attributes_changed(&self,
        value: &native_status_bar_icon_sdk::attributes::SystemBarAttributes<'_>) -> Result<(), CallbackFailure> {
        if self.display != value.display {
            return Ok(());
        }
        self.call(|fields| {
            if fields.appearance.replace(value.appearance) != value.appearance {
                unsafe { fields.transition_mode()?; }
            }
            if fields.behavior.replace(value.behavior) != value.behavior {
                fields.publish_navigation_state()?;
            }
            Ok(())
        })
    }

    fn set_window_state(&self, display: i32, window: i32, state: i32) -> Result<(), CallbackFailure> {
        if display != self.display || window != WINDOW_NAVIGATION_BAR {
            return Ok(());
        }
        self.call(|fields| {
            if fields.window_state.replace(state) != state {
                fields.publish_navigation_state()?;
            }
            Ok(())
        })
    }

    fn show_transient(&self, display: i32, types: i32, _gesture: bool) -> Result<(), CallbackFailure> {
        self.set_transient(display, types, true)
    }

    fn abort_transient(&self, display: i32, types: i32) -> Result<(), CallbackFailure> {
        self.set_transient(display, types, false)
    }

    fn set_ime_window_status(&self, display: i32, _token: Option<&SpIBinder>, visibility: i32,
        disposition: i32, switcher: bool) -> Result<(), CallbackFailure> {
        if display != self.display { return Ok(()); }
        self.call(|fields| unsafe { fields.set_ime_window_status(visibility, disposition, switcher) })
    }
}

impl ModeChangedListener for Callbacks {
    fn on_navigation_mode_changed(&self, _new_mode: i32) -> Result<(), CallbackFailure> {
        self.call(|fields| unsafe {
            fields.update_edge_back()?;
            let user = fields.modes.current_user_context()?;
            fields.window.reposition(&user, fields.edge_insets()?, None)?;
            fields.refresh_layout()
        })?;
        self.refresh_keyguard_visibility()
    }
}

impl keyguard_state_controller::Callback for Callbacks {
    fn on_showing_changed(&self) -> Result<(), CallbackFailure> { self.refresh_keyguard_visibility() }
    fn on_bouncer_showing_changed(&self) -> Result<(), CallbackFailure> { self.refresh_keyguard_visibility() }
}

impl crate::status_bar_state_controller::StateListener for Callbacks {
    fn on_dozing_changed(&self, _dozing: bool) -> Result<(), CallbackFailure> { self.refresh_keyguard_visibility() }
}

impl OverviewListener for Callbacks {
    fn on_connection_changed(&self, _connected: bool) -> Result<(), CallbackFailure> {
        self.call(Fields::refresh_layout)
    }
}

/// The NavigationBarController's strong field for one original NavigationBar.
/// The queue/listener registrations retain only the owner's inward weak binding.
pub(crate) struct NavigationBar {
    fields: MainLocalValue<Fields>,
    callbacks: Arc<Callbacks>,
    command: Arc<CommandQueue>,
    modes: Arc<NavigationModeController>,
    overview: Option<Arc<OverviewProxyService>>,
    keyguard: Arc<KeyguardStateController>,
    status_bar_state: Arc<crate::status_bar_state_controller::StatusBarStateController>,
    tracker: Arc<UserTrackerImpl>,
}

impl NavigationBar {
    /// Creates the same window that CentralSurfaces requests after its status
    /// bar registration. The caller has selected a display with system decor.
    pub(crate) unsafe fn start(
        application: InwardApplicationContext,
        display: DisplayBindings,
        registration: Option<&RegisterStatusBarResult>,
        saved: Option<ButtonState>,
        values: MainValueFactory,
        command: Arc<CommandQueue>,
        modes: Arc<NavigationModeController>,
        overview: Option<Arc<OverviewProxyService>>,
        keyguard: Arc<KeyguardStateController>,
        tracker: Arc<UserTrackerImpl>,
        background: Arc<ExecutorImpl>,
        sys_ui_state: Arc<crate::sys_ui_state::SysUiState>,
        status_bar_state: Arc<crate::status_bar_state_controller::StatusBarStateController>,
        metrics: MetricsLogger,
        events: UiEventLogger,
    ) -> Result<Self, CallbackFailure> {
        let root = application.rooted()?;
        let default = Context::from_borrowed(root.as_abi());
        let context = display.context.as_ref().unwrap_or(&default);
        let user = tracker.create_current_user_context(context)?;
        let defer_auxiliary_buttons = display.buttons.is_none();
        let overview_selected = overview.is_some();
        let effect = unsafe { NavigationButtonEffects::new(context, display.display, metrics, events,
            command.clone(), overview_selected, display.buttons) }?;
        let edge_back = EdgeBackGestureHandler::new(application.clone(), display.main.clone(),
            display.display, display.context.clone(), sys_ui_state.clone())?;
        let handler = display.main.handler().clone();
        let window = Rc::new(NavigationBarWindow::inflate(application, display.context, modes.clone(),
            overview.clone(), effect, handler.clone())?);
        let transitions = NavigationBarTransitions::new(&window.view()?, handler)?;
        let initial = registration.map(RegisterStatusBarResult::fields).transpose()?;
        let mut buttons = saved.unwrap_or_default();
        if let Some(initial) = &initial { buttons.disabled = initial.disabled1; }
        buttons.secondary_display = display.display != display.default_display;
        buttons.defer_auxiliary_buttons = defer_auxiliary_buttons;
        buttons.overview_selected = overview_selected;
        let fields = Rc::new(Fields {
            display: display.display,
            default_display: display.default_display,
            window, modes: modes.clone(), overview: overview.clone(), policy: display.policy,
            edge_back,
            buttons: Rc::new(Cell::new(buttons)),
            background, main: display.main, transitions,
            auto_dim: RefCell::new(None),
            appearance: Cell::new(initial.as_ref().map_or(0, |value| value.appearance)),
            behavior: Cell::new(initial.as_ref().map_or(0, |value| value.behavior)),
            transient_shown: Cell::new(initial.as_ref().is_some_and(|value| value.transient & 2 != 0)),
            window_state: Cell::new(WINDOW_STATE_SHOWING), sys_ui_state, status_bar_state: status_bar_state.clone(),
            show_swipe_up: Cell::new(false),
        });
        let fields = values.create_typed(fields)?;
        let callbacks = Arc::new(Callbacks { owner: fields.weak_binding(),
            display: display.display, active: std::sync::atomic::AtomicBool::new(true) });
        let bar = Self { fields, callbacks, command, modes, overview, keyguard, status_bar_state, tracker };
        let registered = (|| {
            unsafe { bar.fields.with(|fields| {
                fields.update_edge_back()?;
                fields.edge_back.set_transient(fields.transient_shown.get());
                fields.apply_current()?;
                let touch = Rc::new(fields.dead_zone_effects(bar.callbacks.clone()));
                fields.window.attach(&user, fields.edge_insets()?,
                    fields.policy.keyguard_nav_bar_visible()?, fields.display, touch)?;
                fields.apply_current()?;
                fields.transition_mode()?;
                fields.publish_disable_state()?;
                fields.publish_navigation_state()
            }) }?;
            bar.command.add_callback(bar.callbacks.clone())?;
            bar.modes.add_listener(bar.callbacks.clone())?;
            if let Some(overview) = &bar.overview { overview.add_callback(bar.callbacks.clone())?; }
            bar.keyguard.add_callback(bar.callbacks.clone())?;
            bar.status_bar_state.add_callback(bar.callbacks.clone(), i32::MAX);
            unsafe { bar.fields.with(|fields| {
                if let Some(initial) = initial {
                    let callback = bar.callbacks.clone();
                    let (visibility, disposition, switcher) =
                        (initial.ime_vis, initial.ime_back, initial.show_switcher);
                    navigation_bar_view::on_first_attach(
                        &fields.window.view()?, Box::new(move || callback.call(|fields|
                            fields.set_ime_window_status(visibility, disposition, switcher))))?;
                }
                fields.window.report_active_touch_regions(true)
            }) }
        })();
        if let Err(failure) = registered {
            if let Err(cleanup) = bar.destroy() {
                native_log_output::warning_record(native_log_output::MAIN, "NavigationBar",
                    &format!("Failed to remove the partially attached navigation bar: {cleanup}"));
            }
            return Err(failure);
        }
        Ok(bar)
    }

    /// Original display rotation/Insets parameters change on the same window.
    pub(crate) fn reposition(&self) -> Result<(), CallbackFailure> {
        unsafe { self.fields.with(|fields| {
            fields.update_edge_back()?;
            fields.window.with_display_context(|context| {
                let user = self.tracker.create_current_user_context(context)?;
                fields.window.reposition(&user, fields.edge_insets()?, None)?;
                fields.refresh_layout()
            })
        }) }
    }

    pub(crate) fn on_display_event(&self, event: DisplayEvent) -> Result<(), CallbackFailure> {
        unsafe { self.fields.with(|fields| match event {
            DisplayEvent::WallpaperVisibility { visible, .. } =>
                fields.transitions.set_wallpaper_visibility(visible),
            DisplayEvent::Rotation(rotation) if fields.display == fields.default_display => {
                let needs_reorient = {
                    let view = fields.window.view()?;
                    view.view().is_attached_to_window()? && navigation_bar_view::needs_reorient(&view, rotation)
                };
                if needs_reorient {
                    fields.update_edge_back()?;
                    fields.refresh_layout()?;
                    fields.window.with_display_context(|context| {
                        let user = self.tracker.create_current_user_context(context)?;
                        fields.window.reposition(&user, fields.edge_insets()?, Some(rotation))
                    })?;
                }
                Ok(())
            }
            DisplayEvent::Rotation(_) => Ok(()),
        }) }
    }

    pub(crate) fn button_state(&self) -> Result<ButtonState, CallbackFailure> {
        self.fields.with(|fields| Ok(fields.buttons.get()))
    }

    pub(crate) fn refresh_navigation_mode(&self) -> Result<(), CallbackFailure> {
        self.fields.with(Fields::refresh_layout)
    }

    pub(crate) fn destroy(&self) -> Result<(), CallbackFailure> {
        self.callbacks.active.store(false, std::sync::atomic::Ordering::Release);
        let command: Arc<dyn CommandCallback> = self.callbacks.clone();
        let mode: Arc<dyn ModeChangedListener> = self.callbacks.clone();
        let overview: Arc<dyn OverviewListener> = self.callbacks.clone();
        self.command.remove_callback(&command);
        self.modes.remove_listener(&mode);
        if let Some(service) = &self.overview { service.remove_callback(&overview); }
        let keyguard: Arc<dyn keyguard_state_controller::Callback> = self.callbacks.clone();
        let status: Arc<dyn crate::status_bar_state_controller::StateListener> = self.callbacks.clone();
        let detached = self.keyguard.remove_callback(&keyguard);
        self.status_bar_state.remove_callback(&status);
        detached.and(unsafe { self.fields.with(|fields| {
            let canceled = fields.cancel_auto_dim();
            let edge = fields.edge_back.stop();
            let transitions = fields.transitions.destroy();
            let removed = fields.window.remove();
            canceled.and(edge).and(transitions).and(removed)
        }) })
    }
}
