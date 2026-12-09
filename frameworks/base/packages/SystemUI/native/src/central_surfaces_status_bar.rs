// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! CentralSurfacesImpl.start status-bar registration and its initial callbacks.
//! CommandQueue remains the same IStatusBar Binder and continues to serialize
//! live requests. The registration reply belongs to the original start call.
use crate::command_queue::{CommandCallback, CommandQueue};
use crate::{
    core_startable::{CoreStartable, StartableClass},
    dump_manager::Dumpable,
    light_bar_controller::LightBarController,
    letterbox_appearance_calculator::LetterboxAppearanceCalculator,
    status_bar_bounds_provider::{Bounds, StatusBarBoundsProvider},
    phone_status_bar_transitions::{Mode, PhoneStatusBarTransitions},
    notification_shade_window_controller::NotificationShadeWindowController,
    status_bar_initializer::OnStatusBarViewInitializedListener,
    status_bar_hide_icons_for_bouncer_manager::StatusBarHideIconsForBouncerManager,
    status_bar_state_controller::{StateListener, StatusBarStateController},
    navigation_bar_controller::NavigationBarController,
    reference_component_providers::ReferenceSysUIProviders,
    status_bar_keyguard_view_manager::StatusBarKeyguardViewManager,
    status_bar_initializer::StatusBarInitializer,
};
use binder::SpIBinder;
use native_handler_runtime::CallbackFailure;
use native_status_bar_icon_sdk::{
    attributes::SystemBarAttributes,
    registration::{self, RegisterStatusBarResult},
};
use native_status_bar_icon_sdk::arrays::{AppearanceRegions, Letterboxes};
use native_throwable_sdk::null_pointer_failure;
use native_view_client::{MainLocalValue, MainValueFactory, View};
use std::{cell::{Cell, RefCell}, rc::Rc, sync::{Arc, Mutex, PoisonError, Weak}};

const STATUS_BARS: i32 = 1;
const APPEARANCE_OPAQUE_STATUS_BARS: i32 = 1;
const APPEARANCE_LOW_PROFILE_BARS: i32 = 1 << 2;
const APPEARANCE_SEMI_TRANSPARENT_STATUS_BARS: i32 = 1 << 5;

pub(crate) const STARTABLE_NAME: &str = "com.android.systemui.statusbar.phone.CentralSurfaces";

// CentralSurfacesComponent supplies the actual display's view controllers on MAIN.
pub(crate) type PrepareWindows = dyn Fn(&Arc<ReferenceSysUIProviders>, &Arc<StatusBarKeyguardViewManager>)
    -> Result<SystemBarWindowSetup, CallbackFailure>;

struct MainFields {
    prepare_windows: Box<PrepareWindows>,
    windows: RefCell<Option<SystemBarWindows>>,
    starting: Cell<bool>,
}

/// Original CentralSurfaces startable. MAIN retains the windows across Binder
/// requests and configuration changes. The factory and windows hold inward edges.
pub(crate) struct CentralSurfaces {
    component: Weak<ReferenceSysUIProviders>,
    main: MainLocalValue<MainFields>,
    keyguard: Arc<StatusBarKeyguardViewManager>,
}

impl CentralSurfaces {
    pub(crate) fn new(component: &Arc<ReferenceSysUIProviders>, values: MainValueFactory,
        keyguard: Arc<StatusBarKeyguardViewManager>, prepare_windows: Box<PrepareWindows>)
        -> Result<Arc<Self>, CallbackFailure> {
        let fields = Rc::new(MainFields { prepare_windows, windows: RefCell::new(None), starting: Cell::new(false) });
        Ok(Arc::new(Self { component: Arc::downgrade(component), main: values.create_typed(fields)?, keyguard }))
    }

