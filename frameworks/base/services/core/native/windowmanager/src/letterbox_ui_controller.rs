// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! ActivityRecord's LetterboxUiController, from policy and layout to surface and input.

#[cfg(native_services_image)]
use native_framework::native_floating_decimal as native_float_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_framework::native_compat_changes_client::is_change_enabled_by_package;
use native_framework::native_context_impl::NativeContextPackageManager;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_letterbox_details::LetterboxDetails;
use native_framework::native_rect::Rect;
use crate::window_manager::letterbox_configuration::LetterboxConfiguration;
use crate::window_manager::activity_record::ActivityRecord;
use crate::window_manager::display_content::DisplayContent;
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, Ordering};

mod letterbox;
use letterbox::{Letterbox, SurfaceStyle};

pub(in crate::window_manager) trait LetterboxDestroyListener: Send + Sync {
    fn update_inherited_letterbox(&self) -> Result<(), CallbackFailure>;
}
pub(in crate::window_manager) trait LetterboxConfigListener: Send + Sync {
    fn on_removed(&self) -> Result<(), CallbackFailure>;
}

pub(in crate::window_manager) struct LetterboxCleanup {
    letterbox: Option<Arc<Letterbox>>,
    destroy_listeners: Vec<Arc<dyn LetterboxDestroyListener>>,
    config_listener: Option<Arc<dyn LetterboxConfigListener>>,
}

const PROPERTY_IGNORE_REQUESTED_ORIENTATION: &str =
    "android.window.PROPERTY_COMPAT_IGNORE_REQUESTED_ORIENTATION";
const PROPERTY_ALLOW_IGNORING_ORIENTATION_REQUEST_WHEN_LOOP_DETECTED: &str =
    "android.window.PROPERTY_COMPAT_ALLOW_IGNORING_ORIENTATION_REQUEST_WHEN_LOOP_DETECTED";
const PROPERTY_ENABLE_FAKE_FOCUS: &str =
    "android.window.PROPERTY_COMPAT_ENABLE_FAKE_FOCUS";
const PROPERTY_CAMERA_ALLOW_FORCE_ROTATION: &str =
    "android.window.PROPERTY_CAMERA_COMPAT_ALLOW_FORCE_ROTATION";
const PROPERTY_CAMERA_ALLOW_REFRESH: &str =
    "android.window.PROPERTY_CAMERA_COMPAT_ALLOW_REFRESH";
const PROPERTY_CAMERA_ENABLE_REFRESH_VIA_PAUSE: &str =
    "android.window.PROPERTY_CAMERA_COMPAT_ENABLE_REFRESH_VIA_PAUSE";
const PROPERTY_ALLOW_ORIENTATION_OVERRIDE: &str =
    "android.window.PROPERTY_COMPAT_ALLOW_ORIENTATION_OVERRIDE";
const PROPERTY_ALLOW_DISPLAY_ORIENTATION_OVERRIDE: &str =
    "android.window.PROPERTY_COMPAT_ALLOW_DISPLAY_ORIENTATION_OVERRIDE";
const PROPERTY_ALLOW_MIN_ASPECT_RATIO_OVERRIDE: &str =
    "android.window.PROPERTY_COMPAT_ALLOW_MIN_ASPECT_RATIO_OVERRIDE";
const PROPERTY_ALLOW_RESIZEABLE_ACTIVITY_OVERRIDES: &str =
    "android.window.PROPERTY_COMPAT_ALLOW_RESIZEABLE_ACTIVITY_OVERRIDES";

// ActivityInfo.isChangeEnabled delegates to CompatChanges with application package
// and UserHandle.getUserHandleForUid(application UID). Keep the original query order.
const OVERRIDE_ANY_ORIENTATION: i64 = 265464455;
const OVERRIDE_TO_PORTRAIT: i64 = 265452344;
const OVERRIDE_TO_REVERSE_LANDSCAPE: i64 = 266124927;
const OVERRIDE_TO_NOSENSOR: i64 = 265451093;
const OVERRIDE_ORIENTATION_ONLY_FOR_CAMERA: i64 = 265456536;
const OVERRIDE_USE_DISPLAY_LANDSCAPE_NATURAL_ORIENTATION: i64 = 255940284;
const OVERRIDE_RESPECT_REQUESTED_ORIENTATION: i64 = 236283604;
const OVERRIDE_CAMERA_DISABLE_FORCE_ROTATION: i64 = 263959004;
const OVERRIDE_CAMERA_DISABLE_REFRESH: i64 = 264304459;
const OVERRIDE_CAMERA_ENABLE_REFRESH_VIA_PAUSE: i64 = 264301586;
const OVERRIDE_ENABLE_COMPAT_IGNORE_REQUESTED_ORIENTATION: i64 = 254631730;
const OVERRIDE_ENABLE_COMPAT_IGNORE_ORIENTATION_REQUEST_WHEN_LOOP_DETECTED: i64 = 273509367;
const OVERRIDE_ENABLE_COMPAT_FAKE_FOCUS: i64 = 263259275;
const OVERRIDE_MIN_ASPECT_RATIO: i64 = 174042980;
const FORCE_RESIZE_APP: i64 = 174042936;
const FORCE_NON_RESIZE_APP: i64 = 181136395;

fn property(manager: &NativeContextPackageManager, package: &str, enabled: bool,
    name: &str) -> Result<Option<bool>, CallbackFailure> {
    if !enabled { return Ok(None); }
    // NameNotFound leaves Java's nullable Boolean null. A present non-Boolean
    // Property.getBoolean returns false; Package's retained manager projects it.
    manager.application_boolean_property(name, package).map_err(native_framework::native_binder_death::failure::status_to_callback_failure)
}

fn change(change_id: i64, package: &str, user_id: i32)
    -> Result<bool, CallbackFailure> {
    is_change_enabled_by_package(change_id, package, user_id).map_err(native_framework::native_binder_death::failure::status_to_callback_failure)
}

