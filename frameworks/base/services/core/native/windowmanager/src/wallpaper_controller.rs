// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! WallpaperController's DisplayContent construction and ordinary APP placement.
//! Its target/result fields retain the same concrete windows across traversal;
//! token visibility reads use the same WallpaperWindowToken client-visible field.

#[cfg(native_services_image)]
use native_framework::native_floating_decimal as native_float_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::window_manager::display_content::DisplayContent;
use crate::window_manager::display_area::DisplayAreaObject;
use crate::window_manager::root_window_container::RootDisplayChild;
use crate::window_manager::window_state::{WindowState, WindowStateReference};
use crate::window_manager::wms_instance::{resources, WindowManagerService};
use native_framework::native_handler_runtime::{CallbackFailure, ObjectToken};
use native_framework::native_display_client::Display;
use native_framework::native_graphics_point_client::Point;
use std::error::Error;
use parking_lot::Mutex;
use std::sync::{Arc, Weak};

type AnyError = Box<dyn Error + Send + Sync>;
const TYPE_INTERNAL: i32 = 1;
const WALLPAPER_DRAW_NORMAL: i32 = 0;
const WALLPAPER_DRAW_PENDING: i32 = 1;
const WALLPAPER_DRAW_TIMEOUT: i32 = 2;

#[allow(dead_code)]
#[derive(Default)]
struct TopWallpaper {
    hide_when_locked: Option<WindowStateReference>,
    show_when_locked: Option<WindowStateReference>,
}

#[allow(dead_code)]
#[derive(Default)]
struct FindWallpaperTargetResult {
    top_wallpaper: TopWallpaper,
    needs_show_when_locked: bool,
    use_top_wallpaper_as_target: bool,
    wallpaper_target: Option<WindowStateReference>,
    is_wallpaper_target_for_letterbox: bool,
}

#[allow(dead_code)]
struct WallpaperState {
    tokens: Vec<Arc<crate::window_manager::window_token::WindowToken>>,
    target: Option<crate::window_manager::window_state::WindowStateReference>,
    previous_target: Option<WindowStateReference>,
    last_x: f32,
    last_y: f32,
    last_x_step: f32,
    last_y_step: f32,
    last_zoom_out: f32,
    last_display_offset_x: i32,
    last_display_offset_y: i32,
    max_scale: Option<f32>,
    last_frozen: bool,
    waiting_on_wallpaper: Option<WindowStateReference>,
    last_wallpaper_timeout_time: i64,
    wallpaper_draw_state: i32,
    should_update_zoom: bool,
    largest_display_size: Option<Point>,
    find_results: FindWallpaperTargetResult,
    should_offset_wallpaper_center: bool,
    lockscreen_live_wallpaper_enabled: Option<bool>,
}

#[allow(dead_code)]
enum WallpaperCallbackKind {
    FindWallpapers,
    FindWallpaperTarget,
    ComputeMaxZoomOut,
}

#[allow(dead_code)]
struct WallpaperCallbackIdentity {
    controller: Weak<WallpaperController>,
    kind: WallpaperCallbackKind,
}

/// One controller allocated for one DisplayContent, with separately retained
/// field callback identities and original constructor resource/property reads.
#[allow(dead_code)]
pub(in crate::window_manager) struct WallpaperController {
    message_object: ObjectToken,
    state: Mutex<WallpaperState>,
    find_wallpapers: Arc<WallpaperCallbackIdentity>,
    find_wallpaper_target: Arc<WallpaperCallbackIdentity>,
    compute_max_zoom_out: Arc<WallpaperCallbackIdentity>,
    service: Weak<WindowManagerService>,
    display_content: Weak<DisplayContent>,
}

impl WallpaperController {
    pub(in crate::window_manager) fn add_wallpaper_token(&self, token: Arc<crate::window_manager::window_token::WindowToken>) {
        self.state.lock().tokens.push(token);
    }
    pub(in crate::window_manager) fn remove_wallpaper_token(&self, token: &Arc<crate::window_manager::window_token::WindowToken>) {
        let retired = {
            let mut state = self.state.lock();
            state.tokens.iter().position(|entry| Arc::ptr_eq(entry, token))
                .map(|index| state.tokens.remove(index))
        };
        drop(retired);
    }
    pub(in crate::window_manager) fn lockscreen_live_wallpaper_enabled(&self) -> Result<bool, CallbackFailure> {
        self.state.lock()
            .lockscreen_live_wallpaper_enabled.ok_or_else(|| Self::unsupported(
                "WallpaperController constructor has not read lockscreen-live policy"))
    }
    fn display(&self) -> Result<Arc<DisplayContent>, CallbackFailure> {
        self.display_content.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn service(&self) -> Result<Arc<WindowManagerService>, CallbackFailure> {
        self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    #[cold]
    #[inline(never)]
    fn unsupported(message: &'static str) -> CallbackFailure {
        CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message))
    }
    fn same_window(left: &Option<WindowStateReference>, right: &Option<WindowStateReference>) -> bool {
        match (left, right) {
            (None, None) => true,
            (Some(left), Some(right)) => Arc::ptr_eq(&left.window, &right.window),
            _ => false,
        }
    }
    fn top_wallpaper(&self, locked: bool) -> Option<WindowStateReference> {
        let state = self.state.lock();
        let top = &state.find_results.top_wallpaper;
        // A separate home wallpaper wins only while unlocked. The same shared
        // wallpaper remains the original fallback for both lock screen and Home.
        if !locked {
            if let Some(home) = &top.hide_when_locked {
                return Some(home.clone());
            }
        }
        top.show_when_locked.clone()
    }

