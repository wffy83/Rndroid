// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! DisplayPolicy class initialization and its eagerly allocated DecorInsets.
//! The full constructor must retain this allocation while registering the real
//! gesture, transition and settings callbacks before DisplayContent is published.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::window_manager::display_content::DisplayContent;
use crate::window_manager::root_window_container::PlacementError;
use crate::window_manager::display_frames::DisplayFrames;
#[path = "display_policy_decor.rs"] mod decor_layout;
use crate::window_manager::display_policy_app_transition_listener::DisplayPolicyAppTransitionListener;
use crate::window_manager::immersive_mode_confirmation::ImmersiveModeConfirmation;
use crate::window_manager::refresh_rate_policy::RefreshRatePolicy;
use crate::window_manager::display_policy_settings_observers::{
    ForceShowNavBarSettingsObserver, GestureNavigationSettingsObserver,
};
use crate::window_manager::system_gestures_pointer_event_listener::{
    SystemGesturesCallbacks, SystemGesturesPointerEventListener,
};
use crate::window_manager::wms_instance::WindowManagerService;
use native_framework::AccessibilityManager;
use crate::native_activity_task_manager::{ActivityTaskManagerAuthority, WindowManagerGlobalLock};
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_display_client::Display;
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerError, HandlerExecutor};
use native_framework::native_handler_runtime::CallbackToken;
use native_framework::native_rect::Rect;
use native_framework::native_appearance_region::AppearanceRegion;
use native_framework::native_array_set::{ResidentObjects, ResidentValue};
use native_framework::native_letterbox_details::LetterboxDetails;
use crate::native_statusbar::internal::StatusBarManagerInternal;
use native_framework::native_screenshot_helper::ScreenshotHelper;
use native_framework::native_system_resources_client::Resources;
use native_framework::native_throwable_sdk;
use crate::native_phone_window_manager::{DefaultDisplayPolicy, ScreenOnListener, WindowManagerFuncs};
use native_framework::native_intent::{Intent, FLAG_RECEIVER_REGISTERED_ONLY_BEFORE_BOOT};
use native_framework::native_view_root_impl_client::client_transient;
use native_framework::native_window_manager_policy_constants::PointerEventListener;
use crate::native_ui_thread::UiThread;
use once_cell::sync::OnceCell;
use once_cell::sync::Lazy;
use native_framework::native_client_window_frames::ClientWindowFrames;
use native_framework::native_window_layout::WindowLayout;
use std::{
    error::Error,
    io,
    sync::{
        atomic::{AtomicBool, AtomicI32, Ordering},
        Arc, Mutex, Weak,
    },
};

type AnyError = Box<dyn Error + Send + Sync>;
const TYPE_INTERNAL: i32 = 1;
static TMP_CLIENT_FRAMES: Lazy<Mutex<ClientWindowFrames>> = Lazy::new(|| Mutex::new(ClientWindowFrames::default()));

/// The same per-display Policy allocation later stored by DisplayContent and PhoneWindowManager.
/// This first constructor segment ends at creation of its UiThread PolicyHandler; gesture and
/// transition registrations still gate installation in DisplayContent.
#[allow(dead_code)]
pub(in crate::window_manager) struct DisplayPolicy {
    display: Weak<DisplayContent>,
    service: Weak<WindowManagerService>,
    context: NativeApplicationContext,
    ui_context: NativeApplicationContext,
    decor_insets: Mutex<DecorInsets>,
    window_layout: Mutex<WindowLayout>,
    // Inward membership in the same display hierarchy; outward leases are made
    // only for calls, so this set cannot retain its owning DisplayContent.
    insets_source_windows_except_ime: Mutex<Vec<Arc<crate::window_manager::window_state::WindowState>>>,
    windows: Mutex<PolicyWindows>,
    global_lock: WindowManagerGlobalLock,
    handler: Handler,
    car_dock_enables_accelerometer: bool,
    desk_dock_enables_accelerometer: bool,
    can_system_bars_be_shown_by_user: bool,
    accessibility_manager: Option<AccessibilityManager>,
    awake: AtomicBool,
    screen_on_early: AtomicBool,
    screen_on_fully: AtomicBool,
    keyguard_draw_complete: AtomicBool,
    window_manager_draw_complete: AtomicBool,
    screen_on_listener: Mutex<Option<Arc<dyn ScreenOnListener>>>,
    system_gestures: Mutex<Option<Weak<SystemGesturesPointerEventListener>>>,
    app_transition_listener: Mutex<Option<Arc<DisplayPolicyAppTransitionListener>>>,
    immersive_mode_confirmation: Mutex<Option<ImmersiveModeConfirmation>>,
    screenshot_helper: Mutex<Option<ScreenshotHelper>>,
    has_status_bar: AtomicBool,
    has_navigation_bar: AtomicBool,
    dock_mode: AtomicI32,
    hdmi_plugged: AtomicBool,
    persistent_vr_mode_enabled: AtomicBool,
    lid_state: AtomicI32,
    refresh_rate_policy: Mutex<Option<Arc<RefreshRatePolicy>>>,
    pointer_location_view: Mutex<Option<Arc<native_framework::native_view::View>>>,
    gesture_settings_observer: Mutex<Option<Arc<GestureNavigationSettingsObserver>>>,
    force_nav_settings_observer: Mutex<Option<Arc<ForceShowNavBarSettingsObserver>>>,
    force_show_navigation_bar_enabled: AtomicBool,
    current_user_resources: Mutex<Option<Resources>>,
    nav_bar_opacity_mode: AtomicI32,
    left_gesture_inset: AtomicI32,
    right_gesture_inset: AtomicI32,
    navigation_bar_always_show_on_side_gesture: AtomicBool,
    remote_insets_controller_controls_system_bars: AtomicBool,
    navigation_bar_can_move: AtomicBool,
    should_attach_nav_bar_to_app_during_transition: AtomicBool,
    post_layout: Mutex<PostLayoutState>,
    system_bars: Mutex<SystemBarState>,
    service_acquire_lock: Arc<native_monitor_client::Monitor>,
    status_bar_internal: Arc<Mutex<Option<StatusBarManagerInternal>>>,
}

// The posted transition Runnables use DisplayPolicy's same acquisition monitor and
// nullable cache, not an independent LocalService lookup/cache in the listener.
pub(super) fn cached_status_bar_manager_internal(
    monitor: &native_monitor_client::Monitor,
    slot: &Mutex<Option<StatusBarManagerInternal>>,
) -> Option<StatusBarManagerInternal> {
    let _monitor = monitor.enter();
    if slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_none() {
        let service = crate::native_statusbar::internal::get();
        let retired = std::mem::replace(&mut *slot.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), service);
        drop(retired);
    }
    slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
}

struct DisplayPolicyHandler {
    owner: Mutex<Weak<DisplayPolicy>>,
}
impl native_framework::native_handler_runtime_owner::RustMessageDispatcher for DisplayPolicyHandler {
    fn class_name(&self) -> &'static str { "com.android.server.wm.DisplayPolicy$PolicyHandler" }
    unsafe fn handle_message(&self, raw: *const std::ffi::c_void)
        -> Result<(), native_framework::native_handler_runtime_owner::CallbackFailure> {
        let owner = self.owner.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .upgrade().expect("queued PolicyHandler retains the same DisplayPolicy");
        let message = native_framework::native_message_client::Message::from_borrowed(raw);
        owner.handle_pointer_location_message(message.scalars().what).map_err(|failure|
            native_framework::native_handler_runtime_owner::CallbackFailure::from_owned_runtime_handle(
                failure.into_owned_handle()))
    }
}

#[derive(Default)]
struct PostLayoutState {
    showing_dream: bool,
    last_showing_dream: bool,
    dreaming_lockscreen: bool,
    allow_lockscreen_when_on: bool,
}

#[derive(Default)]
struct PolicyWindows {
    // Original resident members retain the same window allocation. Complete
    // dynamic ancestor roots belong to escaping reads/queued work, not this
    // Display-owned Policy -> window inward relationship.
    status_bar: Option<Arc<crate::window_manager::window_state::WindowState>>,
    navigation_bar: Option<Arc<crate::window_manager::window_state::WindowState>>,
    notification_shade: Option<Arc<crate::window_manager::window_state::WindowState>>,
    focused_window: Option<Arc<crate::window_manager::window_state::WindowState>>,
    last_focused_window: Option<Arc<crate::window_manager::window_state::WindowState>>,
    top_fullscreen_opaque_window: Option<Arc<crate::window_manager::window_state::WindowState>>,
    system_ui_controlling_window: Option<Arc<crate::window_manager::window_state::WindowState>>,
    gesture_hosts: [Option<Arc<crate::window_manager::window_state::WindowState>>; 4],
}

struct SystemBarState {
    force_show: bool,
    force_consume: bool,
    top_is_fullscreen: bool,
    immersive: bool,
    pending_panic_uptime: i64,
    relaunching_color_apps: Arc<ResidentObjects>,
    nav_color_candidate: Option<Arc<crate::window_manager::window_state::WindowState>>,
    nav_background_window: Option<Arc<crate::window_manager::window_state::WindowState>>,
    status_background_windows: Vec<Arc<crate::window_manager::window_state::WindowState>>,
    freeform_overlaps_nav_bar: bool,
    navigation_bar_position: i32,
    status_appearance_regions: Vec<Arc<AppearanceRegion>>,
    letterbox_details: Vec<Arc<LetterboxDetails>>,
    last_disable_flags: i32,
    last_appearance: i32,
    last_behavior: i32,
    last_requested_visible_types: i32,
    focused_app: Option<Vec<u16>>,
    last_focus_fullscreen: bool,
    last_status_regions: Option<crate::native_statusbar::internal::ReferenceArray<AppearanceRegion>>,
    last_letterbox_details: Option<crate::native_statusbar::internal::ReferenceArray<LetterboxDetails>>,
    status_color_checked_bounds: Rect,
    status_background_checked_bounds: Rect,
    system_bar_color_apps: Arc<ResidentObjects>,
}
impl Default for SystemBarState {
    fn default() -> Self {
        Self { force_show: false, force_consume: false, top_is_fullscreen: false,
            immersive: false, pending_panic_uptime: 0, relaunching_color_apps: ResidentObjects::new(),
            nav_color_candidate: None, nav_background_window: None, status_background_windows: Vec::new(),
            freeform_overlaps_nav_bar: false, navigation_bar_position: 4,
            status_appearance_regions: Vec::new(), letterbox_details: Vec::new(),
            last_disable_flags: 0, last_appearance: 0, last_behavior: 0,
            last_requested_visible_types: !8, focused_app: None, last_focus_fullscreen: false,
            last_status_regions: None, last_letterbox_details: None,
            status_color_checked_bounds: Rect::default(), status_background_checked_bounds: Rect::default(),
            system_bar_color_apps: ResidentObjects::new() }
    }
}

struct StatusBarCallRoots {
    policy: Arc<DisplayPolicy>,
    _display: Arc<DisplayContent>,
    _service: Arc<WindowManagerService>,
}
type StatusBarCall = Box<dyn FnOnce(&StatusBarManagerInternal) -> Result<(), CallbackFailure> + Send>;
struct StatusBarCallDispatcher {
    callback: Mutex<Option<StatusBarCall>>,
    roots: Arc<StatusBarCallRoots>,
    token: CallbackToken,
    // Native declaration of this actual lambda Runnable, not a Java synthetic class guess.
    declaration_name: Vec<u16>,
}
impl native_framework::native_message::RustMessageCallback for StatusBarCallDispatcher {
    fn identity(&self) -> CallbackToken { self.token }
    fn class_name_utf16(&self) -> Option<Vec<u16>> { Some(self.declaration_name.clone()) }
    unsafe fn run(&self) -> Result<(), CallbackFailure> {
        let callback = self.callback.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .take().expect("one dispatch of the original posted Runnable");
        let status = self.roots.policy.status_bar_manager_internal();
        let result = match status { Some(status) => callback(&status), None => Ok(()) };
        result
    }
}

impl DefaultDisplayPolicy for DisplayPolicy {
    fn set_awake(&self, value: bool) -> Result<(), CallbackFailure> {
        self.global_lock.with_lock(|| {
            if value == self.awake.load(Ordering::SeqCst) { return Ok(()); }
            self.awake.store(value, Ordering::SeqCst);
            let display = self.display.upgrade().ok_or_else(|| CallbackFailure::new(io::Error::new(
                io::ErrorKind::BrokenPipe, "DisplayPolicy display retired during setAwake")))?;
            if display.display_id_for_root() != 0 { return Ok(()); }
            let service = self.service.upgrade().ok_or_else(|| CallbackFailure::new(io::Error::new(
                io::ErrorKind::BrokenPipe, "DisplayPolicy WMS retired during setAwake")))?;
            service.activity_task_manager_for_display_window_settings()
                .map_err(CallbackFailure::new)?.update_defer_transition_for_aod(value)
        })
    }

    fn screen_on_listener(&self) -> Option<Arc<dyn ScreenOnListener>> {
        self.screen_on_listener.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    fn screen_turning_on(&self, listener: Option<Arc<dyn ScreenOnListener>>) {
        self.global_lock.with_lock(|| {
            self.screen_on_early.store(true, Ordering::SeqCst);
            self.screen_on_fully.store(false, Ordering::SeqCst);
            self.keyguard_draw_complete.store(false, Ordering::SeqCst);
            self.window_manager_draw_complete.store(false, Ordering::SeqCst);
            let previous = std::mem::replace(&mut *self.screen_on_listener.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner), listener);
            // No provider destructor runs under a non-reentrant Rust field borrow.
            drop(previous);
        });
    }

