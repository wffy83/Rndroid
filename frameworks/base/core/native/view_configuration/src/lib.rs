// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/ViewConfiguration.java
// Copyright (C) 2006 The Android Open Source Project

//! Original ViewConfiguration values and density-keyed process cache.
//! Context calls remain synchronous; no View, WindowManager or Resources state is copied here.
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::{ResourceReadError, Resources};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
/// Original process-independent ViewConfiguration.SCROLL_BAR_DEFAULT_DELAY.
pub fn scroll_default_delay()->i32{300}
/// Original ViewConfiguration.SCROLL_BAR_FADE_DURATION.
pub fn scroll_bar_fade_duration()->i32{250}

/// Original Context methods at ViewConfiguration.get and its private constructor.
/// Implementations retain the actual derived Context and execute its virtual getters.
pub trait ConfigurationContext {
    /// # Safety
    /// The original Context callback owner is active for this synchronous call.
    unsafe fn assert_configuration_context(&self, method: &str) -> Result<(), CallbackFailure>;
    /// # Safety
    /// Invoke the actual virtual getResources on its original callback owner.
    unsafe fn configuration_resources(&self) -> Result<Resources, CallbackFailure>;
    /// Original Context.getDisplayId, evaluated inside the navigation-bar try block.
    fn configuration_display_id(&self) -> Result<i32, CallbackFailure>;
}

// Borrow only the same caller's Context. This adapter never escapes get,
// allocates, retains a Context, or changes any virtual receiver.
struct BorrowedConfigurationContext<'a, C: ?Sized>(&'a C);
impl<C: ConfigurationContext + ?Sized> ConfigurationContext for BorrowedConfigurationContext<'_, C> {
    unsafe fn assert_configuration_context(&self, method: &str) -> Result<(), CallbackFailure> {
        self.0.assert_configuration_context(method)
    }
    unsafe fn configuration_resources(&self) -> Result<Resources, CallbackFailure> {
        self.0.configuration_resources()
    }
    fn configuration_display_id(&self) -> Result<i32, CallbackFailure> {
        self.0.configuration_display_id()
    }
}

/// Exact framework-res IDs supplied by the original generated resource table.
/// These are names, not caller-selected configuration defaults or alternate resources.
pub struct ResourceIds {
    /// config_scrollbarSize.
    pub scrollbar_size: u32,
    /// config_ambiguousGestureMultiplier.
    pub ambiguous_gesture_multiplier: u32,
    /// config_overrideHasPermanentMenuKey.
    pub override_has_permanent_menu_key: u32,
    /// config_ui_enableFadingMarquee.
    pub fading_marquee: u32,
    /// config_viewConfigurationTouchSlop.
    pub touch_slop: u32,
    /// config_viewConfigurationHandwritingSlop.
    pub handwriting_slop: u32,
    /// config_viewConfigurationHoverSlop.
    pub hover_slop: u32,
    /// config_minScrollbarTouchTarget.
    pub min_scrollbar_touch_target: u32,
    /// config_viewConfigurationHandwritingGestureLineMargin.
    pub handwriting_gesture_line_margin: u32,
    /// config_viewMinFlingVelocity.
    pub min_fling_velocity: u32,
    /// config_viewMaxFlingVelocity.
    pub max_fling_velocity: u32,
    /// config_viewMinRotaryEncoderFlingVelocity.
    pub min_rotary_fling_velocity: u32,
    /// config_viewMaxRotaryEncoderFlingVelocity.
    pub max_rotary_fling_velocity: u32,
    /// config_globalActionsKeyTimeout.
    pub global_actions_key_timeout: u32,
    /// config_horizontalScrollFactor.
    pub horizontal_scroll_factor: u32,
    /// config_verticalScrollFactor.
    pub vertical_scroll_factor: u32,
    /// config_showMenuShortcutsWhenKeyboardPresent.
    pub show_menu_shortcuts: u32,
    /// config_minScalingSpan.
    pub min_scaling_span: u32,
    /// config_screenshotChordKeyTimeout.
    pub screenshot_chord_key_timeout: u32,
    /// config_smartSelectionInitializedTimeoutMillis.
    pub smart_selection_initialized_timeout: u32,
    /// config_smartSelectionInitializingTimeoutMillis.
    pub smart_selection_initializing_timeout: u32,
    /// config_preferKeepClearForFocus.
    pub prefer_keep_clear_for_focus: u32,
}

