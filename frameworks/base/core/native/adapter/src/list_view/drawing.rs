// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/ListView.java
//   Copyright (C) 2006 The Android Open Source Project

use super::{ListView, Result, ViewReadLoan};
use crate::{
    native_adapter::ListAdapter,
    native_rect::Rect,
    native_render_node::canvas::DrawingCanvas,
    native_view::{with_drawable, DrawableReference},
};

struct DividerRows {
    header_count: i32,
    footer_limit: i32,
    headers_enabled: bool,
    footers_enabled: bool,
}

impl DividerRows {
    fn includes(&self, position: i32) -> bool {
        (self.headers_enabled || position >= self.header_count)
            && (self.footers_enabled || position < self.footer_limit)
    }

    fn draw_between(
        &self,
        adapter: &dyn ListAdapter,
        position: i32,
        neighbor: i32,
        at_edge: bool,
    ) -> Result<bool> {
        Ok(adapter.is_enabled(position)?
            && (self.headers_enabled || neighbor >= self.header_count)
            && (at_edge
                || (adapter.is_enabled(neighbor)?
                    && (self.footers_enabled || neighbor < self.footer_limit))))
    }
}

impl ListView {
    pub(super) fn set_edge_color(&self, top: bool, color: u32) -> Result<()> {
        let edge = if top { &self.top } else { &self.bottom };
        edge.set_color(color);
        if self.displays_edges() {
            self.base.view().invalidate()?;
        }
        Ok(())
    }

    pub(super) fn edge_color(&self, top: bool) -> u32 {
        let edge = if top { &self.top } else { &self.bottom };
        edge.color()
    }

    pub(super) unsafe fn draw_edge_effects(&self, canvas: &DrawingCanvas<'_>) -> Result<()> {
        if !self.displays_edges() || (self.top.is_finished() && self.bottom.is_finished()) {
            return Ok(());
        }
        let view = self.base.view();
        let padding = if self.base.group().clip_to_padding() {
            view.padding()
        } else {
            [0; 4]
        };
        let [left, top, right, bottom] = padding;
        let width = view.width().wrapping_sub(left).wrapping_sub(right);
        let height = view.height().wrapping_sub(top).wrapping_sub(bottom);
        let scroll = view.scroll()[1];
        let (first, last) = {
            let state = self.state();
            (
                state.first_position_distance_guess,
                state.last_position_distance_guess,
            )
        };
        self.top.set_size(width, height);
        self.bottom.set_size(width, height);
        for (edge, is_top) in [(&self.top, true), (&self.bottom, false)] {
            if edge.is_finished() {
                continue;
            }
            let saved = unsafe { canvas.save() };
            if is_top {
                let edge_y = scroll.wrapping_add(first).min(0).wrapping_add(top);
                unsafe {
                    canvas.clip_rect(
                        left as f32,
                        top as f32,
                        left.wrapping_add(width) as f32,
                        top.wrapping_add(edge.max_height()) as f32,
                    );
                    canvas.translate(left as f32, edge_y as f32);
                }
            } else {
                let end = top.wrapping_add(height);
                let edge_y = view
                    .height()
                    .max(scroll.wrapping_add(last))
                    .wrapping_sub(bottom);
                unsafe {
                    canvas.clip_rect(
                        left as f32,
                        end.wrapping_sub(edge.max_height()) as f32,
                        left.wrapping_add(width) as f32,
                        end as f32,
                    );
                    canvas.translate(left.wrapping_sub(width) as f32, edge_y as f32);
                    canvas.rotate_pivot(180.0, width as f32, 0.0);
                }
            }
            let draw = unsafe { edge.draw(Some(canvas)) };
            let restore = unsafe { canvas.restore_to_count(saved) };
            let more = draw?;
            restore?;
            if more {
                view.post_invalidate_on_animation()?;
            }
        }
        Ok(())
    }

