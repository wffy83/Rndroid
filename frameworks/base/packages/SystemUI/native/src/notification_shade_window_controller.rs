// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original notification shade WindowManager owner used by CentralSurfaces and Keyguard.
use crate::{
    auth_keyguard_message_area::{self, AuthKeyguardMessageArea},
    configuration_controller::{ConfigurationControllerImpl, ConfigurationListener},
    light_reveal_scrim::{self, LightRevealScrim, OpaqueChanged},
    notification_shade_window_view::{self, NotificationShadeWindowView},
    scrim_view::ShadeScrims,
    shade_expansion_state_manager::{FullExpansionListener, QsExpansionListener, ShadeExpansionStateManager},
    status_bar_state_controller::{StateListener, StatusBarStateController, KEYGUARD, RANK_STATUS_BAR_WINDOW_CONTROLLER},
};
use native_application_client::InwardApplicationContext;
use native_context_sdk::Context;
use native_handler_runtime::{CallbackFailure, CallbackToken};
use native_throwable_sdk::null_pointer_failure;
use native_view_client::{MainLocalBinding, MainLocalValue, MainValueFactory, OwnedView, ViewMember, ViewWeak};
use native_window_layout_params_sdk::{IntField, LayoutParams};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeSet,
    rc::{Rc, Weak},
    sync::Arc,
};

use crate::status_bar_content_insets_provider::ids;

const MATCH_PARENT: i32 = -1;
const TYPE_NOTIFICATION_SHADE: i32 = 2040;
const FLAG_NOT_FOCUSABLE: i32 = 0x8;
const FLAG_NOT_TOUCHABLE: i32 = 0x10;
const FLAG_NOT_TOUCH_MODAL: i32 = 0x20;
const FLAG_TOUCHABLE_WHEN_WAKING: i32 = 0x40;
const FLAG_SECURE: i32 = 0x2000;
const FLAG_ALT_FOCUSABLE_IM: i32 = 0x20000;
const FLAG_WATCH_OUTSIDE_TOUCH: i32 = 0x40000;
const FLAG_SHOW_WALLPAPER: i32 = 0x10_0000;
const FLAG_SPLIT_TOUCH: i32 = 0x80_0000;
const FLAG_DRAWS_SYSTEM_BAR_BACKGROUNDS: i32 = i32::MIN;
const PRIVATE_FLAG_OPTIMIZE_MEASURE: i32 = 1 << 9;
const SYSTEM_FLAG_HIDE_NON_SYSTEM_OVERLAY_WINDOWS: i32 = 1 << 19;
const PRIVATE_FLAG_STATUS_FORCE_SHOW_NAVIGATION: i32 = 1 << 23;
const PRIVATE_FLAG_COLOR_SPACE_AGNOSTIC: i32 = 1 << 24;
const PRIVATE_FLAG_BEHAVIOR_CONTROLLED: i32 = 1 << 27;
const BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE: i32 = 2;
const INPUT_FEATURE_DISABLE_USER_ACTIVITY: i32 = 1 << 1;
const AWAKE_INTERVAL_BOUNCER_MS: i64 = 10_000;
const LIGHT_SYSTEM_BAR_FLAGS: i32 = 0x2010;

#[derive(Clone, Copy, Default)]
pub(crate) struct WindowState {
    pub keyguard_showing: bool,
    pub keyguard_occluded: bool,
    pub keyguard_needs_input: bool,
    pub keyguard_fading_away: bool,
    pub keyguard_going_away: bool,
    pub bouncer_showing: bool,
    pub panel_visible: bool,
    pub panel_expanded: bool,
    pub shade_focusable: bool,
    pub qs_expanded: bool,
    pub remote_input_active: bool,
    pub heads_up_showing: bool,
    pub media_backdrop_showing: bool,
    pub light_reveal_scrim_opaque: bool,
    pub force_window_collapsed: bool,
    pub force_doze_brightness: bool,
    pub force_user_activity: bool,
    pub launching: bool,
    pub not_touchable: bool,
    pub dozing: bool,
    pub dreaming: bool,
    pub scrims_visibility: i32,
    pub background_blur_radius: i32,
    pub status_bar_state: i32,
}

impl WindowState {
    fn keyguard_showing_and_not_occluded(self) -> bool {
        self.keyguard_showing && !self.keyguard_occluded
    }