/// The original successfully constructed value. Unreached API getters do not discard
/// other original fields or make its constructor skip their resource reads.
#[allow(dead_code)]
pub struct ViewConfiguration {
    edge_slop: i32,
    fading_edge_length: i32,
    scrollbar_size: i32,
    double_tap_slop: i32,
    window_touch_slop: i32,
    ambiguous_gesture_multiplier: f32,
    maximum_drawing_cache_size: i32,
    overscroll_distance: i32,
    overfling_distance: i32,
    has_permanent_menu_key: bool,
    has_permanent_menu_key_set: bool,
    fading_marquee: bool,
    touch_slop: i32,
    handwriting_slop: i32,
    hover_slop: i32,
    min_scrollbar_touch_target: i32,
    paging_touch_slop: i32,
    double_tap_touch_slop: i32,
    handwriting_gesture_line_margin: i32,
    min_fling_velocity: i32,
    max_fling_velocity: i32,
    min_rotary_fling_velocity: i32,
    max_rotary_fling_velocity: i32,
    global_actions_key_timeout: i64,
    horizontal_scroll_factor: f32,
    vertical_scroll_factor: f32,
    show_menu_shortcuts: bool,
    min_scaling_span: i32,
    screenshot_chord_key_timeout: i64,
    smart_selection_initialized_timeout: i64,
    smart_selection_initializing_timeout: i64,
    prefer_keep_clear_for_focus: bool,
}

// Same original ViewConfiguration.sConfigurations. A field borrow never spans a
// Context callback or Binder call. Misses construct outside the borrow; publication
// occurs only after the complete constructor returns, as in SparseArray.put.
static CONFIGURATIONS: Mutex<BTreeMap<i32, Arc<ViewConfiguration>>> = Mutex::new(BTreeMap::new());

impl ViewConfiguration {
    /// Original density-cached fading marquee setting.
    pub fn is_fading_marquee_enabled(&self) -> bool { self.fading_marquee }

    /// Original density-scaled Window outside-touch allowance.
    pub fn scaled_window_touch_slop(&self) -> i32 { self.window_touch_slop }
    pub(crate) fn scaled_maximum_drawing_cache_size(&self) -> i32 { self.maximum_drawing_cache_size }
    /// Original density-keyed get. The constructor rereads the actual Resources rather
    /// than inheriting the first virtual getter's result or current H configuration.
    /// # Safety
    /// context is accessed synchronously on its original callback owner.
    pub unsafe fn get<C: ConfigurationContext + ?Sized>(context: &C, ids: &ResourceIds)
        -> Result<Arc<Self>, CallbackFailure> {
        Self::get_shared(&BorrowedConfigurationContext(context), ids)
    }

    #[inline(never)]
    unsafe fn get_shared(context: &dyn ConfigurationContext, ids: &ResourceIds)
        -> Result<Arc<Self>, CallbackFailure> {
        context.assert_configuration_context("ViewConfiguration")?;
        let resources = context.configuration_resources()?;
        let density = (100.0_f32 * resources.density().map_err(resource_failure)?) as i32;
        let existing = CONFIGURATIONS.lock().unwrap_or_else(|error| error.into_inner())
            .get(&density).cloned();
        if let Some(existing) = existing { return Ok(existing); }
        let created = Arc::new(Self::construct(context, ids)?);
        let previous = CONFIGURATIONS.lock().unwrap_or_else(|error| error.into_inner())
            .insert(density, created.clone());
        // A competing original get may also construct. Do not turn that into a new
        // single-flight initialization or replace this invocation's returned instance.
        drop(previous);
        Ok(created)
    }