    /// Both original WindowState traversals execute even with no wallpaper tokens.
    /// The persistent FindResults object is reset before consulting freeform state.
    fn find_wallpaper_target(&self) -> Result<(), CallbackFailure> {
        let retired = std::mem::take(&mut self.state.lock().find_results);
        drop(retired);
        let service = self.service()?;
        let display = self.display()?;
        let atm = service.activity_task_manager_for_display_window_settings().map_err(CallbackFailure::new)?;
        if atm.windowing_capabilities().map_err(CallbackFailure::new)?.supports_freeform_window_management {
            for task in display.default_task_display_area().map_err(crate::window_manager::display_area::ordering_failure)?
                .root_tasks_top_down()? {
                if task.windowing_mode_for_launch()? == 5 {
                    if task.is_visible_for_system_bars()? {
                        self.state.lock()
                            .find_results.use_top_wallpaper_as_target = true;
                    }
                    break;
                }
            }
        }
        display.for_all_windows_top_to_bottom(&mut |window| {
            if window.window_type() == 2013 {
                let window = window.retained_window_reference();
                let token = window.token.as_non_activity()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let can_show = token.can_show_when_locked()?;
                let missing = self.state.lock()
                    .find_results.top_wallpaper.show_when_locked.is_none();
                if can_show && missing {
                    self.state.lock()
                        .find_results.top_wallpaper.show_when_locked = Some(window.clone());
                } else if !token.can_show_when_locked()? && self.state.lock()
                    .find_results.top_wallpaper.hide_when_locked.is_none() {
                    self.state.lock()
                        .find_results.top_wallpaper.hide_when_locked = Some(window);
                }
            }
            Ok(false)
        })?;
        display.for_all_windows_top_to_bottom(&mut |window| {
            self.find_wallpaper_target_for_window(&window.retained_window_reference())
        })?;
        {
            let mut state = self.state.lock();
            if state.find_results.needs_show_when_locked {
                state.find_results.use_top_wallpaper_as_target = true;
            }
        }
        let use_top = {
            let state = self.state.lock();
            state.find_results.wallpaper_target.is_none() && state.find_results.use_top_wallpaper_as_target
        };
        if use_top {
            let target = self.top_wallpaper(atm.is_keyguard_locked_for_launch(display.display_id_for_root()));
            let retired = std::mem::replace(&mut self.state.lock().find_results.wallpaper_target, target);
            drop(retired);
        }
        Ok(())
    }

    fn find_wallpaper_target_for_window(&self, window: &WindowStateReference)
        -> Result<bool, CallbackFailure> {
        let transition = window.transition_controller_for_wallpaper();
        let shell = transition.is_shell_transitions_enabled();
        let activity = window.activity_for_wallpaper()?;
        if let Some(activity) = activity.as_ref() {
            if !shell {
                if !activity.is_visible() && !activity.is_animating(1 | 2, -1)? { return Ok(false); }
            } else if !activity.is_visible_requested() && !activity.is_visible() { return Ok(false); }
        }
        // Same original getAnimatingContainer(PARENTS, ALL), retaining the
        // actual container and reading its SurfaceAnimator rather than a flag substitute.
        let animating = activity.as_ref().map(|activity|
            crate::window_manager::display_area::app_transition_animating_container(activity.clone(), -1))
            .transpose()?.flatten();
        if !shell {
            if let Some(container) = animating.as_ref() {
                if container.is_animating(1 | 2, -1)? {
                    let (transit, flags) = container.app_animation_transit()?;
                    if matches!(transit, 20 | 21) && flags & 0x4 != 0 {
                        self.state.lock()
                            .find_results.use_top_wallpaper_as_target = true;
                    }
                }
            }
        }
        let service = self.service()?;
        let policy = service.policy_for_display_content().map_err(CallbackFailure::new)?;
        if policy.is_keyguard_locked() && window.can_show_when_locked()? {
            let occluded = policy.is_keyguard_occluded();
            let transitioning = if occluded { true } else if shell {
                transition.is_container_in_transition(window.window.as_ref())?
            } else { policy.is_keyguard_unoccluding()? };
            if transitioning {
                let fullscreen = window.attributes.x.load(std::sync::atomic::Ordering::Relaxed) == 0
                    && window.attributes.y.load(std::sync::atomic::Ordering::Relaxed) == 0
                    && window.attributes.width.load(std::sync::atomic::Ordering::Relaxed) == -1
                    && window.attributes.height.load(std::sync::atomic::Ordering::Relaxed) == -1;
                let needs = !fullscreen || activity.as_ref()
                    .map(|activity| activity.occludes_parent_for_visibility(true).map(|fills| !fills))
                    .transpose()?.unwrap_or(false);
                self.state.lock()
                    .find_results.needs_show_when_locked = needs;
            }
        }
        let animation_wallpaper = if let Some(container) = animating.as_ref() {
            if container.app_transition_animation()?.is_some() {
                container.app_transition_animation()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .show_wallpaper()
            } else { false }
        } else { false };
        let has_wallpaper = window.has_wallpaper_for_window() || animation_wallpaper;
        let recents = if shell {
            let display = self.display()?;
            let atm = service.activity_task_manager_for_display_window_settings().map_err(CallbackFailure::new)?;
            if activity.is_some() && window.window_type() == 1 && atm.is_keyguard_locked_for_launch(display.display_id_for_root()) {
                let activity = activity.as_ref().expect("original nonnull ActivityRecord short circuit");
                let task = activity.task_for_info().map_err(crate::window_manager::display_area::ordering_failure)?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                transition.is_transient_hide(task.as_ref())?
            } else { false }
        } else {
            if service.recents_animation_controller_for_keep_clear().is_some() {
                return Err(Self::unsupported("RecentsAnimationController.isWallpaperVisible receiver is not paired"));
            }
            false
        };
        let back = if recents { false } else {
            service.activity_task_manager_for_display_window_settings().map_err(CallbackFailure::new)?
                .back_navigation_wallpaper_visible()?
        };
        if recents || back {
            let retired = std::mem::replace(&mut self.state.lock().find_results.wallpaper_target,
                Some(window.clone()));
            drop(retired);
            return Ok(true);
        }
        if has_wallpaper && window.is_on_screen()?
            && (self.is_wallpaper_target(&window.window) || window.is_draw_finished_for_wallpaper()) {
            let retired = std::mem::replace(&mut self.state.lock().find_results.wallpaper_target,
                Some(window.clone()));
            drop(retired);
            let letterbox = activity.as_ref().map_or(false, |activity| activity.has_wallpaper_background_for_letterbox());
            self.state.lock()
                .find_results.is_wallpaper_target_for_letterbox = letterbox;
            return Ok(activity.is_some());
        }
        Ok(false)
    }

