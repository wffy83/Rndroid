// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original android.view.WindowLayout; Root and server layout use this same class.
//! InsetsState must contain the actual producer's state: this class never creates an
//! inset source or substitutes NO_CUTOUT for an unavailable cutout parser/transport.
#![deny(missing_docs)]
use crate::native_client_window_frames::ClientWindowFrames;
use crate::native_insets_state::InsetsState;
use crate::native_rect::Rect;
use crate::native_window_manager_layout_params::WindowAttributes;
use native_handler_runtime::CallbackFailure;
use std::sync::atomic::Ordering::Relaxed;

const MIN_COORDINATE: i32 = -100_000;
const MAX_COORDINATE: i32 = 100_000;
const FLAG_LAYOUT_IN_SCREEN: i32 = 0x100;
const FLAG_LAYOUT_NO_LIMITS: i32 = 0x200;
const FLAG_SCALED: i32 = 0x4000;
const FLAG_LAYOUT_INSET_DECOR: i32 = 0x10000;
const PRIVATE_INSET_PARENT_FRAME_BY_IME: i32 = 1 << 30;
const PRIVATE_LAYOUT_CHILD_WINDOW_IN_PARENT_FRAME: i32 = 1 << 14;
const PRIVATE_LAYOUT_SIZE_EXTENDED_BY_CUTOUT: i32 = 1 << 12;
// InsetsSource.createId(null, 0, Type.ime()) uses the original type index, not type bit.
const ID_IME: i32 = 3;