    unsafe fn start_windows(&self, fields: &MainFields) -> Result<(), CallbackFailure> {
        let component = self.component.upgrade().ok_or_else(null_pointer_failure)?;
        let command = component.command_queue()?;
        let registration = component.register_status_bar()?;
        let prepared = (fields.prepare_windows)(&component, &self.keyguard)?;
        let (windows, disabled) = unsafe { prepared.attach(&component, &command, registration.as_ref(), self.keyguard.clone()) }?;
        let display = windows.appearance.display;
        let current_queue = Arc::downgrade(&command);
        let flags = Arc::new(move |first, second| {
            current_queue.upgrade().ok_or_else(null_pointer_failure)?.disable(display, first, second, false)
        });
        if let Err(failure) = component.enqueue_initial_disable_refresh(disabled, flags) {
            windows.clean_up_failed_start(&command);
            return Err(failure);
        }
        fields.windows.replace(Some(windows));
        Ok(())
    }
}

impl Dumpable for CentralSurfaces {}

impl CoreStartable for CentralSurfaces {
    fn class_identity(&self) -> StartableClass {
        StartableClass { name: "com.android.systemui.statusbar.phone.CentralSurfacesImpl", simple_name: "CentralSurfacesImpl" }
    }

    fn start(&self) -> Result<(), CallbackFailure> {
        self.main.with(|fields| {
            if fields.windows.borrow().is_some() { return Ok(()); }
            if fields.starting.replace(true) {
                return Err(native_throwable_sdk::illegal_state_message(Some(
                    &"CentralSurfaces already starting".encode_utf16().collect::<Vec<_>>())));
            }
            let started = unsafe { self.start_windows(fields) };
            fields.starting.set(false);
            started
        })
    }
}

/// Original consumers of CentralSurfacesCommandQueueCallbacks and SystemBarAttributesListener.
pub trait StatusBarCallbacks: Send + Sync {
    fn update_bubbles_visibility(&self) -> Result<(), CallbackFailure>;
    fn touch_auto_hide(&self) -> Result<(), CallbackFailure>;
    fn should_animate_bar_mode(&self) -> bool;
    fn ongoing_call_in_fullscreen(&self) -> bool;
    fn on_status_bar_transient_changed(&self, shown: bool) -> Result<(), CallbackFailure>;
}

/// Basic windows have their real wakefulness and WindowState sources. The
/// notification and transient auto-hide consumers enter with the full graph.
pub enum StatusBarModeDependencies {
    Full(Arc<dyn StatusBarCallbacks>),
    Basic {
        wakefulness: Arc<crate::wakefulness_lifecycle::WakefulnessLifecycle>,
        window_state: Arc<crate::status_bar_window_state_controller::StatusBarWindowStateController>,
    },
}

impl StatusBarModeDependencies {
    fn full(&self) -> Option<&dyn StatusBarCallbacks> {
        match self { Self::Full(callbacks) => Some(callbacks.as_ref()), Self::Basic { .. } => None }
    }

    fn should_animate(&self) -> bool {
        match self {
            Self::Full(callbacks) => callbacks.should_animate_bar_mode(),
            Self::Basic { wakefulness, window_state } => matches!(wakefulness.wakefulness(),
                crate::wakefulness_lifecycle::AWAKE | crate::wakefulness_lifecycle::WAKING)
                && window_state.window_is_showing(),
        }
    }
}

#[derive(Clone)]
struct ReceivedAppearance {
    appearance: i32,
    regions: AppearanceRegions,
    letterboxes: Letterboxes,
    ime_color: bool,
    requested: i32,
}

impl ReceivedAppearance {
    fn new(attributes: &SystemBarAttributes<'_>) -> Result<Self, CallbackFailure> {
        let received_regions = attributes.regions.ok_or_else(null_pointer_failure)?;
        let received_letterboxes = attributes.letterboxes.ok_or_else(null_pointer_failure)?;
        // SystemBarAttributesParams copies array membership but retains the actual
        // AppearanceRegions and LetterboxDetails objects, including their bounds.
        let region_count = received_regions.len()? as i32;
        let letterbox_count = received_letterboxes.len()? as i32;
        let regions = AppearanceRegions::new(region_count)?;
        for index in 0..region_count {
            let region = received_regions.get(index)?;
            regions.set(index, region.as_ref())?;
        }
        let letterboxes = Letterboxes::new(letterbox_count)?;
        for index in 0..letterbox_count {
            let details = received_letterboxes.get(index)?;
            letterboxes.set(index, details.as_ref())?;
        }
        Ok(Self {
            appearance: attributes.appearance,
            regions,
            letterboxes,
            ime_color: attributes.ime_color,
            requested: attributes.requested,
        })
    }
}

