// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/PopupWindow.java
//   Copyright (C) 2007 The Android Open Source Project

//! PopupWindow's original screen/window coordinate conversion and anchor fit.
use super::attributes::MATCH_PARENT;
use crate::{
    native_rect::Rect, native_view::ViewReference, native_view_gravity as gravity,
    native_window_manager_global_registry::WindowManagerGlobal,
    native_window_manager_layout_params::WindowAttributes,
};
use native_handler_runtime::CallbackFailure;
use std::sync::atomic::{AtomicI32, Ordering::Relaxed};

const HORIZONTAL_GRAVITY_MASK: i32 = 7;
const RIGHT: i32 = 5;

#[derive(Clone, Copy)]
pub(super) struct Request {
    pub offset: [i32; 2],
    pub dimensions: [i32; 2],
    pub gravity: i32,
    pub overlap_anchor: bool,
    pub allow_scroll: bool,
}

fn application_root(anchor: &ViewReference) -> Result<ViewReference, CallbackFailure> {
    let token = anchor.view().application_window_token();
    let app = WindowManagerGlobal::get_instance().window_view_for_token(token.as_ref());
    match app {
        Some(app) => Ok(app),
        None => anchor.view().root_view(),
    }
}

pub(super) unsafe fn maximum_height(
    anchor: &ViewReference,
    y_offset: i32,
    ignore_bottom_decorations: bool,
    overlap_anchor: bool,
    background_padding: impl FnOnce() -> Result<Rect, CallbackFailure>,
) -> Result<i32, CallbackFailure> {
    let app = application_root(anchor)?;
    let visible = unsafe { app.view().window_display_frame(true)? };
    let bottom = if ignore_bottom_decorations {
        unsafe { anchor.view().window_display_frame(false)? }.bottom
    } else {
        visible.bottom
    };
    let mut anchor_position = [0, 0];
    unsafe {
        anchor
            .view()
            .location_on_screen(Some(&mut anchor_position))?
    };
    let anchor_y = anchor_position[1];
    let top = anchor_y.wrapping_sub(visible.top).wrapping_add(y_offset);
    let anchor_bottom = if overlap_anchor {
        anchor_y
    } else {
        anchor_y.wrapping_add(anchor.view().height())
    };
    let below = bottom.wrapping_sub(anchor_bottom).wrapping_sub(y_offset);
    let padding = background_padding()?;
    Ok(top
        .max(below)
        .wrapping_sub(padding.top.wrapping_add(padding.bottom)))
}