    /// Original keyguard cancellation/unlock prefix on the same retained FindResults.
    pub(in crate::window_manager) fn show_wallpaper_in_transition(&self, show_home: bool)
        -> Result<(), CallbackFailure> {
        self.update_wallpaper_windows_target()?;
        let Some(show_when_locked) = self.top_wallpaper(true) else {
            native_framework::native_log_output::warning_nullable(3,
                Some(crate::window_manager::WINDOW_MANAGER_LOG_TAG),
                Some(&"There is no wallpaper for the lock screen".to_utf16_vec()))?;
            return Ok(());
        };
        let show = show_when_locked.token.as_non_activity()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if let Some(hide_when_locked) = self.top_wallpaper(false) {
            hide_when_locked.token.as_non_activity().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .update_wallpaper_windows_in_transition(show_home)?;
            show.update_wallpaper_windows_in_transition(!show_home)
        } else { show.update_wallpaper_windows(true) }
    }

    fn update_wallpaper_windows_target(&self) -> Result<(), CallbackFailure> {
        let (found, target, previous) = {
            let state = self.state.lock();
            (state.find_results.wallpaper_target.clone(), state.target.clone(), state.previous_target.clone())
        };
        if Self::same_window(&target, &found)
            || (previous.is_some() && Self::same_window(&previous, &found)) {
            let Some(previous) = previous else { return Ok(()); };
            if !previous.is_animating(1 | 2, -1)? {
                let retired = {
                    let mut state = self.state.lock();
                    (state.previous_target.take(), std::mem::replace(&mut state.target, found))
                };
                drop(retired);
            }
            return Ok(());
        }
        let retired = {
            let mut state = self.state.lock();
            (state.previous_target.take(), std::mem::replace(&mut state.target, found.clone()))
        };
        drop(retired);
        if target.is_none() {
            if let Some(found) = found.as_ref() { self.update_wallpaper_offset_locked(found, false)?; }
        }
        let (Some(found), Some(target)) = (found, target) else { return Ok(()); };
        let old_animating = target.is_animating(1 | 2, -1)?;
        let found_animating = found.is_animating(1 | 2, -1)?;
        if !found_animating || !old_animating { return Ok(()); }
        let display = self.display()?;
        let mut present = false;
        display.for_all_windows_top_to_bottom(&mut |window| {
            present = Arc::ptr_eq(&window.retained_window_reference().window, &target.window);
            Ok(present)
        })?;
        if !present { return Ok(()); }
        let found_activity = found.activity_for_wallpaper()?;
        let old_activity = target.activity_for_wallpaper()?;
        let new_hidden = found_activity.as_ref().map_or(false, |activity| !activity.is_visible_requested());
        let old_hidden = old_activity.as_ref().map_or(false, |activity| !activity.is_visible_requested());
        let retired = std::mem::replace(&mut self.state.lock().previous_target, Some(target.clone()));
        drop(retired);
        if (new_hidden && !old_hidden) || (new_hidden == old_hidden
            && !found_activity.as_ref().map(|activity| display.is_opening_activity(activity)).transpose()?.unwrap_or(false)
            && (old_activity.as_ref().map(|activity| display.is_opening_activity(activity)).transpose()?.unwrap_or(false)
                || old_activity.as_ref().map(|activity| display.is_closing_activity(activity)).transpose()?.unwrap_or(false))) {
            let retired = std::mem::replace(&mut self.state.lock().target, Some(target));
            drop(retired);
        }
        let retired = std::mem::replace(&mut self.state.lock().find_results.wallpaper_target, Some(found));
        drop(retired);
        Ok(())
    }