    fn expanded(self) -> bool {
        !self.force_window_collapsed && (self.keyguard_showing_and_not_occluded() || self.panel_visible
            || self.keyguard_fading_away || self.bouncer_showing || self.heads_up_showing
            || self.scrims_visibility != 0) || self.background_blur_radius > 0 || self.launching
    }

    fn lockscreen_timeout_applies(self) -> bool {
        self.keyguard_showing_and_not_occluded() && self.status_bar_state == KEYGUARD && !self.qs_expanded
    }
}

/// Values acquired from the original live providers when a window state is applied.
pub(crate) trait Policy {
    fn rotation_allowed(&self) -> Result<bool, CallbackFailure>;
    fn wallpaper_supports_dark_text(&self) -> Result<bool, CallbackFailure>;
    fn keyguard_showing_and_not_occluded(&self) -> bool;
    fn animating_keyguard_surface(&self) -> bool;
    fn always_on(&self) -> Result<bool, CallbackFailure>;
    fn ignore_touches_for_screen_off(&self) -> bool;
    fn bypass_enabled(&self) -> bool;
    fn udfps_enrolled_for_current_user(&self) -> Result<bool, CallbackFailure>;
    fn debug_build(&self) -> bool;
    fn remote_input_enabled(&self) -> bool;
}

/// Same StatusBarWindowCallback interface, retaining neither the Window nor its View.
pub(crate) trait WindowCallback {
    fn on_state_changed(&self, state: WindowState) -> Result<(), CallbackFailure>;
}

struct Fields {
    application: InwardApplicationContext,
    view: ViewMember<NotificationShadeWindowView>,
    has_basic_keyguard: bool,
    policy: Rc<dyn Policy>,
    // The accepted WindowManager layout is distinct from original mLpChanged.
    changed: LayoutParams,
    attached: RefCell<Option<LayoutParams>>,
    state: Cell<WindowState>,
    window_callbacks: RefCell<Vec<Weak<dyn WindowCallback>>>,
    top_ui_requests: RefCell<BTreeSet<String>>,
    has_top_ui: Cell<bool>,
    defer_layout: Cell<usize>,
    refresh_rate: f32,
    maximum_refresh_rate: f32,
    last_rotation_allowed: Cell<bool>,
    lockscreen_timeout: i64,
    doze_brightness: Cell<f32>,
    auth_message_area: ViewMember<AuthKeyguardMessageArea>,
}

impl Fields {
    fn with_context<T>(&self, body: impl FnOnce(&Context) -> Result<T, CallbackFailure>)
        -> Result<T, CallbackFailure> {
        let root = self.application.rooted()?;
        body(&Context::from_borrowed(root.as_abi()))
    }

    fn attach(&self) -> Result<(), CallbackFailure> {
        if self.attached.borrow().is_some() {
            return Ok(());
        }

        let params = self.with_context(|context| {
            let params = layout_params(context)?;
            let manager = context.window_manager().map_err(native_context_sdk::Error::into_callback_failure)?;
            manager.add_view(Some(self.view.acquire_on_owner()?.view()), &params)?;
            Ok(params)
        })?;
        self.attached.replace(Some(params.clone()));
        self.changed.copy_from_on_main(&params)?;
        self.apply_theme()?;
        if self.policy.keyguard_showing_and_not_occluded() {
            self.update(|state| state.keyguard_showing = true)?;
        } else {
            // Restore the state received before the real View entered WindowManager.
            self.apply()?;
        }
        Ok(())
    }

    fn apply_theme(&self) -> Result<(), CallbackFailure> {
        let dark = self.policy.wallpaper_supports_dark_text()?;
        let root = self.view.acquire_on_owner()?;
        let view = root.view();
        let previous = view.system_ui_visibility()?;
        let next = if dark { previous | LIGHT_SYSTEM_BAR_FLAGS } else { previous & !LIGHT_SYSTEM_BAR_FLAGS };
        view.set_system_ui_visibility(next)?;
        if self.has_basic_keyguard {
            let clock = view.find_view_by_id(crate::resources::KEYGUARD_DEFAULT_CLOCK as i32)?
                .ok_or_else(null_pointer_failure)?;
            let color = if dark { 0xff000000 } else { 0xffffffff };
            native_text_view_client::TextView::set_text_color(clock.view(), color)?;
        }
        Ok(())
    }