struct Fields {
    bounds: Option<Arc<StatusBarBoundsProvider>>,
    received: Option<ReceivedAppearance>,
    appearance: i32,
    mode: Mode,
    transient_shown: bool,
    transitions: Option<MainLocalValue<PhoneStatusBarTransitions>>,
}

/// MAIN-owned views created by the same CentralSurfaces start call. Binder
/// recipients hold independent leases on their owner; no window lives there.
pub(crate) struct SystemBarWindows {
    status: StatusBarInitializer,
    navigation: NavigationBarController,
    shade: Rc<NotificationShadeWindowController>,
    appearance: Arc<CentralSurfacesStatusBar>,
    keyguard: Arc<StatusBarKeyguardViewManager>,
}

type Setup = Box<dyn FnOnce() -> Result<(), CallbackFailure>>;
type FinishShade = Box<dyn FnOnce(&crate::scrim_view::ShadeScrims,
    &native_view_client::ViewMember<crate::light_reveal_scrim::LightRevealScrim>)
    -> Result<(), CallbackFailure>>;

/// Controllers and initialization already resolved by CentralSurfacesComponent.
/// These callbacks edit the actual Shade, wallpaper and presenter owners on MAIN.
pub(crate) struct SystemBarWindowSetup {
    pub(crate) status: StatusBarInitializer,
    pub(crate) navigation: Option<NavigationBarController>,
    pub(crate) shade: NotificationShadeWindowController,
    pub(crate) appearance: Arc<CentralSurfacesStatusBar>,
    pub(crate) full_shade: Option<FullShadeStartup>,
}

pub(crate) struct FullShadeStartup {
    pub(crate) setup_shade_touchable_region: Setup,
    pub(crate) screen_off_animation: Rc<crate::light_reveal_scrim::OpaqueChanged>,
    pub(crate) finish_make_status_bar_view: FinishShade,
    pub(crate) bind_wallpaper: Setup,
    pub(crate) set_up_presenter: Setup,
}