    fn compute_last_wallpaper_zoom_out(&self) -> Result<(), CallbackFailure> {
        if !self.state.lock().should_update_zoom {
            return Ok(());
        }
        let mut last_zoom_out = 0.0;
        // The WMS monitor serializes the traversal and these window field
        // reads. Publish the computed value with a single field borrow.
        let result = self.display().and_then(|display| {
            display.for_all_windows_top_to_bottom(&mut |window| {
                let window = window.retained_window_reference();
                if !window.is_wallpaper() {
                    let zoom = window.wallpaper_zoom_out();
                    if native_framework::native_java_float::compare(zoom, last_zoom_out) > 0 {
                        last_zoom_out = zoom;
                    }
                }
                Ok(false)
            })
        });
        let mut state = self.state.lock();
        state.last_zoom_out = last_zoom_out;
        if result.is_ok() {
            state.should_update_zoom = false;
        }
        result.map(|_| ())
    }

    fn update_wallpaper_offset_locked(&self, changing: &WindowStateReference, sync: bool)
        -> Result<(), CallbackFailure> {
        let mut target = self.wallpaper_target_for_surface();
        if target.is_none() && changing.token.is_visible()
            && changing.transition_controller_for_wallpaper().in_transition() {
            target = Some(changing.clone());
        }
        if let Some(target) = target {
            let (x, y, x_step, y_step, offset_x, offset_y) = target.wallpaper_position();
            let (changing_x, changing_y, changing_x_step, changing_y_step,
                changing_offset_x, changing_offset_y) = changing.wallpaper_position();
            {
                let mut state = self.state.lock();
                if x >= 0.0 { state.last_x = x; }
                else if changing_x >= 0.0 { state.last_x = changing_x; }
                if y >= 0.0 { state.last_y = y; }
                else if changing_y >= 0.0 { state.last_y = changing_y; }
            }
            self.compute_last_wallpaper_zoom_out()?;
            let mut state = self.state.lock();
            if offset_x != i32::MIN { state.last_display_offset_x = offset_x; }
            else if changing_offset_x != i32::MIN { state.last_display_offset_x = changing_offset_x; }
            if offset_y != i32::MIN { state.last_display_offset_y = offset_y; }
            else if changing_offset_y != i32::MIN { state.last_display_offset_y = changing_offset_y; }
            if x_step >= 0.0 { state.last_x_step = x_step; }
            else if changing_x_step >= 0.0 { state.last_x_step = changing_x_step; }
            if y_step >= 0.0 { state.last_y_step = y_step; }
            else if changing_y_step >= 0.0 { state.last_y_step = changing_y_step; }
        }
        let count = self.state.lock().tokens.len();
        for index in (0..count).rev() {
            let token = self.state.lock()
                .tokens.get(index).cloned().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            token.update_wallpaper_offset(sync)?;
        }
        Ok(())
    }

    pub(in crate::window_manager) fn set_window_wallpaper_position(&self, window: &WindowStateReference,
        x: f32, y: f32, x_step: f32, y_step: f32) -> Result<(), CallbackFailure> {
        if window.set_wallpaper_raw_position(x, y, x_step, y_step) {
            self.update_wallpaper_offset_locked(window, true)?;
        }
        Ok(())
    }

    pub(in crate::window_manager) fn set_wallpaper_zoom_out(&self,window:&WindowStateReference,zoom:f32)->Result<(),CallbackFailure>{
        if window.set_wallpaper_raw_zoom(zoom){
            self.state.lock().should_update_zoom=true;
            self.update_wallpaper_offset_locked(window,false)?;
        }
        Ok(())
    }

    pub(in crate::window_manager) fn set_should_zoom_out_wallpaper(&self, window: &WindowStateReference,
        should_zoom: bool) -> Result<(), CallbackFailure> {
        if window.set_should_scale_wallpaper(should_zoom) {
            self.update_wallpaper_offset_locked(window, false)?;
        }
        Ok(())
    }

    /// Both original completion methods use the same waiter and notifyAll.
    /// No Rust field borrow spans notify or the retiring window's final release.
    pub(in crate::window_manager) fn wallpaper_completion(&self, client: Option<&binder::SpIBinder>)
        -> Result<(), CallbackFailure> {
        let retired = {
            let mut state = self.state.lock();
            if state.waiting_on_wallpaper.as_ref().is_some_and(|window| Some(&window.client) == client) {
                state.waiting_on_wallpaper.take()
            } else {
                None
            }
        };
        if retired.is_some() {
            self.service()?.global_lock_for_animator()?.notify_all();
        }
        Ok(())
    }

    fn display_width_offset(&self, avail_width: i32,
        frame: native_framework::native_rect::Rect, rtl: bool)
        -> Result<i32, CallbackFailure> {
        let cached_size = {
            let state = self.state.lock();
            if !state.should_offset_wallpaper_center {
                return Ok(0);
            }
            state.largest_display_size
        };
        let largest = if let Some(size) = cached_size {
            size
        } else {
            let mut largest = Point::default();
            for display in self.service()?.possible_display_info_locked(0)? {
                if display.kind == TYPE_INTERNAL && display.logical_width.max(display.logical_height)
                    > largest.x.max(largest.y) {
                    largest.set(display.logical_width, display.logical_height);
                }
            }
            self.state.lock()
                .largest_display_size = Some(largest);
            largest
        };
        let page_width = frame.width();
        if largest.x != page_width && frame.width() < frame.height() {
            let ratio = frame.height() as f32 / largest.y as f32;
            // Math.round(float): widen the already-rounded float before +0.5,
            // retaining Java's signed saturation/NaN conversion.
            let adjusted = (f64::from(largest.x as f32 * ratio) + 0.5).floor() as i32;
            return Ok(if rtl {
                adjusted.wrapping_sub(adjusted.wrapping_add(page_width) / 2)
            } else { adjusted.wrapping_sub(page_width).min(avail_width) / 2 });
        }
        Ok(0)
    }