    fn on_configuration_changed(&self) -> Result<(), CallbackFailure> {
        let allowed = self.policy.rotation_allowed()?;
        if self.last_rotation_allowed.get() != allowed {
            self.apply()?;
            self.last_rotation_allowed.set(allowed);
        }
        Ok(())
    }

    fn update(&self, edit: impl FnOnce(&mut WindowState)) -> Result<(), CallbackFailure> {
        let mut state = self.state.get();
        edit(&mut state);
        self.state.set(state);
        self.apply()
    }

    fn adjust(&self, field: IntField, mask: i32, enabled: bool) -> Result<(), CallbackFailure> {
        let old = self.changed.integer(field)?;
        let next = if enabled { old | mask } else { old & !mask };
        self.changed.set_integer(field, next)
    }

    fn apply_keyguard_flags(&self, state: WindowState) -> Result<(), CallbackFailure> {
        let keyguard_or_aod = state.keyguard_showing || state.dozing && self.policy.always_on()?;
        let show_wallpaper = keyguard_or_aod && !state.media_backdrop_showing && !state.light_reveal_scrim_opaque
            || self.policy.animating_keyguard_surface();
        self.adjust(IntField::Flags, FLAG_SHOW_WALLPAPER, show_wallpaper)?;
        self.adjust(IntField::PrivateFlags, SYSTEM_FLAG_HIDE_NON_SYSTEM_OVERLAY_WINDOWS, state.dozing)?;

        let on_keyguard = state.status_bar_state == KEYGUARD && !state.keyguard_fading_away
            && !state.keyguard_going_away;
        if self.refresh_rate > 0.0 {
            let rate = if on_keyguard && self.policy.udfps_enrolled_for_current_user()? {
                self.refresh_rate
            } else {
                0.0
            };
            self.changed.set_preferred_refresh_rates(rate, rate)?;
        } else if self.maximum_refresh_rate > 0.0 {
            let rate = if state.dozing || self.policy.bypass_enabled() && on_keyguard {
                self.maximum_refresh_rate
            } else {
                0.0
            };
            self.changed.set_preferred_refresh_rates(0.0, rate)?;
        }

        self.adjust(IntField::Flags, FLAG_SECURE, state.bouncer_showing && !self.policy.debug_build())
    }

    fn apply_focus(&self, state: WindowState) -> Result<(), CallbackFailure> {
        let keyguard_visible = state.keyguard_showing_and_not_occluded();
        let force_ime_target = state.bouncer_showing && (state.keyguard_occluded || state.keyguard_needs_input)
            || state.remote_input_active && self.policy.remote_input_enabled() || self.policy.ignore_touches_for_screen_off();
        let panel_focusable = state.shade_focusable && state.panel_expanded;
        let focusable = force_ime_target || keyguard_visible || panel_focusable;
        let alt_focusable_ime = focusable && !force_ime_target && !(state.keyguard_needs_input && keyguard_visible);
        self.adjust(IntField::Flags, FLAG_NOT_FOCUSABLE, !focusable)?;
        self.adjust(IntField::Flags, FLAG_ALT_FOCUSABLE_IM, alt_focusable_ime)
    }