    fn screen_turned_off(&self) {
        self.global_lock.with_lock(|| {
            self.screen_on_early.store(false, Ordering::SeqCst);
            self.screen_on_fully.store(false, Ordering::SeqCst);
            self.keyguard_draw_complete.store(false, Ordering::SeqCst);
            self.window_manager_draw_complete.store(false, Ordering::SeqCst);
            let retired = self.screen_on_listener.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).take();
            drop(retired);
        });
    }

    fn finish_keyguard_drawn(&self) -> bool {
        self.global_lock.with_lock(|| {
            if !self.screen_on_early.load(Ordering::SeqCst)
                || self.keyguard_draw_complete.load(Ordering::SeqCst) { return false; }
            self.keyguard_draw_complete.store(true, Ordering::SeqCst);
            self.window_manager_draw_complete.store(false, Ordering::SeqCst);
            true
        })
    }

    fn finish_windows_drawn(&self) -> bool {
        self.global_lock.with_lock(|| {
            if !self.screen_on_early.load(Ordering::SeqCst)
                || self.window_manager_draw_complete.load(Ordering::SeqCst) { return false; }
            self.window_manager_draw_complete.store(true, Ordering::SeqCst);
            true
        })
    }

    fn finish_screen_turning_on(&self) -> Result<bool, CallbackFailure> {
        self.global_lock.with_lock(|| {
            let log = native_framework::native_protolog_owner::wm_debug_screen_on_enabled();
            if log {
                // Original generated hash/mask 1865125884/1023 and field evaluation order.
                let values = [self.awake.load(Ordering::SeqCst),
                    self.screen_on_early.load(Ordering::SeqCst), self.screen_on_fully.load(Ordering::SeqCst),
                    self.keyguard_draw_complete.load(Ordering::SeqCst),
                    self.window_manager_draw_complete.load(Ordering::SeqCst)];
                native_framework::native_protolog_owner::debug_wm_screen_on_bools(1865125884, &values)?;
            }
            if self.screen_on_fully.load(Ordering::SeqCst)
                || !self.screen_on_early.load(Ordering::SeqCst)
                || !self.window_manager_draw_complete.load(Ordering::SeqCst)
                || (self.awake.load(Ordering::SeqCst) && !self.keyguard_draw_complete.load(Ordering::SeqCst)) {
                return Ok(false);
            }
            if native_framework::native_protolog_owner::wm_debug_screen_on_enabled() {
                native_framework::native_protolog_owner::info_wm_screen_on(1140424002)?;
            }
            let previous = self.screen_on_listener.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).take();
            drop(previous);
            self.screen_on_fully.store(true, Ordering::SeqCst);
            Ok(true)
        })
    }

    fn set_lid_state(&self, lid_state: i32) {
        self.lid_state.store(lid_state, Ordering::SeqCst);
    }

    fn lid_state(&self) -> i32 { self.lid_state.load(Ordering::SeqCst) }

    fn is_awake(&self) -> bool { self.awake.load(Ordering::SeqCst) }

    fn is_screen_on_early(&self) -> bool { DisplayPolicy::is_screen_on_early(self) }

    fn is_screen_on_fully(&self) -> bool { self.screen_on_fully.load(Ordering::SeqCst) }

    fn is_keyguard_draw_complete(&self) -> bool {
        self.keyguard_draw_complete.load(Ordering::SeqCst)
    }

    fn set_dock_mode(&self, dock_mode: i32) {
        self.dock_mode.store(dock_mode, Ordering::SeqCst);
    }

    fn set_hdmi_plugged(&self, plugged: bool, force: bool) -> Result<(), CallbackFailure> {
        if !force && self.hdmi_plugged.load(Ordering::SeqCst) == plugged {
            return Ok(());
        }
        // The original field write precedes rotation and broadcast. A failure after this
        // assignment leaves the new state retained; it is not rolled back.
        self.hdmi_plugged.store(plugged, Ordering::SeqCst);
        let service = self.service.upgrade().ok_or_else(|| CallbackFailure::new(io::Error::new(
            io::ErrorKind::Other, "WMS released during HDMI update")))?;
        service.update_rotation(true, true)?;
        let mut intent = Intent::with_action("android.intent.action.HDMI_PLUGGED");
        intent.add_flags(FLAG_RECEIVER_REGISTERED_ONLY_BEFORE_BOOT);
        intent.extra_hdmi_plugged_state = Some(plugged);
        service.system_thread_for_display_policy().send_sticky_broadcast_in_context(
            &self.context, intent, -1).map_err(|error| error.into_callback_failure())?;
        Ok(())
    }
}

impl DisplayPolicy {
    pub(in crate::window_manager) fn on_power_key_down(self: &Arc<Self>, screen_on: bool) -> Result<(), CallbackFailure> {
        const DISABLE_NAVIGATION: i32 = 0x0020_0000 | 0x0040_0000 | 0x0100_0000;
        let (immersive, disabled) = {
            let bars = self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (bars.immersive, bars.last_disable_flags)
        };
        let confirmation = self.immersive_mode_confirmation.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let now = native_framework::native_system_clock_client::elapsed_realtime();
        if !confirmation.on_power_key_down(screen_on, now, immersive,
            disabled & DISABLE_NAVIGATION == DISABLE_NAVIGATION) {
            return Ok(());
        }
        let owner = Arc::downgrade(self);
        HandlerExecutor::new(&self.handler).execute_fallible(move || {
            let Some(owner) = owner.upgrade() else { return Ok(()); };
            owner.global_lock.with_lock(|| {
                let service = owner.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if service.policy_for_display_content().map_err(CallbackFailure::new)?.is_user_setup_complete()? {
                    owner.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .pending_panic_uptime = native_framework::native_handler_runtime::uptime_millis() as i64;
                    owner.update_system_bar_attributes()?;
                }
                Ok(())
            })
        }).map_err(CallbackFailure::new)
    }

    /// Original getSystemUiContext, retaining the constructor-selected SAME per-display Context.
    pub(in crate::window_manager) fn system_ui_context(&self) -> NativeApplicationContext { self.ui_context.clone() }