/// The original two scratch Rect fields. Calls retain the original Root/main-thread
/// or WMS/global-monitor contract rather than adding a shared layout singleton.
#[derive(Default)]
pub struct WindowLayout {
    temp_display_cutout_safe: Rect,
    temp_rect: Rect,
    windowless: bool,
}
impl WindowLayout {
    /// The original WindowlessWindowLayout subclass selected only after WMG
    /// found its actual parent Root and non-null windowless Session.
    pub fn windowless() -> Self {
        Self { windowless: true, ..Self::default() }
    }
    /// Original computeFrames, including inset fitting, cutout clipping, raw gravity,
    /// display fitting and compatibility rounding. Output mutations occur in Java order.
    #[allow(clippy::too_many_arguments)] // Original ten independent layout inputs.
    pub fn compute_frames(&mut self, attrs: &WindowAttributes, state: &InsetsState,
        display_cutout_safe: Rect, window_bounds: Rect, windowing_mode: i32,
        requested_width: i32, requested_height: i32, requested_visible_types: i32,
        compat_scale: f32, frames: &mut ClientWindowFrames) -> Result<(), CallbackFailure> {
        if self.windowless {
            self.compute_windowless_frames(attrs, requested_width, requested_height, frames);
            return Ok(());
        }
        let window_type = attrs.window_type.load(Relaxed);
        let flags = attrs.flags.load(Relaxed);
        let private_flags = attrs.private_flags.load(Relaxed);
        let layout_in_screen = flags & FLAG_LAYOUT_IN_SCREEN == FLAG_LAYOUT_IN_SCREEN;
        let attached_window_frame = frames.attached_frame;

        let insets = state.calculate_insets(window_bounds, attrs.fit_insets_types.load(Relaxed),
            attrs.fit_insets_ignoring_visibility.load(Relaxed));
        let sides = attrs.fit_insets_sides.load(Relaxed);
        let left = if sides & 1 != 0 { insets[0] } else { 0 };
        let top = if sides & 2 != 0 { insets[1] } else { 0 };
        let right = if sides & 4 != 0 { insets[2] } else { 0 };
        let bottom = if sides & 8 != 0 { insets[3] } else { 0 };
        frames.display_frame = Rect {
            left: window_bounds.left.wrapping_add(left),
            top: window_bounds.top.wrapping_add(top),
            right: window_bounds.right.wrapping_sub(right),
            bottom: window_bounds.bottom.wrapping_sub(bottom),
        };
        match attached_window_frame {
            None => {
                frames.parent_frame = frames.display_frame;
                if private_flags & PRIVATE_INSET_PARENT_FRAME_BY_IME != 0 {
                    if let Some(source) = state.peek_source(ID_IME) {
                        frames.parent_frame.inset(source.calculate_insets(
                            rect_array(frames.parent_frame), false));
                    }
                }
            }
            Some(attached) => {
                frames.parent_frame = if !layout_in_screen { attached } else { frames.display_frame };
            }
        }

        let cutout_mode = attrs.layout_in_display_cutout_mode.load(Relaxed);
        let cutout = state.display_cutout();
        self.temp_display_cutout_safe = display_cutout_safe;
        frames.is_parent_frame_clipped_by_display_cutout = false;
        if cutout_mode != 3 && !cutout.ok_or_else(native_throwable_sdk::null_pointer_failure)?.is_empty() {
            let display_frame = state.display_frame();
            if cutout_mode == 1 {
                if display_frame.width() < display_frame.height() {
                    self.temp_display_cutout_safe.top = MIN_COORDINATE;
                    self.temp_display_cutout_safe.bottom = MAX_COORDINATE;
                } else {
                    self.temp_display_cutout_safe.left = MIN_COORDINATE;
                    self.temp_display_cutout_safe.right = MAX_COORDINATE;
                }
            }
            let layout_inset_decor = attrs.flags.load(Relaxed) & FLAG_LAYOUT_INSET_DECOR != 0;
            if layout_in_screen && layout_inset_decor && (cutout_mode == 0 || cutout_mode == 1) {
                let bars = state.calculate_requested_visible_insets(
                    display_frame, 519, requested_visible_types);
                if bars[0] > 0 { self.temp_display_cutout_safe.left = MIN_COORDINATE; }
                if bars[1] > 0 { self.temp_display_cutout_safe.top = MIN_COORDINATE; }
                if bars[2] > 0 { self.temp_display_cutout_safe.right = MAX_COORDINATE; }
                if bars[3] > 0 { self.temp_display_cutout_safe.bottom = MAX_COORDINATE; }
            }
            if window_type == 2011 && self.temp_display_cutout_safe.bottom != MAX_COORDINATE
                && state.calculate_insets(display_frame, 2, true)[3] > 0 {
                self.temp_display_cutout_safe.bottom = MAX_COORDINATE;
            }
            let attached_in_parent = attached_window_frame.is_some() && !layout_in_screen;
            let floating_in_screen_window = !attrs.is_fullscreen()
                && layout_in_screen && window_type != 1;
            if !attached_in_parent && !floating_in_screen_window {
                self.temp_rect = frames.parent_frame;
                frames.parent_frame.intersect_unchecked(self.temp_display_cutout_safe);
                frames.is_parent_frame_clipped_by_display_cutout =
                    self.temp_rect != frames.parent_frame;
            }
            frames.display_frame.intersect_unchecked(self.temp_display_cutout_safe);
        }

        let no_limits = attrs.flags.load(Relaxed) & FLAG_LAYOUT_NO_LIMITS != 0;
        let in_multi_window_mode = crate::native_window_configuration::WindowConfiguration
            ::in_multi_window_mode(windowing_mode);
        if no_limits && window_type != 2010 && !in_multi_window_mode {
            frames.display_frame = Rect { left: MIN_COORDINATE, top: MIN_COORDINATE,
                right: MAX_COORDINATE, bottom: MAX_COORDINATE };
        }
        let has_compat_scale = compat_scale != 1.0;
        let parent_width = frames.parent_frame.width();
        let parent_height = frames.parent_frame.height();
        let extended_by_cutout =
            attrs.private_flags.load(Relaxed) & PRIVATE_LAYOUT_SIZE_EXTENDED_BY_CUTOUT != 0;
        let mut requested_width = requested_width;
        let mut requested_height = requested_height;
        if requested_width == -1 || extended_by_cutout {
            requested_width = if attrs.width.load(Relaxed) >= 0 {
                attrs.width.load(Relaxed)
            } else { parent_width };
        }
        if requested_height == -1 || extended_by_cutout {
            requested_height = if attrs.height.load(Relaxed) >= 0 {
                attrs.height.load(Relaxed)
            } else { parent_height };
        }
        let (mut width, mut height);
        if attrs.flags.load(Relaxed) & FLAG_SCALED != 0 {
            width = if attrs.width.load(Relaxed) < 0 { parent_width }
                else if has_compat_scale { (attrs.width.load(Relaxed) as f32 * compat_scale + 0.5) as i32 }
                else { attrs.width.load(Relaxed) };
            height = if attrs.height.load(Relaxed) < 0 { parent_height }
                else if has_compat_scale { (attrs.height.load(Relaxed) as f32 * compat_scale + 0.5) as i32 }
                else { attrs.height.load(Relaxed) };
        } else {
            width = if attrs.width.load(Relaxed) == -1 { parent_width }
                else if has_compat_scale { (requested_width as f32 * compat_scale + 0.5) as i32 }
                else { requested_width };
            height = if attrs.height.load(Relaxed) == -1 { parent_height }
                else if has_compat_scale { (requested_height as f32 * compat_scale + 0.5) as i32 }
                else { requested_height };
        }
        let (x, y) = if has_compat_scale {
            (attrs.x.load(Relaxed) as f32 * compat_scale, attrs.y.load(Relaxed) as f32 * compat_scale)
        } else { (attrs.x.load(Relaxed) as f32, attrs.y.load(Relaxed) as f32) };
        if in_multi_window_mode
            && attrs.private_flags.load(Relaxed) & PRIVATE_LAYOUT_CHILD_WINDOW_IN_PARENT_FRAME == 0 {
            width = width.min(parent_width);
            height = height.min(parent_height);
        }
        let fit_to_display = !in_multi_window_mode
            || (attrs.window_type.load(Relaxed) != 1 && !no_limits);
        let gravity = attrs.gravity.load(Relaxed);
        let x_adjustment = (x + *attrs.horizontal_margin.lock().unwrap() * parent_width as f32) as i32;
        let y_adjustment = (y + *attrs.vertical_margin.lock().unwrap() * parent_height as f32) as i32;
        frames.frame = array_rect(crate::native_view_gravity::apply_with_adjustments(gravity,
            width, height, rect_array(frames.parent_frame), x_adjustment, y_adjustment));
        if fit_to_display {
            let mut frame = rect_array(frames.frame);
            crate::native_view_gravity::apply_display(attrs.gravity.load(Relaxed),
                rect_array(frames.display_frame), &mut frame);
            frames.frame = array_rect(frame);
        }
        if extended_by_cutout {
            Self::extend_frame_by_cutout(display_cutout_safe, frames.display_frame,
                &mut frames.frame, &mut self.temp_rect);
        }
        Ok(())
    }

