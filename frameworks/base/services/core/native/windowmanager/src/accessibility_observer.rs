// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! The original per-display WindowsForAccessibilityObserver and WindowInfo production.

use super::AccessibilityController;
use crate::window_manager::{
    accessibility_windows_populator::{AccessibilityWindowsPopulator, VisibleWindow},
    display_area::{MagnificationContainer, ordering_failure},
    window_manager_local_service::{WindowInfo, WindowsForAccessibilityCallback},
    window_state::WindowState,
    wms_instance::WindowManagerService,
};
use binder::SpIBinder;
use native_framework::{native_graphics_matrix_client::{Matrix, RectF}, native_graphics_region_client::Region,
    native_handler_runtime::{CallbackFailure, Handler, HandlerError, MessageOptions, TypedEventDispatcher, TypedHandler}};
use std::sync::{Arc, Weak, atomic::{AtomicBool, Ordering}};

type Result<T> = std::result::Result<T, CallbackFailure>;
const COMPUTE_CHANGED_WINDOWS: i32 = 1;
const RECURRING_EVENT_DELAY_MILLIS: u64 = 100;
const IDENTITY: [f32; 9] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
const DIFFERENCE: i32 = 0;
const UNION: i32 = 2;
const TYPE_NAVIGATION_BAR: i32 = 2019;
const TYPE_ACCESSIBILITY_OVERLAY: i32 = 2032;
const TYPE_DOCK_DIVIDER: i32 = 2034;

pub(super) struct WindowsForAccessibilityObserver {
    display: i32,
    callback: Arc<dyn WindowsForAccessibilityCallback>,
    handler: TypedHandler<()>,
    registered: AtomicBool,
    initialized: AtomicBool,
}

struct Dispatch {
    observer: Weak<WindowsForAccessibilityObserver>,
    controller: Weak<AccessibilityController>,
}

impl TypedEventDispatcher<()> for Dispatch {
    fn dispatch(&self, event: ()) {
        self.try_dispatch(event).expect("WindowsForAccessibilityObserver Handler dispatch");
    }

    fn try_dispatch(&self, _: ()) -> Result<()> {
        let (Some(observer), Some(controller)) = (self.observer.upgrade(), self.controller.upgrade())
        else { return Ok(()); };
        controller.compute_observer(&observer, false)
    }
}

impl WindowsForAccessibilityObserver {
    pub(super) fn new(controller: &Arc<AccessibilityController>, handler: &Handler, display: i32,
        callback: Arc<dyn WindowsForAccessibilityCallback>,
    ) -> Arc<Self> {
        Arc::new_cyclic(|observer| Self { display, callback,
            handler: handler.create_handler(false, false).typed(Arc::new(Dispatch {
                observer: observer.clone(), controller: Arc::downgrade(controller),
            })),
            registered: AtomicBool::new(true), initialized: AtomicBool::new(false) })
    }

    pub(super) fn initialized(&self) -> bool { self.initialized.load(Ordering::Acquire) }

    pub(super) fn retire(&self) {
        self.registered.store(false, Ordering::Release);
        self.handler.handler().remove_messages(COMPUTE_CHANGED_WINDOWS);
    }

    pub(super) fn perform_compute_changed_windows(&self, service: &WindowManagerService,
        populator: &AccessibilityWindowsPopulator, force_send: bool) -> Result<()> {
        self.handler.handler().remove_messages(COMPUTE_CHANGED_WINDOWS);
        if !self.registered.load(Ordering::Acquire) { return Ok(()); }
        let windows = service.global_lock_for_animator()?.with_lock(|| self.compute_locked(service, populator))?;
        if let Some((display, token, windows)) = windows {
            if self.registered.load(Ordering::Acquire) {
                self.callback.on_windows_for_accessibility_changed(force_send, display, token, windows)?;
                self.initialized.store(true, Ordering::Release);
            }
        }
        Ok(())
    }

