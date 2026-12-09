// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/TextView.java
// Copyright (C) 2006 The Android Open Source Project

//! TextView rendering over its main and hint layouts and their original paint.
use super::{TextView, measurement::Boring};
use crate::native_graphics_path::Path;
use native_handler_runtime::CallbackFailure;
use crate::native_text_layout::{HighlightPaint, HighlightPaints, HighlightPaths, Highlights, Layout, LayoutRead};
use crate::native_view::{DrawableReference, DrawingCanvas, ViewReadLoan};
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub(super) struct TextHighlights {
    paths: Vec<Arc<Mutex<Path>>>,
    paints: Vec<HighlightPaint>,
}

impl HighlightPaths for TextHighlights {
    fn size(&self) -> Result<i32, CallbackFailure> { Ok(self.paths.len() as i32) }

    fn get(&self, index: i32) -> Result<Option<Arc<Mutex<Path>>>, CallbackFailure> {
        self.paths.get(index as usize).cloned().map(Some)
            .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)
    }
}

impl HighlightPaints for TextHighlights {
    fn size(&self) -> Result<i32, CallbackFailure> { Ok(self.paints.len() as i32) }

    fn get(&self, index: i32) -> Result<Option<HighlightPaint>, CallbackFailure> {
        self.paints.get(index as usize).cloned().map(Some)
            .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)
    }
}

impl TextView {
    pub(super) fn transformed_cursor_offset(&self, offset: i32) -> Result<i32, CallbackFailure> {
        let transformed = self.read_fields(|fields| {
            if fields.transformation.is_some() { fields.transformed.clone() } else { None }
        });
        if let Some(text) = transformed {
            let text = text.rooted();
            if let Some(mapping) = text.text().offset_mapping() {
                return mapping.original_to_transformed(offset, crate::native_text_method_offset::MAP_STRATEGY_CURSOR);
            }
        }
        Ok(offset)
    }