    pub(in crate::window_manager) fn task_animation_background_color(&self) -> Result<i32, CallbackFailure> {
        fn resource_failure(mut error: native_framework::native_system_resources_client::ResourceReadError)
            -> CallbackFailure {
            match error.original.take() {
                Some(original) => native_framework::native_binder_death::failure::status_to_callback_failure(
                    binder::Status::from(binder::StatusCode::UNKNOWN_ERROR).with_local_exception(original)),
                None => CallbackFailure::new(error),
            }
        }
        // Original getTaskAnimationBackgroundColor evaluates the fallback even
        // when a custom TaskTransitionSpec later supplies a nonzero color.
        let resources = self.ui_context.context_resources().map_err(resource_failure)?;
        let theme = self.ui_context.get_theme_classified()?;
        Ok(resources.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .color_with_theme(native_framework::native_system_resources_client::styleables::OVERVIEW_BACKGROUND, Some(&theme))
            .map_err(resource_failure)? as i32)
    }
    pub(in crate::window_manager) fn snapshot_bar_resources(&self, semi_transparent: u32, needs_scrim: u32)
        -> Result<(u32, bool), CallbackFailure> {
        use native_framework::native_system_resources_client::ResourceReadError;
        let resources = self.ui_context.context_resources().map_err(ResourceReadError::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let theme = self.ui_context.get_theme_classified()?;
        let color = resources.color_with_theme(semi_transparent, Some(&theme))
            .map_err(ResourceReadError::into_callback_failure)?;
        let scrim = resources.boolean(needs_scrim).map_err(ResourceReadError::into_callback_failure)?;
        Ok((color, scrim))
    }
    /// Original selectAnimation. Preview-done for an app that has shown windows
    /// selects R.anim.app_starting_exit.
    pub(in crate::window_manager) fn select_window_animation(&self, window: &crate::window_manager::window_state::WindowState,
        transit: i32) -> Result<i32, CallbackFailure> {
        if native_framework::native_protolog_owner::wm_debug_anim_enabled() {
            let window = window.description_utf16();
            let transit = i64::from(transit).to_string().to_utf16_vec();
            native_framework::native_protolog_owner::info_wm_debug_anim_strings(
                341_360_111, &[Some(&window), Some(&transit)])?;
        }
        if transit == 5 { // TRANSIT_PREVIEW_DONE
            let shown = match window.activity_record()? {
                Some(activity) => activity.first_window_drawn_for_starting_exit()
                    || activity.starting_displayed_for_app_transition(),
                None => false,
            };
            if shown {
                if window.activity_record()?.map_or(false, |activity| activity.activity_type_for_task() == 2) {
                    return Ok(-1); // ANIMATION_NONE
                }
                if native_framework::native_protolog_owner::wm_debug_anim_enabled() {
                    native_framework::native_protolog_owner::info_wm_debug_anim_strings(-1_303_628_829, &[])?;
                }
                return Ok(crate::window_manager::wms_instance::resources::APP_STARTING_EXIT as i32);
            }
        }
        Ok(0) // Original ANIMATION_STYLEABLE, not ANIMATION_NONE.
    }

    pub(in crate::window_manager) fn layout_window(&self, window: &crate::window_manager::window_state::WindowStateReference,
        attached: Option<&crate::window_manager::window_state::WindowStateReference>, display_frames: &Arc<Mutex<DisplayFrames>>)
        -> Result<(), CallbackFailure> {
        if window.skip_layout()? { return Ok(()); }
        let (rotation, cutout_safe) = window.layout_display_geometry(display_frames)?;
        let original = native_framework::native_window_manager_layout_params::WindowAttributesReference
            ::from_attributes(window.attributes.clone());
        let attributes = original.for_rotation(rotation)?;
        TMP_CLIENT_FRAMES.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .attached_frame = attached.map(|parent| parent.frame_for_policy());
        let trusted = attributes.same_instance(&original);
        let (requested_width, requested_height) = if trusted { window.requested_size_for_layout() } else { (-1, -1) };
        let state = window.insets_state(false)?;
        let bounds = window.bounds_for_window()?;
        let mode = window.windowing_mode_for_policy()?;
        let visible = window.requested_visible_types();
        let scale = window.global_scale_for_layout();
        let output = {
            let mut layout = self.window_layout.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut frames = TMP_CLIENT_FRAMES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let state = state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            layout.compute_frames(attributes.attributes(), &state, cutout_safe, bounds, mode,
                requested_width, requested_height, visible, scale, &mut frames)?;
            frames.clone()
        };
        let (width, height) = window.requested_size_for_layout();
        window.set_frames(&output, width, height)
    }
    /// Original adjustment on the WindowState's copied mAttrs, before WMS
    /// sanitizes the distinct caller LayoutParams and publishes an InputChannel.
    pub(in crate::window_manager) fn adjust_window_attributes_for_add(&self,
        window: &crate::window_manager::window_state::WindowStateReference,
        attributes: &native_framework::native_window_manager_layout_params::WindowAttributes)
        -> Result<(), CallbackFailure> {
        let kind = attributes.window_type.load(Ordering::Relaxed);
        match kind {
            2006 | 2015 => {
                attributes.flags.fetch_or(8 | 16, Ordering::Relaxed);
                attributes.flags.fetch_and(!0x0004_0000, Ordering::Relaxed);
            }
            2013 => attributes.layout_in_display_cutout_mode.store(3, Ordering::Relaxed),
            2005 => {
                let timeout = attributes.hide_timeout_milliseconds.load(Ordering::Relaxed);
                if !(0..=3500).contains(&timeout) {
                    attributes.hide_timeout_milliseconds.store(3500, Ordering::Relaxed);
                }
                return Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
                    "Toast accessibility recommended-timeout getter is not paired")));
            }
            1 => {
                if attributes.is_fullscreen() && window.token.as_activity_record()
                    .map(|activity| activity.occludes_parent_for_visibility(true)).transpose()?.unwrap_or(false)
                    && window.attributes.private_flags.load(Ordering::Relaxed) & (1 << 17) != 0
                    && attributes.fit_insets_types.load(Ordering::Relaxed) != 0 {
                    // The original IAE includes the full LayoutParams.toString;
                    // do not fabricate a partial Debug/string replacement.
                    return Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
                        "Main-window illegal fit-insets LayoutParams formatter is not paired")));
                }
            }
            _ => {}
        }
        if crate::window_manager::session::is_system_alert_window_type(kind) {
            let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let opacity = service.maximum_obscuring_opacity_for_window();
            let alpha = *attributes.alpha.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if alpha > opacity
                && attributes.flags.load(Ordering::Relaxed) & 16 != 0
                && attributes.private_flags.load(Ordering::Relaxed) & (1 << 29) == 0 {
                // Original String.format/Slog is evaluated before either alpha
                // field changes. Its positive alert-window producer is outside
                // the selected application-window cohort, not a false guard.
                return Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
                    "Alert-window opacity String.format/Slog suffix is not paired")));
            }
        }
        if !window.session.can_set_unrestricted_gesture_exclusion {
            attributes.private_flags.fetch_and(!(1 << 5), Ordering::Relaxed);
        }
        if let Some(provider) = window.controllable_inset_provider_for_policy() {
            let source = provider.source();
            let source_rounded = unsafe {
                native_framework::native_insets_source::source_rounded_corner_frame(source.as_handle())
            };
            if source_rounded != attributes.insets_rounded_corner_frame.load(Ordering::Relaxed) {
                unsafe { native_framework::native_insets_source::source_set_rounded_corner_frame(
                    provider.source().as_handle(),
                    attributes.insets_rounded_corner_frame.load(Ordering::Relaxed)) };
            }
        }
        Ok(())
    }

    /// Original permissions and live per-display singleton checks. Root's
    /// copied mAttrs is not used here: validation consumes the original caller.
    pub(in crate::window_manager) fn validate_adding_window(&self,
        attributes: &native_framework::native_window_manager_layout_params::WindowAttributes,
        calling_pid: i32, calling_uid: i32) -> Result<i32, CallbackFailure> {
        let enforce = |permission: &str| self.context.enforce_permission(permission,
            calling_pid, calling_uid, Some("DisplayPolicy"))
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure);
        if attributes.private_flags.load(Ordering::Relaxed) & (1 << 29) != 0 {
            enforce("android.permission.INTERNAL_SYSTEM_WINDOW")?;
        }
        if attributes.private_flags.load(Ordering::Relaxed) & i32::MIN != 0 {
            return Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
                "ATMS enforceTaskPermission for intercept-global-drag is not paired")));
        }
        let caller_recents = || -> Result<bool, CallbackFailure> {
            self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .activity_task_manager_for_display_window_settings().map_err(CallbackFailure::new)?
                .is_caller_recents(calling_uid).map_err(CallbackFailure::new)
        };
        let kind = attributes.window_type.load(Ordering::Relaxed);
        match kind {
            2000 | 2019 | 2040 => {
                enforce("android.permission.STATUS_BAR_SERVICE")?;
                let window = {
                    let fields = self.windows.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    match kind {
                        2000 => fields.status_bar.clone(), 2019 => fields.navigation_bar.clone(),
                        _ => fields.notification_shade.clone(),
                    }
                };
                if window.map_or(false,|window| window.is_alive()) { return Ok(-7); }
            }
            2024 => {
                if !caller_recents()? { enforce("android.permission.STATUS_BAR_SERVICE")?; }
            }
            2041 | 2017 | 2033 => enforce("android.permission.STATUS_BAR_SERVICE")?,
            2001 => return Ok(-10),
            _ => {}
        }
        let has_providers = attributes.provided_insets.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).is_some();
        if has_providers && !caller_recents()? { enforce("android.permission.STATUS_BAR_SERVICE")?; }
        Ok(0)
    }

    /// Original getImeSourceFrameProvider lambda, capturing this same Policy.
    /// InsetsSourceProvider supplies its real WindowState and mutable source Rect.
    pub(in crate::window_manager) fn ime_source_frame(&self, rotation: i32,
        window: &crate::window_manager::window_state::WindowStateReference, frame: &mut Rect)
        -> Result<i32, CallbackFailure> {
        let navigation = self.navigation_bar();
        let bottom = if let Some(navigation) = navigation {
            let attributes = native_framework::native_window_manager_layout_params::WindowAttributesReference
                ::from_attributes(navigation.attributes.clone()).for_rotation(rotation)?;
            !matches!(attributes.attributes().gravity.load(Ordering::Relaxed), 3 | 5)
        } else { false };
        if bottom {
            let mut overlap = *frame;
            // Re-read the same member at the original second mNavigationBar access.
            let navigation = self.navigation_bar().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            overlap.intersect_unchecked(navigation.frame_for_policy());
            let insets = window.given_content_insets_for_ime();
            frame.inset([insets.left, insets.top, insets.right, insets.bottom]);
            frame.union(overlap);
        } else {
            let insets = window.given_content_insets_for_ime();
            frame.inset([insets.left, insets.top, insets.right, insets.bottom]);
        }
        Ok(0)
    }
    /// Original addWindowLw. Provider callbacks retain array indexes and read
    /// the latest LayoutParams for the layout rotation when invoked.
    pub(in crate::window_manager) fn add_window(&self, window: &crate::window_manager::window_state::WindowStateReference,
        attributes: &native_framework::native_window_manager_layout_params::WindowAttributes)
        -> Result<(), CallbackFailure> {
        let previous = {
            let mut windows = self.windows.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match attributes.window_type.load(Ordering::Relaxed) {
                2040 => windows.notification_shade.replace(window.window.clone()),
                2000 => windows.status_bar.replace(window.window.clone()),
                2019 => windows.navigation_bar.replace(window.window.clone()),
                _ => None,
            }
        };
        drop(previous);
        let providers = attributes.provided_insets.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(providers) = providers {
            use crate::window_manager::insets_state_controller::FrameProvider;
            let count = providers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
            for index in (0..count).rev() {
                let provider = providers.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .get(index).cloned().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let overrides = provider.insets_size_overrides();
                let overrides = if let Some(overrides) = overrides {
                    let mut callbacks = std::collections::BTreeMap::new();
                    let count = overrides.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
                    for override_index in (0..count).rev() {
                        let value = overrides.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                            .get(override_index).cloned()
                            .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?
                            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                        callbacks.insert(value.window_type,
                            FrameProvider::Window { index, override_index: Some(override_index) });
                    }
                    Some(callbacks)
                } else { None };
                let display = self.display.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                display.insets_state_controller_for_policy().map_err(crate::window_manager::display_area::ordering_failure)?
                    .get_or_create_source_provider(provider.id(), provider.source_type())
                    .set_window_container(Some(window),
                        Some(FrameProvider::Window { index, override_index: None }), overrides)?;
                let mut windows = self.insets_source_windows_except_ime.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if !windows.iter().any(|value| Arc::ptr_eq(value, &window.window)) {
                    let hash = window.original_identity_hash_code_for_policy();
                    let position = windows.iter().position(|value|
                        value.original_identity_hash_code_for_policy() > hash).unwrap_or(windows.len());
                    windows.insert(position, window.window.clone());
                }
            }
        }
        Ok(())
    }

    pub(in crate::window_manager) fn set_drop_input_mode_policy(&self, window: &crate::window_manager::window_state::WindowState,
        attributes: &native_framework::native_window_manager_layout_params::WindowAttributes)
        -> Result<(), CallbackFailure> {
        if attributes.window_type.load(Ordering::Relaxed) == 2005
            && attributes.private_flags.load(Ordering::Relaxed) & (1 << 29) == 0 {
            let _ = window;
            return Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
                "Toast same-surface drop-input transaction receiver is not paired")));
        }
        Ok(())
    }

    /// Original focusChangedLw commits both window fields before the default-display
    /// PhoneWindowManager callback and the system-bar update. Old native roots retire
    /// outside the member guard, including when the following callback throws.
    pub(in crate::window_manager) fn focus_changed(&self,
        last_focus: Option<crate::window_manager::window_state::WindowStateReference>,
        new_focus: Option<crate::window_manager::window_state::WindowStateReference>)
        -> Result<(), CallbackFailure> {
        let retired = {
            let mut fields = self.windows.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (std::mem::replace(&mut fields.focused_window, new_focus.as_ref().map(|window| window.window.clone())),
                std::mem::replace(&mut fields.last_focused_window, last_focus.as_ref().map(|window| window.window.clone())))
        };
        drop(retired);
        let display = self.display.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if display.display_id_for_root() == 0 {
            self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .policy_for_display_content().map_err(CallbackFailure::new)?
                .on_default_display_focus_changed(new_focus.as_ref().map(|window|
                    window.window.as_ref() as &dyn crate::native_phone_window_manager::PolicyWindowState));
        }
        self.update_system_bar_attributes()
    }

    pub(in crate::window_manager) fn status_bar_manager_internal(&self) -> Option<StatusBarManagerInternal> {
        cached_status_bar_manager_internal(&self.service_acquire_lock, &self.status_bar_internal)
    }
    pub(in crate::window_manager) fn notification_shade(&self) -> Option<crate::window_manager::window_state::WindowStateReference> {
        let window = self.windows.lock().unwrap_or_else(std::sync::PoisonError::into_inner).notification_shade.clone();
        window.map(|window| window.reference())
    }

    pub(in crate::window_manager) fn on_user_activity_event_touch(&self) -> Result<(), CallbackFailure> {
        if self.awake.load(Ordering::SeqCst) {
            return Ok(());
        }
        let shade = self.windows.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .notification_shade.clone();
        let process = shade.and_then(|window| window.process());
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        service.activity_task_manager_for_display_window_settings().map_err(CallbackFailure::new)?
            .set_process_animating_while_dozing(process.as_ref())
    }

    pub(in crate::window_manager) fn status_bar_window(&self) -> Option<crate::window_manager::window_state::WindowStateReference> {
        let window = self.windows.lock().unwrap_or_else(std::sync::PoisonError::into_inner).status_bar.clone();
        window.map(|window| window.reference())
    }
    pub(in crate::window_manager) fn navigation_bar(&self) -> Option<crate::window_manager::window_state::WindowStateReference> {
        let window = self.windows.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .navigation_bar.clone();
        window.map(|window| window.reference())
    }
    pub(in crate::window_manager) fn navigation_bar_can_move(&self) -> bool {
        self.navigation_bar_can_move.load(Ordering::SeqCst)
    }
    pub(in crate::window_manager) fn top_fullscreen_opaque_window(&self) -> Option<crate::window_manager::window_state::WindowStateReference> {
        let window = self.windows.lock().unwrap_or_else(std::sync::PoisonError::into_inner).top_fullscreen_opaque_window.clone();
        window.map(|window| window.reference())
    }

    pub(in crate::window_manager) fn is_immersive_mode(&self) -> bool {
        self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner).immersive
    }
    pub(in crate::window_manager) fn are_system_bars_forced_shown(&self) -> bool {
        self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner).force_show
    }
    pub(in crate::window_manager) fn are_system_bars_forced_consumed(&self) -> bool {
        self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner).force_consume
    }
    pub(in crate::window_manager) fn force_show_navigation_bar_enabled(&self) -> bool {
        self.force_show_navigation_bar_enabled.load(Ordering::Relaxed)
    }
    pub(in crate::window_manager) fn remote_insets_controller_controls_system_bars(&self) -> bool {
        self.remote_insets_controller_controls_system_bars.load(Ordering::Relaxed)
    }
    pub(in crate::window_manager) fn top_app_hides_system_bar(&self, types: i32) -> bool {
        let top = self.top_fullscreen_opaque_window();
        let Some(top) = top else { return false; };
        if self.are_system_bars_forced_shown() { return false; }
        !top.is_requested_visible(types)
    }

    /// Same original addRelaunchingApp condition and short circuit. The actual
    /// native startRelaunching producer remains at its existing unpaired boundary.
    pub(in crate::window_manager) fn add_relaunching_app(&self, app: &crate::window_manager::activity_record::ActivityRecord)
        -> Result<(), CallbackFailure> {
        let colors = self.system_bar_color_apps_for_policy();
        let value = Self::color_app_value(app);
        if unsafe { colors.contains(Some(&value)) }? && !app.has_starting_window()? {
            let relaunching = self.relaunching_color_apps_for_policy();
            let _ = unsafe { relaunching.add(Some(&value)) }?;
        }
        Ok(())
    }
    /// Original remove precedes the independent isEmpty even when it returns
    /// false; the bitwise & is intentional. No set/field guard spans callbacks.
    pub(in crate::window_manager) fn remove_relaunching_app(&self, app: &crate::window_manager::activity_record::ActivityRecord)
        -> Result<(), CallbackFailure> {
        let relaunching = self.relaunching_color_apps_for_policy();
        let value = Self::color_app_value(app);
        let removed = unsafe { relaunching.remove(Some(&value)) }?;
        let empty = self.relaunching_color_apps_for_policy().is_empty();
        if removed & empty { self.update_system_bar_attributes()?; }
        Ok(())
    }

    fn system_bar_color_apps_for_policy(&self) -> Arc<ResidentObjects> {
        let bars = self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        bars.system_bar_color_apps.clone()
    }
    fn relaunching_color_apps_for_policy(&self) -> Arc<ResidentObjects> {
        let bars = self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        bars.relaunching_color_apps.clone()
    }

    fn color_app_value(app: &crate::window_manager::activity_record::ActivityRecord) -> ResidentValue {
        // The AR owner issues a real Arc root of this SAME class allocation;
        // identity is that allocation, never the wrapper or its lazy hash.
        unsafe { ResidentValue::new(app.resident_reference_for_policy(),
            app as *const crate::window_manager::activity_record::ActivityRecord as usize,
            hash_policy_activity, equals_policy_activity) }
    }

    pub(in crate::window_manager) fn reset_system_bar_attributes(&self) -> Result<(), CallbackFailure> {
        self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .last_disable_flags = 0;
        self.update_system_bar_attributes()
    }

    pub(in crate::window_manager) fn on_system_ui_settings_changed(&self) -> Result<bool, CallbackFailure> {
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let immersive = self.immersive_mode_confirmation.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref().cloned()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        immersive.on_setting_changed(service.current_user_id_for_snapshot())
    }

    pub(in crate::window_manager) fn update_system_bar_attributes(&self) -> Result<(), CallbackFailure> {
        let mut candidate = {
            let fields = self.windows.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.focused_window.clone().or_else(|| fields.top_fullscreen_opaque_window.clone())
        };
        let mut candidate = candidate.take().map(|window| window.reference());
        let Some(initial) = candidate.as_ref() else { return Ok(()); };
        let confirmation_token = self.immersive_mode_confirmation.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .map(ImmersiveModeConfirmation::window_token)
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let candidate_token = initial.attributes.token.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if candidate_token.as_ref() == Some(&confirmation_token) {
            let shade = self.notification_shade();
            if shade.as_ref().map(|shade| shade.can_receive_keys(false)).transpose()?.unwrap_or(false) {
                candidate = shade;
            } else {
                let last = self.windows.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .last_focused_window.clone();
                let last = last.map(|window| window.reference());
                candidate = if last.as_ref().map(|last| last.can_receive_keys(false)).transpose()?.unwrap_or(false) {
                    last
                } else { self.top_fullscreen_opaque_window() };
            }
        }
        let Some(window) = candidate else { return Ok(()); };
        let retired = self.windows.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .system_ui_controlling_window.replace(window.window.clone());
        drop(retired);
        let display = self.display.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let display_id = display.display_id_for_root();
        let disable_flags = window.disable_flags();
        let opaque = self.update_system_bars(&window, disable_flags)?;
        if !self.relaunching_color_apps_for_policy().is_empty() { return Ok(()); }
        let (nav_candidate, nav_position) = {
            let fields = self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.nav_color_candidate.clone(), fields.navigation_bar_position)
        };
        let nav_candidate = nav_candidate.map(|window| window.reference());
        let nav_color = Self::choose_navigation_color_window(nav_candidate,
            display.input_method_window_for_insets(), nav_position);
        let managed_by_ime = match (nav_color.as_ref(), display.input_method_window_for_insets().as_ref()) {
            (Some(first), Some(second)) => Arc::ptr_eq(&first.window, &second.window), _ => false,
        };
        let appearance = self.update_light_navigation_bar(
            window.attributes.insets_flags.appearance.load(Ordering::Relaxed), nav_color.as_ref())? | opaque;
        let nav_control = if self.top_app_hides_system_bar(2) { self.top_fullscreen_opaque_window() }
            else { Some(window.clone()) };
        let behavior = nav_control.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .attributes.insets_flags.behavior.load(Ordering::Relaxed);
        let focused_app = window.attributes.package_name.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_deref().map(<[u16]>::to_vec);
        let fullscreen = !window.is_requested_visible(1) || !window.is_requested_visible(2);
        let regions = self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .status_appearance_regions.clone();
        let disable_changed = {
            let mut fields = self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.last_disable_flags == disable_flags { false }
            else { fields.last_disable_flags = disable_flags; true }
        };
        if disable_changed {
            let cause = window.description_utf16();
            self.call_status_bar_safely(move |status| status.set_disable_flags(display_id, disable_flags, Some(&cause)))?;
        }
        let requested = window.requested_visible_types();
        let details = self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .letterbox_details.clone();
        let (last_appearance, last_fullscreen, unchanged) = {
            let fields = self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let same_regions = fields.last_status_regions.as_ref().map_or(false, |last| {
                let last = last.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                last.len() == regions.len() && last.iter().zip(&regions)
                    .all(|(first, second)| first.as_ref().is_some_and(|first| first.equals(second)))
            });
            let same_details = fields.last_letterbox_details.as_ref().map_or(false, |last| {
                let last = last.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                last.len() == details.len() && last.iter().zip(&details)
                    .all(|(first, second)| first.as_ref().is_some_and(|first| first.equals(second)))
            });
            (fields.last_appearance, fields.last_focus_fullscreen,
                fields.last_appearance == appearance && fields.last_behavior == behavior
                && fields.last_requested_visible_types == requested && fields.focused_app == focused_app
                && fields.last_focus_fullscreen == fullscreen && same_regions && same_details)
        };
        if unchanged { return Ok(()); }
        if display_id == 0 && last_fullscreen != fullscreen && (last_appearance ^ appearance) & 4 != 0 {
            self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .input_manager_for_display_content().map_err(CallbackFailure::new)?
                .set_system_ui_lights_out(fullscreen || appearance & 4 != 0);
        }
        // Same original toArray results are retained by last-state, the queued
        // callback, StatusBar and RegisterStatusBarResult. No per-hop array copy.
        let regions = Arc::new(Mutex::new(regions.into_iter().map(Some).collect::<Vec<_>>().into_boxed_slice()));
        let details = Arc::new(Mutex::new(details.into_iter().map(Some).collect::<Vec<_>>().into_boxed_slice()));
        let retired = {
            let mut fields = self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.last_appearance = appearance;
            fields.last_behavior = behavior;
            fields.last_requested_visible_types = requested;
            let app = std::mem::replace(&mut fields.focused_app, focused_app.clone());
            fields.last_focus_fullscreen = fullscreen;
            (app, fields.last_status_regions.replace(regions.clone()), fields.last_letterbox_details.replace(details.clone()))
        };
        drop(retired);
        self.call_status_bar_safely(move |status| status.on_system_bar_attributes_changed(
            &crate::native_statusbar::internal::SystemBarAttributesChanged {
                display_id, appearance, appearance_regions: &regions,
                navbar_color_managed_by_ime: managed_by_ime, behavior,
                requested_visible_types: requested, focused_app: focused_app.as_deref(),
                letterbox_details: &details,
            }))
    }

    fn call_status_bar_safely(&self,
        callback: impl FnOnce(&StatusBarManagerInternal) -> Result<(), CallbackFailure> + Send + 'static)
        -> Result<(), CallbackFailure> {
        let display = self.display.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let policy = display.display_policy_for_window_add()?;
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // The real Message.callback owns this same Runnable and its enclosing
        // Policy roots until dispatch/recycle, including rejected post retirement.
        let roots = Arc::new(StatusBarCallRoots { policy, _display: display, _service: service });
        let dispatcher = Arc::new(StatusBarCallDispatcher {
            callback: Mutex::new(Some(Box::new(callback))), roots: roots.clone(),
            token: CallbackToken::new(),
            declaration_name: std::any::type_name::<StatusBarCallDispatcher>().to_utf16_vec(),
        });
        let message = native_framework::native_message::obtain_with_callback(Some(dispatcher));
        // Original Handler.post's false result is ignored. Obtain supplies the
        // actual default what/arg1/arg2/obj; send binds its actual Handler target.
        let result = unsafe {
            // The source is outside the callback allocation, so it still covers the
            // original Runnable's final release RETURN as well as its run method.
            let target = native_framework::native_handler_runtime_owner::handler_with_source_lease(
                self.handler.clone().into_owned_native_handle(),
                native_framework::native_application_abi::SourceLease::Rust(roots.clone()));
            native_framework::native_message::send_to_handler_delayed(message.as_raw(), target, 0)
        };
        result.map(|_| ()).map_err(|failure| unsafe {
            CallbackFailure::from_owned_handle(failure)
        })
    }

    fn choose_navigation_color_window(candidate: Option<crate::window_manager::window_state::WindowStateReference>,
        ime: Option<crate::window_manager::window_state::WindowStateReference>, position: i32)
        -> Option<crate::window_manager::window_state::WindowStateReference> {
        let can_color = ime.as_ref().map_or(false, |ime| ime.is_visible() && position == 4
            && ime.attributes.flags.load(Ordering::Relaxed) & i32::MIN != 0);
        if !can_color { return candidate; }
        if let Some(candidate) = candidate.as_ref() {
            if candidate.is_dimming() {
                let flags = candidate.attributes.flags.load(Ordering::Relaxed) & (8 | 0x20000);
                if flags != 0 { return Some(candidate.clone()); }
            }
        }
        ime
    }

    fn update_light_navigation_bar(&self, mut appearance: i32,
        window: Option<&crate::window_manager::window_state::WindowStateReference>) -> Result<i32, CallbackFailure> {
        let Some(window) = window else { return Ok(appearance & !16); };
        let state = window.insets_state(false)?;
        let count = state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).source_size();
        let mut allowed = false;
        for index in (0..count).rev() {
            let source = state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).source_at(index);
            let handle = source.as_handle();
            if source.source_type() & 2 == 0
                || !unsafe { native_framework::native_insets_source::source_is_visible(handle) } { continue; }
            let [left, top, right, bottom] = unsafe { native_framework::native_insets_source::source_frame(handle) };
            if Rect::intersects(window.frame_for_policy(), Rect { left, top, right, bottom }) { allowed = true; break; }
        }
        appearance &= !16;
        if allowed { appearance |= window.attributes.insets_flags.appearance.load(Ordering::Relaxed) & 16; }
        Ok(appearance)
    }

    fn update_system_bars(&self, window: &crate::window_manager::window_state::WindowStateReference, disable_flags: i32)
        -> Result<i32, CallbackFailure> {
        let display = self.display.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let roots = display.default_task_display_area().map_err(crate::window_manager::display_area::ordering_failure)?.root_tasks_top_down()?;
        let mut adjacent = false;
        for task in &roots {
            if task.is_visible_for_system_bars()? && task.clone().top_leaf_task_for_launch()?.adjacent_task_for_system_bars()?.is_some() {
                adjacent = true; break;
            }
        }
        let mut freeform = false;
        for task in roots {
            if task.windowing_mode_for_launch()? == 5 { freeform = task.is_visible_for_system_bars()?; break; }
        }
        self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner).force_show = adjacent || freeform;
        let insets = display.insets_policy_for_window()?;
        let consume = adjacent || freeform || insets.remote_controls_system_bars(Some(window))?
            || insets.forces_showing_navigation_bars(Some(window))?;
        self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner).force_consume = consume;
        insets.update_bar_control_target(Some(window.clone()))?;
        let hides_status = self.top_app_hides_system_bar(1);
        if self.status_bar_window().is_some() {
            if let Some(status) = self.status_bar_manager_internal() { status.set_top_app_hides_status_bar(hides_status)?; }
        }
        let fullscreen = hides_status && self.notification_shade().map_or(true, |shade| !shade.is_visible());
        self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner).top_is_fullscreen = fullscreen;
        let mut appearance = self.configure_status_bar_opacity(3)?;
        appearance = self.configure_navigation_bar_opacity(appearance, adjacent, freeform)?;
        let immersive = !self.notification_shade().as_ref().map_or(false, |shade| Arc::ptr_eq(&shade.window, &window.window))
            && window.activity_type_for_policy()? != 5 && insets.has_hidden_sources(2)?;
        let was_immersive = self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner).immersive;
        if was_immersive != immersive {
            self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner).immersive = immersive;
            let confirmation = self.immersive_mode_confirmation.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let root = window.display()?.map(|display| display.root_display_area_feature_id())
                .transpose()?.unwrap_or(-1);
            let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let user_setup_complete = service.policy_for_display_content()
                .map_err(CallbackFailure::new)?.is_user_setup_complete()?;
            const DISABLE_NAVIGATION_BUTTONS: i32 = 0x0020_0000 | 0x0040_0000 | 0x0100_0000;
            let nav_bar_empty = disable_flags & DISABLE_NAVIGATION_BUTTONS == DISABLE_NAVIGATION_BUTTONS;
            confirmation.immersive_mode_changed(root, immersive, user_setup_complete, nav_bar_empty)?;
        }
        let hide_nav = !window.is_requested_visible(2);
        let now = native_framework::native_handler_runtime::uptime_millis() as i64;
        let panic_time = self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pending_panic_uptime;
        let pending = panic_time != 0 && now.wrapping_sub(panic_time) <= 30_000;
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let default_display = service.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?
            .default_display_content().map_err(crate::window_manager::display_area::ordering_failure)?;
        let default_policy = default_display.display_policy_for_window_add()?;
        if pending && hide_nav && immersive && default_policy.is_keyguard_draw_complete() {
            self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pending_panic_uptime = 0;
            if disable_flags & (0x00200000 | 0x00400000 | 0x01000000) != (0x00200000 | 0x00400000 | 0x01000000) {
                return Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
                    "InsetsPolicy panic showTransient positive receiver is not paired")));
            }
        }
        Ok(appearance)
    }

    fn draws_bar_background(window: Option<&crate::window_manager::window_state::WindowStateReference>) -> bool {
        window.map_or(true, |window| window.attributes.flags.load(Ordering::Relaxed) & i32::MIN != 0
            || window.attributes.private_flags.load(Ordering::Relaxed) & (1 << 15) != 0)
    }
    fn fully_transparent_allowed(&self, window: Option<&crate::window_manager::window_state::WindowStateReference>, kind: i32)
        -> Result<bool, CallbackFailure> {
        let Some(window) = window else { return Ok(true); };
        window.is_fully_transparent_bar_allowed(self.bar_content_frame_for_window(window, kind)?)
    }
    fn bar_content_frame_for_window(&self, window: &crate::window_manager::window_state::WindowStateReference, kind: i32)
        -> Result<Rect, CallbackFailure> {
        let display = self.display.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let (state, df, cutout_safe) = window.bar_display_geometry(&display.display_frames_for_policy()?)?;
        let waterfall = state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).display_cutout()
            .map(|cutout| cutout.waterfall_insets()).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut safe = cutout_safe;
        let mut out = Rect::default();
        let count = state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).source_size();
        for index in (0..count).rev() {
            let source = state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).source_at(index);
            if source.source_type() != kind { continue; }
            if kind == 1 {
                safe = cutout_safe;
                let insets = source.calculate_insets([df.left, df.top, df.right, df.bottom], true);
                if insets[0] > 0 { safe.left = df.left.wrapping_add(waterfall[0]).max(df.left); }
                else if insets[1] > 0 { safe.top = df.top.wrapping_add(waterfall[1]).max(df.top); }
                else if insets[2] > 0 { safe.right = df.right.wrapping_sub(waterfall[2]).max(df.right); }
                else if insets[3] > 0 { safe.bottom = df.bottom.wrapping_sub(waterfall[3]).max(df.bottom); }
            }
            let [left, top, right, bottom] = unsafe { native_framework::native_insets_source::source_frame(source.as_handle()) };
            let mut content = Rect { left, top, right, bottom };
            content.intersect(safe);
            out.union(content);
        }
        Ok(out)
    }
    fn configure_status_bar_opacity(&self, mut appearance: i32) -> Result<i32, CallbackFailure> {
        let count = self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner).status_background_windows.len();
        let mut draw = true;
        let mut transparent = true;
        for index in (0..count).rev() {
            let window = self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .status_background_windows.get(index).cloned().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            let window = window.reference();
            draw &= Self::draws_bar_background(Some(&window));
            transparent &= self.fully_transparent_allowed(Some(&window), 1)?;
        }
        if draw { appearance &= !1; }
        if !transparent { appearance |= 32; }
        Ok(appearance)
    }
    fn configure_navigation_bar_opacity(&self, mut appearance: i32, adjacent: bool, freeform: bool)
        -> Result<i32, CallbackFailure> {
        let (window, overlaps) = {
            let fields = self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.nav_background_window.clone(), fields.freeform_overlaps_nav_bar)
        };
        let window = window.map(|window| window.reference());
        let draw = Self::draws_bar_background(window.as_ref());
        match self.nav_bar_opacity_mode.load(Ordering::Relaxed) {
            2 if draw => appearance &= !2,
            0 => { if adjacent || freeform { if overlaps { appearance &= !2; } } else if draw { appearance &= !2; } },
            1 if freeform => appearance &= !2,
            _ => {},
        }
        if !self.fully_transparent_allowed(window.as_ref(), 2)? { appearance |= 64; }
        Ok(appearance)
    }

    pub(in crate::window_manager) fn remove_window(&self, window: &crate::window_manager::window_state::WindowState)
        -> Result<(), CallbackFailure> {
        let (removed_bar, removed_focus) = {
            let mut fields = self.windows.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let matches = |entry: &Option<Arc<crate::window_manager::window_state::WindowState>>| entry.as_ref()
                .map_or(false,|entry| std::ptr::eq(entry.as_ref(), window));
            let removed = if matches(&fields.status_bar) { fields.status_bar.take() }
                else if matches(&fields.navigation_bar) { fields.navigation_bar.take() }
                else if matches(&fields.notification_shade) { fields.notification_shade.take() }
                else { None };
            let focus = if matches(&fields.last_focused_window) { fields.last_focused_window.take() }
                else { None };
            (removed, focus)
        };
        drop(removed_bar);
        drop(removed_focus);
        if let Some(providers) = window.insets_source_providers_for_policy() {
            let count = providers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
            let display = self.display.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let controller = display.insets_state_controller_for_policy()
                .map_err(crate::window_manager::display_area::ordering_failure)?;
            for index in (0..count).rev() {
                let provider = providers.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .values().nth(index).cloned().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
                provider.clear_window_container()?;
                let source = provider.source();
                let id = unsafe { native_framework::native_insets_source::source_id(source.as_handle()) };
                controller.remove_source_provider(id);
            }
        }
        let removed = {
            let mut windows = self.insets_source_windows_except_ime.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            windows.iter().position(|entry| std::ptr::eq(entry.as_ref(), window))
                .map(|index| windows.remove(index))
        };
        drop(removed);
        Ok(())
    }
    pub(in crate::window_manager) fn dock_mode_for_rotation(&self) -> i32 { self.dock_mode.load(Ordering::SeqCst) }
    pub(in crate::window_manager) fn hdmi_plugged_for_rotation(&self) -> bool { self.hdmi_plugged.load(Ordering::SeqCst) }
    pub(in crate::window_manager) fn car_dock_enables_accelerometer(&self) -> bool { self.car_dock_enables_accelerometer }
    pub(in crate::window_manager) fn desk_dock_enables_accelerometer(&self) -> bool { self.desk_dock_enables_accelerometer }
    pub(in crate::window_manager) fn persistent_vr_mode_enabled(&self) -> bool { self.persistent_vr_mode_enabled.load(Ordering::SeqCst) }
    /// Original PhoneWindowManager persistent-VR listener writes this same display-policy field.
    pub(in crate::window_manager) fn set_persistent_vr_mode_enabled(&self, enabled: bool) {
        self.persistent_vr_mode_enabled.store(enabled, Ordering::SeqCst);
    }
    pub(in crate::window_manager) fn screen_on_fully_for_activity_start(&self) -> bool {
        self.screen_on_fully.load(Ordering::SeqCst)
    }

    pub(in crate::window_manager) fn has_navigation_bar_for_window_manager(&self) -> bool {
        self.has_navigation_bar.load(Ordering::Relaxed)
    }

    pub(in crate::window_manager) fn has_side_gestures(&self) -> bool {
        self.has_navigation_bar.load(Ordering::Relaxed)
            && (self.left_gesture_inset.load(Ordering::Relaxed) > 0
                || self.right_gesture_inset.load(Ordering::Relaxed) > 0)
    }

    /// InsetsPolicy reads this Policy's selected Context resources, including
    /// the original non-default-display branch rather than WMS base Context.
    pub(in crate::window_manager) fn context_for_insets_policy(&self) -> NativeApplicationContext {
        self.context.clone()
    }
    pub(in crate::window_manager) fn should_attach_nav_bar_for_app_transition(&self) -> bool {
        self.should_attach_nav_bar_to_app_during_transition.load(Ordering::Relaxed)
    }

    fn current_user_resources(&self) -> Result<Option<Resources>, CallbackFailure> {
        if let Some(resources) = self.current_user_resources.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref().cloned() {
            return Ok(Some(resources));
        }
        let service = self.service.upgrade().ok_or_else(|| CallbackFailure::new(io::Error::new(
            io::ErrorKind::Other, "WMS released during DisplayPolicy current-user resources")))?;
        let user_id = service.activity_manager_internal_for_policy()
            .map_err(CallbackFailure::new)?.current_user_id();
        if user_id != 0 {
            return Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
                "DisplayPolicy non-system-user ResourcesManager overlay branch is unfinished")));
        }
        let resources = self.ui_context.context_resources().map_err(
            native_framework::native_system_resources_client::ResourceReadError::into_callback_failure)?;
        *self.current_user_resources.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = resources.clone();
        Ok(resources)
    }

    /// DisplayContent.setWindowingMode's synchronous Policy callback. Reads all current-user
    /// resources and gesture Settings in Java assignment order before updating Rotation.
    pub(in crate::window_manager) fn on_configuration_changed(&self) -> Result<(), CallbackFailure> {
        let resources = self.current_user_resources()?;
        let resources = resources.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.nav_bar_opacity_mode.store(resources.integer(
            crate::window_manager::wms_instance::resources::CONFIG_NAVBAROPACITYMODE).map_err(
                native_framework::native_system_resources_client::ResourceReadError::into_callback_failure)?, Ordering::Relaxed);
        let gesture = self.gesture_settings_observer.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(|| CallbackFailure::new(io::Error::new(io::ErrorKind::Other,
                "DisplayPolicy gesture observer is not assigned")))?;
        self.left_gesture_inset.store(gesture.left_sensitivity(resources)?, Ordering::Relaxed);
        self.right_gesture_inset.store(gesture.right_sensitivity(resources)?, Ordering::Relaxed);
        self.navigation_bar_always_show_on_side_gesture.store(resources.boolean(
            crate::window_manager::wms_instance::resources::CONFIG_NAVBARALWAYSSHOWONSIDEEDGEGESTURE).map_err(
                native_framework::native_system_resources_client::ResourceReadError::into_callback_failure)?,
            Ordering::Relaxed);
        self.remote_insets_controller_controls_system_bars.store(resources.boolean(
            crate::window_manager::wms_instance::resources::CONFIG_REMOTEINSETSCONTROLLERCONTROLSSYSTEMBARS).map_err(
                native_framework::native_system_resources_client::ResourceReadError::into_callback_failure)?,
            Ordering::Relaxed);
        self.update_configuration_and_screen_size_dependent_behaviors()?;
        let should_attach = resources.boolean(
            crate::window_manager::wms_instance::resources::CONFIG_ATTACHNAVBARTOAPPDURINGTRANSITION).map_err(
                native_framework::native_system_resources_client::ResourceReadError::into_callback_failure)?;
        if self.should_attach_nav_bar_to_app_during_transition.load(Ordering::Relaxed) != should_attach {
            self.should_attach_nav_bar_to_app_during_transition.store(should_attach, Ordering::Relaxed);
        }
        Ok(())
    }

    /// DisplayContent.configureDisplayPolicy calls only this suffix, not the entire Policy
    /// onConfigurationChanged callback, when Root first attaches the display.
    pub(in crate::window_manager) fn update_configuration_and_screen_size_dependent_behaviors(
        &self,
    ) -> Result<(), CallbackFailure> {
        let resources = self.current_user_resources()?;
        self.update_configuration_and_screen_size_dependent_behaviors_with(resources.as_ref())
    }

    fn update_configuration_and_screen_size_dependent_behaviors_with(
        &self, resources: Option<&Resources>,
    ) -> Result<(), CallbackFailure> {
        let display = self.display.upgrade().ok_or_else(|| CallbackFailure::new(io::Error::new(
            io::ErrorKind::Other, "DisplayContent released during Policy configuration")))?;
        let (width, height) = display.base_display_size_for_policy();
        self.navigation_bar_can_move.store(width != height && resources.ok_or_else(native_throwable_sdk::null_pointer_failure)?.boolean(
            crate::window_manager::wms_instance::resources::CONFIG_NAVBARCANMOVE).map_err(
                native_framework::native_system_resources_client::ResourceReadError::into_callback_failure)?, Ordering::Relaxed);
        display.display_rotation_for_configuration().map_err(crate::window_manager::display_area::ordering_failure)?.update_user_dependent_configuration(
            resources.ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        Ok(())
    }
}