    fn compute_windowless_frames(&self, attrs: &WindowAttributes,
        requested_width: i32, requested_height: i32, frames: &mut ClientWindowFrames) {
        let Some(parent) = frames.attached_frame else {
            frames.frame = Rect { left: 0, top: 0,
                right: attrs.width.load(Relaxed), bottom: attrs.height.load(Relaxed) };
            frames.parent_frame = frames.frame;
            frames.display_frame = frames.frame;
            return;
        };
        fn length(attribute: i32, requested: i32, parent: i32) -> i32 {
            match attribute { -1 => parent, -2 => requested, value => value }
        }
        // WindowlessWindowLayout reads height before width and uses the raw
        // five-argument Gravity overload, with Java float-to-int narrowing.
        let height = length(attrs.height.load(Relaxed), requested_height, parent.height());
        let width = length(attrs.width.load(Relaxed), requested_width, parent.width());
        let x = (attrs.x.load(Relaxed) as f32 + *attrs.horizontal_margin.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)) as i32;
        let y = (attrs.y.load(Relaxed) as f32 + *attrs.vertical_margin.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)) as i32;
        frames.frame = array_rect(crate::native_view_gravity::apply_with_adjustments(
            attrs.gravity.load(Relaxed), width, height, rect_array(parent), x, y));
        frames.display_frame = frames.frame;
        frames.parent_frame = parent;
    }

    /// Original cutout extension first shifts a temporary copy, then intersects it with
    /// the display; no intersection leaves the actual output frame unchanged.
    pub fn extend_frame_by_cutout(display_cutout_safe: Rect, display_frame: Rect,
        frame: &mut Rect, temporary: &mut Rect) {
        if display_cutout_safe.contains(*frame) { return; }
        *temporary = *frame;
        let mut shifted = rect_array(*temporary);
        crate::native_view_gravity::apply_display(0, rect_array(display_cutout_safe), &mut shifted);
        *temporary = array_rect(shifted);
        if temporary.intersect(display_frame) { frame.union(*temporary); }
    }

    /// Original surface size clamps the selected lengths to one before adding signed
    /// surface insets. These final additions are not clamped or overflow-checked.
    pub fn compute_surface_size(attrs: &WindowAttributes, max_bounds: Rect,
        requested_width: i32, requested_height: i32, window_frame: Rect,
        drag_resizing: bool) -> [i32; 2] {
        let [width, height] = if attrs.flags.load(Relaxed) & FLAG_SCALED != 0 {
            [requested_width, requested_height]
        } else if drag_resizing { [max_bounds.width(), max_bounds.height()] }
        else { [window_frame.width(), window_frame.height()] };
        let insets = *attrs.surface_insets.lock().unwrap();
        [width.max(1).wrapping_add(insets.left.wrapping_add(insets.right)),
            height.max(1).wrapping_add(insets.top.wrapping_add(insets.bottom))]
    }
}
fn rect_array(rect: Rect) -> [i32; 4] { [rect.left, rect.top, rect.right, rect.bottom] }
fn array_rect(rect: [i32; 4]) -> Rect {
    Rect { left: rect[0], top: rect[1], right: rect[2], bottom: rect[3] }
}