    pub(super) unsafe fn dispatch_list_draw(
        &self,
        canvas: &DrawingCanvas<'_>,
        read: &ViewReadLoan<'_>,
    ) -> Result<()> {
        {
            let mut state = self.state();
            if state.caching_started { state.caching_active = true; }
        }
        let group = self.base.group();
        let clip = group.clips_children_to_padding();
        unsafe { self.draw_dividers(canvas, clip)? };

        let view = self.base.view();
        let clip_save = if clip {
            let [x, y] = view.scroll();
            let [left, top, right, bottom] = view.padding();
            let save = unsafe { canvas.save_clip() };
            unsafe {
                canvas.clip_rect(
                    x.wrapping_add(left) as f32,
                    y.wrapping_add(top) as f32,
                    x.wrapping_add(view.width()).wrapping_sub(right) as f32,
                    y.wrapping_add(view.height()).wrapping_sub(bottom) as f32,
                );
            }
            Some(save)
        } else {
            None
        };

        let selector_on_top = self.state().draw_selector_on_top;
        let result = (|| {
            if !selector_on_top {
                unsafe { self.draw_selector(canvas)? };
            }
            unsafe { group.dispatch_draw_children(canvas, read, false, Some(self))? };
            if selector_on_top {
                unsafe { self.draw_selector(canvas)? };
            }
            Ok(())
        })();
        let restore = clip_save.map_or(Ok(()), |save| unsafe { canvas.restore_to_count(save) });
        result.and(restore)
    }

    unsafe fn draw_selector(&self, canvas: &DrawingCanvas<'_>) -> Result<()> {
        let (selector, [left, top, right, bottom]) = {
            let state = self.state();
            (state.selector.clone(), state.selector_bounds)
        };
        if left < right && top < bottom {
            let selector = selector.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            unsafe {
                draw_drawable(
                    canvas,
                    &selector,
                    Rect {
                        left,
                        top,
                        right,
                        bottom,
                    },
                )?
            };
        }
        Ok(())
    }

    pub(super) fn should_adjust_height_for_divider(&self, position: i32) -> Result<bool> {
        let (header, footer) = {
            let state = self.state();
            if state.divider.is_none() || state.divider_height <= 0 {
                return Ok(false);
            }
            (
                state.overscroll_header.is_some(),
                state.overscroll_footer.is_some(),
            )
        };
        let fill_missing = self.is_list_opaque()? && !self.base.view().is_opaque_base();
        let item_count = self.base.count();
        let (headers_enabled, footers_enabled, stack) = {
            let state = self.state();
            (state.header_dividers, state.footer_dividers, state.stack_from_bottom)
        };
        let rows = self.divider_rows(item_count, headers_enabled, footers_enabled);
        if !rows.includes(position) {
            return Ok(false);
        }
        let last_item = position == item_count.wrapping_sub(1);
        let overscroll_replaces_divider = if stack {
            position == i32::from(header)
        } else {
            footer && last_item
        };
        if overscroll_replaces_divider {
            return Ok(false);
        }
        let adapter = self.binding.required_adapter()?;
        let neighbor = position.wrapping_add(if stack { -1 } else { 1 });
        Ok(rows.draw_between(adapter.as_ref(), position, neighbor, !stack && last_item)? || fill_missing)
    }

    fn divider_rows(&self, item_count: i32, headers_enabled: bool, footers_enabled: bool) -> DividerRows {
        DividerRows {
            header_count: self.binding.header_views_count(),
            footer_limit: item_count.wrapping_sub(self.binding.footer_views_count()),
            headers_enabled,
            footers_enabled,
        }
    }

    unsafe fn draw_divider(&self, canvas: &DrawingCanvas<'_>, bounds: Rect) -> Result<()> {
        let divider = self.state().divider.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { draw_drawable(canvas, &divider, bounds) }
    }