struct PolicyGestureCallbacks {
    // The Java anonymous callback captures its enclosing Policy strongly. Once registered,
    // PointerEventDispatcher keeps that Policy alive through partial constructor failure.
    // Policy's back-reference to the registered listener is weak only to avoid an Arc cycle;
    // display removal must still dispose the dispatcher at its original lifecycle slot.
    policy: Arc<DisplayPolicy>,
}

impl PolicyGestureCallbacks {
    fn owner(&self) -> &DisplayPolicy {
        &self.policy
    }

    fn swipe_from_edge(&self, edge: usize) -> Result<(), AnyError> {
        let policy = self.owner();
        let service = policy.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        service.global_lock_for_animator()?.with_lock(|| {
            if client_transient().map_err(crate::window_manager::display_area::ordering_failure)? {
                return Ok(());
            }
            let host = policy.windows.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .gesture_hosts[edge].clone();
            let Some(host) = host else { return Ok(()); };
            if !service.policy_for_display_content().map_err(CallbackFailure::new)?.is_user_setup_complete()?
                || !policy.can_system_bars_be_shown_by_user {
                return Ok(());
            }
            let host = host.reference();
            let Some(provider) = host.controllable_inset_provider_for_policy() else { return Ok(()); };
            let Some(target) = provider.control_target() else { return Ok(()); };
            if policy.notification_shade().as_ref().is_some_and(|shade|
                target.identity() == Arc::as_ptr(&shade.window) as usize) {
                // The lockscreen consumes the gesture with its own Shade input.
                return Ok(());
            }
            if let Some(window) = target.window() {
                if window.activity_type_for_policy()? == 5 { return Ok(()); }
            }
            let is_side = edge == 0 || edge == 2;
            if is_side {
                let bounds = host.bounds_for_window()?;
                let insets = provider.source().calculate_insets(
                    [bounds.left, bounds.top, bounds.right, bounds.bottom], true);
                if insets[edge] <= 0 {
                    if !policy.navigation_bar_always_show_on_side_gesture.load(Ordering::Relaxed) {
                        return Ok(());
                    }
                    let display = policy.display.upgrade()
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    let gestures = policy.system_gestures.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .as_ref().and_then(Weak::upgrade)
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    let mut excluded = native_framework::native_graphics_region_client::Region::obtain();
                    display.calculate_system_gesture_exclusion(&mut excluded, None)?;
                    let inside_exclusion = gestures.current_gesture_started_in_region(&excluded);
                    excluded.recycle();
                    if inside_exclusion {
                        return Ok(());
                    }
                }
            }
            const STATUS_BARS: i32 = 1;
            const NAVIGATION_BARS: i32 = 1 << 1;
            const SWIPE_BARS: i32 = STATUS_BARS | NAVIGATION_BARS;
            if provider.source().source_type() == NAVIGATION_BARS
                && target.is_requested_visible(NAVIGATION_BARS)? {
                return target.show_bar_insets(NAVIGATION_BARS);
            }
            if target.can_show_transient_bars() {
                let display = policy.display.upgrade()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let insets = display.insets_policy_for_window()?;
                if insets.has_hidden_sources(SWIPE_BARS)? {
                    return Err(crate::window_manager::display_area::ordering_failure(
                        "DisplayPolicy transient bar animation is unfinished"));
                }
                let mut restore = 0;
                for source in [STATUS_BARS, NAVIGATION_BARS] {
                    if target.is_requested_visible(source)? {
                        restore |= source;
                    }
                }
                return target.show_bar_insets(restore);
            }

            target.show_bar_insets(SWIPE_BARS)?;
            if policy.status_bar_window().is_some_and(|bar| Arc::ptr_eq(&bar.window, &host.window)) {
                let display = host.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let transferred = if let Some(token) = host.input_channel_token() {
                    service.input_manager_for_display_content().map_err(CallbackFailure::new)?
                        .transfer_touch(&token, display.display_id_for_root())
                } else {
                    false
                };
                if !transferred {
                    native_framework::native_log_output::info(
                        native_framework::native_log_output::SYSTEM, "WindowManager",
                        "Could not transfer touch to the status bar");
                }
            }
            Ok(())
        }).map_err(Into::into)
    }
}