    pub(super) unsafe fn read_focused_rect(&self, read: &crate::native_view::ViewReadLoan<'_>)
        -> Result<[i32; 4], CallbackFailure> {
        let Some(layout) = self.read_fields(|fields| fields.layout.clone()) else {
            return Ok(self.view.drawing_rect());
        };
        let text = self.text()?;
        let end = self.transformed_cursor_offset(
            crate::native_spannable::selection::get_selection_end(Some(text.text()))?,
        )?;
        if end < 0 { return Ok(self.view.drawing_rect()); }
        let start = self.transformed_cursor_offset(
            crate::native_spannable::selection::get_selection_start(Some(text.text()))?,
        )?;
        let [left, top, right, bottom] = LayoutRead::new(&layout).with(|layout| {
            let end_line = layout.line_for_offset(end)?;
            let bottom = layout.line_bottom(end_line, true)?;
            if start < 0 || start >= end {
                let left = (layout.primary_horizontal(end, false)? as i32).wrapping_sub(2);
                return Ok([left, layout.line_top(end_line)?, left.wrapping_add(4), bottom]);
            }
            let start_line = layout.line_for_offset(start)?;
            let top = layout.line_top(start_line)?;
            if start_line == end_line {
                return Ok([layout.primary_horizontal(start, false)? as i32, top,
                    layout.primary_horizontal(end, false)? as i32, bottom]);
            }
            let (cached, dirty) = self.read_fields(|fields|
                (fields.highlight_path.clone(), fields.highlight_path_bogus));
            let path = if dirty {
                let mut path = Path::new().map_err(|error| CallbackFailure::new(std::io::Error::other(error)))?;
                layout.selection_path(crate::native_spannable::TextRange { start, end }, Some(&mut path))?;
                let path = Arc::new(Mutex::new(path));
                let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                fields.highlight_path = Some(path.clone());
                fields.highlight_path_bogus = false;
                path
            } else {
                cached.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            };
            let [left, _, right, _] = path.lock().unwrap_or_else(std::sync::PoisonError::into_inner).bounds();
            Ok([(left as i32).wrapping_sub(1), top, (right as i32).wrapping_add(1), bottom])
        })?;
        let x = self.compound_padding()?[0];
        let mut y = unsafe { self.extended_padding(false, read)? };
        if self.read_fields(|fields| fields.gravity) & 0x70 != 0x30 {
            y = y.wrapping_add(unsafe { self.vertical_offset(false, read)? });
        }
        let bottom_padding = unsafe { self.extended_padding(true, read)? };
        Ok([left.wrapping_add(x), top.wrapping_add(y), right.wrapping_add(x),
            bottom.wrapping_add(y).wrapping_add(bottom_padding)])
    }

    unsafe fn cursor_drawable(&self) -> Result<Option<DrawableReference>, CallbackFailure> {
        let (drawable, id) = self.read_fields(|fields| (fields.loaded_cursor_drawable.clone(), fields.cursor_drawable));
        if drawable.is_some() || id == 0 { return Ok(drawable); }
        let drawable = self.view.context_resource_drawable(id as u32)?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .loaded_cursor_drawable = drawable.clone();
        Ok(drawable)
    }

    unsafe fn position_cursor_drawable(&self, drawable: &DrawableReference, layout: &Arc<dyn Layout>,
        offset: i32, text_empty: bool) -> Result<(), CallbackFailure> {
        let (top, bottom, horizontal) = LayoutRead::new(layout).with(|layout| {
            let line = layout.line_for_offset(offset)?;
            Ok((layout.line_top(line)?, layout.line_bottom(line, false)?,
                layout.primary_horizontal(offset, layout.should_clamp_cursor(line)?)?))
        })?;
        let handle = drawable.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_native_handle();
        let drawable = crate::native_graphics_drawable::borrow_instance(handle);
        let mut padding = crate::native_graphics_drawable::Insets::default();
        drawable.get_padding(&mut padding)?;
        let width = drawable.intrinsic_width()?;
        let scroll_x = self.view.scroll()[0];
        let [padding_left, _, padding_right, _] = self.compound_padding()?;
        let clipped_width = self.view.width().wrapping_sub(padding_left).wrapping_sub(padding_right);
        let horizontal = (horizontal - 0.5).max(0.5);
        let relative = horizontal - scroll_x as f32;
        let left = if relative >= clipped_width as f32 - 1.0 {
            clipped_width.wrapping_add(scroll_x).wrapping_sub(width.wrapping_sub(padding.right))
        } else if relative.abs() <= 1.0
            || (text_empty && (1_048_576_i32.wrapping_sub(scroll_x)) as f32 <= clipped_width as f32 + 1.0
                && horizontal <= 1.0) {
            scroll_x.wrapping_sub(padding.left)
        } else {
            (horizontal as i32).wrapping_sub(padding.left)
        };
        drawable.set_bounds(crate::native_graphics_drawable::Rect {
            left, top: top.wrapping_sub(padding.top),
            right: left.wrapping_add(width), bottom: bottom.wrapping_add(padding.bottom),
        })
    }

    unsafe fn update_selection_highlight(&self, layout: &Arc<dyn Layout>, highlights: &mut Highlights<'_>)
        -> Result<Option<DrawableReference>, CallbackFailure> {
        let text = self.text()?;
        let start = self.transformed_cursor_offset(
            crate::native_spannable::selection::get_selection_start(Some(text.text()))?)?;
        let end = self.transformed_cursor_offset(
            crate::native_spannable::selection::get_selection_end(Some(text.text()))?)?;
        if start < 0 || !(self.view.is_focused() || self.view.is_pressed())
            || !self.read_fields(|fields| fields.movement.is_some()) {
            return Ok(None);
        }
        let cursor = start == end;
        let drawable = if cursor {
            let editor = self.read_fields(|fields| fields.editor.clone());
            let Some(editor) = editor else { return Ok(None); };
            if !editor.should_render_cursor()? { return Ok(None); }
            self.cursor_drawable()?
        } else { None };
        let (cached_path, dirty, paint, color) = self.read_fields(|fields| (
            fields.highlight_path.clone(), fields.highlight_path_bogus, fields.highlight_paint.clone(),
            if cursor { fields.current_text_color } else { fields.highlight_color },
        ));
        let path = if let Some(path) = cached_path.filter(|_| !dirty) {
            path
        } else {
            let mut geometry = Path::new()
                .map_err(|error| CallbackFailure::new(std::io::Error::other(error)))?;
            LayoutRead::new(layout).with(|layout| {
                if cursor {
                    layout.cursor_path(start, Some(&mut geometry), Some(text.text()))
                } else {
                    layout.selection_path(crate::native_spannable::TextRange { start, end }, Some(&mut geometry))
                }
            })?;
            if let Some(drawable) = &drawable {
                self.position_cursor_drawable(drawable, layout, start, text.text().is_empty()?)?;
            }
            let path = Arc::new(Mutex::new(geometry));
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.highlight_path = Some(path.clone());
            fields.highlight_path_bogus = false;
            path
        };
        if drawable.is_some() {
            return Ok(drawable);
        }
        let paint = paint.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        {
            let mut value = paint.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            value.set_color(color);
            value.set_style(if cursor { 1 } else { 0 });
        }
        highlights.selection = Some(path);
        highlights.selection_paint = Some(HighlightPaint::Paint(paint));
        Ok(None)
    }

    pub(super) unsafe fn invalidate_text_cursor_lines(&self, start: i32, end: i32, read: &ViewReadLoan<'_>)
        -> Result<(), CallbackFailure> {
        let (layout, cursor) = self.read_fields(|fields| (fields.layout.clone(), fields.loaded_cursor_drawable.clone()));
        let Some(layout) = layout else { return self.view.invalidate(); };
        let start = self.transformed_cursor_offset(start)?;
        let end = self.transformed_cursor_offset(end)?;
        let (mut top, mut bottom) = LayoutRead::new(&layout).with(|layout| {
            let first = layout.line_for_offset(start)?;
            let last = if end == start { first } else { layout.line_for_offset(end)? };
            let mut top = layout.line_top(first)?;
            if first > 0 { top = top.wrapping_sub(layout.line_descent(first - 1)?); }
            Ok((top, layout.line_bottom(last, true)?))
        })?;
        if let Some(cursor) = cursor {
            let handle = cursor.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_native_handle();
            let bounds = crate::native_graphics_drawable::borrow_instance(handle).bounds()?;
            top = top.min(bounds.top);
            bottom = bottom.max(bounds.bottom);
        }
        let [left, _, right, _] = self.compound_padding()?;
        let vertical_offset = self.extended_padding(false, read)?.wrapping_add(self.vertical_offset(true, read)?);
        let scroll_x = self.view.scroll()[0];
        self.view.invalidate_rect([scroll_x.wrapping_add(left), vertical_offset.wrapping_add(top),
            scroll_x.wrapping_add(self.view.width()).wrapping_sub(right), vertical_offset.wrapping_add(bottom)])
    }

    pub(super) unsafe fn marquee_fade_bounds(&self, read: &crate::native_view::ViewReadLoan<'_>)
        -> Result<[i32; 4], CallbackFailure> {
        let scroll = self.view.scroll();
        let (layout, gravity, compound, radius, dx, dy) = self.read_fields(|fields| (
            fields.layout.clone(), fields.gravity, fields.compound_drawables.is_some(),
            fields.shadow_radius, fields.shadow_dx, fields.shadow_dy));
        let include_shadow = compound || radius != 0.0;
        let (padding, dx, dy) = if include_shadow {
            (self.compound_padding()?, dx, dy)
        } else {
            (self.view.padding(), 0.0, 0.0)
        };
        let shadow_left = (dx - radius).min(0.0) as i32;
        let shadow_right = (dx + radius).max(0.0) as i32;
        let shadow_top = (dy - radius).min(0.0) as i32;
        let shadow_bottom = (dy + radius).max(0.0) as i32;
        let left = scroll[0].wrapping_add(padding[0]).wrapping_add(shadow_left);
        let right = scroll[0].wrapping_add(self.view.width()).wrapping_sub(padding[2]).wrapping_add(shadow_right);
        let Some(layout) = layout else {
            return Ok([left, scroll[1], right, scroll[1]]);
        };
        let offset = if gravity & 0x70 == 0x30 { 0 } else { self.vertical_offset(true, read)? };
        let top = scroll[1].wrapping_add(self.extended_padding(false, read)?)
            .wrapping_add(offset).wrapping_add(shadow_top);
        let bottom = top.wrapping_add(layout.height()?).wrapping_add(shadow_bottom);
        Ok([left, top, right, bottom])
    }

    pub(super) unsafe fn assume_layout(&self, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        let bounds = self.view.bounds();
        let padding = self.compound_padding()?;
        let mut width = bounds[2].wrapping_sub(bounds[0]).wrapping_sub(padding[0]).wrapping_sub(padding[2]);
        if width < 1 { width = 0; }
        let physical = width;
        if self.fields.lock().unwrap_or_else(|e| e.into_inner()).horizontally_scrolling { width = 1024 * 1024; }
        self.make_new_layout([width, physical, physical], [Boring::Unknown, Boring::Unknown], false, read)
    }
    pub(super) unsafe fn extended_padding(&self, bottom: bool, read: &crate::native_view::ViewReadLoan<'_>) -> Result<i32, CallbackFailure> {
        let max_mode = self.fields.lock().unwrap_or_else(|e| e.into_inner()).max_mode;
        if max_mode != 1 { return Ok(self.compound_padding()?[if bottom { 3 } else { 1 }]); }
        if self.fields.lock().unwrap_or_else(|e| e.into_inner()).layout.is_none() { self.assume_layout(read)?; }
        let (layout, maximum) = self.read_fields(|fields| (fields.layout.clone(), fields.maximum));
        let layout = layout.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if layout.line_count()? <= maximum {
            return Ok(self.compound_padding()?[if bottom { 3 } else { 1 }]);
        }
        let padding = self.compound_padding()?;
        let bounds = self.view.bounds();
        let view_height = bounds[3].wrapping_sub(bounds[1]).wrapping_sub(padding[1]).wrapping_sub(padding[3]);
        let layout_height = layout.line_top(maximum)?;
        let base = padding[if bottom { 3 } else { 1 }];
        if layout_height >= view_height { return Ok(base); }
        let gravity = self.fields.lock().unwrap_or_else(|e| e.into_inner()).gravity & 0x70;
        let difference = view_height.wrapping_sub(layout_height);
        let extra = match (bottom, gravity) {
            (false, 0x30) | (true, 0x50) => 0,
            (false, 0x50) | (true, 0x30) => difference,
            _ => difference / 2,
        };
        Ok(base.wrapping_add(extra))
    }
    pub(super) unsafe fn vertical_offset(&self, force_normal: bool, read: &crate::native_view::ViewReadLoan<'_>) -> Result<i32, CallbackFailure> {
        self.vertical_offset_from_edge(force_normal, false, read)
    }

    pub(super) unsafe fn bottom_vertical_offset(&self, force_normal: bool, read: &crate::native_view::ViewReadLoan<'_>) -> Result<i32, CallbackFailure> {
        self.vertical_offset_from_edge(force_normal, true, read)
    }

    unsafe fn vertical_offset_from_edge(&self, force_normal: bool, bottom: bool,
        read: &crate::native_view::ViewReadLoan<'_>) -> Result<i32, CallbackFailure> {
        let (gravity, mut layout) = self.read_fields(|fields| {
            (fields.gravity & 0x70, fields.layout.clone())
        });
        if !force_normal {
            let text = self.read_fields(|fields| fields.text.clone());
            if text.text().len()? == 0 {
                let hint = self.read_fields(|fields| fields.hint_layout.clone());
                if hint.is_some() { layout = hint; }
            }
        }
        let aligned_edge = if bottom { 0x50 } else { 0x30 };
        if gravity == aligned_edge { return Ok(0); }
        let layout = layout.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let optical = if self.view.parent()?.and_then(|parent| parent.inherited_group())
            .map_or(false, |parent| parent.is_layout_mode_optical()) { self.view.get_optical_insets()? }
            else { crate::native_graphics_drawable::Insets::default() };
        let hint = self.fields.lock().unwrap_or_else(|e| e.into_inner()).hint_layout.clone();
        let is_hint = hint.as_ref().map_or(false, |hint| std::ptr::eq(
            std::sync::Arc::as_ptr(hint).cast::<()>(), std::sync::Arc::as_ptr(&layout).cast::<()>()));
        let padding = if is_hint { self.compound_padding()?[1].wrapping_add(self.compound_padding()?[3]) }
            else { self.extended_padding(false, read)?.wrapping_add(self.extended_padding(true, read)?) };
        let box_height = self.view.measured_height().wrapping_sub(padding)
            .wrapping_add(optical.top).wrapping_add(optical.bottom);
        let text_height = layout.height()?;
        if text_height >= box_height { return Ok(0); }
        let difference = box_height.wrapping_sub(text_height);
        let opposite_edge = if bottom { 0x30 } else { 0x50 };
        Ok(if gravity == opposite_edge { difference } else { difference >> 1 })
    }
    /// Top of TextView.getLineBounds(0) in the actual View's coordinate space.
    pub(crate) unsafe fn first_line_top_in_view(&self, read: &ViewReadLoan<'_>) -> Result<i32, CallbackFailure> {
        let Some(layout) = self.layout_reference()? else { return Ok(0); };
        let mut top = layout.layout().line_top(0)?.wrapping_add(self.extended_padding(false, read)?);
        if self.read_fields(|fields| fields.gravity) & 0x70 != 0x30 {
            top = top.wrapping_add(unsafe { self.vertical_offset(true, read)? });
        }
        Ok(top)
    }

    pub(super) unsafe fn baseline(&self, read: &crate::native_view::ViewReadLoan<'_>) -> Result<i32, CallbackFailure> {
        if self.fields.lock().unwrap_or_else(|e| e.into_inner()).layout.is_none() { return Ok(-1); }
        let mut offset = 0;
        if self.fields.lock().unwrap_or_else(|e| e.into_inner()).gravity & 0x70 != 0x30 { offset = self.vertical_offset(true, read)?; }
        if self.view.parent()?.and_then(|parent| parent.inherited_group())
            .map_or(false, |parent| parent.is_layout_mode_optical()) {
            offset = offset.wrapping_sub(self.view.get_optical_insets()?.top);
        }
        let offset = self.extended_padding(false, read)?.wrapping_add(offset);
        let layout = self.read_fields(|fields| fields.layout.clone());
        let layout = layout.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(offset.wrapping_add(crate::native_text_layout::LayoutRead::new(&layout).with(|layout| layout.line_baseline(0))?))
    }
    pub(super) unsafe fn on_draw(&self, canvas: &DrawingCanvas<'_>, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        self.restart_marquee_if_needed()?;
        // Original View.onDraw body is empty, not View.draw/background again.
        let padding = self.compound_padding()?;
        let scroll = self.view.scroll();
        let bounds = self.view.bounds();
        let _layout_rtl = self.view.layout_direction()? == 1;
        // The actual TextView class inherits getHorizontalOffsetForDrawables=0.
        self.draw_compound_drawables(canvas,padding,scroll,bounds)?;
        let mut color = self.fields.lock().unwrap_or_else(|e| e.into_inner()).current_text_color;
        if self.fields.lock().unwrap_or_else(|e| e.into_inner()).layout.is_none() { self.assume_layout(read)?; }
        let mut layout = self.read_fields(|fields| fields.layout.clone());
        let show_hint = {
            let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            fields.hint.is_some() && !fields.hide_hint
        };
        if show_hint {
            let text = self.read_fields(|fields| fields.text.clone());
            if text.text().len()? == 0 {
                let (hint_color, current_hint_color, hint) = self.read_fields(|fields|
                    (fields.hint_color.is_some(), fields.current_hint_color, fields.hint_layout.clone()));
                if hint_color { color = current_hint_color; }
                layout = hint;
            }
        }
        self.text_paint().lock().unwrap_or_else(|e| e.into_inner()).paint.set_color(color);
        let state = self.view.drawable_state()?;
        self.text_paint().lock().unwrap_or_else(|e| e.into_inner()).drawable_state = state;
        canvas.save();
        let extended_top = self.extended_padding(false, read)?;
        let extended_bottom = self.extended_padding(true, read)?;
        let live_bounds = self.view.bounds();
        let vspace = live_bounds[3].wrapping_sub(live_bounds[1]).wrapping_sub(padding[3]).wrapping_sub(padding[1]);
        let current_layout = self.read_fields(|fields| fields.layout.clone());
        let current_layout = current_layout.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let max_scroll_y = current_layout.height()?.wrapping_sub(vspace);
        let mut clip_left = padding[0].wrapping_add(scroll[0]) as f32;
        let mut clip_top = if scroll[1] == 0 { 0.0 } else { extended_top.wrapping_add(scroll[1]) as f32 };
        let mut clip_right = bounds[2].wrapping_sub(bounds[0]).wrapping_sub(self.compound_padding()?[2])
            .wrapping_add(scroll[0]) as f32;
        let mut clip_bottom = bounds[3].wrapping_sub(bounds[1]).wrapping_add(scroll[1])
            .wrapping_sub(if scroll[1] == max_scroll_y { 0 } else { extended_bottom }) as f32;
        let (radius, dx, dy) = {
            let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            (fields.shadow_radius, fields.shadow_dx, fields.shadow_dy)
        };
        if radius != 0.0 {
            clip_left += 0.0f32.min(dx - radius);
            clip_right += 0.0f32.max(dx + radius);
            clip_top += 0.0f32.min(dy - radius);
            clip_bottom += 0.0f32.max(dy + radius);
        }
        canvas.clip_rect(clip_left, clip_top, clip_right, clip_bottom);
        let mut text_offset = 0;
        let mut cursor_offset = 0;
        if self.fields.lock().unwrap_or_else(|e| e.into_inner()).gravity & 0x70 != 0x30 {
            text_offset = self.vertical_offset(false, read)?;
            cursor_offset = self.vertical_offset(true, read)?;
        }
        canvas.translate(padding[0] as f32, extended_top.wrapping_add(text_offset) as f32);
        let layout_direction = self.view.layout_direction()?;
        let layout = layout.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let marquee = self.read_fields(|fields| fields.marquee.clone());
        let (scroll_offset, ghost) = marquee.as_ref().map_or((0.0, None), |marquee| marquee.drawing_offsets());
        let text_direction = if self.marquee_fade_enabled() {
            let direction = layout.paragraph_direction(0)? as f32;
            let gravity = self.read_fields(|fields| fields.gravity);
            if !self.read_fields(|fields| fields.single_line)
                && current_layout.line_count()? == 1 && self.can_marquee()? {
                let relative = gravity & 0x0080_0000 != 0;
                let horizontal = gravity & 7;
                let beyond_left = if relative && layout_direction == 1 { horizontal != 5 } else { horizontal != 3 };
                if beyond_left {
                    let line_right = crate::native_text_layout::LayoutRead::new(&current_layout)
                        .with(|layout| layout.line_right(0))?;
                    canvas.translate(direction * (line_right - self.marquee_width()? as f32), 0.0);
                }
            }
            if scroll_offset != 0.0 {
                canvas.translate(-direction * scroll_offset, 0.0);
            }
            direction
        } else {
            1.0
        };
        let lists = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.highlight_paths_bogus {
                fields.highlights.get_or_insert_with(Default::default);
                fields.highlight_paths_bogus = false;
            }
            fields.highlights.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?
        };
        let mut highlights = Highlights {
            paths: Some(lists.as_ref()),
            paints: Some(lists.as_ref()),
            selection: None,
            selection_paint: None,
            cursor_offset: cursor_offset.wrapping_sub(text_offset),
        };
        let cursor = self.update_selection_highlight(&current_layout, &mut highlights)?;
        let editor = self.read_fields(|fields| fields.editor.clone());
        if let Some(editor) = editor {
            editor.draw_layout(canvas, layout, &highlights, cursor)?;
        } else {
            LayoutRead::new(layout).with(|layout| layout.draw(canvas, &highlights))?;
        }
        if let Some(ghost_offset) = ghost {
            canvas.translate(text_direction * ghost_offset, 0.0);
            crate::native_text_layout::LayoutRead::new(&layout)
                .with(|layout| layout.draw(canvas, &crate::native_text_layout::Highlights::none()))?;
        }
        // Original onDraw has no finally for this Canvas save.
        canvas.restore()
    }
}