    fn apply(&self) -> Result<(), CallbackFailure> {
        let state = self.state.get();
        self.apply_keyguard_flags(state)?;
        self.apply_focus(state)?;
        self.adjust(IntField::PrivateFlags, PRIVATE_FLAG_STATUS_FORCE_SHOW_NAVIGATION,
            state.panel_expanded || state.bouncer_showing || state.remote_input_active && self.policy.remote_input_enabled())?;
        let orientation = if state.bouncer_showing || state.keyguard_showing_and_not_occluded() || state.dozing {
            if self.policy.rotation_allowed()? { 2 } else { 5 } // USER, NOSENSOR
        } else {
            -1 // UNSPECIFIED
        };
        self.changed.set_integer(IntField::ScreenOrientation, orientation)?;
        self.view.acquire_on_owner()?.view().set_visibility(if state.expanded() { 0 } else { 4 })?;

        let lockscreen = state.lockscreen_timeout_applies();
        let timeout = if lockscreen {
            if state.bouncer_showing { AWAKE_INTERVAL_BOUNCER_MS } else { self.lockscreen_timeout }
        } else {
            -1
        };
        self.changed.set_user_activity_timeout(timeout)?;
        self.adjust(IntField::InputFeatures, INPUT_FEATURE_DISABLE_USER_ACTIVITY, lockscreen && !state.force_user_activity)?;
        let fits_system_windows = !state.keyguard_showing_and_not_occluded();
        {
            let root = self.view.acquire_on_owner()?;
            let view = root.view();
            if view.fits_system_windows()? != fits_system_windows {
                view.set_fits_system_windows(fits_system_windows)?;
                view.request_apply_insets()?;
            }
        }

        self.adjust(IntField::Flags, FLAG_NOT_TOUCH_MODAL, state.heads_up_showing)?;
        let brightness = if state.force_doze_brightness { self.doze_brightness.get() } else { -1.0 };
        self.changed.set_screen_brightness(brightness)?;
        self.adjust(IntField::Flags, FLAG_NOT_TOUCHABLE, state.not_touchable)?;
        self.adjust(IntField::PrivateFlags, PRIVATE_FLAG_COLOR_SPACE_AGNOSTIC, !state.expanded())?;
        self.apply_layout()?;

        let top_ui = state.expanded() || !self.top_ui_requests.borrow().is_empty();
        if self.has_top_ui.get() != top_ui {
            Self::set_has_top_ui(top_ui)?;
            self.has_top_ui.set(top_ui);
        }
        self.notify_callbacks()
    }

    fn apply_layout(&self) -> Result<(), CallbackFailure> {
        if self.defer_layout.get() != 0 {
            return Ok(());
        }
        let Some(params) = self.attached.borrow().clone() else { return Ok(()); };
        if params.copy_from_on_main(&self.changed)? == 0 {
            return Ok(());
        }
        self.with_context(|context| {
            let manager = context.window_manager().map_err(native_context_sdk::Error::into_callback_failure)?;
            manager.update_view_layout(self.view.acquire_on_owner()?.view(), &params)
        })
    }

    fn set_has_top_ui(value: bool) -> Result<(), CallbackFailure> {
        match native_activity_manager_graphics_sdk::set_has_top_ui(value) {
            Err(failure) if native_binder_failure_sdk::is_remote_callback_failure(&failure) => {
                native_log_output::warning_record(native_log_output::MAIN, "NotificationShadeWindowController",
                    &format!("Failed to call setHasTopUi: {failure}"));
                Ok(())
            }
            result => result,
        }
    }

    fn notify_callbacks(&self) -> Result<(), CallbackFailure> {
        let listeners: Vec<_> = self.window_callbacks.borrow().iter().filter_map(Weak::upgrade).collect();
        for listener in listeners {
            listener.on_state_changed(self.state.get())?;
        }
        Ok(())
    }

    fn detach(&self) -> Result<(), CallbackFailure> {
        if self.attached.borrow().is_some() {
            self.with_context(|context| {
                let manager = context.window_manager().map_err(native_context_sdk::Error::into_callback_failure)?;
                manager.remove_view_immediate(self.view.acquire_on_owner()?.view())
            })?;
            self.attached.take();
        }
        if self.has_top_ui.get() {
            Self::set_has_top_ui(false)?;
            self.has_top_ui.set(false);
        }
        Ok(())
    }
}

pub(crate) fn layout_params(context: &Context) -> Result<LayoutParams, CallbackFailure> {
    let params = LayoutParams::new(MATCH_PARENT, MATCH_PARENT, TYPE_NOTIFICATION_SHADE,
        FLAG_NOT_FOCUSABLE | FLAG_TOUCHABLE_WHEN_WAKING | FLAG_SPLIT_TOUCH | FLAG_WATCH_OUTSIDE_TOUCH
            | FLAG_DRAWS_SYSTEM_BAR_BACKGROUNDS, -3)?;
    params.set_token(Some(&native_binder_constructor_sdk::new_plain_token()?))?;
    params.set_integer(IntField::Gravity, 48)?;
    params.set_integer(IntField::FitInsetsTypes, 0)?;
    params.set_title(Some(&"NotificationShade".encode_utf16().collect::<Vec<_>>()))?;
    params.set_package(Some(&context.package_name().encode_utf16().collect::<Vec<_>>()))?;
    params.set_integer(IntField::CutoutMode, 3)?;
    params.set_integer(IntField::PrivateFlags, PRIVATE_FLAG_OPTIMIZE_MEASURE | PRIVATE_FLAG_BEHAVIOR_CONTROLLED)?;
    params.set_integer(IntField::InsetsBehavior, BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE)?;
    Ok(params)
}