impl SystemBarWindowSetup {
    /// Runs after CentralSurfaces resolves its status and window dependencies.
    /// The supplied setup callbacks use the original Shade and Keyguard owners.
    /// # Safety
    /// Call on the SystemUI MAIN that owns all the supplied views.
    unsafe fn attach(self,
        component: &Arc<ReferenceSysUIProviders>,
        commands: &CommandQueue,
        initial: Option<&RegisterStatusBarResult>,
        keyguard: Arc<StatusBarKeyguardViewManager>,
    ) -> Result<(SystemBarWindows, (i32, i32)), CallbackFailure> {
        let Self { status, navigation, shade, appearance, full_shade } = self;
        let navigation = match navigation {
            Some(controller) => Ok(controller),
            None => unsafe { component.create_basic_navigation_bar_controller(&keyguard) },
        };
        let navigation = match navigation {
            Ok(controller) => controller,
            Err(original) => {
                let cleanup = shade.destroy().and(appearance.destroy(commands)).and(status.destroy());
                if let Err(failure) = cleanup {
                    native_log_output::warning_record(native_log_output::MAIN, "CentralSurfaces",
                        &format!("Window setup cleanup after navigation creation failed: {failure}"));
                }
                return Err(original);
            }
        };
        let windows = SystemBarWindows { status, navigation, shade: Rc::new(shade), appearance, keyguard };
        let result = (|| {
            windows.status.initialize_status_bar()?;
            let remaining = if let Some(full) = full_shade {
                (full.setup_shade_touchable_region)()?;
                Some((full.screen_off_animation, full.finish_make_status_bar_view, full.bind_wallpaper, full.set_up_presenter))
            } else {
                None
            };
            windows.navigation.create_navigation_bars(true, initial)?;
            windows.shade.bind_light_reveal(remaining.as_ref().map(|(animation, ..)| animation.clone()))?;
            let after_attach = if let Some((_, finish_view, wallpaper, presenter)) = remaining {
                finish_view(windows.shade.scrims(), windows.shade.light_reveal())?;
                Some((wallpaper, presenter))
            } else {
                windows.shade.set_basic_scrim(false)?;
                None
            };
            windows.shade.attach()?;
            windows.status.window_controller().attach()?;
            windows.keyguard.bind_window(&windows.shade)?;
            if let Some((wallpaper, presenter)) = after_attach {
                wallpaper()?;
                presenter()?;
            }
            restore_initial_state(initial, windows.appearance.display, &*windows.appearance,
                commands, || windows.appearance.show_transient_unchecked())
        })();
        match result {
            Ok(disabled) => Ok((windows, disabled)),
            Err(original) => {
                // The original start failure still escapes. Release acquired
                // native windows and their observers while MAIN can remove them.
                windows.clean_up_failed_start(commands);
                // StatusBarManagerService owns the IStatusBar death registration.
                // It observes the original app crash and clears the peer itself.
                Err(original)
            }
        }
    }
}

impl SystemBarWindows {
    fn clean_up_failed_start(self, commands: &CommandQueue) {
        if let Err(cleanup) = self.destroy(commands) {
            native_log_output::warning_record(native_log_output::MAIN,
                "CentralSurfaces", &format!("System bar cleanup during startup failed: {cleanup}"));
        }
    }

    pub(crate) fn destroy(self, commands: &CommandQueue) -> Result<(), CallbackFailure> {
        let Self { status, navigation, shade, appearance, keyguard } = self;
        let unbind = keyguard.unbind_window(&shade);
        let shade = shade.destroy();
        let windows = status.window_controller().detach();
        let navigation = navigation.destroy();
        let appearance = appearance.destroy(commands);
        let status = status.destroy();
        unbind.and(shade).and(windows).and(navigation).and(appearance).and(status)
    }
}

/// CentralSurfacesImpl's status-bar mode fields and the per-display CommandQueue recipient.
pub struct CentralSurfacesStatusBar {
    display: i32,
    fields: Mutex<Fields>,
    light_bar: Arc<LightBarController>,
    state: std::sync::Weak<StatusBarStateController>,
    callbacks: StatusBarModeDependencies,
    bouncer_icons: Arc<StatusBarHideIconsForBouncerManager>,
    letterbox: Arc<LetterboxAppearanceCalculator>,
    values: MainValueFactory,
}

impl CentralSurfacesStatusBar {
    pub(crate) fn new(display: i32, light_bar: Arc<LightBarController>,
        callbacks: StatusBarModeDependencies, state: Arc<StatusBarStateController>,
        bouncer_icons: Arc<StatusBarHideIconsForBouncerManager>,
        letterbox: Arc<LetterboxAppearanceCalculator>, values: MainValueFactory) -> Arc<Self> {
        Arc::new(Self {
            display, light_bar, callbacks, bouncer_icons, letterbox, state: Arc::downgrade(&state), values,
            fields: Mutex::new(Fields { bounds: None, received: None, appearance: 0, mode: Mode::Transparent,
                transient_shown: false, transitions: None }),
        })
    }

    /// Publishes the real collapsed view's transition controller when FragmentHostManager creates it.
    pub fn creation_listener(self: &Arc<Self>) -> Rc<dyn OnStatusBarViewInitializedListener> {
        Rc::new(StatusBarViewUpdatedListener(self.clone()))
    }