impl SystemGesturesCallbacks for PolicyGestureCallbacks {
    fn on_swipe_from_top(&self) -> Result<(), AnyError> { self.swipe_from_edge(1) }
    fn on_swipe_from_bottom(&self) -> Result<(), AnyError> { self.swipe_from_edge(3) }
    fn on_swipe_from_right(&self) -> Result<(), AnyError> { self.swipe_from_edge(2) }
    fn on_swipe_from_left(&self) -> Result<(), AnyError> { self.swipe_from_edge(0) }

    fn on_fling(&self, duration_ms: i32) -> Result<(), AnyError> {
        let policy = self.owner();
        let service = policy.service.upgrade().ok_or_else(|| io::Error::new(
            io::ErrorKind::Other, "WMS released during DisplayPolicy fling"))?;
        if let Some(power) = service.power_manager_internal_for_policy() {
            power.set_power_boost(0, duration_ms)?; // Boost.INTERACTION
        }
        Ok(())
    }

    fn on_down(&self) -> Result<(), AnyError> {
        let policy = self.owner();
        let display = policy.display.upgrade().ok_or_else(|| io::Error::new(
            io::ErrorKind::Other, "DisplayContent released during gesture down"))?;
        if let Some(rotation) = display.display_rotation_if_assigned() {
            rotation.on_touch_start();
        }
        Ok(())
    }

    fn on_up_or_cancel(&self) -> Result<(), AnyError> {
        let policy = self.owner();
        let display = policy.display.upgrade().ok_or_else(|| io::Error::new(
            io::ErrorKind::Other, "DisplayContent released during gesture up"))?;
        if let Some(rotation) = display.display_rotation_if_assigned() {
            rotation.on_touch_end()?;
        }
        Ok(())
    }

    fn on_mouse_hover(&self, edge: i32) -> Result<(), AnyError> {
        let _policy = self.owner();
        Err(io::Error::new(io::ErrorKind::Unsupported,
            format!("DisplayPolicy mouse-hover delayed swipe edge {edge} is unfinished")).into())
    }

    fn on_mouse_leave(&self, edge: i32) -> Result<(), AnyError> {
        let _policy = self.owner();
        Err(io::Error::new(io::ErrorKind::Unsupported,
            format!("DisplayPolicy mouse-hover cancellation edge {edge} is unfinished")).into())
    }
}