    pub(super) fn schedule_compute_changed_windows(&self) -> Result<()> {
        if !self.registered.load(Ordering::Acquire)
            || self.handler.handler().has_messages(COMPUTE_CHANGED_WINDOWS, None) { return Ok(()); }
        match self.handler.send_delayed((), RECURRING_EVENT_DELAY_MILLIS,
            MessageOptions { what: COMPUTE_CHANGED_WINDOWS, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    fn compute_locked(&self, service: &WindowManagerService, populator: &AccessibilityWindowsPopulator)
        -> Result<Option<(i32, SpIBinder, Vec<WindowInfo>)>> {
        let root = service.root_for_animator().map_err(ordering_failure)?;
        let Some(top_display) = root.top_focused_display_content_for_ime()? else { return Ok(None); };
        let recents = service.recents_animation_controller_for_keep_clear();
        let focus = match recents.as_ref() {
            Some(recents) => recents.target_app_main_window()?,
            None => top_display.current_focus_for_window(),
        };
        let Some(focus) = focus else { return Ok(None); };
        let Some(display) = root.display_content_for_window(self.display)? else { return Ok(None); };
        let info = display.display_info_for_policy().map_err(ordering_failure)?;
        let (display_snapshot, windows, magnification) = populator.visible_windows(self.display);
        let mut display_transform = Matrix::new();
        if let Some(snapshot) = display_snapshot { display_transform.set_values(&snapshot.transform); }
        let mut spec = Matrix::new();
        let [scale, x, y] = magnification;
        spec.set_values(&[scale, 0.0, x, 0.0, scale, y, 0.0, 0.0, 1.0]);
        let mut inverse = Matrix::new();
        spec.invert(&mut inverse);
        let mut unaccounted = Region::new();
        unaccounted.set_rect(0, 0, info.logical_width, info.logical_height);
        let mut reported = Vec::new();
        let mut tokens = Vec::new();
        let mut focused_added = false;
        for visible in windows.as_deref().unwrap_or_default() {
            let input = &visible.input;
            let window = input.token.as_ref().and_then(|token| service.window_for_client_token_locked(token));
            let owner = window.as_deref();
            let ignore = match (owner, recents.as_ref()) {
                (Some(owner), Some(recents)) => recents.should_ignore_for_accessibility(owner)?,
                _ => false,
            };
            let focused = owner.map(WindowState::is_focused).transpose()?.unwrap_or(false);
            let magnifiable = owner.map(MagnificationContainer::should_magnify).transpose()?.unwrap_or(true);
            let clipped = transformed_region(visible, true, magnifiable, &display_transform, &inverse);
            let kind = input.window_type;
            let matters = !ignore && (focused || ((input.touchable || kind == TYPE_DOCK_DIVIDER)
                && intersects(&unaccounted, &clipped) && reported_window_type(kind)));
            if matters {
                if let Some(token) = input.token.as_ref() {
                    let mut window = create_window_info(visible, owner, token.clone(), focused, clipped,
                        &display_transform, if magnifiable { magnification } else { [1.0, 0.0, 0.0] })?;
                    window.layer = tokens.len() as i32;
                    if !tokens.contains(token) { tokens.push(token.clone()); }
                    reported.push(window);
                }
                if kind != TYPE_ACCESSIBILITY_OVERLAY
                    && (input.touchable || !input.trusted_overlay || kind == TYPE_DOCK_DIVIDER) {
                    let region = transformed_region(visible, false, magnifiable, &display_transform, &inverse);
                    unaccounted.op_region(&region, DIFFERENCE);
                }
                focused_added |= focused;
            } else if kind == TYPE_NAVIGATION_BAR {
                let region = transformed_region(visible, false, magnifiable, &display_transform, &inverse);
                if region.is_empty() {
                    if let Some(provider) = owner.and_then(WindowState::controllable_inset_provider_for_policy) {
                        let [left, top, right, bottom] = provider.source().frame();
                        unaccounted.op_rect(left, top, right, bottom, DIFFERENCE);
                    }
                }
            }
            if unaccounted.is_empty() && focused_added { break; }
        }
        for window in &mut reported {
            if window.parent_token.as_ref().is_some_and(|parent| !tokens.contains(parent)) {
                window.parent_token = None;
            }
            if let Some(children) = &mut window.child_tokens {
                children.retain(|child| tokens.contains(child));
            }
        }
        Ok(Some((top_display.display_id_for_root(), focus.client.clone(), reported)))
    }
}

fn create_window_info(visible: &VisibleWindow, owner: Option<&WindowState>, token: SpIBinder,
    focused: bool, region_in_screen: Region, display_transform: &Matrix, magnification: [f32; 3],
) -> Result<WindowInfo> {
    let input = &visible.input;
    let mut surface_transform = Matrix::new();
    surface_transform.set_values(&input.transform);
    let mut inverse = Matrix::new();
    surface_transform.invert(&mut inverse);
    inverse.post_concat(display_transform);
    let mut transform = IDENTITY;
    inverse.get_values(&mut transform);
    let mut info = WindowInfo { display_id: input.display_id, window_type: input.window_type, layer: 0,
        token, activity_token: None, parent_token: None, child_tokens: None,
        accessibility_id_of_anchor: 0x7fff_ffff_7fff_ffff, focused, in_picture_in_picture: false,
        task_id: -1, has_flag_watch_outside_touch: input.watch_outside_touch, region_in_screen,
        transform, magnification };
    if let Some(owner) = owner {
        info.window_type = owner.window_type();
        info.accessibility_id_of_anchor = owner.attributes.accessibility_id_of_anchor.load(Ordering::Relaxed);
        info.has_flag_watch_outside_touch = owner.attributes.flags.load(Ordering::Relaxed) & 0x40000 != 0;
        if let Some(activity) = owner.activity_record()? {
            info.activity_token = Some(activity.token.clone());
            if let Some(task) = activity.task_for_info().map_err(ordering_failure)? {
                info.task_id = task.task_id_for_launch();
                info.in_picture_in_picture = task.windowing_mode_for_launch()? == 2;
            }
        }
        info.parent_token = owner.parent_window().map(|parent| parent.client.clone());
        for child in owner.animation_children()? {
            let window = child.as_window_state().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            info.child_tokens.get_or_insert_with(Vec::new)
                .push(window.retained_window_reference().client.clone());
        }
    }
    Ok(info)
}

fn transformed_region(window: &VisibleWindow, clip_frame: bool, magnifiable: bool,
    display: &Matrix, inverse: &Matrix,
) -> Region {
    let input = &window.input;
    let apply_transform = (magnifiable && !inverse.is_identity()) || !display.is_identity();
    let mut region = Region::new();
    for &[mut left, mut top, mut right, mut bottom] in &input.touchable_rects {
        if clip_frame {
            let [x1, y1, x2, y2] = input.frame;
            left = left.max(x1); top = top.max(y1); right = right.min(x2); bottom = bottom.min(y2);
        }
        if left >= right || top >= bottom { continue; }
        if apply_transform {
            let mut rect = RectF { left: left as f32, top: top as f32, right: right as f32, bottom: bottom as f32 };
            display.map_rect(&mut rect);
            inverse.map_rect(&mut rect);
            [left, top, right, bottom] = [rect.left, rect.top, rect.right, rect.bottom].map(|edge| edge as i32);
        }
        region.op_rect(left, top, right, bottom, UNION);
    }
    region
}

fn intersects(first: &Region, second: &Region) -> bool {
    if first.is_empty() || second.is_empty() { return false; }
    let [a_left, a_top, a_right, a_bottom] = first.bounds();
    let [b_left, b_top, b_right, b_bottom] = second.bounds();
    a_left < b_right && b_left < a_right && a_top < b_bottom && b_top < a_bottom
}

fn reported_window_type(kind: i32) -> bool {
    !matches!(kind, 2013 | 2021 | 2026 | 2016 | 2022 | 2018 | 2027 | 1004 | 2015 | 2030)
}