    /// The original callback registered by CentralSurfaces on its shared CommandQueue.
    pub fn command_callback(self: &Arc<Self>) -> Arc<dyn CommandCallback> { self.clone() }

    pub fn show_transient_unchecked(&self) -> Result<(), CallbackFailure> {
        self.set_transient(true)
    }

    fn set_transient(&self, shown: bool) -> Result<(), CallbackFailure> {
        let appearance = {
            let mut fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
            let previous = std::mem::replace(&mut fields.transient_shown, shown);
            if previous == shown { return Ok(()); }
            fields.appearance
        };
        let (mode, changed) = self.update_bar_mode(appearance, shown)?;
        if changed {
            self.light_bar.status_bar_mode_changed(mode)?;
        }
        self.callbacks.full().map_or(Ok(()), |callbacks| callbacks.on_status_bar_transient_changed(shown))
    }

    fn update_bar_mode(&self, appearance: i32, transient: bool) -> Result<(Mode, bool), CallbackFailure> {
        let mode = bar_mode(transient || self.callbacks.full().is_some_and(|callbacks|
            callbacks.ongoing_call_in_fullscreen()), appearance);
        let changed = {
            let mut fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
            std::mem::replace(&mut fields.mode, mode) != mode
        };
        if changed {
            self.apply_mode(mode, self.callbacks.should_animate())?;
            if let Some(callbacks) = self.callbacks.full() { callbacks.touch_auto_hide()?; }
        }
        Ok((mode, changed))
    }

    fn apply_mode(&self, mode: Mode, animate: bool) -> Result<(), CallbackFailure> {
        let value = self.fields.lock().unwrap_or_else(PoisonError::into_inner).transitions.clone();
        let Some(value) = value else { return Ok(()); };
        value.with(|transitions| transitions.transition_to(mode, animate))
    }

    fn update_appearance(&self, attributes: &ReceivedAppearance) -> Result<(), CallbackFailure> {
        let (appearance, regions) = if attributes.letterboxes.is_empty()? {
            (attributes.appearance, attributes.regions.clone())
        } else {
            let bounds = self.fields.lock().unwrap_or_else(PoisonError::into_inner).bounds.clone();
            // Both CommandQueue and View layout run on the same SystemUI display owner.
            let bounds = match bounds {
                Some(bounds) => bounds.bounds()?,
                None => Bounds::default(),
            };
            self.letterbox.calculate(attributes.appearance, &attributes.regions, &attributes.letterboxes, bounds)?
        };
        let (transient, previous) = {
            let mut fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
            (fields.transient_shown, std::mem::replace(&mut fields.appearance, appearance))
        };
        let (mode, changed) = if previous != appearance {
            self.update_bar_mode(appearance, transient)?
        } else {
            (self.fields.lock().unwrap_or_else(PoisonError::into_inner).mode, false)
        };
        self.light_bar.appearance_changed(&regions, changed, mode, attributes.ime_color)?;
        if let Some(callbacks) = self.callbacks.full() { callbacks.update_bubbles_visibility()?; }
        self.state.upgrade().ok_or_else(null_pointer_failure)?
            .set_system_bar_attributes(attributes.requested)
    }

    fn status_bar_bounds_changed(&self) -> Result<(), CallbackFailure> {
        let previous = self.fields.lock().unwrap_or_else(PoisonError::into_inner).received.clone();
        if let Some(previous) = previous {
            if !previous.letterboxes.is_empty()? {
                self.update_appearance(&previous)?;
            }
        }
        Ok(())
    }

    /// Forwards the shared StatusBarStateController's live eased doze value.
    pub fn on_doze_amount_changed(&self, eased: f32) -> Result<(), CallbackFailure> {
        self.light_bar.on_doze_amount_changed(eased)
    }