    unsafe fn draw_dividers(&self, canvas: &DrawingCanvas<'_>, clip: bool) -> Result<()> {
        let (draw_dividers, header, footer, height) = {
            let state = self.state();
            (
                state.divider.is_some() && state.divider_height > 0,
                state.overscroll_header.clone(),
                state.overscroll_footer.clone(),
                state.divider_height,
            )
        };
        if !draw_dividers && header.is_none() && footer.is_none() {
            return Ok(());
        }

        let view = self.base.view();
        let [left, _, right, _] = view.padding();
        let mut bounds = Rect {
            left,
            right: view.width().wrapping_sub(right),
            ..Rect::default()
        };
        let count = self.base.group().child_count() as i32;
        let first = self.base.first_visible_position();
        let item_count = self.base.count();
        let (headers_enabled, footers_enabled) = {
            let state = self.state();
            (state.header_dividers, state.footer_dividers)
        };
        let rows = self.divider_rows(item_count, headers_enabled, footers_enabled);
        let adapter = self.binding.adapter();
        let fill_missing = self.is_list_opaque()? && !view.is_opaque_base();
        let (paint, stack, padding) = {
            let mut state = self.state();
            if fill_missing && state.divider_paint.is_none() && state.cache_color_opaque {
                let mut paint = crate::native_graphics_paint::Paint::new(1)?;
                paint.set_color(state.cache_color_hint as u32);
                state.divider_paint = Some(paint);
            }
            let paint = if fill_missing { state.divider_paint.clone() } else { None };
            (paint, state.stack_from_bottom, state.list_padding)
        };
        let scroll = view.scroll()[1];
        let [padding_top, padding_bottom] = if clip {
            [padding[1], padding[3]]
        } else {
            [0, 0]
        };
        let list_bottom = view
            .height()
            .wrapping_sub(padding_bottom)
            .wrapping_add(scroll);

        if stack {
            if let Some(header) = header.as_ref().filter(|_| count > 0) {
                bounds.top = scroll;
                bounds.bottom = self.child_bounds(0)?[1];
                unsafe { draw_overscroll(canvas, header, bounds, true)? };
            }
        } else if count > 0 && scroll < 0 {
            bounds.bottom = 0;
            if let Some(header) = header.as_ref() {
                bounds.top = scroll;
                unsafe { draw_overscroll(canvas, header, bounds, true)? };
            } else if draw_dividers {
                bounds.top = height.wrapping_neg();
                unsafe { self.draw_divider(canvas, bounds)? };
            }
        }

        let start = i32::from(stack && header.is_some());
        let mut last_bottom = 0;
        for index in start..count {
            let position = first.wrapping_add(index);
            if !rows.includes(position) {
                continue;
            }
            let [_, top, _, bottom] = self.child_bounds(index)?;
            last_bottom = bottom;
            if !draw_dividers {
                continue;
            }
            let last = index == count - 1;
            if if stack {
                top <= padding_top
            } else {
                bottom >= list_bottom || (last && footer.is_some())
            } {
                continue;
            }
            let adapter = adapter
                .as_ref()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let neighbor = position.wrapping_add(if stack { -1 } else { 1 });
            let at_edge = if stack { index == start } else { last };
            let draw = rows.draw_between(adapter.as_ref(), position, neighbor, at_edge)?;
            if stack {
                bounds.top = top.wrapping_sub(height);
                bounds.bottom = top;
            } else {
                bounds.top = bottom;
                bounds.bottom = bottom.wrapping_add(height);
            }
            if draw {
                unsafe { self.draw_divider(canvas, bounds)? };
            } else if fill_missing {
                let paint = paint.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                unsafe { canvas.draw_rect_with_owner_paint(bounds.left as f32, bounds.top as f32,
                    bounds.right as f32, bounds.bottom as f32, paint.as_borrowed_native_handle())?; }
            }
        }

        if stack {
            if count > 0 && scroll > 0 {
                if let Some(footer) = footer.as_ref() {
                    bounds.top = view.bounds()[3];
                    bounds.bottom = bounds.top.wrapping_add(scroll);
                    unsafe { draw_overscroll(canvas, footer, bounds, false)? };
                } else if draw_dividers {
                    bounds.top = list_bottom;
                    bounds.bottom = list_bottom.wrapping_add(height);
                    unsafe { self.draw_divider(canvas, bounds)? };
                }
            }
        } else if let Some(footer) = footer.as_ref() {
            let footer_bottom = view.bounds()[3].wrapping_add(scroll);
            if first.wrapping_add(count) == item_count && footer_bottom > last_bottom {
                bounds.top = last_bottom;
                bounds.bottom = footer_bottom;
                unsafe { draw_overscroll(canvas, footer, bounds, false)? };
            }
        }
        Ok(())
    }
}

unsafe fn draw_drawable(
    canvas: &DrawingCanvas<'_>,
    drawable: &DrawableReference,
    bounds: Rect,
) -> Result<()> {
    unsafe {
        with_drawable(drawable, |drawable| {
            drawable.set_bounds(bounds)?;
            drawable.draw(canvas)
        })
    }
}

unsafe fn draw_overscroll(
    canvas: &DrawingCanvas<'_>,
    drawable: &DrawableReference,
    mut bounds: Rect,
    header: bool,
) -> Result<()> {
    unsafe {
        with_drawable(drawable, |drawable| {
            let height = drawable.minimum_height()?;
            let save = canvas.save_clip();
            canvas.clip_rect(
                bounds.left as f32,
                bounds.top as f32,
                bounds.right as f32,
                bounds.bottom as f32,
            );
            if bounds.bottom.wrapping_sub(bounds.top) < height {
                if header {
                    bounds.top = bounds.bottom.wrapping_sub(height);
                } else {
                    bounds.bottom = bounds.top.wrapping_add(height);
                }
            }
            let draw = drawable
                .set_bounds(bounds)
                .and_then(|()| drawable.draw(canvas));
            draw.and(canvas.restore_to_count(save))
        })
    }
}