struct Callbacks {
    owner: MainLocalBinding<Fields>,
}

impl Callbacks {
    fn on_main(&self, body: impl FnOnce(&Fields) -> Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
        // Configuration and shared state always invoke on the original SystemUI MAIN.
        self.owner.with(body)
    }
}

impl ConfigurationListener for Callbacks {
    fn on_config_changed(&self, _config: &native_configuration_client::Configuration) -> Result<(), CallbackFailure> {
        self.on_main(|fields| {
            fields.on_configuration_changed()?;
            auth_keyguard_message_area::on_configuration_changed(&fields.auth_message_area.acquire_on_owner()?)
        })
    }

    fn on_theme_changed(&self) -> Result<(), CallbackFailure> {
        self.on_main(|fields| {
            fields.apply_theme()?;
            auth_keyguard_message_area::on_theme_changed(&fields.auth_message_area.acquire_on_owner()?)
        })
    }

    fn on_density_or_font_scale_changed(&self) -> Result<(), CallbackFailure> {
        self.on_main(|fields| {
            auth_keyguard_message_area::on_density_or_font_scale_changed(&fields.auth_message_area.acquire_on_owner()?)
        })
    }
}

impl StateListener for Callbacks {
    fn on_state_changed(&self, state: i32) -> Result<(), CallbackFailure> {
        self.on_main(|fields| fields.update(|current| current.status_bar_state = state))
    }

    fn on_dozing_changed(&self, dozing: bool) -> Result<(), CallbackFailure> {
        self.on_main(|fields| fields.update(|current| current.dozing = dozing))
    }

    fn on_dreaming_changed(&self, dreaming: bool) -> Result<(), CallbackFailure> {
        self.on_main(|fields| fields.update(|current| current.dreaming = dreaming))
    }
}

impl FullExpansionListener for Callbacks {
    fn on_shade_expansion_fully_changed(&self, expanded: bool) -> Result<(), CallbackFailure> {
        self.on_main(|fields| fields.update(|state| state.panel_expanded = expanded))
    }
}

impl QsExpansionListener for Callbacks {
    fn on_qs_expansion_changed(&self, expanded: bool) -> Result<(), CallbackFailure> {
        self.on_main(|fields| fields.update(|state| state.qs_expanded = expanded))
    }
}

/// Actual shade view, callbacks, and LayoutParams all stay with the current SystemUI MAIN owner.
pub(crate) struct NotificationShadeWindowController {
    fields: MainLocalValue<Fields>,
    callbacks: Arc<Callbacks>,
    configuration: Arc<ConfigurationControllerImpl>,
    status_bar: Arc<StatusBarStateController>,
    expansion: Arc<ShadeExpansionStateManager>,
    interaction: Rc<dyn notification_shade_window_view::InteractionEventHandler>,
    scrims: ShadeScrims,
    light_reveal: ViewMember<LightRevealScrim>,
    opaque_listener: RefCell<Option<Rc<OpaqueChanged>>>,
    opaque_dispatch: RefCell<Option<Rc<OpaqueDispatch>>>,
    keyguard_contents: Option<crate::keyguard_status_view::KeyguardStatusView>,
    notifications: RefCell<Option<crate::notification_listener::NotificationListener>>,
}