    /// Releases the component-scoped tint callbacks before the original owner stops.
    pub fn destroy(self: &Arc<Self>, queue: &CommandQueue) -> Result<(), CallbackFailure> {
        queue.remove_callback(&self.command_callback());
        if let Some(state) = self.state.upgrade() {
            let listener: Arc<dyn StateListener> = self.clone();
            state.remove_callback(&listener);
        }
        self.light_bar.destroy()?;
        let (transitions, received, bounds) = {
            let mut fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
            (fields.transitions.take(), fields.received.take(), fields.bounds.take())
        };
        drop((transitions, received));
        if let Some(bounds) = bounds {
            // The original Window and its listeners retire on the same display MAIN.
            bounds.stop()?;
        }
        Ok(())
    }
}

impl StateListener for CentralSurfacesStatusBar {
    fn on_doze_amount_changed(&self, _linear: f32, eased: f32) -> Result<(), CallbackFailure> {
        CentralSurfacesStatusBar::on_doze_amount_changed(self, eased)
    }
}

impl CommandCallback for CentralSurfacesStatusBar {
    fn set_top_app_hides_status_bar(&self, hides: bool) -> Result<(), CallbackFailure> {
        self.bouncer_icons.set_top_app_hides_status_bar(hides)
    }

    fn on_system_bar_attributes_changed(&self, attributes: &SystemBarAttributes<'_>)
        -> Result<(), CallbackFailure> {
        if attributes.display != self.display { return Ok(()); }
        let incoming = ReceivedAppearance::new(attributes)?;
        let retired = self.fields.lock().unwrap_or_else(PoisonError::into_inner)
            .received.replace(incoming.clone());
        drop(retired);
        self.update_appearance(&incoming)
    }

    fn show_transient(&self, display: i32, types: i32, _gesture: bool) -> Result<(), CallbackFailure> {
        if display == self.display && types & STATUS_BARS != 0 { self.set_transient(true)?; }
        Ok(())
    }

    fn abort_transient(&self, display: i32, types: i32) -> Result<(), CallbackFailure> {
        if display == self.display && types & STATUS_BARS != 0 { self.set_transient(false)?; }
        Ok(())
    }
}

struct StatusBarViewUpdatedListener(Arc<CentralSurfacesStatusBar>);

impl OnStatusBarViewInitializedListener for StatusBarViewUpdatedListener {
    fn on_status_bar_view_initialized(&self, view: &View, transitions: &Rc<PhoneStatusBarTransitions>)
        -> Result<(), CallbackFailure> {
        let value = self.0.values.create_typed(transitions.clone())?;
        let surface = Arc::downgrade(&self.0);
        let bounds = StatusBarBoundsProvider::start(view, move || {
            if let Some(surface) = surface.upgrade() {
                surface.status_bar_bounds_changed()?;
            }
            Ok(())
        })?;
        let (retired, old_bounds, mode) = {
            let mut fields = self.0.fields.lock().unwrap_or_else(PoisonError::into_inner);
            (fields.transitions.replace(value), fields.bounds.replace(bounds), fields.mode)
        };
        drop(retired);
        if let Some(old) = old_bounds {
            old.stop()?;
        }
        self.0.apply_mode(mode, self.0.callbacks.should_animate())
    }