    #[inline(never)]
    unsafe fn construct(context: &dyn ConfigurationContext, ids: &ResourceIds)
        -> Result<Self, CallbackFailure> {
        let resources = context.configuration_resources()?;
        let density = resources.density().map_err(resource_failure)?;
        let configuration = crate::native_system_resources::reference_configuration(
            resources.borrowed_handle()).map_err(resource_failure)?;
        let size = configuration.screen_layout & 0x0f;
        let size_and_density = if size >= 4 { density * 1.5_f32 } else { density };
        let edge_slop = scaled(size_and_density, 12);
        let fading_edge_length = scaled(size_and_density, 12);
        let scrollbar_size = resources.dimension(ids.scrollbar_size).map_err(resource_failure)?;
        let double_tap_slop = scaled(size_and_density, 100);
        let window_touch_slop = scaled(size_and_density, 16);
        let (_, raw_multiplier) = resources.raw_value(ids.ambiguous_gesture_multiplier, true)
            .map_err(resource_failure)?;
        // TypedValue.getFloat reads raw bits even when its type is not TYPE_FLOAT.
        // Java Math.max propagates NaN; Rust f32::max would not.
        let raw_multiplier = f32::from_bits(raw_multiplier);
        let ambiguous_gesture_multiplier = if raw_multiplier.is_nan() { raw_multiplier }
            else { raw_multiplier.max(1.0_f32) };
        let bounds = &configuration.window.max_bounds;
        let width = bounds.right.wrapping_sub(bounds.left);
        let height = bounds.bottom.wrapping_sub(bounds.top);
        let maximum_drawing_cache_size = 4_i32.wrapping_mul(width).wrapping_mul(height);
        let overscroll_distance = scaled(size_and_density, 0);
        let overfling_distance = scaled(size_and_density, 6);
        // Despite their s-prefix, these Java fields are per-instance, not static.
        let (has_permanent_menu_key, has_permanent_menu_key_set) = match resources
            .integer(ids.override_has_permanent_menu_key).map_err(resource_failure)? {
            1 => (true, true),
            2 => (false, true),
            _ => {
                // Original service lookup is outside try. The display argument is
                // evaluated before dereferencing a nullable returned service.
                let service = crate::native_window_manager_global::get_window_manager_service_platform()
                    .map_err(window_manager_failure)?;
                let display_id = context.configuration_display_id()?;
                let service = service.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                match service.has_navigation_bar(display_id) {
                    Ok(has_navigation_bar) => (!has_navigation_bar, true),
                    Err(error) if native_binder_death::is_remote_aidl_exception_status(&error) =>
                        (false, false),
                    Err(error) => return Err(native_binder_failure_sdk::status_to_callback_failure(error)),
                }
            }
        };
        let fading_marquee = resources.boolean(ids.fading_marquee).map_err(resource_failure)?;
        let touch_slop = resources.dimension(ids.touch_slop).map_err(resource_failure)?;
        let handwriting_slop = resources.dimension(ids.handwriting_slop).map_err(resource_failure)?;
        let hover_slop = resources.dimension(ids.hover_slop).map_err(resource_failure)?;
        let min_scrollbar_touch_target = resources.dimension(ids.min_scrollbar_touch_target)
            .map_err(resource_failure)?;
        let paging_touch_slop = touch_slop.wrapping_mul(2);
        let double_tap_touch_slop = touch_slop;
        let handwriting_gesture_line_margin = resources.dimension(ids.handwriting_gesture_line_margin)
            .map_err(resource_failure)?;
        let min_fling_velocity = resources.dimension(ids.min_fling_velocity).map_err(resource_failure)?;
        let max_fling_velocity = resources.dimension(ids.max_fling_velocity).map_err(resource_failure)?;
        let min_rotary = resources.dimension(ids.min_rotary_fling_velocity).map_err(resource_failure)?;
        let max_rotary = resources.dimension(ids.max_rotary_fling_velocity).map_err(resource_failure)?;
        let (min_rotary_fling_velocity, max_rotary_fling_velocity) = if min_rotary < 0 || max_rotary < 0 {
            (i32::MAX, i32::MIN)
        } else { (min_rotary, max_rotary) };
        let global_actions_key_timeout = i64::from(resources.integer(ids.global_actions_key_timeout)
            .map_err(resource_failure)?);
        let horizontal_scroll_factor = resources.dimension(ids.horizontal_scroll_factor)
            .map_err(resource_failure)? as f32;
        let vertical_scroll_factor = resources.dimension(ids.vertical_scroll_factor)
            .map_err(resource_failure)? as f32;
        let show_menu_shortcuts = resources.boolean(ids.show_menu_shortcuts).map_err(resource_failure)?;
        let min_scaling_span = resources.dimension(ids.min_scaling_span).map_err(resource_failure)?;
        let screenshot_chord_key_timeout = i64::from(resources.integer(ids.screenshot_chord_key_timeout)
            .map_err(resource_failure)?);
        let smart_selection_initialized_timeout = i64::from(resources
            .integer(ids.smart_selection_initialized_timeout).map_err(resource_failure)?);
        let smart_selection_initializing_timeout = i64::from(resources
            .integer(ids.smart_selection_initializing_timeout).map_err(resource_failure)?);
        let prefer_keep_clear_for_focus = resources.boolean(ids.prefer_keep_clear_for_focus)
            .map_err(resource_failure)?;
        Ok(Self { edge_slop, fading_edge_length, scrollbar_size, double_tap_slop,
            window_touch_slop, ambiguous_gesture_multiplier, maximum_drawing_cache_size,
            overscroll_distance, overfling_distance, has_permanent_menu_key,
            has_permanent_menu_key_set, fading_marquee, touch_slop, handwriting_slop,
            hover_slop, min_scrollbar_touch_target, paging_touch_slop, double_tap_touch_slop,
            handwriting_gesture_line_margin, min_fling_velocity, max_fling_velocity,
            min_rotary_fling_velocity, max_rotary_fling_velocity, global_actions_key_timeout,
            horizontal_scroll_factor, vertical_scroll_factor, show_menu_shortcuts,
            min_scaling_span, screenshot_chord_key_timeout, smart_selection_initialized_timeout,
            smart_selection_initializing_timeout, prefer_keep_clear_for_focus })
    }