/// Original final field values; no property or CompatChanges result is prefetched
/// outside `new`, cached by WMS, or shared with a different ActivityRecord.
#[allow(dead_code)] // Original UI/rotation methods consume these after ActivityRecord attach.
pub(in crate::window_manager) struct LetterboxUiController {
    cleanup: Arc<Mutex<LetterboxCleanup>>,
    first_opaque_activity_beneath: Mutex<Option<Arc<crate::window_manager::activity_record::ActivityRecord>>>,
    inherited_app_compat_state: AtomicI32,
    inherited_compat_display_insets: Mutex<Option<Arc<crate::window_manager::activity_record::CompatDisplayInsets>>>,
    time_ms_last_set_orientation_request: AtomicI64,
    set_orientation_request_counter: AtomicI32,
    relaunching_after_requested_orientation_changed: AtomicBool,
    // Original mShowWallpaperForLetterboxBackground. Its layout producer updates
    // this same field, independently of the Letterbox object's nullable surface.
    show_wallpaper_for_letterbox_background: AtomicBool,
    // Original mDoubleTapEvent starts false and is consumed by Task.fillTaskInfo.
    // The actual input/double-tap writer remains with this original controller.
    double_tap_event: AtomicBool,
    last_should_show_letterbox_ui: AtomicBool,
    ignore_requested_orientation: Option<bool>,
    allow_ignoring_orientation_request_when_loop_detected: Option<bool>,
    fake_focus: Option<bool>,
    camera_allow_force_rotation: Option<bool>,
    camera_allow_refresh: Option<bool>,
    camera_enable_refresh_via_pause: Option<bool>,
    allow_orientation_override: Option<bool>,
    allow_display_orientation_override: Option<bool>,
    allow_min_aspect_ratio_override: Option<bool>,
    allow_resizeable_activity_overrides: Option<bool>,
    override_any_orientation: bool,
    override_to_portrait: bool,
    override_to_reverse_landscape: bool,
    override_to_nosensor: bool,
    override_orientation_only_for_camera: bool,
    override_use_display_landscape_natural_orientation: bool,
    override_respect_requested_orientation: bool,
    override_camera_disable_force_rotation: bool,
    override_camera_disable_refresh: bool,
    override_camera_enable_refresh_via_pause: bool,
    override_enable_compat_ignore_requested_orientation: bool,
    override_enable_compat_ignore_orientation_request_when_loop_detected: bool,
    override_enable_compat_fake_focus: bool,
    override_min_aspect_ratio: bool,
    override_force_resize_app: bool,
    override_force_non_resize_app: bool,
}

impl LetterboxUiController {
    pub(in crate::window_manager) fn fixed_orientation_aspect_ratio(activity: &ActivityRecord, display: Option<&DisplayContent>)
        -> Result<f32, CallbackFailure> {
        let config = activity.service_for_window_layout()?.letterbox_configuration_for_activity()
            .map_err(CallbackFailure::new)?;
        // The DisplayRotation constructor admits displays without a FoldController.
        if config.camera_compat_split_screen_aspect_ratio_enabled() && !activity.should_create_compat_display_insets()? {
            if let Some(display) = display {
                if display.camera_compat_treatment_active(activity)? { return activity.split_screen_aspect_ratio(); }
            }
        }
        if activity.should_create_compat_display_insets()? {
            if config.split_screen_aspect_ratio_for_unresizable_apps_enabled() && display.is_some() {
                return activity.split_screen_aspect_ratio();
            }
            let ratio = config.default_min_aspect_ratio_for_unresizable_apps();
            if ratio > 1.0 { return Ok(ratio); }
        }
        if config.display_aspect_ratio_for_fixed_orientation_enabled() {
            if let Some(display) = display {
                let bounds = display.configuration_pair_for_child().map_err(crate::window_manager::display_area::ordering_failure)?.0.window.bounds;
                return Ok(ActivityRecord::aspect_ratio_of_bounds(bounds));
            }
        }
        Ok(config.fixed_orientation_letterbox_aspect_ratio())
    }

    pub(in crate::window_manager) fn horizontal_position_multiplier(activity: &ActivityRecord, screen: Rect,
        parent_app: Rect, parent_orientation: i32, parent_mode: i32) -> Result<f32, CallbackFailure> {
        let config = activity.service_for_window_layout()?.letterbox_configuration_for_activity()
            .map_err(CallbackFailure::new)?;
        if Self::horizontal_reachability_enabled(activity, &config, screen, parent_app, parent_orientation, parent_mode)? {
            return Self::position_multiplier(config.horizontal_reachability_position(false));
        }
        Ok(config.horizontal_position_multiplier())
    }

    pub(in crate::window_manager) fn vertical_position_multiplier(activity: &ActivityRecord, screen: Rect,
        parent_bounds: Rect, parent_orientation: i32, parent_mode: i32) -> Result<f32, CallbackFailure> {
        let config = activity.service_for_window_layout()?.letterbox_configuration_for_activity()
            .map_err(CallbackFailure::new)?;
        if Self::vertical_reachability_enabled(activity, &config, screen, parent_bounds, parent_orientation, parent_mode)? {
            return Self::position_multiplier(config.vertical_reachability_position(false));
        }
        Ok(config.vertical_position_multiplier())
    }

    fn position_multiplier(position: i32) -> Result<f32, CallbackFailure> {
        match position {
            0 => Ok(0.0),
            1 => Ok(0.5),
            2 => Ok(1.0),
            value => Err(crate::window_manager::display_area::ordering_failure(format!("Unexpected letterbox position type: {value}"))),
        }
    }

    fn horizontal_reachability_enabled(activity: &ActivityRecord, config: &LetterboxConfiguration,
        screen: Rect, parent_app: Rect, parent_orientation: i32, parent_mode: i32) -> Result<bool, CallbackFailure> {
        Ok(config.horizontal_reachability_enabled() && parent_mode == 1 && parent_orientation == 2
            && activity.orientation_for_letterbox_reachability()? == 1 && parent_app.height() <= screen.height())
    }