impl NotificationShadeWindowController {
    /// The caller provides the original NotificationShadeWindowView and its policy owners.
    pub(crate) fn new(application: InwardApplicationContext, view: OwnedView<NotificationShadeWindowView>,
        interaction: Rc<dyn notification_shade_window_view::InteractionEventHandler>,
        values: MainValueFactory, policy: Rc<dyn Policy>, configuration: Arc<ConfigurationControllerImpl>,
        status_bar: Arc<StatusBarStateController>, expansion: Arc<ShadeExpansionStateManager>,
        doze_brightness: f32, supported_rates: &[f32],
        keyguard_contents: Option<crate::keyguard_status_view::KeyguardStatusView>)
        -> Result<Self, CallbackFailure> {
        let source = application.rooted()?;
        let context = Context::from_borrowed(source.as_abi());
        let scrims = ShadeScrims::from_window(view.view(), application.source_binding().clone())?;
        let light_reveal = light_reveal_scrim::admit(
            view.view().find_view_by_id(ids::LIGHT_REVEAL_SCRIM as i32)?
                .ok_or_else(null_pointer_failure)?)?.member();
        let auth_message_area = auth_keyguard_message_area::admit(
            view.view().find_view_by_id(ids::KEYGUARD_MESSAGE_AREA as i32)?
                .ok_or_else(null_pointer_failure)?)?.member();
        notification_shade_window_view::set_interaction_event_handler(&view, Some(&interaction));
        let view = view.member();
        let resources = context.context_resources().map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?
            .ok_or_else(null_pointer_failure)?;
        let read = |id| resources.integer(id).map_err(native_system_resources_client::ResourceReadError::into_callback_failure);
        let lockscreen_timeout = i64::from(read(ids::LOCKSCREEN_DISPLAY_TIMEOUT)?);
        let desired_rate = read(ids::KEYGUARD_REFRESH_RATE)? as f32;
        let refresh_rate = if desired_rate > -1.0 {
            supported_rates.iter().copied().find(|rate| (rate - desired_rate).abs() <= 0.1).unwrap_or(-1.0)
        } else {
            -1.0
        };
        let maximum_refresh_rate = read(ids::KEYGUARD_MAX_REFRESH_RATE)? as f32;
        let rotation_allowed = policy.rotation_allowed()?;
        let fields = Rc::new(Fields {
            application, view, has_basic_keyguard: keyguard_contents.is_some(), policy,
            changed: LayoutParams::new(0, 0, 2, 0, -1)?,
            attached: RefCell::new(None), state: Cell::new(WindowState::default()),
            window_callbacks: RefCell::new(Vec::new()), top_ui_requests: RefCell::new(BTreeSet::new()),
            has_top_ui: Cell::new(false), defer_layout: Cell::new(0), refresh_rate, maximum_refresh_rate,
            last_rotation_allowed: Cell::new(rotation_allowed), lockscreen_timeout,
            doze_brightness: Cell::new(doze_brightness), auth_message_area,
        });
        let fields = values.create_typed(fields)?;
        let callbacks = Arc::new(Callbacks { owner: fields.weak_binding() });
        let owner = Self { fields, callbacks, configuration, status_bar, expansion, interaction, scrims,
            light_reveal, opaque_listener: RefCell::new(None), opaque_dispatch: RefCell::new(None),
            keyguard_contents, notifications: RefCell::new(None) };
        let registered = (|| {
            owner.status_bar.add_callback(owner.callbacks.clone(), RANK_STATUS_BAR_WINDOW_CONTROLLER);
            owner.configuration.add_callback(owner.callbacks.clone())?;
            owner.expansion.add_qs_listener(owner.callbacks.clone())?;
            owner.expansion.add_full_listener(owner.callbacks.clone())
        })();
        if let Err(failure) = registered {
            owner.unregister();
            return Err(failure);
        }
        Ok(owner)
    }

    pub(crate) fn scrims(&self) -> &ShadeScrims { &self.scrims }

    pub(crate) fn has_basic_keyguard(&self) -> bool { self.keyguard_contents.is_some() }

    /// ScrimState.KEYGUARD and UNLOCKED for the awake lockscreen without QS.
    /// Sets the three original ScrimViews before the window is admitted to WMS.
    pub(crate) fn set_basic_scrim(&self, locked: bool) -> Result<(), CallbackFailure> {
        use crate::scrim_view::Layer;
        const BLACK: u32 = 0xff000000;
        const KEYGUARD_SCRIM_ALPHA: f32 = 0.2;
        self.scrims.update_color(Layer::InFront, 0.0, BLACK)?;
        self.scrims.update_color(Layer::Notifications, 0.0, 0)?;
        self.scrims.update_color(Layer::Behind, if locked { KEYGUARD_SCRIM_ALPHA } else { 0.0 }, BLACK)
    }