    pub(in crate::window_manager) fn update_wallpaper_offset(&self, window: &WindowStateReference, sync: bool)
        -> Result<bool, CallbackFailure> {
        use std::sync::atomic::Ordering;
        let (bounds, frame) = window.wallpaper_frames();
        let diff_width = frame.width().wrapping_sub(bounds.width());
        let diff_height = frame.height().wrapping_sub(bounds.height());
        if window.attributes.flags.load(Ordering::Relaxed) & 0x4000 != 0
            && diff_width.wrapping_abs() > 1 && diff_height.wrapping_abs() > 1 {
            let message = format!("Skip wallpaper offset with inconsistent orientation, bounds=Rect({}, {} - {}, {}) frame=Rect({}, {} - {}, {})",
                bounds.left, bounds.top, bounds.right, bounds.bottom,
                frame.left, frame.top, frame.right, frame.bottom).to_utf16_vec();
            native_framework::native_log_output::debug_nullable(3,
                Some(crate::window_manager::WINDOW_MANAGER_LOG_TAG), Some(&message))?;
            return Ok(false);
        }
        let rtl = window.is_rtl_for_wallpaper();
        let (last_x, last_x_step) = {
            let state = self.state.lock();
            (state.last_x, state.last_x_step)
        };
        let x = if last_x >= 0.0 { last_x } else if rtl { 1.0 } else { 0.0 };
        let x_step = if last_x_step >= 0.0 { last_x_step } else { -1.0 };
        let display_offset = self.display_width_offset(diff_width, bounds, rtl)?;
        let avail_width = diff_width.wrapping_sub(display_offset);
        let mut offset_x = if avail_width > 0 {
            (avail_width as f32 * x + 0.5) as i32
        } else { 0 }.wrapping_neg();
        let (last_offset_x, last_y, last_y_step, last_offset_y, last_zoom, max_scale) = {
            let state = self.state.lock();
            (state.last_display_offset_x, state.last_y, state.last_y_step,
             state.last_display_offset_y, state.last_zoom_out, state.max_scale)
        };
        if last_offset_x != i32::MIN { offset_x = offset_x.wrapping_add(last_offset_x); }
        else if !window.is_rtl_for_wallpaper() { offset_x = offset_x.wrapping_sub(display_offset); }
        let y = if last_y >= 0.0 { last_y } else { 0.5 };
        let y_step = if last_y_step >= 0.0 { last_y_step } else { -1.0 };
        let mut offset_y = if diff_height > 0 {
            (diff_height as f32 * y + 0.5) as i32
        } else { 0 }.wrapping_neg();
        if last_offset_y != i32::MIN { offset_y = offset_y.wrapping_add(last_offset_y); }
        let (raw_changed, should_scale, zoom) =
            window.set_computed_wallpaper_position(x, x_step, y, y_step, last_zoom);
        let scale = if should_scale {
            let max_scale = max_scale.ok_or_else(||
                Self::unsupported("WallpaperController max scale constructor is incomplete"))?;
            1.0 + (max_scale - 1.0) * (1.0 - zoom)
        } else { 1.0 };
        let changed = window.set_wallpaper_offset(offset_x, offset_y, scale)?;
        if raw_changed && window.attributes.private_flags.load(Ordering::Relaxed) & 4 != 0 {
            let result = (|| {
                if sync {
                    let retired = std::mem::replace(&mut self.state.lock().waiting_on_wallpaper,
                        Some(window.clone()));
                    drop(retired);
                }
                let (x, y, x_step, y_step, _, _) = window.wallpaper_position();
                native_framework::native_window_session_client::WindowClient::from_binder(window.client.clone())
                    .and_then(|client| client.dispatch_wallpaper_offsets_status(
                        native_framework::native_window_session_client::WallpaperOffsetsRequest {
                            x, y, x_step, y_step, zoom: window.wallpaper_zoom_out(), sync }))
                    .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
                if sync && self.state.lock()
                    .waiting_on_wallpaper.is_some() {
                    let start = native_framework::native_handler_runtime::uptime_millis() as i64;
                    let last_timeout = self.state.lock()
                        .last_wallpaper_timeout_time;
                    if last_timeout.wrapping_add(10_000) < start {
                        match self.service()?.global_lock_for_animator()?.wait_millis(150) {
                            Ok(()) | Err(native_monitor_client::WaitError::Interrupted) => {}
                            Err(error) => return Err(CallbackFailure::new(error)),
                        }
                        if start.wrapping_add(150) < native_framework::native_handler_runtime::uptime_millis() as i64 {
                            let mut message = "Timeout waiting for wallpaper to offset: ".to_utf16_vec();
                            message.extend(window.diagnostic_string());
                            native_framework::native_log_output::info_nullable(3,
                                Some(crate::window_manager::WINDOW_MANAGER_LOG_TAG), Some(&message))?;
                            self.state.lock()
                                .last_wallpaper_timeout_time = start;
                        }
                    }
                    let retired = self.state.lock()
                        .waiting_on_wallpaper.take();
                    drop(retired);
                }
                Ok::<_, CallbackFailure>(())
            })();
            if let Err(failure) = result {
                if !native_framework::native_binder_death::is_remote_callback_failure(&failure) {
                    return Err(failure);
                }
            }
        }
        Ok(changed)
    }