    fn on_status_bar_view_destroyed(&self) -> Result<(), CallbackFailure> {
        let (retired, bounds) = {
            let mut fields = self.0.fields.lock().unwrap_or_else(PoisonError::into_inner);
            (fields.transitions.take(), fields.bounds.take())
        };
        drop(retired);
        if let Some(bounds) = bounds {
            bounds.stop()?;
        }
        Ok(())
    }
}

fn bar_mode(transient: bool, appearance: i32) -> Mode {
    let lights_out_opaque = APPEARANCE_LOW_PROFILE_BARS | APPEARANCE_OPAQUE_STATUS_BARS;
    if transient {
        Mode::SemiTransparent
    } else if appearance & lights_out_opaque == lights_out_opaque {
        Mode::LightsOut
    } else if appearance & APPEARANCE_LOW_PROFILE_BARS != 0 {
        Mode::LightsOutTransparent
    } else if appearance & APPEARANCE_OPAQUE_STATUS_BARS != 0 {
        Mode::Opaque
    } else if appearance & APPEARANCE_SEMI_TRANSPARENT_STATUS_BARS != 0 {
        Mode::SemiTransparent
    } else {
        Mode::Transparent
    }
}

/// Original registerStatusBar call made before createAndAddWindows.
/// The peer lease lasts through the synchronous transaction. Its real remote
/// registration owns it afterward, with death observed in system_server.
pub(crate) fn register(
    service: &SpIBinder,
    queue: &Arc<CommandQueue>,
) -> Result<Option<RegisterStatusBarResult>, CallbackFailure> {
    let peer = queue.as_binder()?;
    registration::register_status_bar(service, Some(&peer)).map_err(|failure| {
        if native_binder_failure_sdk::is_remote_callback_failure(&failure) {
            native_binder_failure_sdk::rethrow_callback_failure_from_system_server(failure)
        } else {
            failure
        }
    })
}

/// Original initial delivery after window attachment and presenter setup.
/// Attributes and IME go directly to CentralSurfaces' callback on MAIN. Icons
/// enter CommandQueue's real H, preserving their ordering with live callbacks.
/// The returned disable masks are used at the later InitController stage.
pub(crate) fn restore_initial_state(
    result: Option<&RegisterStatusBarResult>,
    display: i32,
    callbacks: &dyn CommandCallback,
    queue: &CommandQueue,
    show_transient_unchecked: impl FnOnce() -> Result<(), CallbackFailure>,
) -> Result<(i32, i32), CallbackFailure> {
    let initial = result.ok_or_else(native_throwable_sdk::null_pointer_failure)?.fields()?;
    if initial.transient & 1 != 0 {
        show_transient_unchecked()?;
    }
    callbacks.on_system_bar_attributes_changed(&SystemBarAttributes {
        display,
        appearance: initial.appearance,
        regions: initial.regions.as_ref(),
        ime_color: initial.ime_color,
        behavior: initial.behavior,
        requested: initial.requested,
        package: initial.package.as_deref(),
        letterboxes: initial.letterboxes.as_ref(),
    })?;
    callbacks.set_ime_window_status(
        display,
        initial.ime_token.as_ref(),
        initial.ime_vis,
        initial.ime_back,
        initial.show_switcher,
    )?;
    let count = initial.icons.size()?;
    for index in 0..count {
        let slot = initial.icons.key_at(index)?;
        let icon = initial.icons.value_at(index)?;
        queue.set_icon(slot.map(|name| name.units().to_vec()), icon)?;
    }
    Ok((initial.disabled1, initial.disabled2))
}

/// The original post-init task applies the registration masks first. It then
/// forces a fresh service dispatch using one new Binder for both writes. This
/// avoids overwriting persistent flags owned by another SystemUI caller.
pub(crate) fn enqueue_disable_refresh(
    init: &crate::init_controller::InitController,
    service: SpIBinder,
    context: native_application_client::InwardApplicationContext,
    disabled: (i32, i32),
    set_up_disable_flags: Arc<dyn Fn(i32, i32) -> Result<(), CallbackFailure> + Send + Sync>,
) -> Result<(), CallbackFailure> {
    const DISABLE_HOME: i32 = 0x0020_0000;
    init.add_post_init_task(Arc::new(move || {
        set_up_disable_flags(disabled.0, disabled.1)?;
        let token = native_binder_constructor_sdk::new_plain_token()?;
        let source = context.rooted()?;
        let context = native_context_sdk::Context::from_borrowed(source.as_abi());
        let package: Vec<u16> = context.package_name().encode_utf16().collect();
        for flags in [DISABLE_HOME, 0] {
            registration::disable(&service, flags, Some(&token), Some(&package)).map_err(|failure| {
                if native_binder_failure_sdk::is_remote_callback_failure(&failure) {
                    native_binder_failure_sdk::rethrow_callback_failure_from_system_server(failure)
                } else {
                    failure
                }
            })?;
        }
        Ok(())
    }))
}