pub(super) unsafe fn position(
    anchor: &ViewReference,
    request: Request,
    attributes: &WindowAttributes,
    popup_gravity: i32,
    options_after_scroll: impl FnOnce() -> (bool, bool),
) -> Result<bool, CallbackFailure> {
    let view = anchor.view();
    let [mut width, mut height] = request.dimensions;
    let [x_offset, mut y_offset] = request.offset;
    let (anchor_width, anchor_height) = (view.width(), view.height());
    if request.overlap_anchor {
        y_offset = y_offset.wrapping_sub(anchor_height);
    }

    let app = application_root(anchor)?;
    let mut app_location = [0, 0];
    let mut screen_location = [0, 0];
    unsafe {
        app.view().location_on_screen(Some(&mut app_location))?;
        view.location_on_screen(Some(&mut screen_location))?;
    }
    let drawing_location = |screen: [i32; 2]| {
        std::array::from_fn::<_, 2, _>(|axis| screen[axis].wrapping_sub(app_location[axis]))
    };
    let mut drawing = drawing_location(screen_location);
    let initial_y = |drawing_y: i32| drawing_y.wrapping_add(anchor_height).wrapping_add(y_offset);
    attributes
        .x
        .store(drawing[0].wrapping_add(x_offset), Relaxed);
    attributes.y.store(initial_y(drawing[1]), Relaxed);
    let display = unsafe { app.view().window_display_frame(true)? };
    if width == MATCH_PARENT {
        width = display.width();
    }
    if height == MATCH_PARENT {
        height = display.height();
    }
    attributes.gravity.store(popup_gravity, Relaxed);
    attributes.width.store(width, Relaxed);
    attributes.height.store(height, Relaxed);
    let horizontal_gravity = gravity::absolute(request.gravity, view.layout_direction()? == 1);
    let align_right = horizontal_gravity & HORIZONTAL_GRAVITY_MASK == RIGHT;
    let offsets = |drawing: [i32; 2]| {
        let mut left = drawing[0].wrapping_add(x_offset);
        if align_right {
            left = left.wrapping_sub(width.wrapping_sub(anchor_width));
        }
        [left, initial_y(drawing[1])]
    };
    attributes.x.store(offsets(drawing)[0], Relaxed);
    let horizontal = Axis {
        position: &attributes.x,
        length: &attributes.width,
    };
    let vertical = Axis {
        position: &attributes.y,
        length: &attributes.height,
    };
    let fit_vertical = |drawing_y: i32, overlap_anchor: bool, resize: bool| {
        let anchor_top = vertical
            .position
            .load(Relaxed)
            .wrapping_add(app_location[1]);
        if anchor_top >= display.top && height <= display.bottom.wrapping_sub(anchor_top) {
            return true;
        }
        let space_above = anchor_top
            .wrapping_sub(anchor_height)
            .wrapping_sub(display.top);
        if height <= space_above {
            let adjusted_offset = if overlap_anchor {
                y_offset.wrapping_add(anchor_height)
            } else {
                y_offset
            };
            vertical.position.store(
                drawing_y.wrapping_sub(height).wrapping_add(adjusted_offset),
                Relaxed,
            );
            return true;
        }
        // Android restores height on a vertical refit. Horizontal refits only write width when clipping.
        vertical.length.store(height, Relaxed);
        vertical.fit_display(app_location[1], height, display.top, display.bottom, resize)
    };
    let fit_horizontal = |resize: bool| {
        let left = horizontal
            .position
            .load(Relaxed)
            .wrapping_add(app_location[0]);
        if left >= display.left && width <= display.right.wrapping_sub(left) {
            return true;
        }
        horizontal.fit_display(app_location[0], width, display.left, display.right, resize)
    };

    let fits_vertical = fit_vertical(drawing[1], request.overlap_anchor, false);
    let fits_horizontal = fit_horizontal(false);
    if !fits_vertical || !fits_horizontal {
        if request.allow_scroll {
            let [left, top] = view.scroll();
            let region = [
                left,
                top,
                left.wrapping_add(width).wrapping_add(x_offset),
                top.wrapping_add(height)
                    .wrapping_add(anchor_height)
                    .wrapping_add(y_offset),
            ];
            if unsafe { view.request_rectangle_on_screen(region, true)? } {
                unsafe { view.location_on_screen(Some(&mut screen_location))? };
                drawing = drawing_location(screen_location);
                let [x, y] = offsets(drawing);
                horizontal.position.store(x, Relaxed);
                vertical.position.store(y, Relaxed);
            }
        }
        let (overlap_anchor, clip_to_screen) = options_after_scroll();
        fit_vertical(drawing[1], overlap_anchor, clip_to_screen);
        fit_horizontal(clip_to_screen);
    }

    Ok(vertical.position.load(Relaxed) < drawing[1])
}

struct Axis<'a> {
    position: &'a AtomicI32,
    length: &'a AtomicI32,
}

impl Axis<'_> {
    fn fit_display(
        &self,
        window_origin: i32,
        length: i32,
        start: i32,
        end: i32,
        resize: bool,
    ) -> bool {
        let mut first = self.position.load(Relaxed).wrapping_add(window_origin);
        let last = first.wrapping_add(length);
        if last > end {
            first = first.wrapping_sub(last.wrapping_sub(end));
        }
        let mut fits = true;
        if first < start {
            first = start;
            let available = end.wrapping_sub(start);
            if resize && length > available {
                self.length.store(available, Relaxed);
            } else {
                fits = false;
            }
        }
        self.position
            .store(first.wrapping_sub(window_origin), Relaxed);
        fits
    }
}