#[allow(dead_code)]
impl DisplayPolicy {
    /// Evaluates Java's default/secondary Context branches, DecorInsets, resource reads,
    /// AccessibilityManager lookup and UiThread Handler in original constructor order.
    /// Secondary-display Context.createDisplayContext is not yet connected, so that branch
    /// fails before a default UI Context can be wrongly reused.
    pub(in crate::window_manager) fn construct_through_handler(
        service: &Arc<WindowManagerService>,
        display: &Arc<DisplayContent>,
        atm: &ActivityTaskManagerAuthority,
        base_context: NativeApplicationContext,
        global_lock: WindowManagerGlobalLock,
        display_id: i32,
        is_default_display: bool,
    ) -> Result<Arc<Self>, AnyError> {
        initialize_policy_class().map_err(|error| io::Error::new(io::ErrorKind::Other, error))?;
        // The original ArraySet field is allocated before constructor-body Context reads.
        let insets_source_windows_except_ime = Vec::new();
        let context = if is_default_display {
            base_context
        } else {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "DisplayPolicy non-default Context.createDisplayContext is unfinished",
            )
            .into());
        };
        let ui_context = if is_default_display {
            atm.ui_context()
        } else {
            atm.system_ui_context(display_id)?
        };
        let decor_insets = DecorInsets::new(display);
        let resources = context.context_resources()?;
        let car_dock_enables_accelerometer = resources.as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .boolean(crate::window_manager::wms_instance::resources::CONFIG_CARDOCKENABLESACCELEROMETER)?;
        let desk_dock_enables_accelerometer = resources.as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .boolean(crate::window_manager::wms_instance::resources::CONFIG_DESKDOCKENABLESACCELEROMETER)?;
        let remote_controls = resources.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.boolean(
            crate::window_manager::wms_instance::resources::CONFIG_REMOTEINSETSCONTROLLERCONTROLSSYSTEMBARS,
        )?;
        let can_system_bars_be_shown_by_user = !remote_controls || resources.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.boolean(
            crate::window_manager::wms_instance::resources::CONFIG_REMOTEINSETSCONTROLLERSYSTEMBARSCANBESHOWNBYUSERACTION)?;
        let accessibility_manager = context.accessibility_manager()?;
        // `new PolicyHandler(UiThread.getHandler().getLooper())` creates a distinct Handler on
        // the one UiThread Looper. No pointer-location message is posted by this constructor.
        let binding = Arc::new(DisplayPolicyHandler { owner: Mutex::new(Weak::new()) });
        let handler = unsafe { Handler::from_owned_native_handle(
            native_framework::native_handler_runtime_owner::new_rust_message_handler_on_owned_queue(
                UiThread::process_shared()?.handler().queue().into_owned_native_handle(),
                false, binding.clone())) };
        let policy = Arc::new(Self {
            display: Arc::downgrade(display),
            service: Arc::downgrade(service),
            context,
            ui_context,
            decor_insets: Mutex::new(decor_insets),
            window_layout: Mutex::new(WindowLayout::default()),
            insets_source_windows_except_ime: Mutex::new(insets_source_windows_except_ime),
            windows: Mutex::new(PolicyWindows::default()),
            global_lock,
            handler,
            car_dock_enables_accelerometer,
            desk_dock_enables_accelerometer,
            can_system_bars_be_shown_by_user,
            accessibility_manager,
            awake: AtomicBool::new(!is_default_display),
            screen_on_early: AtomicBool::new(!is_default_display),
            keyguard_draw_complete: AtomicBool::new(false),
            window_manager_draw_complete: AtomicBool::new(false),
            screen_on_listener: Mutex::new(None),
            screen_on_fully: AtomicBool::new(!is_default_display),
            system_gestures: Mutex::new(None),
            app_transition_listener: Mutex::new(None),
            immersive_mode_confirmation: Mutex::new(None),
            screenshot_helper: Mutex::new(None),
            has_status_bar: AtomicBool::new(false),
            has_navigation_bar: AtomicBool::new(false),
            dock_mode: AtomicI32::new(0),
            hdmi_plugged: AtomicBool::new(false),
            persistent_vr_mode_enabled: AtomicBool::new(false),
            lid_state: AtomicI32::new(-1), // LID_ABSENT
            refresh_rate_policy: Mutex::new(None),
            pointer_location_view: Mutex::new(None),
            gesture_settings_observer: Mutex::new(None),
            force_nav_settings_observer: Mutex::new(None),
            force_show_navigation_bar_enabled: AtomicBool::new(false),
            current_user_resources: Mutex::new(None),
            nav_bar_opacity_mode: AtomicI32::new(0),
            left_gesture_inset: AtomicI32::new(0),
            right_gesture_inset: AtomicI32::new(0),
            navigation_bar_always_show_on_side_gesture: AtomicBool::new(false),
            remote_insets_controller_controls_system_bars: AtomicBool::new(false),
            navigation_bar_can_move: AtomicBool::new(false),
            should_attach_nav_bar_to_app_during_transition: AtomicBool::new(false),
            post_layout: Mutex::new(PostLayoutState::default()),
            system_bars: Mutex::new(SystemBarState::default()),
            service_acquire_lock: Arc::new(native_monitor_client::Monitor::new()),
            status_bar_internal: Arc::new(Mutex::new(None)),
        });
        *binding.owner.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Arc::downgrade(&policy);
        Ok(policy)
    }

    pub(in crate::window_manager) fn begin_post_layout_policy(&self) {
        let retired_windows = {
            let mut windows = self.windows.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (std::mem::take(&mut windows.gesture_hosts), windows.top_fullscreen_opaque_window.take())
        };
        drop(retired_windows);
        let retired_bars = {
            let mut bars = self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let retired = (bars.nav_color_candidate.take(), bars.nav_background_window.take(),
                std::mem::take(&mut bars.status_appearance_regions), std::mem::take(&mut bars.letterbox_details),
                std::mem::take(&mut bars.status_background_windows));
            bars.status_color_checked_bounds = Rect::default();
            bars.status_background_checked_bounds = Rect::default();
            retired
        };
        drop(retired_bars);
        let colors = self.system_bar_color_apps_for_policy();
        colors.clear();
        {
            let mut state = self.post_layout.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.allow_lockscreen_when_on = false;
            state.showing_dream = false;
        }
        self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner).freeform_overlaps_nav_bar = false;
    }

    pub(in crate::window_manager) fn is_showing_dream(&self) -> bool {
        self.post_layout.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .showing_dream
    }

    pub(in crate::window_manager) fn apply_post_layout_policy(&self, window: &crate::window_manager::window_state::WindowStateReference,
        attached: Option<&crate::window_manager::window_state::WindowStateReference>, ime_target: Option<&crate::window_manager::window_state::WindowStateReference>)
        -> Result<(), CallbackFailure> {
        let kind = window.window_type();
        if kind == 2019 {
            let display = self.display.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let rotation = display.display_frames_for_policy()?.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).rotation();
            let navigation = self.navigation_bar();
            let position = match navigation {
                None => 0,
                Some(navigation) => {
                    let attributes = native_framework::native_window_manager_layout_params::WindowAttributesReference
                        ::from_attributes(navigation.attributes.clone()).for_rotation(rotation)?;
                    match attributes.attributes().gravity.load(Ordering::Relaxed) { 3 => 1, 5 => 2, _ => 4 }
                },
            };
            self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner).navigation_bar_position = position;
        }
        let affects = window.can_affect_system_ui_flags()?;
        self.apply_keyguard_policy(window, ime_target)?;
        if !self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner).freeform_overlaps_nav_bar
            && window.windowing_mode_for_policy()? == 5 && self.overlaps_navigation_bar(window)? {
            self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner).freeform_overlaps_nav_bar = true;
        }
        if let Some(providers) = window.insets_source_providers_for_policy() {
            let bounds = window.bounds_for_window()?;
            let count = providers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
            for index in (0..count).rev() {
                let provider = providers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).values()
                    .nth(index).cloned().ok_or_else(|| crate::window_manager::display_area::ordering_failure(
                        "Insets provider SparseArray index exception is not paired"))?;
                let source = provider.source();
                if source.source_type() & (16 | 32) == 0 { continue; }
                if self.windows.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .gesture_hosts.iter().all(Option::is_some) { continue; }
                let insets = source.calculate_insets([bounds.left, bounds.top, bounds.right, bounds.bottom], false);
                let mut windows = self.windows.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                for (side, inset) in insets.iter().enumerate() {
                    if windows.gesture_hosts[side].is_none() && *inset > 0 {
                        windows.gesture_hosts[side] = Some(window.window.clone());
                    }
                }
            }
        }
        if !affects { return Ok(()); }
        let mut app_window = (1..2000).contains(&kind);
        if self.windows.lock().unwrap_or_else(std::sync::PoisonError::into_inner).top_fullscreen_opaque_window.is_none() {
            if window.is_dream_window()? {
                let dreaming = self.post_layout.lock().unwrap_or_else(std::sync::PoisonError::into_inner).dreaming_lockscreen;
                if !dreaming || window.is_visible() && window.has_drawn() {
                    self.post_layout.lock().unwrap_or_else(std::sync::PoisonError::into_inner).showing_dream = true;
                    app_window = true;
                }
            }
            if app_window && attached.is_none() && window.attributes.is_fullscreen()
                && window.attributes.flags.load(Ordering::Relaxed) & 1 != 0 {
                self.post_layout.lock().unwrap_or_else(std::sync::PoisonError::into_inner).allow_lockscreen_when_on = true;
            }
        }
        if app_window && attached.is_none() && window.attributes.is_fullscreen() || kind == 2031 {
            {
                let mut windows = self.windows.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if windows.top_fullscreen_opaque_window.is_none() {
                    windows.top_fullscreen_opaque_window = Some(window.window.clone());
                }
            }
            let status = self.windows.lock().unwrap_or_else(std::sync::PoisonError::into_inner).status_bar.clone();
            if let Some(status) = status {
                let mut intersection = window.frame_for_policy();
                if intersection.intersect(status.frame_for_policy()) {
                    let needs_background = !self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .status_background_checked_bounds.contains(intersection);
                    if needs_background {
                        {
                            let mut bars = self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                            bars.status_background_windows.push(window.window.clone());
                            bars.status_background_checked_bounds.union(intersection);
                        }
                        if !self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                            .status_color_checked_bounds.contains(intersection) {
                            let region = Arc::new(AppearanceRegion::new(
                                window.attributes.insets_flags.appearance.load(Ordering::Relaxed) & 8,
                                Some(Arc::new(Mutex::new(window.frame_for_policy()))))?);
                            {
                                let mut bars = self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                                bars.status_appearance_regions.push(region);
                                bars.status_color_checked_bounds.union(intersection);
                            }
                            self.add_system_bar_color_app(window)?;
                        }
                    }
                }
            }
            if self.overlaps_navigation_bar(window)? {
                let add = {
                    let mut bars = self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    if bars.nav_color_candidate.is_none() { bars.nav_color_candidate = Some(window.window.clone()); true }
                    else { false }
                };
                if add { self.add_system_bar_color_app(window)?; }
                let mut bars = self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if bars.nav_background_window.is_none() { bars.nav_background_window = Some(window.window.clone()); }
            }
            if let Some(activity) = window.token.as_activity_record() {
                if let Some(details) = activity.letterbox_details_for_policy()? {
                    self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner).letterbox_details.push(details);
                }
            }
        } else if window.is_dimming() {
            let status = self.windows.lock().unwrap_or_else(std::sync::PoisonError::into_inner).status_bar.clone();
            if let Some(status) = status {
                if self.add_status_bar_regions_for_dimming(window.attributes.insets_flags.appearance.load(Ordering::Relaxed) & 8,
                    status.frame_for_policy(), window.bounds_for_window()?, window.frame_for_policy())? {
                    self.add_system_bar_color_app(window)?;
                }
            }
            if self.overlaps_navigation_bar(window)? {
                let mut bars = self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if bars.nav_color_candidate.is_none() { bars.nav_color_candidate = Some(window.window.clone()); }
            }
        } else if app_window && attached.is_none() && self.system_bars.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).nav_color_candidate.is_none()
            && window.frame_for_policy().contains(self.bar_content_frame_for_window(window, 2)?) {
            self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .nav_color_candidate = Some(window.window.clone());
            self.add_system_bar_color_app(window)?;
        }
        Ok(())
    }
    fn overlaps_navigation_bar(&self, window: &crate::window_manager::window_state::WindowStateReference)
        -> Result<bool, CallbackFailure> {
        if !window.is_visible() { return Ok(false); }
        let bounds = if window.is_dimming() { window.bounds_for_window()? } else { window.frame_for_policy() };
        let state = window.insets_state(false)?;
        let count = state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).source_size();
        for index in (0..count).rev() {
            let source = state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).source_at(index);
            if source.source_type() & 2 == 0 || !unsafe {
                native_framework::native_insets_source::source_is_visible(source.as_handle()) } { continue; }
            let [left, top, right, bottom] = unsafe {
                native_framework::native_insets_source::source_frame(source.as_handle()) };
            if Rect::intersects(bounds, Rect { left, top, right, bottom }) { return Ok(true); }
        }
        Ok(false)
    }
    fn add_system_bar_color_app(&self, window: &crate::window_manager::window_state::WindowStateReference)
        -> Result<(), CallbackFailure> {
        let Some(activity) = window.token.as_activity_record() else { return Ok(()); };
        let colors = self.system_bar_color_apps_for_policy();
        let value = Self::color_app_value(activity.as_ref());
        let _ = unsafe { colors.add(Some(&value)) }?;
        Ok(())
    }
    fn add_status_bar_regions_for_dimming(&self, appearance: i32, status_frame: Rect, bounds: Rect, frame: Rect)
        -> Result<bool, CallbackFailure> {
        let mut intersection = bounds;
        if !intersection.intersect(status_frame) { return Ok(false); }
        if self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .status_color_checked_bounds.contains(intersection) { return Ok(false); }
        let mut frame_intersection = frame;
        if appearance == 0 || !frame_intersection.intersect(status_frame) {
            let region = Arc::new(AppearanceRegion::new(0, Some(Arc::new(Mutex::new(bounds))))?);
            let mut bars = self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            bars.status_appearance_regions.push(region);
            bars.status_color_checked_bounds.union(intersection);
            return Ok(true);
        } else {
            let region = Arc::new(AppearanceRegion::new(appearance, Some(Arc::new(Mutex::new(frame))))?);
            self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .status_appearance_regions.push(region);
            if intersection != frame_intersection && intersection.height() == frame_intersection.height() {
                if intersection.left != frame_intersection.left {
                    let region = Arc::new(AppearanceRegion::new(0, Some(Arc::new(Mutex::new(Rect {
                        left: bounds.left, top: bounds.top, right: frame_intersection.left, bottom: bounds.bottom }))))?);
                    self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .status_appearance_regions.push(region);
                }
                if intersection.right != frame_intersection.right {
                    let region = Arc::new(AppearanceRegion::new(0, Some(Arc::new(Mutex::new(Rect {
                        left: frame_intersection.right, top: bounds.top, right: bounds.right, bottom: bounds.bottom }))))?);
                    self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .status_appearance_regions.push(region);
                }
            }
        }
        let mut bars = self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        bars.status_color_checked_bounds.union(intersection);
        Ok(true)
    }

    pub(in crate::window_manager) fn finish_post_layout_policy(&self) -> Result<(), CallbackFailure> {
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let policy = service.policy_for_display_content().map_err(CallbackFailure::new)?;
        if !self.post_layout.lock().unwrap_or_else(std::sync::PoisonError::into_inner).showing_dream {
            let dreaming = policy.is_keyguard_showing_and_not_occluded();
            self.post_layout.lock().unwrap_or_else(std::sync::PoisonError::into_inner).dreaming_lockscreen = dreaming;
        }
        self.update_system_bar_attributes()?;
        let (showing, last) = {
            let state = self.post_layout.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (state.showing_dream, state.last_showing_dream)
        };
        let display = self.display.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if showing != last {
            self.post_layout.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .last_showing_dream = showing;
            display.owner_arc()?.notify_keyguard_flags_changed_for_window()?;
        }
        let allow = self.post_layout.lock().unwrap_or_else(std::sync::PoisonError::into_inner).allow_lockscreen_when_on;
        policy.set_allow_lockscreen_when_on(display.display_id_for_root(), allow)
            .map_err(crate::window_manager::display_area::ordering_failure)
    }

    /// DisplayPolicy.getDecorInsetsInfo returns the per-rotation Info retained by this one
    /// DecorInsets object. The first read computes it from a fresh DisplayFrames/InsetsState.
    pub(in crate::window_manager) fn decor_insets_info(&self, rotation: i32, width: i32, height: i32)
        -> Result<DecorInsetsInfo, PlacementError> {
        self.decor_insets.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(self, rotation, width, height)
    }

    fn apply_keyguard_policy(&self, window: &crate::window_manager::window_state::WindowStateReference,
        ime_target: Option<&crate::window_manager::window_state::WindowStateReference>) -> Result<(), CallbackFailure> {
        if !window.can_be_hidden_by_keyguard()? {
            return Ok(());
        }
        let display = self.display.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let hidden = self.should_hide_for_keyguard(&display, window, ime_target)?;
        if window.is_im_window() {
            // Keep the last published IME frame during screen-off. Unfreeze
            // the same provider only when this display admits the window again.
            display.insets_state_controller_for_policy().map_err(crate::window_manager::display_area::ordering_failure)?
                .set_ime_insets_frozen(hidden)?;
        }
        if hidden {
            window.hide(false, true)?;
        } else {
            window.show(false, true)?;
        }
        Ok(())
    }

    fn should_hide_for_keyguard(&self, display: &DisplayContent,
        window: &crate::window_manager::window_state::WindowStateReference,
        ime_target: Option<&crate::window_manager::window_state::WindowStateReference>) -> Result<bool, CallbackFailure> {
        let default = display.is_default_display_for_policy();
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if window.is_im_window() {
            let atm = service.activity_task_manager_for_display_window_settings().map_err(CallbackFailure::new)?;
            if atm.is_aod_showing_for_window(display.display_id_for_root())
                || default && !self.is_window_manager_draw_complete() {
                return Ok(true);
            }
        }
        let policy = service.policy_for_display_content().map_err(CallbackFailure::new)?;
        if !default || !policy.is_keyguard_showing() {
            return Ok(false);
        }
        if let Some(target) = ime_target {
            if target.is_visible() && window.is_im_window()
                && (target.can_show_when_locked()? || !target.can_be_hidden_by_keyguard()?) {
                return Ok(false);
            }
        }
        const PRIVATE_FLAG_SYSTEM_ERROR: i32 = 1 << 8;
        let allowed = policy.is_keyguard_occluded() && (window.can_show_when_locked()?
            || window.attributes.private_flags.load(Ordering::Relaxed) & PRIVATE_FLAG_SYSTEM_ERROR != 0);
        Ok(!allowed)
    }

    /// DisplayPolicy.onDisplayInfoChanged observes the same ViewRootImpl class value that
    /// selected whether the retained SystemGestures listener was created at construction.
    pub(in crate::window_manager) fn on_display_info_changed(&self, info: &native_framework::native_display_info::DisplayInfo)
        -> Result<(), AnyError> {
        if client_transient().map_err(|error| io::Error::new(io::ErrorKind::Other, error))? {
            return Ok(());
        }
        let listener = self.system_gestures.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| io::Error::new(io::ErrorKind::Other,
                "DisplayPolicy SystemGestures listener was not assigned"))?
            .upgrade().ok_or_else(|| io::Error::new(io::ErrorKind::Other,
                "DisplayPolicy SystemGestures listener was released"))?;
        listener.on_display_info_changed(info)
    }

    /// Original CLIENT_TRANSIENT class read, SystemGestures construction and ordered pointer
    /// listener registration. The real gesture object is retained before registration, so a
    /// later constructor failure does not turn an already registered callback into a no-op.
    pub(in crate::window_manager) fn construct_through_gestures(self: &Arc<Self>) -> Result<(), AnyError> {
        if client_transient().map_err(|error| io::Error::new(io::ErrorKind::Other, error))? {
            return Ok(());
        }
        let callbacks: Arc<dyn SystemGesturesCallbacks> = Arc::new(PolicyGestureCallbacks {
            policy: Arc::clone(self),
        });
        let gestures = SystemGesturesPointerEventListener::new(
            self.ui_context.clone(), self.handler.clone(), callbacks,
            crate::window_manager::wms_instance::resources::SYSTEM_GESTURES_START_THRESHOLD,
            crate::window_manager::wms_instance::resources::DISPLAY_CUTOUT_TOUCHABLE_REGION_SIZE)?;
        *self.system_gestures.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(Arc::downgrade(&gestures));
        let display = self.display.upgrade().ok_or_else(|| io::Error::new(
            io::ErrorKind::Other, "DisplayContent released before gesture registration"))?;
        let listener: Arc<dyn PointerEventListener> = gestures;
        display.register_policy_pointer_listener(listener)?;
        Ok(())
    }

    /// Original systemReady reads CLIENT_TRANSIENT before either gesture
    /// initialization or the live WMS pointer-location gate.
    pub(in crate::window_manager) fn system_ready(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        if !client_transient().map_err(crate::window_manager::display_area::ordering_failure)? {
            let listener = self.system_gestures.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
                .ok_or_else(|| CallbackFailure::new(io::Error::new(io::ErrorKind::Other,
                    "DisplayPolicy SystemGestures listener was not assigned")))?
                .upgrade().ok_or_else(|| CallbackFailure::new(io::Error::new(io::ErrorKind::BrokenPipe,
                    "DisplayPolicy SystemGestures listener was released")))?;
            listener.system_ready()?;
        }
        let service = self.service.upgrade().ok_or_else(|| CallbackFailure::new(io::Error::new(
            io::ErrorKind::BrokenPipe, "WMS released before DisplayPolicy.systemReady")))?;
        if service.pointer_location_enabled_for_policy() { self.set_pointer_location_enabled(true)?; }
        Ok(())
    }

    pub(in crate::window_manager) fn set_pointer_location_enabled(self: &Arc<Self>, enabled: bool)
        -> Result<(), CallbackFailure> {
        let display = self.display.upgrade().ok_or_else(|| CallbackFailure::new(io::Error::new(
            io::ErrorKind::BrokenPipe, "DisplayContent released before pointer-location message")))?;
        if !display.is_default_display_for_policy() &&
            display.is_private().map_err(crate::window_manager::display_area::ordering_failure)? { return Ok(()); }
        let rooted = unsafe { Handler::from_owned_native_handle(
            native_framework::native_handler_runtime_owner::handler_with_source_lease(
                self.handler.clone().into_owned_native_handle(),
                native_framework::native_application_abi::SourceLease::Rust(self.clone()))) };
        let message = native_framework::native_message_client::Message::obtain();
        message.set_target(Some(&rooted));
        message.set_what(if enabled { 4 } else { 5 });
        let target = message.target().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let _sent = message.send_to_handler(&target)?;
        Ok(())
    }

    fn handle_pointer_location_message(&self, what: i32) -> Result<(), CallbackFailure> {
        let present = self.pointer_location_view.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).is_some();
        match what {
            4 if !present => Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
                "DisplayPolicy PointerLocationView construction/add/listener path is unfinished"))),
            5 if present => Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
                "DisplayPolicy PointerLocationView removal/unregister path is unfinished"))),
            _ => Ok(()), // Original early returns and the PolicyHandler switch's empty default.
        }
    }

    /// Called at DisplayContent.onDisplayRemoved's original Policy.release slot. The
    /// PointerEventDispatcher has already disposed its listener list. The weak Policy field
    /// is cleared at the same original removal slot.
    pub(in crate::window_manager) fn release_gesture_reference(&self) {
        self.system_gestures.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).take();
    }

    /// Posts the two original `unregister` Runnables on Policy's UiThread Handler, in order.
    /// Java's observer callback closes over Policy strongly; each Rust field is cleared only
    /// after its posted unregister runs, so the same queued callbacks keep their owner alive
    /// while the native reference cycle is eventually broken without early cancellation.
    pub(in crate::window_manager) fn release_settings_observers(self: &Arc<Self>) -> Result<(), HandlerError> {
        if let Some(gesture) = self.gesture_settings_observer.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref().cloned() {
            let owner = Arc::downgrade(self);
            let posted = HandlerExecutor::new(&self.handler).execute_fallible(move || {
                gesture.unregister().map_err(CallbackFailure::from_boxed)?;
                if let Some(owner) = owner.upgrade() {
                    let removed = owner.gesture_settings_observer.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner).take();
                    drop(removed);
                }
                Ok(())
            });
            match posted { Ok(()) | Err(HandlerError::QueueClosed) => {}, Err(error) => return Err(error) }
        }
        if let Some(force) = self.force_nav_settings_observer.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref().cloned() {
            let owner = Arc::downgrade(self);
            let posted = HandlerExecutor::new(&self.handler).execute_fallible(move || {
                force.unregister().map_err(CallbackFailure::from_boxed)?;
                if let Some(owner) = owner.upgrade() {
                    let removed = owner.force_nav_settings_observer.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner).take();
                    drop(removed);
                }
                Ok(())
            });
            match posted { Ok(()) | Err(HandlerError::QueueClosed) => {}, Err(error) => return Err(error) }
        }
        Ok(())
    }

    /// DisplayContent removal invokes this after its own child-removal sequence, preserving
    /// DisplayPolicy.release's ATMS listener, observer-post, immersive-handler order.
    pub(in crate::window_manager) fn release(self: &Arc<Self>) -> Result<(), AnyError> {
        let display = self.display.upgrade().ok_or_else(|| io::Error::new(
            io::ErrorKind::Other, "DisplayContent released before DisplayPolicy.release"))?;
        let listener = self.app_transition_listener.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned().ok_or_else(|| io::Error::new(
                io::ErrorKind::Other, "DisplayPolicy transition listener is not assigned"))?;
        display.unregister_display_policy_transition_listener(&listener)
            .map_err(|error| io::Error::new(io::ErrorKind::Other, error))?;
        self.release_settings_observers()?;
        let immersive = self.immersive_mode_confirmation.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref().cloned()
            .ok_or_else(|| io::Error::new(
                io::ErrorKind::Other, "DisplayPolicy immersive confirmation is not assigned"))?;
        immersive.release();
        if let Some(service) = self.service.upgrade() {
            if service.pointer_location_enabled_for_policy() {
                return Err(io::Error::new(io::ErrorKind::Unsupported,
                    "DisplayPolicy.release pointer-location disable is unfinished").into());
            }
        }
        Ok(())
    }

    /// The exact listener allocated by Policy is first appended to legacy AppTransition,
    /// then to ATMS TransitionController. Both registries retain this same Arc identity.
    pub(in crate::window_manager) fn construct_through_transition_listener(self: &Arc<Self>,
        display_id: i32) -> Result<(), AnyError> {
        let listener = DisplayPolicyAppTransitionListener::new(
            self.context.clone(), display_id, self.handler.clone(),
            self.service_acquire_lock.clone(), self.status_bar_internal.clone());
        *self.app_transition_listener.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::clone(&listener));
        let display = self.display.upgrade().ok_or_else(|| io::Error::new(
            io::ErrorKind::Other, "DisplayContent released before transition registration"))?;
        display.register_display_policy_transition_listener(listener)?;
        Ok(())
    }

    /// Continues immediately after both transition-listener registrations. Each assignment
    /// remains visible on this same Policy if a later constructor call fails.
    pub(in crate::window_manager) fn construct_through_refresh_rate_policy(self: &Arc<Self>,
        is_default_display: bool) -> Result<(), AnyError> {
        let service = self.service.upgrade().ok_or_else(|| io::Error::new(
            io::ErrorKind::Other, "WMS released before DisplayPolicy helper construction"))?;
        let activity_thread = service.system_thread_for_policy();
        let immersive = ImmersiveModeConfirmation::new(&self.context,
            &activity_thread, &self.handler, service.vr_mode_enabled_for_policy(),
            self.can_system_bars_be_shown_by_user,
            crate::window_manager::wms_instance::resources::DOCK_ENTER_EXIT_DURATION,
            crate::window_manager::wms_instance::resources::CONFIG_IMMERSIVE_MODE_CONFIRMATION_PANIC)?;
        *self.immersive_mode_confirmation.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(immersive);
        if is_default_display {
            let screenshot = ScreenshotHelper::new(self.context.clone(), &activity_thread)?;
            *self.screenshot_helper.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(screenshot);
            self.has_status_bar.store(true, Ordering::Relaxed);
            let has_navigation_bar = self.context.context_boolean_classified(
                crate::window_manager::wms_instance::resources::CONFIG_SHOWNAVIGATIONBAR)?;
            self.has_navigation_bar.store(has_navigation_bar, Ordering::Relaxed);
            let override_keys = native_framework::native_system_properties::get("qemu.hw.mainkeys")?;
            match override_keys.as_str() {
                "1" => self.has_navigation_bar.store(false, Ordering::Relaxed),
                "0" => self.has_navigation_bar.store(true, Ordering::Relaxed),
                _ => {}
            }
        } else {
            self.has_status_bar.store(false, Ordering::Relaxed);
            // DisplayContent.supportsSystemDecorations is a separate non-default branch.
            return Err(io::Error::new(io::ErrorKind::Unsupported,
                "DisplayPolicy non-default supportsSystemDecorations is unfinished").into());
        }
        let display = self.display.upgrade().ok_or_else(|| io::Error::new(
            io::ErrorKind::Other, "DisplayContent released before RefreshRatePolicy"))?;
        let info = display.display_info_for_policy().map_err(|error|
            io::Error::new(io::ErrorKind::Other, error))?;
        let denylist = service.high_refresh_denylist_for_policy()?;
        let refresh = RefreshRatePolicy::new(&display, info, denylist).map_err(|error|
            io::Error::new(io::ErrorKind::Other, error))?;
        *self.refresh_rate_policy.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::new(refresh));
        Ok(())
    }

    /// The same per-display RefreshRatePolicy object. The short installation
    /// guard cannot span WindowState/transition or DMS calls made by the policy.
    pub(in crate::window_manager) fn refresh_rate_policy_for_window(&self)
        -> Result<Arc<RefreshRatePolicy>, CallbackFailure> {
        self.refresh_rate_policy.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(in crate::window_manager) fn is_window_excluded_from_content(&self, window: &crate::window_manager::window_state::WindowState)
        -> Result<bool, CallbackFailure> {
        let view = self.pointer_location_view.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let Some(view) = view else { return Ok(false); };
        Ok(view.get_window_token()?.as_ref() == Some(&window.client))
    }

    /// The Gesture observer is posted first. Force-nav observer is then allocated, its first
    /// USER_CURRENT Settings read is synchronous, and only then is its register Runnable posted.
    /// Both observer objects retain this Policy until release; queued registration is not a
    /// substitute for synchronous registration in the constructor.
    pub(in crate::window_manager) fn construct_through_settings_observers(self: &Arc<Self>)
        -> Result<(), AnyError> {
        let service = self.service.upgrade().ok_or_else(|| io::Error::new(
            io::ErrorKind::Other, "WMS released before DisplayPolicy observers"))?;
        let (settings, config) = service.settings_and_device_config_for_display_policy();
        let owner = Arc::clone(self);
        let on_gesture_change: Arc<dyn Fn() -> Result<(), CallbackFailure> + Send + Sync> =
            Arc::new(move || owner.global_lock.with_lock(|| {
                owner.on_configuration_changed()?;
                if !client_transient().map_err(crate::window_manager::display_area::ordering_failure)? {
                    let gestures = owner.system_gestures.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .as_ref().and_then(Weak::upgrade)
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    gestures.on_configuration_changed().map_err(CallbackFailure::from_boxed)?;
                }
                let display = owner.display.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                display.update_system_gesture_exclusion()?;
                Ok(())
            }));
        let gesture = GestureNavigationSettingsObserver::new(
            self.context.clone(), self.handler.clone(), settings.clone(), config,
            on_gesture_change);
        *self.gesture_settings_observer.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::clone(&gesture));
        let admission = HandlerExecutor::new(&self.handler).execute_fallible(move || {
            gesture.register().map_err(CallbackFailure::from_boxed)
        });
        match admission {
            Ok(()) | Err(HandlerError::QueueClosed) => {}
            Err(error) => return Err(Box::new(error)),
        }

        let owner = Arc::clone(self);
        let on_force_nav_change: Arc<dyn Fn() -> Result<(), CallbackFailure> + Send + Sync> =
            Arc::new(move || owner.update_force_show_nav_bar_settings());
        let force = ForceShowNavBarSettingsObserver::new(
            self.context.clone(), self.handler.clone(), settings, on_force_nav_change);
        *self.force_nav_settings_observer.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::clone(&force));
        let enabled = force.is_enabled().map_err(|error|
            io::Error::new(io::ErrorKind::Other, error))?;
        self.force_show_navigation_bar_enabled.store(enabled, Ordering::Relaxed);
        let admission = HandlerExecutor::new(&self.handler).execute_fallible(move || {
            force.register().map_err(CallbackFailure::from_boxed)
        });
        match admission {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(Box::new(error)),
        }
    }

    fn update_force_show_nav_bar_settings(&self) -> Result<(), CallbackFailure> {
        self.global_lock.with_lock(|| {
            let observer = self.force_nav_settings_observer.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().cloned().ok_or_else(|| CallbackFailure::new(io::Error::new(
                    io::ErrorKind::Other, "Force-nav settings observer is not assigned")))?;
            let enabled = observer.is_enabled().map_err(|error| CallbackFailure::new(
                io::Error::new(io::ErrorKind::Other, error)))?;
            self.force_show_navigation_bar_enabled.store(enabled, Ordering::Relaxed);
            self.update_system_bar_attributes()
        })
    }

    pub(in crate::window_manager) fn is_screen_on_early(&self) -> bool {
        self.screen_on_early.load(Ordering::SeqCst)
    }

    /// The same original volatile draw-complete field, not screen-on fully/readiness.
    pub(in crate::window_manager) fn is_window_manager_draw_complete(&self) -> bool {
        self.window_manager_draw_complete.load(Ordering::SeqCst)
    }

    /// DisplayContent calls this after the default PhoneWindowManager binding and before its
    /// per-display PiP controller. It reads this Policy's own Context and Display identity.
    pub(in crate::window_manager) fn get_window_corner_radius(&self) -> Result<f32, AnyError> {
        let display = self.display.upgrade().ok_or_else(|| io::Error::new(
            io::ErrorKind::Other, "DisplayContent released before corner-radius read"))?;
        let actual = display.display_for_policy().map_err(|error|
            io::Error::new(io::ErrorKind::Other, error))?;
        window_corner_radius(&self.context, &actual)
    }
}