    fn vertical_reachability_enabled(activity: &ActivityRecord, config: &LetterboxConfiguration,
        screen: Rect, parent_bounds: Rect, parent_orientation: i32, parent_mode: i32) -> Result<bool, CallbackFailure> {
        Ok(config.vertical_reachability_enabled() && parent_mode == 1 && parent_orientation == 1
            && activity.orientation_for_letterbox_reachability()? == 2 && parent_bounds.width() == screen.width())
    }

    pub(in crate::window_manager) fn position_for_logging(activity: &ActivityRecord) -> Result<i32, CallbackFailure> {
        let config = activity.service_for_window_layout()?.letterbox_configuration_for_activity()
            .map_err(CallbackFailure::new)?;
        let (screen, parent) = activity.letterbox_reachability_configuration()?;
        let mode = parent.window.windowing_mode;
        if let Some(app_bounds) = parent.window.app_bounds {
            if Self::horizontal_reachability_enabled(activity, &config, screen, app_bounds, parent.orientation, mode)? {
                return Self::position_value(config.horizontal_reachability_position(false), [3, 2, 4]);
            }
        }
        if Self::vertical_reachability_enabled(activity, &config, screen, parent.window.bounds, parent.orientation, mode)? {
            return Self::position_value(config.vertical_reachability_position(false), [5, 2, 6]);
        }
        Ok(0) // AppCompatStateChanged.LetterboxPosition.UNKNOWN_POSITION.
    }

    fn position_value<T: Copy>(position: i32, values: [T; 3]) -> Result<T, CallbackFailure> {
        values.get(position as usize).copied().ok_or_else(|| crate::window_manager::display_area::ordering_failure(
            format!("Unexpected letterbox position type: {position}")))
    }

    fn handle_horizontal_double_tap(activity: &ActivityRecord, inner: Rect, x: i32) -> Result<(), CallbackFailure> {
        let config = activity.service_for_window_layout()?.letterbox_configuration_for_activity()
            .map_err(CallbackFailure::new)?;
        let (screen, parent) = activity.letterbox_reachability_configuration()?;
        let parent_app = parent.window.app_bounds.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !Self::horizontal_reachability_enabled(activity, &config, screen, parent_app,
            parent.orientation, parent.window.windowing_mode)? || activity.is_in_transition_for_input_sink()?
            || (inner.left..=inner.right).contains(&x) {
            return Ok(());
        }
        config.advance_horizontal_reachability(if x < inner.left { -1 } else { 1 });
        activity.letterbox_for_layout()?.double_tap_event.store(true, Ordering::Relaxed);
        activity.recompute_configuration_for_letterbox()
    }

    fn handle_vertical_double_tap(activity: &ActivityRecord, inner: Rect, y: i32) -> Result<(), CallbackFailure> {
        let config = activity.service_for_window_layout()?.letterbox_configuration_for_activity()
            .map_err(CallbackFailure::new)?;
        let (screen, parent) = activity.letterbox_reachability_configuration()?;
        if !Self::vertical_reachability_enabled(activity, &config, screen, parent.window.bounds,
            parent.orientation, parent.window.windowing_mode)? || activity.is_in_transition_for_input_sink()?
            || (inner.top..=inner.bottom).contains(&y) {
            return Ok(());
        }
        config.advance_vertical_reachability(if y < inner.top { -1 } else { 1 });
        activity.letterbox_for_layout()?.double_tap_event.store(true, Ordering::Relaxed);
        activity.recompute_configuration_for_letterbox()
    }