    pub(in crate::window_manager) fn adjust_wallpaper_windows(&self) -> Result<(), CallbackFailure> {
        let display = self.display()?;
        display.clear_wallpaper_may_change();
        self.find_wallpaper_target()?;
        self.update_wallpaper_windows_target()?;
        let target = self.wallpaper_target_for_surface();
        let visible = target.is_some();
        if let Some(target) = target {
            let (x, _, x_step, _, _, _) = target.wallpaper_position();
            if x >= 0.0 {
                let mut state = self.state.lock();
                state.last_x = x;
                state.last_x_step = x_step;
            }
            self.compute_last_wallpaper_zoom_out()?;
            let (_, y, _, y_step, offset_x, offset_y) = target.wallpaper_position();
            let mut state = self.state.lock();
            if y >= 0.0 { state.last_y = y; state.last_y_step = y_step; }
            if offset_x != i32::MIN { state.last_display_offset_x = offset_x; }
            if offset_y != i32::MIN { state.last_display_offset_y = offset_y; }
        }
        let atm = self.service()?.activity_task_manager_for_display_window_settings().map_err(CallbackFailure::new)?;
        if !atm.keyguard_going_away_for_display(display.display_id_for_root())
            || !self.state.lock()
                .lockscreen_live_wallpaper_enabled.expect("original constructor completed") {
            let top = self.top_wallpaper(atm.is_keyguard_locked_for_launch(display.display_id_for_root()));
            let top = top.as_ref().and_then(|window| window.token.as_non_activity());
            let count = self.state.lock().tokens.len();
            for index in (0..count).rev() {
                let token = self.state.lock()
                    .tokens.get(index).cloned().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
                token.update_wallpaper_windows(visible && top.map_or(false, |top| Arc::ptr_eq(top, &token)))?;
            }
        }
        if visible {
            let changed = {
                let mut state = self.state.lock();
                if state.last_frozen == state.find_results.is_wallpaper_target_for_letterbox { false }
                else { state.last_frozen = state.find_results.is_wallpaper_target_for_letterbox; true }
            };
            if changed {
                let frozen = self.state.lock()
                    .find_results.is_wallpaper_target_for_letterbox;
                let action = if frozen { "android.wallpaper.freeze" } else { "android.wallpaper.unfreeze" }
                    .to_utf16_vec();
                let count = self.state.lock().tokens.len();
                for index in (0..count).rev() {
                    let token = self.state.lock()
                        .tokens.get(index).cloned().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
                    token.send_window_wallpaper_command(Some(&action), 0, 0, 0, None, false)?;
                }
            }
        }
        if native_framework::native_protolog_owner::wm_debug_wallpaper_enabled() {
            let (target, previous) = {
                let state = self.state.lock();
                (state.target.clone(), state.previous_target.clone())
            };
            let target = target.map(|window| window.diagnostic_string());
            let previous = previous.map(|window| window.diagnostic_string());
            native_framework::native_protolog_owner::debug_wm_debug_wallpaper_strings(0,
                &[target.as_deref(), previous.as_deref()])?;
        }
        Ok(())
    }

    pub(in crate::window_manager) fn hide_wallpapers(&self, going_away: &WindowState) -> Result<(), CallbackFailure> {
        {
            let state = self.state.lock();
            if state.target.as_ref().map_or(false, |target|
                !std::ptr::eq(target.window.as_ref(), going_away) || state.previous_target.is_some()) {
                return Ok(());
            }
            if state.find_results.use_top_wallpaper_as_target { return Ok(()); }
        }
        let count = self.state.lock().tokens.len();
        for index in (0..count).rev() {
            let token = self.state.lock()
                .tokens.get(index).cloned().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            token.set_wallpaper_visibility(false)?;
            if native_framework::native_protolog_owner::wm_debug_wallpaper_enabled() && token.is_visible() {
                let token = token.diagnostic_name()?;
                let going_away = going_away.diagnostic_string();
                let (target, previous) = {
                    let state = self.state.lock();
                    (state.target.clone(), state.previous_target.clone())
                };
                let target = target.map(|window| window.diagnostic_string());
                let previous = previous.map(|window| window.diagnostic_string());
                let callers = native_framework::native_debug_callers::get_callers(5)?;
                native_framework::native_protolog_owner::debug_wm_debug_wallpaper_strings(0,
                    &[Some(token.as_slice()), Some(going_away.as_slice()), target.as_deref(), previous.as_deref(), Some(callers.as_slice())])?;
            }
        }
        Ok(())
    }
    pub(in crate::window_manager) fn update_wallpaper_visibility(&self) -> Result<(), CallbackFailure> {
        let visible = {
            let state = self.state.lock();
            state.target.is_some() || state.previous_target.is_some()
        };
        let count = self.state.lock().tokens.len();
        for index in (0..count).rev() {
            let token = self.state.lock()
                .tokens.get(index).cloned().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            token.set_wallpaper_visibility(visible)?;
        }
        Ok(())
    }
    pub(in crate::window_manager) fn clear_last_wallpaper_timeout_time(&self) {
        self.state.lock()
            .last_wallpaper_timeout_time = 0;
    }
    pub(in crate::window_manager) fn send_window_wallpaper_command(&self,window:&WindowStateReference,
        request:&native_framework::native_window_session_client::WallpaperCommandRequest)->Result<(),CallbackFailure>{
        let selected={
            let state=self.state.lock();
            state.target.as_ref().map_or(false,|target|Arc::ptr_eq(&target.window,&window.window))
                ||state.previous_target.as_ref().map_or(false,|target|Arc::ptr_eq(&target.window,&window.window))
        };
        if selected{
            let count=self.state.lock().tokens.len();
            for index in (0..count).rev(){
                let token=self.state.lock().tokens.get(index).cloned()
                    .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
                token.send_window_wallpaper_command(request.action.as_deref(),request.x,request.y,request.z,request.extras.as_ref(),request.sync)?;
            }
            // AOSP's doWait block is empty; the method always returns null.
        }
        Ok(())
    }
    pub(in crate::window_manager) fn is_wallpaper_target(&self, window: &crate::window_manager::window_state::WindowState) -> bool {
        self.state.lock().target.as_ref()
            .map_or(false,|target| std::ptr::eq(target.window.as_ref(), window))
    }
    pub(in crate::window_manager) fn has_wallpaper_target(&self) -> bool {
        self.state.lock().target.is_some()
    }
    pub(in crate::window_manager) fn is_below_wallpaper_target(&self, window: &crate::window_manager::window_state::WindowState) -> bool {
        let target = self.state.lock().target.clone();
        target.map_or(false, |target| target.original_window_layer() >= window.base_layer_for_wallpaper())
    }