/// DisplayPolicy.getWindowCornerRadius at DisplayContent's constructor slot.
/// The external-display gate precedes ScreenDecorationsUtils's Resources read;
/// the Framework helper's own support gate precedes Context.getDisplayNoVerify.
#[allow(dead_code)] // Called after this display's Policy/Rotation construction.
pub(in crate::window_manager) fn window_corner_radius(
    context: &NativeApplicationContext,
    display: &Display,
) -> Result<f32, AnyError> {
    if display.kind() != TYPE_INTERNAL {
        return Ok(0.0);
    }
    let resources = context.context_resources()?;
    if !resources.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.boolean(crate::window_manager::wms_instance::resources::CONFIG_SUPPORTSROUNDEDCORNERSONWINDOWS)? {
        return Ok(0.0);
    }
    let actual_display = context.get_display_no_verify()?.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "NullPointerException: Context.getDisplayNoVerify returned null",
        )
    })?;
    let id = actual_display.unique_id().unwrap_or_default();
    native_framework::display_geometry::window_corner_radius(resources.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?, &id)
}

static POLICY_CLASS: OnceCell<Result<PolicyClass, String>> = OnceCell::new();

#[allow(dead_code)]
pub(in crate::window_manager) struct PolicyClass {
    /// `persist.wm.debug.cached_insets_switch` is a class-initializer snapshot.
    pub(in crate::window_manager) use_cached_insets_for_display_switch: bool,
}

#[allow(dead_code)]
pub(in crate::window_manager) fn initialize_policy_class() -> Result<&'static PolicyClass, &'static str> {
    POLICY_CLASS
        .get_or_init(|| {
            native_framework::native_system_properties::get_boolean("persist.wm.debug.cached_insets_switch", true)
                .map(|use_cached_insets_for_display_switch| PolicyClass {
                    use_cached_insets_for_display_switch,
                })
                .map_err(|error| error.to_string())
        })
        .as_ref()
        .map_err(String::as_str)
}

/// One Java `DecorInsets.Info`, initially empty and dirty; its first `get`
/// invokes DisplayContent.updateDisplayFrames and Policy.simulateLayoutDisplay.
#[allow(dead_code)]
#[derive(Clone)]
pub(in crate::window_manager) struct DecorInsetsInfo {
    non_decor_insets: Rect,
    config_insets: Rect,
    non_decor_frame: Rect,
    config_frame: Rect,
    last_insets_source_count: i32,
    need_update: bool,
}
impl Default for DecorInsetsInfo {
    fn default() -> Self {
        Self {
            non_decor_insets: Rect::default(),
            config_insets: Rect::default(),
            non_decor_frame: Rect::default(),
            config_frame: Rect::default(),
            last_insets_source_count: 0,
            need_update: true,
        }
    }
}

impl DecorInsetsInfo {
    fn update(&mut self, display: &DisplayContent, policy: &DisplayPolicy,
        rotation: i32, width: i32, height: i32) -> Result<(), PlacementError> {
        let frames = display.temporary_decor_display_frames(rotation, width, height)?;
        let source_count = policy.simulate_layout_display_for_decor(&frames)?;
        let state = frames.insets_state();
        let state = state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let frame = state.display_frame();
        const DISPLAY_CUTOUT: i32 = 1 << 7;
        const NAVIGATION_BARS: i32 = 1 << 1;
        const STATUS_BARS: i32 = 1;
        let decor = state.calculate_insets(frame, DISPLAY_CUTOUT | NAVIGATION_BARS, true);
        let status_bar = state.calculate_insets(frame, STATUS_BARS, true);
        self.non_decor_insets = Rect { left: decor[0], top: decor[1],
            right: decor[2], bottom: decor[3] };
        self.config_insets = Rect { left: status_bar[0].max(decor[0]),
            top: status_bar[1].max(decor[1]), right: status_bar[2].max(decor[2]),
            bottom: status_bar[3].max(decor[3]) };
        self.non_decor_frame = inset_frame(frame, self.non_decor_insets);
        self.config_frame = inset_frame(frame, self.config_insets);
        self.last_insets_source_count = source_count;
        self.need_update = false;
        Ok(())
    }

    #[allow(dead_code)] // Read by DisplayContent.computeScreenAppConfiguration.
    pub(in crate::window_manager) fn non_decor_frame(&self) -> Rect { self.non_decor_frame }