    /// CentralSurfaces installs its listener before the screen-off controller
    /// starts changing alpha or reveal amount. The callback reads the current
    /// opaqueness when it runs, including when a newer frame cancels the fade.
    pub(crate) fn bind_light_reveal(
        &self, screen_off_animation: Option<Rc<OpaqueChanged>>,
    ) -> Result<(), CallbackFailure> {
        let view = self.light_reveal.acquire_on_owner()?;
        let dispatch = Rc::new(OpaqueDispatch {
            owner: self.fields.weak_binding(),
            view: view.downgrade()?, screen_off_animation,
            callback_token: CallbackToken::new(), active: Cell::new(true),
        });
        let callback = dispatch.clone();
        let callback: Rc<OpaqueChanged> = Rc::new(move |opaque| {
            if opaque {
                callback.post()
            } else {
                callback.run()
            }
        });
        light_reveal_scrim::set_opaque_listener(&view, Some(&callback));
        if let Some(old) = self.opaque_dispatch.replace(Some(dispatch)) {
            old.active.set(false);
        }
        let retired = self.opaque_listener.replace(Some(callback));
        drop(retired);
        Ok(())
    }

    pub(crate) fn light_reveal(&self) -> &ViewMember<LightRevealScrim> { &self.light_reveal }

    pub(crate) fn set_auth_message(&self, message: Option<&[u16]>) -> Result<(), CallbackFailure> {
        self.fields.with(|fields| {
            auth_keyguard_message_area::set_message(&fields.auth_message_area.acquire_on_owner()?, message)
        })
    }

    pub(crate) fn set_auth_message_visible(&self, visible: bool) -> Result<(), CallbackFailure> {
        self.fields.with(|fields| {
            auth_keyguard_message_area::set_visible(&fields.auth_message_area.acquire_on_owner()?, visible)
        })
    }

    pub(crate) fn attach(&self) -> Result<(), CallbackFailure> {
        self.fields.with(Fields::attach)?;
        self.keyguard_contents.as_ref().map_or(Ok(()), |contents| contents.attach())
    }

    pub(crate) fn view(&self) -> Result<ViewMember<NotificationShadeWindowView>, CallbackFailure> {
        self.fields.with(|fields| Ok(fields.view.clone()))
    }

    pub(crate) fn is_showing_wallpaper(&self) -> Result<bool, CallbackFailure> {
        self.fields.with(|fields| Ok(fields.changed.integer(IntField::Flags)? & FLAG_SHOW_WALLPAPER != 0))
    }

    pub(crate) fn update(&self, edit: impl FnOnce(&mut WindowState)) -> Result<(), CallbackFailure> {
        self.fields.with(|fields| fields.update(edit))
    }

    pub(crate) fn set_panel_visible(&self, visible: bool) -> Result<(), CallbackFailure> {
        self.fields.with(|fields| {
            let previous = fields.state.get();
            if previous.panel_visible == visible && previous.shade_focusable == visible {
                return Ok(());
            }
            fields.update(|state| {
                state.panel_visible = visible;
                state.shade_focusable = visible;
            })
        })
    }

    pub(crate) fn set_notification_listener(&self, listener: crate::notification_listener::NotificationListener) {
        self.notifications.replace(Some(listener));
    }

    pub(crate) fn set_unlocked_shade_visible(&self, visible: bool) -> Result<(), CallbackFailure> {
        if let Some(listener) = self.notifications.borrow().as_ref() {
            listener.set_shown(visible)?;
        }
        self.fields.with(|fields| {
            let root = fields.view.acquire_on_owner()?;
            let content = root.view().find_view_by_id(crate::resources::BASIC_NOTIFICATION_CONTENT as i32)?
                .ok_or_else(null_pointer_failure)?;
            let panel = root.view().find_view_by_id(crate::resources::NOTIFICATION_PANEL as i32)?
                .ok_or_else(null_pointer_failure)?;
            content.view().set_visibility(if visible { 0 } else { 8 })?;
            panel.view().set_visibility(if visible { 0 } else { 4 })?;
            fields.update(|state| {
                state.panel_visible = visible;
                state.panel_expanded = visible;
                state.shade_focusable = visible;
            })
        })
    }

    pub(crate) fn hide_unlocked_shade_content(&self) -> Result<(), CallbackFailure> {
        if let Some(listener) = self.notifications.borrow().as_ref() {
            listener.set_shown(false)?;
        }
        self.fields.with(|fields| {
            let root = fields.view.acquire_on_owner()?;
            let content = root.view().find_view_by_id(crate::resources::BASIC_NOTIFICATION_CONTENT as i32)?
                .ok_or_else(null_pointer_failure)?;
            content.view().set_visibility(8)
        })
    }

    pub(crate) fn unlocked_shade_visible(&self) -> Result<bool, CallbackFailure> {
        self.fields.with(|fields| {
            let root = fields.view.acquire_on_owner()?;
            let content = root.view().find_view_by_id(crate::resources::BASIC_NOTIFICATION_CONTENT as i32)?
                .ok_or_else(null_pointer_failure)?;
            Ok(content.view().visibility()? == 0)
        })
    }