    /// Original getScaledHandwritingSlop used by HandwritingInitiator's constructor.
    pub fn scaled_handwriting_slop(&self) -> i32 { self.handwriting_slop }
    /// Original AppGlobals lookup, reading the same ActivityThread core-settings state.
    pub fn long_press_timeout() -> Result<i32, CallbackFailure> {
        crate::native_activity_thread_package_manager::get_int_core_setting("long_press_timeout", 400)
    }
    /// Original getScaledTouchSlop used by View's constructor.
    pub fn scaled_touch_slop(&self) -> i32 { self.touch_slop }
    /// Original getScaledHoverSlop, in display pixels.
    pub fn scaled_hover_slop(&self) -> i32 { self.hover_slop }
    pub(crate) fn has_permanent_menu_key(&self) -> bool { self.has_permanent_menu_key }
    pub(crate) fn should_show_menu_shortcuts_when_keyboard_present(&self) -> bool { self.show_menu_shortcuts }
    /// Original same-density fading edge length.
    pub fn scaled_fading_edge_length(&self) -> i32 { self.fading_edge_length }
    /// Original same-density scrollbar thickness.
    pub fn scaled_scroll_bar_size(&self) -> i32 { self.scrollbar_size }
    /// Original same-density minimum scrollbar touch target.
    pub fn scaled_min_scrollbar_touch_target(&self) -> i32 { self.min_scrollbar_touch_target }
    /// Original getScaledPagingTouchSlop on this same density-cached instance.
    pub fn scaled_paging_touch_slop(&self) -> i32 { self.paging_touch_slop }
    /// Original GestureDetector constructor reads from this same cached value.
    pub fn scaled_double_tap_touch_slop(&self) -> i32 { self.double_tap_touch_slop }
    /// Original getScaledDoubleTapSlop.
    pub fn scaled_double_tap_slop(&self) -> i32 { self.double_tap_slop }
    /// Original getScaledOverscrollDistance field on this same cached configuration.
    pub fn scaled_overscroll_distance(&self) -> i32 { self.overscroll_distance }
    /// Original getScaledOverflingDistance field on this same cached configuration.
    pub fn scaled_overfling_distance(&self) -> i32 { self.overfling_distance }
    /// Original density-scaled edge slop for the gesture panel.
    pub fn scaled_edge_slop(&self) -> i32 { self.edge_slop }

    /// Original getScaledMinimumFlingVelocity.
    pub fn scaled_minimum_fling_velocity(&self) -> i32 { self.min_fling_velocity }
    /// Original getScaledMaximumFlingVelocity.
    pub fn scaled_maximum_fling_velocity(&self) -> i32 { self.max_fling_velocity }
    /// Original same-density horizontal scroll factor.
    pub fn scaled_horizontal_scroll_factor(&self)->f32{self.horizontal_scroll_factor}
    /// Original same-density vertical scroll factor.
    pub fn scaled_vertical_scroll_factor(&self)->f32{self.vertical_scroll_factor}
    /// Original ViewConfiguration static timeout constants, not Resources defaults.
    pub fn tap_timeout() -> i32 { 100 }
    /// Original getPressedStateDuration.
    pub fn pressed_state_duration() -> i32 { 64 }
    /// Original getDoubleTapTimeout.
    pub fn double_tap_timeout() -> i32 { 300 }
    /// Original getDoubleTapMinTime.
    pub fn double_tap_min_time() -> i32 { 40 }
    /// Original isPreferKeepClearForFocusEnabled from this cached configuration.
    pub fn prefer_keep_clear_for_focus_enabled(&self) -> bool { self.prefer_keep_clear_for_focus }
    /// Original getScaledAmbiguousGestureMultiplier used by View's constructor.
    pub fn scaled_ambiguous_gesture_multiplier(&self) -> f32 { self.ambiguous_gesture_multiplier }
}

fn scaled(density: f32, size: i32) -> i32 { (density * size as f32 + 0.5_f32) as i32 }
fn resource_failure(mut error: ResourceReadError) -> CallbackFailure {
    match error.original.take() {
        Some(original) => native_binder_failure_sdk::status_to_callback_failure(
            binder::Status::from(binder::StatusCode::UNKNOWN_ERROR).with_local_exception(original)),
        None => CallbackFailure::new(error),
    }
}
fn window_manager_failure(error: crate::native_window_manager_global_client::Error) -> CallbackFailure {
    match error {
        crate::native_window_manager_global_client::Error::Binder(error) =>
            native_binder_failure_sdk::status_to_callback_failure(error),
        crate::native_window_manager_global_client::Error::Animation(error) => error,
    }
}