    #[allow(dead_code)] // Read by DisplayContent.computeScreenAppConfiguration.
    pub(in crate::window_manager) fn config_frame(&self) -> Rect { self.config_frame }
    pub(in crate::window_manager) fn non_decor_insets(&self) -> Rect { self.non_decor_insets }
    pub(in crate::window_manager) fn config_insets(&self) -> Rect { self.config_insets }
}

fn inset_frame(frame: Rect, insets: Rect) -> Rect {
    Rect { left: frame.left.wrapping_add(insets.left),
        top: frame.top.wrapping_add(insets.top),
        right: frame.right.wrapping_sub(insets.right),
        bottom: frame.bottom.wrapping_sub(insets.bottom) }
}

/// The four per-rotation objects and a separate temporary Info are allocated
/// during DisplayPolicy's constructor before any Context resource reads.
#[allow(dead_code)]
pub(in crate::window_manager) struct DecorInsets {
    display: Weak<DisplayContent>,
    by_rotation: [DecorInsetsInfo; 4],
    temporary: DecorInsetsInfo,
}
#[allow(dead_code)]
impl DecorInsets {
    pub(in crate::window_manager) fn new(display: &Arc<DisplayContent>) -> Self {
        // Java field initialization creates mTmpInfo before entering the
        // constructor; its loop then allocates rotation entries 3, 2, 1, 0.
        let temporary = DecorInsetsInfo::default();
        let info3 = DecorInsetsInfo::default();
        let info2 = DecorInsetsInfo::default();
        let info1 = DecorInsetsInfo::default();
        let info0 = DecorInsetsInfo::default();
        Self {
            display: Arc::downgrade(display),
            by_rotation: [info0, info1, info2, info3],
            temporary,
        }
    }

    fn get(&mut self, policy: &DisplayPolicy, rotation: i32, width: i32, height: i32)
        -> Result<DecorInsetsInfo, PlacementError> {
        let index = usize::try_from(rotation)
            .map_err(|_| "DecorInsets rotation is outside [0, 3]")?;
        let info = self.by_rotation.get_mut(index)
            .ok_or("DecorInsets rotation is outside [0, 3]")?;
        if info.need_update {
            let display = self.display.upgrade().ok_or("DisplayContent released during DecorInsets")?;
            info.update(&display, policy, rotation, width, height)?;
        }
        Ok(info.clone())
    }

    pub(in crate::window_manager) fn invalidate(&mut self) {
        for info in &mut self.by_rotation {
            info.need_update = true;
        }
    }

    pub(in crate::window_manager) fn copy_from(&mut self, source: &Self) {
        for (destination, value) in self.by_rotation.iter_mut().zip(&source.by_rotation) {
            *destination = value.clone();
            destination.need_update = false;
        }
    }
}


impl DisplayPolicy {
    /// Original DisplayPolicy.dump for the full WMS ANR snapshot. The caller
    /// holds the original Global monitor; field guards never cross printing.
    pub(in crate::window_manager) fn dump_anr(&self,
        writer: &native_framework::native_fast_print_writer::FastPrintWriter<'_>,
        outer_prefix: &[u16]) -> Result<(), CallbackFailure> {
        use crate::window_manager::wms_instance::anr_diagnostics::{print, print_str, line, line_str};
        use native_framework::native_view_debug::{flags_to_string, FlagField};
        print(writer, outer_prefix)?; line_str(writer, "DisplayPolicy")?;
        let mut prefix = outer_prefix.to_vec(); prefix.extend([32, 32]);
        let mut inner = prefix.clone(); inner.extend([32, 32]);
        macro_rules! bars {($field:ident) => {{
            self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner).$field
        }};}
        macro_rules! post {($field:ident) => {{
            self.post_layout.lock().unwrap_or_else(std::sync::PoisonError::into_inner).$field
        }};}
        macro_rules! window {($state:ident,$field:ident,$label:literal) => {{
            if self.$state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).$field.is_some() {
                print(writer, &prefix)?; print_str(writer, $label)?;
                let value = { self.$state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).$field.clone() };
                let text = value.as_ref().map_or_else(|| "null".to_utf16_vec(), |window| window.diagnostic_string());
                line(writer, &text)?;
            }
        }};}
        macro_rules! gesture {($index:expr,$label:literal) => {{
            if self.windows.lock().unwrap_or_else(std::sync::PoisonError::into_inner).gesture_hosts[$index].is_some() {
                print(writer, &prefix)?; print_str(writer, $label)?;
                let value = { self.windows.lock().unwrap_or_else(std::sync::PoisonError::into_inner).gesture_hosts[$index].clone() };
                let text = value.as_ref().map_or_else(|| "null".to_utf16_vec(), |window| window.diagnostic_string());
                line(writer, &text)?;
            }
        }};}
        print(writer, &prefix)?; print_str(writer, "mCarDockEnablesAccelerometer=")?;
        print_str(writer, &self.car_dock_enables_accelerometer.to_string())?;
        print_str(writer, " mDeskDockEnablesAccelerometer=")?;
        line_str(writer, &self.desk_dock_enables_accelerometer.to_string())?;
        print(writer, &prefix)?; print_str(writer, "mDockMode=")?;
        print_str(writer, &Intent::dock_state_to_string(self.dock_mode.load(Ordering::SeqCst)))?;
        print_str(writer, " mLidState=")?;
        line_str(writer, &crate::native_phone_window_manager::lid_state_to_string(self.lid_state.load(Ordering::SeqCst)))?;
        print(writer, &prefix)?; print_str(writer, "mAwake=")?; print_str(writer, &self.awake.load(Ordering::SeqCst).to_string())?;
        print_str(writer, " mScreenOnEarly=")?; print_str(writer, &self.screen_on_early.load(Ordering::SeqCst).to_string())?;
        print_str(writer, " mScreenOnFully=")?; line_str(writer, &self.screen_on_fully.load(Ordering::SeqCst).to_string())?;
        print(writer, &prefix)?; print_str(writer, "mKeyguardDrawComplete=")?;
        print_str(writer, &self.keyguard_draw_complete.load(Ordering::SeqCst).to_string())?;
        print_str(writer, " mWindowManagerDrawComplete=")?;
        line_str(writer, &self.window_manager_draw_complete.load(Ordering::SeqCst).to_string())?;
        print(writer, &prefix)?; print_str(writer, "mHdmiPlugged=")?;
        line_str(writer, &self.hdmi_plugged.load(Ordering::SeqCst).to_string())?;
        if bars!(last_disable_flags) != 0 {
            print(writer, &prefix)?; print_str(writer, "mLastDisableFlags=0x")?;
            line_str(writer, &format!("{:x}", bars!(last_disable_flags) as u32))?;
        }
        if bars!(last_appearance) != 0 {
            print(writer, &prefix)?; print_str(writer, "mLastAppearance=")?;
            line_str(writer, &flags_to_string(FlagField::InsetsAppearance, bars!(last_appearance)))?;
        }
        if bars!(last_behavior) != 0 {
            print(writer, &prefix)?; print_str(writer, "mLastBehavior=")?;
            line_str(writer, &flags_to_string(FlagField::InsetsBehavior, bars!(last_behavior)))?;
        }
        print(writer, &prefix)?; print_str(writer, "mShowingDream=")?; print_str(writer, &post!(showing_dream).to_string())?;
        print_str(writer, " mDreamingLockscreen=")?; line_str(writer, &post!(dreaming_lockscreen).to_string())?;
        window!(windows, status_bar, "mStatusBar=");
        window!(windows, notification_shade, "mExpandedPanel=");
        print(writer, &prefix)?; print_str(writer, "isKeyguardShowing=")?;
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        line_str(writer, &service.policy_for_display_content().map_err(CallbackFailure::new)?.is_keyguard_showing().to_string())?;
        if self.windows.lock().unwrap_or_else(std::sync::PoisonError::into_inner).navigation_bar.is_some() {
            print(writer, &prefix)?; print_str(writer, "mNavigationBar=")?;
            let value = { self.windows.lock().unwrap_or_else(std::sync::PoisonError::into_inner).navigation_bar.clone() };
            let text = value.as_ref().map_or_else(|| "null".to_utf16_vec(), |window| window.diagnostic_string());
            line(writer, &text)?;
            print(writer, &prefix)?; print_str(writer, "mNavBarOpacityMode=")?; line_str(writer, &self.nav_bar_opacity_mode.load(Ordering::SeqCst).to_string())?;
            print(writer, &prefix)?; print_str(writer, "mNavigationBarCanMove=")?; line_str(writer, &self.navigation_bar_can_move.load(Ordering::SeqCst).to_string())?;
            print(writer, &prefix)?; print_str(writer, "mNavigationBarPosition=")?; line_str(writer, &bars!(navigation_bar_position).to_string())?;
        }
        gesture!(0, "mLeftGestureHost="); gesture!(1, "mTopGestureHost=");
        gesture!(2, "mRightGestureHost="); gesture!(3, "mBottomGestureHost=");
        window!(windows, focused_window, "mFocusedWindow=");
        window!(windows, top_fullscreen_opaque_window, "mTopFullscreenOpaqueWindowState=");
        if !self.system_bar_color_apps_for_policy().is_empty() {
            print(writer, &prefix)?; print_str(writer, "mSystemBarColorApps=")?;
            let colors = self.system_bar_color_apps_for_policy();
            let text = colors.to_string_original(&mut Self::color_app_text)?;
            line(writer, text.as_slice())?;
        }
        if !self.relaunching_color_apps_for_policy().is_empty() {
            print(writer, &prefix)?; print_str(writer, "mRelaunchingSystemBarColorApps=")?;
            let relaunching = self.relaunching_color_apps_for_policy();
            let text = relaunching.to_string_original(&mut Self::color_app_text)?;
            line(writer, text.as_slice())?;
        }
        window!(system_bars, nav_color_candidate, "mNavBarColorWindowCandidate=");
        window!(system_bars, nav_background_window, "mNavBarBackgroundWindow=");
        if self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_status_regions.is_some() {
            print(writer, &prefix)?; line_str(writer, "mLastStatusBarAppearanceRegions=")?;
            let count = { self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_status_regions.as_ref().map(|values| values.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len()) }
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            for index in (0..count).rev() {
                print(writer, &inner)?;
                let value = { self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_status_regions.as_ref().map(|values| values.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(index).cloned()) }
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?.ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
                line_str(writer, &value.map_or_else(|| "null".to_owned(), |value| value.to_string_native()))?;
            }
        }
        if self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_letterbox_details.is_some() {
            print(writer, &prefix)?; line_str(writer, "mLastLetterboxDetails=")?;
            let count = { self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_letterbox_details.as_ref().map(|values| values.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len()) }
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            for index in (0..count).rev() {
                print(writer, &inner)?;
                let value = { self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_letterbox_details.as_ref().map(|values| values.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(index).cloned()) }
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?.ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
                line_str(writer, &value.map_or_else(|| "null".to_owned(), |value| value.to_string_native()))?;
            }
        }
        if !self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner).status_background_windows.is_empty() {
            print(writer, &prefix)?; line_str(writer, "mStatusBarBackgroundWindows=")?;
            let count = { self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner).status_background_windows.len() };
            for index in (0..count).rev() {
                let value = { self.system_bars.lock().unwrap_or_else(std::sync::PoisonError::into_inner).status_background_windows.get(index).cloned() }
                    .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
                print(writer, &inner)?; line(writer, &value.diagnostic_string())?;
            }
        }
        print(writer, &prefix)?; print_str(writer, "mTopIsFullscreen=")?; line_str(writer, &bars!(top_is_fullscreen).to_string())?;
        print(writer, &prefix)?; print_str(writer, "mForceShowNavigationBarEnabled=")?;
        print_str(writer, &self.force_show_navigation_bar_enabled.load(Ordering::SeqCst).to_string())?;
        print_str(writer, " mAllowLockscreenWhenOn=")?; line_str(writer, &post!(allow_lockscreen_when_on).to_string())?;
        print(writer, &prefix)?; print_str(writer, "mRemoteInsetsControllerControlsSystemBars=")?;
        line_str(writer, &self.remote_insets_controller_controls_system_bars.load(Ordering::SeqCst).to_string())?;
        print(writer, &prefix)?; line_str(writer, "mDecorInsetsInfo:")?;
        self.dump_decor_insets_anr(writer, &inner)?;
        if !client_transient().map_err(crate::window_manager::display_area::ordering_failure)? {
            let value = { self.system_gestures.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone() };
            let value = value.and_then(|value| value.upgrade()).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            value.dump_anr(writer, &prefix)?;
        }
        print(writer, &prefix)?; line_str(writer, "Looper state:")?;
        let mut looper_prefix = prefix; looper_prefix.extend([32, 32]);
        // The same Handler's queue transfers exactly one owned lease. The
        // resident callee consumes it on every success/failure/early return.
        unsafe { native_framework::native_handler_runtime_owner::dump_looper_on_owned_queue(
            self.handler.queue().into_owned_native_handle(), &looper_prefix, &mut |units| {
                line(writer, units).map_err(|failure|
                    native_framework::native_handler_runtime_owner::CallbackFailure::from_owned_runtime_handle(
                        failure.into_owned_handle()))
            }) }.map_err(|failure| unsafe { CallbackFailure::from_owned_handle(failure.into_owned_runtime_handle()) })
    }

    fn color_app_text(value: Option<&ResidentValue>) -> Result<Vec<u16>, CallbackFailure> {
        let Some(value) = value else { return Ok("null".to_utf16_vec()); };
        let activity = unsafe { crate::window_manager::activity_record::ActivityRecord::from_policy_resident_reference(value.as_reference()) }?;
        activity.diagnostic_string().map(|text| text.to_utf16_vec())
    }

    fn dump_decor_insets_anr(&self,
        writer: &native_framework::native_fast_print_writer::FastPrintWriter<'_>,
        prefix: &[u16]) -> Result<(), CallbackFailure> {
        for rotation in 0..4 {
            let info = self.decor_insets.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .by_rotation[rotation].clone();
            let mut text = prefix.to_vec();
            text.extend(native_framework::native_surface::Surface::rotation_to_string(rotation as i32).encode_utf16());
            text.extend(format!("={{nonDecorInsets={}, configInsets={}, nonDecorFrame={}, configFrame={}}}",
                info.non_decor_insets.to_short_string_native(), info.config_insets.to_short_string_native(),
                info.non_decor_frame.to_short_string_native(), info.config_frame.to_short_string_native()).encode_utf16());
            crate::window_manager::wms_instance::anr_diagnostics::line(writer, &text)?;
        }
        Ok(())
    }
}


// Existing Object.hashCode profile of the original same-AR Reference, not a
// new exported Rust-owner bridge. The class owner alone reads its hash slot.
// API: M:java.lang.Object#hashCode()
unsafe extern "C" fn hash_policy_activity(data: *const std::ffi::c_void, output: *mut i32) -> *mut std::ffi::c_void {
    output.write((*data.cast::<crate::window_manager::activity_record::ActivityRecord>()).original_identity_hash_code_for_policy());
    std::ptr::null_mut()
}
// Same finite Set only accepts the canonical AR allocation issued by its owner.
// Object.equals is reference identity, independent of a possibly colliding hash.
// API: M:java.lang.Object#equals(Object)
unsafe extern "C" fn equals_policy_activity(data: *const std::ffi::c_void,
    other: *const native_framework::native_application_abi::Reference, output: *mut bool) -> *mut std::ffi::c_void {
    output.write(other.as_ref().map_or(false, |other| data == other.as_ptr()));
    std::ptr::null_mut()
}