    /// Original per-Activity setRequestedOrientation policy, under the same
    /// ATMS/WMS global monitor as its Record caller. No short field guard crosses
    /// the real camera query, Activity diagnostic, logger or callback return.
    pub(in crate::window_manager) fn should_ignore_requested_orientation(&self,
        activity: &crate::window_manager::activity_record::ActivityRecord, requested: i32)
        -> Result<bool, CallbackFailure> {
        let config = activity.service_for_window_layout()?.letterbox_configuration_for_activity()
            .map_err(CallbackFailure::new)?;
        if config.is_policy_for_ignoring_requested_orientation_enabled()
            && self.ignore_requested_orientation != Some(false)
            && (self.ignore_requested_orientation == Some(true)
                || self.override_enable_compat_ignore_requested_orientation) {
            if self.relaunching_after_requested_orientation_changed.load(Ordering::Relaxed) {
                Self::warn_ignored_orientation(activity, requested,
                    " due to relaunching after setRequestedOrientation for ")?;
                return Ok(true);
            }
            let display = activity.with_container_for_removal(|container|
                container.display_content())?.map_err(crate::window_manager::display_area::ordering_failure)?;
            if let Some(display) = display {
                if display.camera_compat_treatment_active(activity)? {
                    Self::warn_ignored_orientation(activity, requested,
                        " due to camera compat treatment for ")?;
                    return Ok(true);
                }
            }
        }
        if config.is_policy_for_ignoring_requested_orientation_enabled()
            && self.allow_ignoring_orientation_request_when_loop_detected != Some(false)
            && self.override_enable_compat_ignore_orientation_request_when_loop_detected {
            let now = native_framework::current_time_millis();
            let previous = self.time_ms_last_set_orientation_request.load(Ordering::Relaxed);
            let count = if now.wrapping_sub(previous) < 1000 {
                self.set_orientation_request_counter.load(Ordering::Relaxed).wrapping_add(1)
            } else { 0 };
            self.set_orientation_request_counter.store(count, Ordering::Relaxed);
            self.time_ms_last_set_orientation_request.store(now, Ordering::Relaxed);
            if self.set_orientation_request_counter.load(Ordering::Relaxed) >= 2
                && !activity.is_letterboxed_for_fixed_orientation_and_aspect_ratio() {
                Self::warn_ignored_orientation(activity, requested,
                    " as orientation request loop was detected for ")?;
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn warn_ignored_orientation(activity: &crate::window_manager::activity_record::ActivityRecord,
        requested: i32, reason: &str) -> Result<(), CallbackFailure> {
        let orientation = native_framework::native_activity_info_config::screen_orientation_to_string(requested);
        let record = activity.diagnostic_string()?;
        let message = format!("Ignoring orientation update to {orientation}{reason}{record}");
        native_framework::native_log_output::warning_nullable(
            native_framework::native_log_output::SYSTEM,
            Some(&"ActivityTaskManager".to_utf16_vec()),
            Some(&message.to_utf16_vec()))?;
        Ok(())
    }

    /// Original clearInheritedCompatDisplayInsets nulls the same inherited object.
    pub(in crate::window_manager) fn clear_inherited_compat_display_insets(&self) {
        let retired = self.inherited_compat_display_insets.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).take();
        drop(retired);
    }

    pub(in crate::window_manager) fn insets_for_app_transition(&self) -> Result<native_framework::native_rect::Rect, CallbackFailure> {
        let letterbox = self.cleanup.lock().unwrap_or_else(std::sync::PoisonError::into_inner).letterbox.clone();
        match letterbox {
            Some(letterbox) => Ok(letterbox.insets()),
            None => Ok(native_framework::native_rect::Rect::default()),
        }
    }
    pub(in crate::window_manager) fn update_letterbox_surface(&self, activity: &crate::window_manager::activity_record::ActivityRecord,
        hint: &crate::window_manager::window_state::WindowState,
        transaction: Arc<Mutex<Option<native_framework::native_surface_control_client::Transaction>>>)
        -> Result<(), CallbackFailure> {
        self.update_letterbox_surface_with_hint(activity, Some(hint), transaction)
    }
    pub(in crate::window_manager) fn update_letterbox_surface_with_hint(&self, activity: &crate::window_manager::activity_record::ActivityRecord,
        hint: Option<&crate::window_manager::window_state::WindowState>,
        transaction: Arc<Mutex<Option<native_framework::native_surface_control_client::Transaction>>>)
        -> Result<(), CallbackFailure> {
        let window = activity.find_main_window(true)?;
        if hint.map_or(false, |hint| window.as_ref().map_or(false, |window|
            !std::ptr::eq(window.window.as_ref(), hint))) {
            return Ok(());
        }
        self.layout_letterbox(activity, hint)?;
        let letterbox = self.cleanup.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .letterbox.clone();
        if let Some(letterbox) = letterbox {
            if letterbox.needs_apply_surface_changes() {
                let mut transaction = crate::window_manager::display_area::PendingTransactionLease::new(transaction)
                    .map_err(crate::window_manager::display_area::ordering_failure)?;
                letterbox.apply_surface_changes(transaction.transaction())?;
            }
        }
        Ok(())
    }
    pub(in crate::window_manager) fn inner_bounds_for_input(&self, activity: &ActivityRecord) -> Result<Rect, CallbackFailure> {
        let letterbox = self.cleanup.lock().unwrap_or_else(std::sync::PoisonError::into_inner).letterbox.clone();
        let Some(letterbox) = letterbox else { return Ok(Rect::default()); };
        let mut bounds = letterbox.inner_bounds();
        if let Some(window) = activity.find_main_window(true)? {
            Self::adjust_bounds_for_taskbar(&window, &mut bounds)?;
        }
        Ok(bounds)
    }

    pub(in crate::window_manager) fn details_for_policy(&self, activity: &ActivityRecord)
        -> Result<Option<Arc<LetterboxDetails>>, CallbackFailure> {
        let Some(window) = activity.find_main_window(true)? else { return Ok(None); };
        let Some(letterbox) = self.letterbox_for_transparent_bar() else { return Ok(None); };
        if window.is_letterboxed_for_display_cutout()? { return Ok(None); }
        let (mut inner, outer) = letterbox.bounds();
        Self::adjust_bounds_for_taskbar(&window, &mut inner)?;
        if inner.is_empty() || outer.is_empty() { return Ok(None); }
        let appearance = window.attributes.insets_flags.appearance.load(Ordering::Relaxed);
        let details = LetterboxDetails::new(
            Some(Arc::new(Mutex::new(inner))),
            Some(Arc::new(Mutex::new(outer))),
            appearance,
        )?;
        Ok(Some(Arc::new(details)))
    }

    fn wallpaper_dark_scrim_alpha(config: &LetterboxConfiguration) -> f32 {
        let alpha = config.wallpaper_dark_scrim_alpha();
        if alpha < 0.0 || alpha >= 1.0 { 0.0 } else { alpha }
    }

    pub(in crate::window_manager) fn layout_letterbox(&self, activity: &crate::window_manager::activity_record::ActivityRecord,
        hint: Option<&crate::window_manager::window_state::WindowState>) -> Result<(), CallbackFailure> {
        let Some(window) = activity.find_main_window(true)? else { return Ok(()); };
        if hint.map_or(false, |hint| !std::ptr::eq(hint, window.window.as_ref())) {
            return Ok(());
        }
        self.update_rounded_corners_if_needed(activity, &window)?;
        if let Some(non_starting) = activity.find_main_window(false)? {
            if !Arc::ptr_eq(&window.window, &non_starting.window) {
                self.update_rounded_corners_if_needed(activity, &non_starting)?;
            }
        }
        let service = activity.service_for_window_layout()?;
        let config = service.letterbox_configuration_for_activity().map_err(CallbackFailure::new)?;
        let blur = config.wallpaper_blur_radius().max(0);
        let scrim = Self::wallpaper_dark_scrim_alpha(&config);
        let wallpaper = config.background_type() == 3 && self.is_letterboxed_not_for_display_cutout(activity, &window)?
            && (blur > 0 || scrim > 0.0) && (blur <= 0 || service.blur_enabled_for_window()?);
        if self.show_wallpaper_for_letterbox_background.swap(wallpaper, Ordering::Relaxed) != wallpaper {
            activity.request_update_wallpaper_for_visibility()?;
        }
        let current = self.cleanup.lock().unwrap_or_else(std::sync::PoisonError::into_inner).letterbox.clone();
        if self.should_show_letterbox_ui(activity, &window)? {
            let task = activity.task_for_info().map_err(crate::window_manager::display_area::ordering_failure)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let (outer, origin, parent) = activity.letterbox_placement(&task)?;
            let inner = if self.has_inherited_letterbox_behavior() { activity.bounds_for_window()? }
                else { window.frame_for_policy() };
            let style = SurfaceStyle {
                color: Self::background_color(activity, &window, &config, wallpaper)?,
                wallpaper, dark_scrim_alpha: scrim, blur_radius: blur, parent,
                full_window: wallpaper || (config.activity_corners_radius() != 0 && activity.fills_parent_for_app_transition()?),
                display_id: activity.display_id_for_launch_power()?,
            };
            let letterbox = match current {
                Some(letterbox) => letterbox,
                None => {
                    let letterbox = Letterbox::new(&activity.retained_for_letterbox()?, style.clone())?;
                    self.cleanup.lock().unwrap_or_else(std::sync::PoisonError::into_inner).letterbox = Some(letterbox.clone());
                    letterbox
                }
            };
            letterbox.layout(outer, inner, origin, style);
            task.dispatch_task_info_changed_if_needed(true)?;
        } else if let Some(letterbox) = current {
            letterbox.hide();
        }
        Ok(())
    }

    fn background_color(activity: &ActivityRecord, window: &crate::window_manager::window_state::WindowStateReference,
        config: &LetterboxConfiguration, wallpaper: bool) -> Result<u32, CallbackFailure> {
        if window.is_letterboxed_for_display_cutout()? || wallpaper { return Ok(0xff00_0000); }
        let description = activity.task_description();
        let color = match config.background_type() {
            1 => description.as_ref().map(|description| description.background_color()),
            2 => description.as_ref().map(|description| description.background_color_floating()),
            0 | 3 => None,
            value => return Err(crate::window_manager::display_area::ordering_failure(
                format!("Unexpected letterbox background type: {value}"))),
        };
        match color.filter(|color| *color != 0) {
            Some(color) => Ok(color as u32),
            None => config.background_color().map(|color| color as u32).map_err(|error| error.into_callback_failure()),
        }
    }

    fn should_show_letterbox_ui(&self, activity: &crate::window_manager::activity_record::ActivityRecord,
        window: &crate::window_manager::window_state::WindowStateReference) -> Result<bool, CallbackFailure> {
        if self.relaunching_after_requested_orientation_changed.load(Ordering::Relaxed)
            || !(window.is_drawn() || window.is_drag_resize_changed()?) {
            return Ok(self.last_should_show_letterbox_ui.load(Ordering::Relaxed));
        }
        let show = (activity.is_in_letterbox_animation()?
            || window.is_on_screen()? && (activity.is_visible() || activity.is_visible_requested()))
            && window.are_app_window_bounds_letterboxed()?
            && window.attributes.flags.load(Ordering::Relaxed) & 0x100000 == 0;
        self.last_should_show_letterbox_ui.store(show, Ordering::Relaxed);
        Ok(show)
    }
    fn is_letterboxed_not_for_display_cutout(&self, activity: &crate::window_manager::activity_record::ActivityRecord,
        window: &crate::window_manager::window_state::WindowStateReference) -> Result<bool, CallbackFailure> {
        Ok(self.should_show_letterbox_ui(activity, window)? && !window.is_letterboxed_for_display_cutout()?)
    }
    fn update_rounded_corners_if_needed(&self, activity: &ActivityRecord,
        window: &crate::window_manager::window_state::WindowStateReference) -> Result<(), CallbackFailure> {
        let Some(surface) = window.surface_control() else { return Ok(()); };
        if !surface.is_valid() { return Ok(()); }
        let config = activity.service_for_window_layout()?.letterbox_configuration_for_activity()
            .map_err(CallbackFailure::new)?;
        let configured_radius = config.activity_corners_radius();
        let requires_corners = self.is_letterboxed_not_for_display_cutout(activity, window)? && configured_radius != 0;
        let scale = window.inverse_global_scale_for_window();
        let mut crop = None;
        if requires_corners && !activity.is_in_letterbox_animation()? {
            let mut bounds = activity.bounds_for_window()?;
            let requested = window.requested_size_for_layout();
            if !self.has_inherited_letterbox_behavior() || requested == (bounds.width(), bounds.height()) {
                Self::adjust_bounds_for_taskbar(window, &mut bounds)?;
                if scale != 1.0 && scale > 0.0 { bounds.scale(scale); }
                bounds.offset(bounds.left.wrapping_neg(), bounds.top.wrapping_neg());
                crop = Some(bounds);
            }
        }
        let radius = Self::rounded_corners_radius(window, requires_corners, configured_radius)?;
        let mut transaction = activity.rounded_corner_transaction()?;
        transaction.transaction().set_crop(&surface, crop)?.set_corner_radius(&surface, radius as f32)?;
        Ok(())
    }

    fn rounded_corners_radius(window: &crate::window_manager::window_state::WindowStateReference,
        requires_corners: bool, configured_radius: i32) -> Result<i32, CallbackFailure> {
        let radius = if !requires_corners { 0 }
            else if configured_radius >= 0 { configured_radius }
            else {
                let state = window.insets_state(false)?;
                let corners = state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).rounded_corners().cloned();
                match corners {
                    Some(corners) => corners.rounded_corner_radius(3)?.unwrap_or(0)
                        .min(corners.rounded_corner_radius(2)?.unwrap_or(0)),
                    None => 0,
                }
            };
        let scale = window.inverse_global_scale_for_window();
        Ok(if scale != 1.0 && scale > 0.0 { (scale * radius as f32) as i32 } else { radius })
    }

    fn adjust_bounds_for_taskbar(window: &crate::window_manager::window_state::WindowStateReference, bounds: &mut Rect)
        -> Result<(), CallbackFailure> {
        use native_framework::native_insets_source;
        let state = window.insets_state(false)?;
        let state = state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        for index in (0..state.source_size()).rev() {
            let source = state.source_at(index);
            let handle = source.as_handle();
            if source.source_type() == 2 && unsafe {
                native_insets_source::source_rounded_corner_frame(handle) && native_insets_source::source_is_visible(handle)
            } {
                let frame = unsafe { native_insets_source::source_frame(handle) };
                bounds.bottom = bounds.bottom.min(frame[1]);
                break;
            }
        }
        Ok(())
    }
    pub(in crate::window_manager) fn letterbox_for_transparent_bar(&self) -> Option<Arc<Letterbox>> {
        self.cleanup.lock().unwrap_or_else(std::sync::PoisonError::into_inner).letterbox.clone()
    }
    pub(in crate::window_manager) fn has_wallpaper_background_for_letterbox(&self) -> bool {
        self.show_wallpaper_for_letterbox_background.load(Ordering::Relaxed)
    }
    /// Same original cached activity reference, not a new below-tree query.
    /// The original task/inheritance guards are evaluated by the Record caller.
    pub(in crate::window_manager) fn first_opaque_activity_beneath(&self)
        -> Option<Arc<crate::window_manager::activity_record::ActivityRecord>> {
        self.first_opaque_activity_beneath.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    pub(in crate::window_manager) fn inherited_app_compat_state(&self) -> i32 {
        self.inherited_app_compat_state.load(Ordering::Relaxed)
    }
    pub(in crate::window_manager) fn relaunching_after_requested_orientation_changed(&self) -> bool {
        self.relaunching_after_requested_orientation_changed.load(Ordering::Relaxed)
    }
    pub(in crate::window_manager) fn set_relaunching_after_requested_orientation_changed(&self, relaunching: bool) {
        self.relaunching_after_requested_orientation_changed.store(relaunching, Ordering::Relaxed);
    }
    pub(in crate::window_manager) fn display_landscape_natural_orientation_facts(&self) -> (bool, Option<bool>) {
        (self.override_use_display_landscape_natural_orientation,
            self.allow_display_orientation_override)
    }
    pub(in crate::window_manager) fn respects_requested_orientation(&self) -> bool {
        self.override_respect_requested_orientation
    }
    /// Copies only immutable constructor facts before any display or logging callback.
    pub(in crate::window_manager) fn orientation_overrides(&self) -> OrientationOverrides {
        OrientationOverrides {
            allow: self.allow_orientation_override,
            only_camera: self.override_orientation_only_for_camera,
            reverse_landscape: self.override_to_reverse_landscape,
            any: self.override_any_orientation,
            portrait: self.override_to_portrait,
            nosensor: self.override_to_nosensor,
        }
    }
    pub(in crate::window_manager) fn should_send_fake_focus(&self, configuration: &LetterboxConfiguration) -> bool {
        // Original shouldEnableWithOverrideAndProperty reads the live configuration
        // first, then the nullable captured property, then the captured override.
        if !configuration.is_compat_fake_focus_enabled() { return false; }
        if self.fake_focus == Some(false) { return false; }
        self.fake_focus == Some(true) || self.override_enable_compat_fake_focus
    }

    pub(in crate::window_manager) fn cleanup(&self) -> Arc<Mutex<LetterboxCleanup>> { self.cleanup.clone() }

    pub(in crate::window_manager) fn destroy(cleanup: &Arc<Mutex<LetterboxCleanup>>) -> Result<(), CallbackFailure> {
        let letterbox = cleanup.lock().unwrap_or_else(std::sync::PoisonError::into_inner).letterbox.clone();
        if let Some(letterbox) = letterbox {
            letterbox.destroy()?;
            let previous = cleanup.lock().unwrap_or_else(std::sync::PoisonError::into_inner).letterbox.take();
            drop(previous);
        }
        let size = cleanup.lock().unwrap_or_else(std::sync::PoisonError::into_inner).destroy_listeners.len();
        for index in (0..size).rev() {
            let listener = cleanup.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .destroy_listeners[index].clone();
            listener.update_inherited_letterbox()?;
        }
        let previous = std::mem::take(&mut cleanup.lock().unwrap_or_else(std::sync::PoisonError::into_inner).destroy_listeners);
        drop(previous);
        let listener = cleanup.lock().unwrap_or_else(std::sync::PoisonError::into_inner).config_listener.clone();
        if let Some(listener) = listener {
            listener.on_removed()?;
            let previous = cleanup.lock().unwrap_or_else(std::sync::PoisonError::into_inner).config_listener.take();
            drop(previous);
        }
        Ok(())
    }
    pub(in crate::window_manager) fn should_override_min_aspect_ratio(&self) -> bool {
        self.allow_min_aspect_ratio_override != Some(false) && self.override_min_aspect_ratio
    }
    pub(in crate::window_manager) fn should_override_force_resize_app(&self) -> bool {
        self.allow_resizeable_activity_overrides != Some(false) && self.override_force_resize_app
    }
    pub(in crate::window_manager) fn should_override_force_non_resize_app(&self) -> bool {
        self.allow_resizeable_activity_overrides != Some(false) && self.override_force_non_resize_app
    }
    pub(in crate::window_manager) fn has_inherited_letterbox_behavior(&self) -> bool {
        self.cleanup.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .config_listener.is_some()
    }
    /// The original consuming read; repeated snapshots do not reuse the same event.
    pub(in crate::window_manager) fn is_from_double_tap(&self) -> bool {
        self.double_tap_event.swap(false, Ordering::Relaxed)
    }

    /// Constructor runs with the same WMS LetterboxConfiguration, the WMS
    /// Context-cached PackageManager, and the selected ActivityInfo identity.
    pub(in crate::window_manager) fn new(config: &LetterboxConfiguration,
        manager: &NativeContextPackageManager, package: &str, uid: i32)
        -> Result<Self, CallbackFailure> {
        let user_id = uid.div_euclid(100_000);
        Ok(Self {
            cleanup: Arc::new(Mutex::new(LetterboxCleanup { letterbox: None,
                destroy_listeners: Vec::new(), config_listener: None })),
            first_opaque_activity_beneath: Mutex::new(None),
            inherited_app_compat_state: AtomicI32::new(0), // original STATE_UNKNOWN
            inherited_compat_display_insets: Mutex::new(None),
            time_ms_last_set_orientation_request: AtomicI64::new(0),
            set_orientation_request_counter: AtomicI32::new(0),
            relaunching_after_requested_orientation_changed: AtomicBool::new(false),
            show_wallpaper_for_letterbox_background: AtomicBool::new(false),
            double_tap_event: AtomicBool::new(false),
            last_should_show_letterbox_ui: AtomicBool::new(false),
            ignore_requested_orientation: property(manager, package,
                config.is_policy_for_ignoring_requested_orientation_enabled(),
                PROPERTY_IGNORE_REQUESTED_ORIENTATION)?,
            allow_ignoring_orientation_request_when_loop_detected: property(manager, package,
                config.is_policy_for_ignoring_requested_orientation_enabled(),
                PROPERTY_ALLOW_IGNORING_ORIENTATION_REQUEST_WHEN_LOOP_DETECTED)?,
            fake_focus: property(manager, package, config.is_compat_fake_focus_enabled(),
                PROPERTY_ENABLE_FAKE_FOCUS)?,
            camera_allow_force_rotation: property(manager, package,
                config.is_camera_compat_treatment_enabled(true),
                PROPERTY_CAMERA_ALLOW_FORCE_ROTATION)?,
            camera_allow_refresh: property(manager, package,
                config.is_camera_compat_treatment_enabled(true),
                PROPERTY_CAMERA_ALLOW_REFRESH)?,
            camera_enable_refresh_via_pause: property(manager, package,
                config.is_camera_compat_treatment_enabled(true),
                PROPERTY_CAMERA_ENABLE_REFRESH_VIA_PAUSE)?,
            allow_orientation_override: property(manager, package, true,
                PROPERTY_ALLOW_ORIENTATION_OVERRIDE)?,
            allow_display_orientation_override: property(manager, package, true,
                PROPERTY_ALLOW_DISPLAY_ORIENTATION_OVERRIDE)?,
            allow_min_aspect_ratio_override: property(manager, package, true,
                PROPERTY_ALLOW_MIN_ASPECT_RATIO_OVERRIDE)?,
            allow_resizeable_activity_overrides: property(manager, package, true,
                PROPERTY_ALLOW_RESIZEABLE_ACTIVITY_OVERRIDES)?,
            override_any_orientation: change(OVERRIDE_ANY_ORIENTATION, package, user_id)?,
            override_to_portrait: change(OVERRIDE_TO_PORTRAIT, package, user_id)?,
            override_to_reverse_landscape: change(OVERRIDE_TO_REVERSE_LANDSCAPE,
                package, user_id)?,
            override_to_nosensor: change(OVERRIDE_TO_NOSENSOR, package, user_id)?,
            override_orientation_only_for_camera: change(OVERRIDE_ORIENTATION_ONLY_FOR_CAMERA,
                package, user_id)?,
            override_use_display_landscape_natural_orientation: change(
                OVERRIDE_USE_DISPLAY_LANDSCAPE_NATURAL_ORIENTATION, package, user_id)?,
            override_respect_requested_orientation: change(
                OVERRIDE_RESPECT_REQUESTED_ORIENTATION, package, user_id)?,
            override_camera_disable_force_rotation: change(
                OVERRIDE_CAMERA_DISABLE_FORCE_ROTATION, package, user_id)?,
            override_camera_disable_refresh: change(
                OVERRIDE_CAMERA_DISABLE_REFRESH, package, user_id)?,
            override_camera_enable_refresh_via_pause: change(
                OVERRIDE_CAMERA_ENABLE_REFRESH_VIA_PAUSE, package, user_id)?,
            override_enable_compat_ignore_requested_orientation: change(
                OVERRIDE_ENABLE_COMPAT_IGNORE_REQUESTED_ORIENTATION, package, user_id)?,
            override_enable_compat_ignore_orientation_request_when_loop_detected: change(
                OVERRIDE_ENABLE_COMPAT_IGNORE_ORIENTATION_REQUEST_WHEN_LOOP_DETECTED,
                package, user_id)?,
            override_enable_compat_fake_focus: change(
                OVERRIDE_ENABLE_COMPAT_FAKE_FOCUS, package, user_id)?,
            override_min_aspect_ratio: change(OVERRIDE_MIN_ASPECT_RATIO, package, user_id)?,
            override_force_resize_app: change(FORCE_RESIZE_APP, package, user_id)?,
            override_force_non_resize_app: change(FORCE_NON_RESIZE_APP, package, user_id)?,
        })
    }
}

/// Original per-Activity Letterbox fields; not a second compat policy or cache.
#[derive(Clone, Copy)]
pub(in crate::window_manager) struct OrientationOverrides {
    allow: Option<bool>,
    only_camera: bool,
    reverse_landscape: bool,
    any: bool,
    portrait: bool,
    nosensor: bool,
}

impl OrientationOverrides {
    /// The WMS mapping is evaluated by the caller before these property gates.
    /// Optional display absence differs from a present display's ineligible policy.
    pub(in crate::window_manager) fn apply(&self, candidate: i32,
        camera_eligible: impl FnOnce() -> Result<Option<bool>, CallbackFailure>,
        warn: impl FnOnce(i32, i32) -> Result<(), CallbackFailure>)
        -> Result<i32, CallbackFailure> {
        if self.allow == Some(false) { return Ok(candidate); }
        if self.only_camera && camera_eligible()? == Some(false) { return Ok(candidate); }
        let landscape = matches!(candidate, 0 | 6 | 8 | 11);
        let portrait = matches!(candidate, 1 | 7 | 9 | 12);
        let result = if self.reverse_landscape && (landscape || self.any) { 8 }
            else if !self.any && (landscape || portrait || matches!(candidate, 14 | 5)) { return Ok(candidate); }
            else if self.portrait { 1 }
            else if self.nosensor { 5 }
            else { return Ok(candidate); };
        warn(candidate, result)?;
        Ok(result)
    }
}

impl LetterboxUiController {
    pub(in crate::window_manager) fn dump_anr(&self,activity:&crate::window_manager::activity_record::ActivityRecord,
        writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>,prefix:&[u16])
        ->Result<(),CallbackFailure>{
        use crate::window_manager::wms_instance::anr_diagnostics::line_prefix_str;
        // findMainWindow() is the original includeStartingApp=true overload.
        let Some(window)=activity.find_main_window(true)? else{return Ok(());};
        let letterboxed=window.are_app_window_bounds_letterboxed()?;
        line_prefix_str(writer,prefix,&format!("areBoundsLetterboxed={letterboxed}"))?;
        if !letterboxed{return Ok(());}
        let reason=if activity.in_size_compat_mode()?{"SIZE_COMPAT_MODE"}
            else if activity.is_letterboxed_for_fixed_orientation_and_aspect_ratio(){"FIXED_ORIENTATION"}
            else if window.is_letterboxed_for_display_cutout()?{"DISPLAY_CUTOUT"}
            else if activity.is_aspect_ratio_applied_for_anr(){"ASPECT_RATIO"}else{"UNKNOWN_REASON"};
        line_prefix_str(writer,prefix,&format!("  letterboxReason={reason}"))?;
        let aspect=activity.compute_aspect_ratio_for_anr()?;
        line_prefix_str(writer,prefix,&format!("  activityAspectRatio={}",
            native_float_client::to_string(aspect)))?;
        let show=self.should_show_letterbox_ui(activity,&window)?;
        line_prefix_str(writer,prefix,&format!("shouldShowLetterboxUi={show}"))?;
        if !show{return Ok(());}
        let service = activity.service_for_window_layout()?;
        let config = service.letterbox_configuration_for_activity().map_err(CallbackFailure::new)?;
        let background_type = match config.background_type() {
            0 => "LETTERBOX_BACKGROUND_SOLID_COLOR",
            1 => "LETTERBOX_BACKGROUND_APP_COLOR_BACKGROUND",
            2 => "LETTERBOX_BACKGROUND_APP_COLOR_BACKGROUND_FLOATING",
            3 => "LETTERBOX_BACKGROUND_WALLPAPER",
            value => return Err(crate::window_manager::display_area::ordering_failure(
                format!("Unexpected letterbox background type: {value}"))),
        };
        let color = Self::background_color(activity, &window, &config, self.has_wallpaper_background_for_letterbox())?;
        let configured_radius = config.activity_corners_radius();
        let requires_corners = self.is_letterboxed_not_for_display_cutout(activity, &window)? && configured_radius != 0;
        let radius = Self::rounded_corners_radius(&window, requires_corners, configured_radius)?;
        line_prefix_str(writer, prefix, &format!("  letterboxBackgroundColor={color:x}"))?;
        line_prefix_str(writer, prefix, &format!("  letterboxBackgroundType={background_type}"))?;
        line_prefix_str(writer, prefix, &format!("  letterboxCornerRadius={radius}"))?;
        if config.background_type() == 3 {
            let supported = service.blur_enabled_for_window()?;
            let alpha = native_float_client::to_string(Self::wallpaper_dark_scrim_alpha(&config));
            let blur_radius = config.wallpaper_blur_radius().max(0);
            line_prefix_str(writer, prefix, &format!("  isLetterboxWallpaperBlurSupported={supported}"))?;
            line_prefix_str(writer, prefix, &format!("  letterboxBackgroundWallpaperDarkScrimAlpha={alpha}"))?;
            line_prefix_str(writer, prefix, &format!("  letterboxBackgroundWallpaperBlurRadius={blur_radius}"))?;
        }
        let (screen, parent) = activity.letterbox_reachability_configuration()?;
        let app = parent.window.app_bounds.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let bounds = parent.window.bounds;
        let mode = parent.window.windowing_mode;
        let orientation = parent.orientation;
        let horizontal = Self::horizontal_reachability_enabled(activity, &config, screen, app, orientation, mode)?;
        let vertical = Self::vertical_reachability_enabled(activity, &config, screen, bounds, orientation, mode)?;
        let x = Self::horizontal_position_multiplier(activity, screen, app, orientation, mode)?;
        let y = Self::vertical_position_multiplier(activity, screen, bounds, orientation, mode)?;
        let horizontal_stop = Self::position_value(config.horizontal_reachability_position(false), ["LEFT", "CENTER", "RIGHT"])?;
        let vertical_stop = Self::position_value(config.vertical_reachability_position(false), ["TOP", "CENTER", "BOTTOM"])?;
        let fixed_ratio = config.fixed_orientation_letterbox_aspect_ratio();
        let min_ratio = config.default_min_aspect_ratio_for_unresizable_apps();
        let split = config.split_screen_aspect_ratio_for_unresizable_apps_enabled();
        let display_ratio = config.display_aspect_ratio_for_fixed_orientation_enabled();
        line_prefix_str(writer, prefix, &format!("  isHorizontalReachabilityEnabled={horizontal}"))?;
        line_prefix_str(writer, prefix, &format!("  isVerticalReachabilityEnabled={vertical}"))?;
        line_prefix_str(writer, prefix, &format!("  letterboxHorizontalPositionMultiplier={}", native_float_client::to_string(x)))?;
        line_prefix_str(writer, prefix, &format!("  letterboxVerticalPositionMultiplier={}", native_float_client::to_string(y)))?;
        line_prefix_str(writer, prefix, &format!("  letterboxPositionForHorizontalReachability=LETTERBOX_HORIZONTAL_REACHABILITY_POSITION_{horizontal_stop}"))?;
        line_prefix_str(writer, prefix, &format!("  letterboxPositionForVerticalReachability=LETTERBOX_VERTICAL_REACHABILITY_POSITION_{vertical_stop}"))?;
        line_prefix_str(writer, prefix, &format!("  fixedOrientationLetterboxAspectRatio={}", native_float_client::to_string(fixed_ratio)))?;
        line_prefix_str(writer, prefix, &format!("  defaultMinAspectRatioForUnresizableApps={}", native_float_client::to_string(min_ratio)))?;
        line_prefix_str(writer, prefix, &format!("  isSplitScreenAspectRatioForUnresizableAppsEnabled={split}"))?;
        line_prefix_str(writer, prefix, &format!("  isDisplayAspectRatioEnabledForFixedOrientationLetterbox={display_ratio}"))
    }
}