    /// Original getWallpaperTarget. The result carries the same concrete window
    /// and token root across the synchronous event-log consumer, not a new query.
    pub(in crate::window_manager) fn wallpaper_target_for_surface(&self)
        -> Option<crate::window_manager::window_state::WindowStateReference> {
        self.state.lock().target.clone()
    }

    pub(in crate::window_manager) fn is_wallpaper_visible_for_placement(&self) -> Result<bool, String> {
        let count = self.state.lock().tokens.len();
        for index in (0..count).rev() {
            let token = self.state.lock()
                .tokens[index].clone();
            // Original WallpaperWindowToken overrides isVisible with isClientVisible.
            if token.is_visible() { return Ok(true); }
        }
        Ok(false)
    }
    /// Original wallpaperTransitionReady in the WMS global monitor. Only a
    /// client-visible wallpaper can block, and completion removes this owner's
    /// one timeout without removing events belonging to another display.
    pub(in crate::window_manager) fn wallpaper_transition_ready(self: &Arc<Self>) -> Result<bool, CallbackFailure> {
        let count = self.state.lock().tokens.len();
        for index in (0..count).rev() {
            let token = self.state.lock()
                .tokens.get(index).cloned().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            if !token.has_visible_not_drawn_wallpaper()? {
                continue;
            }
            let state = {
                let mut fields = self.state.lock();
                let state = fields.wallpaper_draw_state;
                if state == WALLPAPER_DRAW_NORMAL {
                    fields.wallpaper_draw_state = WALLPAPER_DRAW_PENDING;
                }
                state
            };
            if state == WALLPAPER_DRAW_NORMAL {
                let service = self.service()?;
                service.cancel_wallpaper_draw_pending_timeout(self.message_object)?;
                service.schedule_wallpaper_draw_pending_timeout(
                    self.clone(), self.display()?, self.message_object)?;
            }
            return Ok(state == WALLPAPER_DRAW_TIMEOUT);
        }
        self.state.lock()
            .wallpaper_draw_state = WALLPAPER_DRAW_NORMAL;
        self.service()?.cancel_wallpaper_draw_pending_timeout(self.message_object)?;
        Ok(true)
    }

    /// Original WMS.H timeout advances the same controller once and starts its
    /// animation consumers before the Handler resumes surface placement.
    pub(in crate::window_manager) fn process_wallpaper_draw_pending_timeout(&self) -> Result<bool, CallbackFailure> {
        {
            let mut fields = self.state.lock();
            if fields.wallpaper_draw_state != WALLPAPER_DRAW_PENDING {
                return Ok(false);
            }
            fields.wallpaper_draw_state = WALLPAPER_DRAW_TIMEOUT;
        }
        let service = self.service()?;
        if let Some(recents) = service.recents_animation_controller_for_keep_clear() {
            recents.start_animation()?;
        }
        service.activity_task_manager_for_display_window_settings().map_err(CallbackFailure::new)?
            .start_back_animation_after_wallpaper_timeout()?;
        Ok(true)
    }