    pub(crate) fn request_top_ui(&self, requested: bool, component: &str) -> Result<(), CallbackFailure> {
        self.fields.with(|fields| {
            if requested {
                fields.top_ui_requests.borrow_mut().insert(component.to_owned());
            } else {
                fields.top_ui_requests.borrow_mut().remove(component);
            }
            fields.apply()
        })
    }

    pub(crate) fn batch_apply(&self, operation: impl FnOnce() -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        self.fields.with(|fields| {
            let previous = fields.defer_layout.get();
            fields.defer_layout.set(previous + 1);
            let result = operation();
            fields.defer_layout.set(previous);
            // A failed member must not leave the window permanently deferred.
            let layout = fields.apply_layout();
            result.and(layout)
        })
    }

    pub(crate) fn add_callback(&self, callback: &Rc<dyn WindowCallback>) -> Result<(), CallbackFailure> {
        { self.fields.with(|fields| {
            let mut callbacks = fields.window_callbacks.borrow_mut();
            let reference = Rc::downgrade(callback);
            if !callbacks.iter().any(|candidate| candidate.ptr_eq(&reference)) {
                callbacks.push(reference);
            }
            Ok(())
        }) }
    }

    fn unregister(&self) {
        let configuration: Arc<dyn ConfigurationListener> = self.callbacks.clone();
        self.configuration.remove_callback(&configuration);
        let state: Arc<dyn StateListener> = self.callbacks.clone();
        self.status_bar.remove_callback(&state);
        let shade: Arc<dyn FullExpansionListener> = self.callbacks.clone();
        self.expansion.remove_full_listener(&shade);
        let qs: Arc<dyn QsExpansionListener> = self.callbacks.clone();
        self.expansion.remove_qs_listener(&qs);
    }

    pub(crate) fn destroy(&self) -> Result<(), CallbackFailure> {
        self.unregister();
        let notifications = self.notifications.take().as_ref()
            .map_or(Ok(()), crate::notification_listener::NotificationListener::stop);
        let contents = self.keyguard_contents.as_ref().map_or(Ok(()), |contents| contents.detach());
        if let Some(dispatch) = self.opaque_dispatch.take() {
            dispatch.active.set(false);
        }
        let listener = self.opaque_listener.take();
        let reveal = self.light_reveal.acquire_on_owner()
            .map(|view| light_reveal_scrim::set_opaque_listener(&view, None));
        drop(listener);
        let window = self.fields.with(|fields| {
            fields.window_callbacks.borrow_mut().clear();
            let detached = fields.detach();
            let cleared = fields.view.acquire_on_owner().map(|root| {
                notification_shade_window_view::set_interaction_event_handler(&root, None);
            });
            detached.and(cleared)
        });
        notifications.and(contents).and(reveal).and(window)
            .and(self.interaction.retire()).and(self.scrims.retire())
    }
}

struct OpaqueDispatch {
    owner: MainLocalBinding<Fields>,
    view: ViewWeak<LightRevealScrim>,
    screen_off_animation: Option<Rc<OpaqueChanged>>,
    callback_token: CallbackToken,
    active: Cell<bool>,
}

impl OpaqueDispatch {
    fn run(&self) -> Result<(), CallbackFailure> {
        if !self.active.get() { return Ok(()); }
        self.owner.with(|fields| {
            let scrim = self.view.upgrade_on_owner()?;
            let opaque = light_reveal_scrim::is_opaque(&scrim);
            if fields.state.get().light_reveal_scrim_opaque != opaque {
                fields.update(|state| state.light_reveal_scrim_opaque = opaque)?;
            }
            self.screen_off_animation.as_ref().map_or(Ok(()), |screen_off| screen_off(opaque))
        })
    }

    fn post(self: &Rc<Self>) -> Result<(), CallbackFailure> {
        let view = self.view.upgrade_on_owner()?;
        view.view().post_local_in_source(self.clone(), self.callback_token, &self.view, &[])?;
        Ok(())
    }
}

impl native_handler_runtime::RunnableAction for OpaqueDispatch {
    fn run(&self) -> Result<(), CallbackFailure> { OpaqueDispatch::run(self) }
}