    pub(in crate::window_manager) fn adjust_windows_for_app_transition(&self) -> Result<(), CallbackFailure> {
        let display = self.display()?;
        let mut adjust = display.pending_layout_changes_for_animator() & 4 != 0;
        if !adjust {
            let count = display.app_transition_activity_count(true)?;
            for index in (0..count).rev() {
                if display.app_transition_activity_at(true, index)?.windows_can_be_wallpaper_target()? {
                    adjust = true; break;
                }
            }
        }
        if adjust { self.adjust_wallpaper_windows()?; }
        Ok(())
    }
    pub(in crate::window_manager) fn hide_deferred_wallpapers_legacy(&self) -> Result<(), CallbackFailure> {
        let count = self.state.lock().tokens.len();
        for index in (0..count).rev() {
            let token = self.state.lock()
                .tokens.get(index).cloned().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            if !crate::window_manager::window_token::WindowTokenReference::Token(token.clone()).is_visible_requested() {
                token.commit_wallpaper_visibility(false)?;
            }
        }
        Ok(())
    }
    /// Runs the field initializers, assigns mService/mDisplayContent, then reads
    /// the two Resources and one property in WallpaperController.java order.
    /// A failed later read does not roll back an earlier successful field write.
    pub(in crate::window_manager) fn new(
        service: &Arc<WindowManagerService>,
        content: &Arc<DisplayContent>,
    ) -> Result<Arc<Self>, AnyError> {
        let controller = Arc::new_cyclic(|weak| Self {
            state: Mutex::new(WallpaperState {
                tokens: Vec::new(),
                target: None,
                previous_target: None,
                last_x: -1.0,
                last_y: -1.0,
                last_x_step: -1.0,
                last_y_step: -1.0,
                last_zoom_out: 0.0,
                last_display_offset_x: i32::MIN,
                last_display_offset_y: i32::MIN,
                max_scale: None,
                last_frozen: false,
                waiting_on_wallpaper: None,
                last_wallpaper_timeout_time: 0,
                wallpaper_draw_state: WALLPAPER_DRAW_NORMAL,
                should_update_zoom: false,
                largest_display_size: None,
                find_results: FindWallpaperTargetResult::default(),
                should_offset_wallpaper_center: false,
                lockscreen_live_wallpaper_enabled: None,
            }),
            message_object: ObjectToken::new(),
            find_wallpapers: Arc::new(WallpaperCallbackIdentity {
                controller: weak.clone(),
                kind: WallpaperCallbackKind::FindWallpapers,
            }),
            find_wallpaper_target: Arc::new(WallpaperCallbackIdentity {
                controller: weak.clone(),
                kind: WallpaperCallbackKind::FindWallpaperTarget,
            }),
            compute_max_zoom_out: Arc::new(WallpaperCallbackIdentity {
                controller: weak.clone(),
                kind: WallpaperCallbackKind::ComputeMaxZoomOut,
            }),
            service: Arc::downgrade(service),
            display_content: Arc::downgrade(content),
        });
        let (context, _, _, _) = service.root_constructor_inputs()?;
        let max_scale = context.context_float(resources::CONFIG_WALLPAPERMAXSCALE)?;
        controller
            .state
            .lock()
            .max_scale = Some(max_scale);
        let offset = context.context_boolean_classified(
            resources::CONFIG_OFFSETWALLPAPERTOCENTEROFLARGESTDISPLAY,
        )?;
        controller
            .state
            .lock()
            .should_offset_wallpaper_center = offset;
        let enabled = native_framework::native_system_properties::get_boolean(
            "persist.wm.debug.lockscreen_live_wallpaper",
            false,
        )?;
        controller
            .state
            .lock()
            .lockscreen_live_wallpaper_enabled = Some(enabled);
        Ok(controller)
    }

    /// The constructor's resetLargestDisplay reads the retained Display's
    /// immutable mType, not DisplayManagerGlobal or a new DMS query.
    pub(in crate::window_manager) fn reset_largest_display(&self, display: &Display) {
        if display.kind() == TYPE_INTERNAL {
            self.state
                .lock()
                .largest_display_size = None;
        }
    }
}

impl WallpaperController {
    #[cold]
    #[inline(never)]
    pub(in crate::window_manager) fn dump_anr(&self,writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>,
        prefix:&[u16])->Result<(),CallbackFailure>{
        use crate::window_manager::wms_instance::anr_diagnostics::{print,line,print_str,line_str};
        print(writer,prefix)?;print_str(writer,"displayId=")?;
        let display=self.display_content.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        line_str(writer,&display.display_id_for_root().to_string())?;
        print(writer,prefix)?;print_str(writer,"mWallpaperTarget=")?;
        let target=self.state.lock().target.clone();
        line(writer,&target.map_or_else(||"null".to_utf16_vec(),|window|window.diagnostic_string()))?;
        let previous=self.state.lock().previous_target.clone();
        if previous.is_some(){
            print(writer,prefix)?;print_str(writer,"mPrevWallpaperTarget=")?;
            let target=self.state.lock().previous_target.clone();
            line(writer,&target.map_or_else(||"null".to_utf16_vec(),|window|window.diagnostic_string()))?;
        }
        print(writer,prefix)?;print_str(writer,"mLastWallpaperX=")?;
        let x=self.state.lock().last_x;
        print_str(writer,&native_float_client::to_string(x))?;print_str(writer," mLastWallpaperY=")?;
        let y=self.state.lock().last_y;
        line_str(writer,&native_float_client::to_string(y))?;
        let offsets={let state=self.state.lock();
            (state.last_display_offset_x,state.last_display_offset_y)};
        if offsets.0!=i32::MIN || offsets.1!=i32::MIN {
            print(writer,prefix)?;print_str(writer,"mLastWallpaperDisplayOffsetX=")?;
            let x=self.state.lock().last_display_offset_x;
            print_str(writer,&x.to_string())?;print_str(writer," mLastWallpaperDisplayOffsetY=")?;
            let y=self.state.lock().last_display_offset_y;
            line_str(writer,&y.to_string())?;
        }
        Ok(())
    }
}
