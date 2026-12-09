// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Layout cursor and selection geometry, over the actual line table.
use super::{LayoutRead, TextRange, CallbackFailure, required_text, required_directions};
use crate::native_graphics_path::Path;

pub(super) unsafe fn cursor_path(layout: &LayoutRead<'_>, point: i32,
    path: Option<&mut Path>, editing: Option<&dyn crate::native_spannable::Text>) -> Result<(), CallbackFailure> {
    let path = path.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    path.reset();
    let line = layout.line_for_offset(point)?;
    let mut top = layout.line_top(line)?;
    let mut bottom = layout.line_bottom(line, false)?;
    let clamped = layout.should_clamp_cursor(line)?;
    let mut horizontal = layout.primary_horizontal(point, clamped)? - 0.5;
    let caps = crate::native_text_method_meta::get_meta_state(editing, crate::native_text_method_meta::SHIFT)?
        | crate::native_text_method_meta::get_meta_state(editing, crate::native_text_method_meta::SELECTING)?;
    let function = crate::native_text_method_meta::get_meta_state(editing, crate::native_text_method_meta::ALT)?;
    let mut distance = 0;
    if caps != 0 || function != 0 {
        distance = bottom.wrapping_sub(top) >> 2;
        if function != 0 { top = top.wrapping_add(distance); }
        if caps != 0 { bottom = bottom.wrapping_sub(distance); }
    }
    if horizontal < 0.5 { horizontal = 0.5; }
    path.move_to(horizontal, top as f32);
    path.line_to(horizontal, bottom as f32);
    if caps == 2 {
        path.move_to(horizontal, bottom as f32);
        path.line_to(horizontal - distance as f32, bottom.wrapping_add(distance) as f32);
        path.line_to(horizontal, bottom as f32);
        path.line_to(horizontal + distance as f32, bottom.wrapping_add(distance) as f32);
    } else if caps == 1 {
        path.move_to(horizontal, bottom as f32);
        path.line_to(horizontal - distance as f32, bottom.wrapping_add(distance) as f32);
        path.move_to(horizontal - distance as f32, bottom.wrapping_add(distance) as f32 - 0.5);
        path.line_to(horizontal + distance as f32, bottom.wrapping_add(distance) as f32 - 0.5);
        path.move_to(horizontal + distance as f32, bottom.wrapping_add(distance) as f32);
        path.line_to(horizontal, bottom as f32);
    }
    if function == 2 {
        path.move_to(horizontal, top as f32);
        path.line_to(horizontal - distance as f32, top.wrapping_sub(distance) as f32);
        path.line_to(horizontal, top as f32);
        path.line_to(horizontal + distance as f32, top.wrapping_sub(distance) as f32);
    } else if function == 1 {
        path.move_to(horizontal, top as f32);
        path.line_to(horizontal - distance as f32, top.wrapping_sub(distance) as f32);
        path.move_to(horizontal - distance as f32, top.wrapping_sub(distance) as f32 + 0.5);
        path.line_to(horizontal + distance as f32, top.wrapping_sub(distance) as f32 + 0.5);
        path.move_to(horizontal + distance as f32, top.wrapping_sub(distance) as f32);
        path.line_to(horizontal, top as f32);
    }
    Ok(())
}
pub(super) unsafe fn selection(layout: &LayoutRead<'_>, mut range: TextRange,
    consumer: &mut dyn FnMut([f32; 4], i32) -> Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
    if range.start == range.end { return Ok(()); }
    if range.end < range.start { std::mem::swap(&mut range.start, &mut range.end); }
    let result = (|| {
        let first = layout.line_for_offset(range.start)?;
        let last = layout.line_for_offset(range.end)?;
        let mut top = layout.line_top(first)?;
        let mut bottom = layout.line_bottom(last, false)?;
        if first == last { return add_selection(layout, first, range, [top, bottom], consumer); }
        let width = layout.width() as f32;
        let first_end = layout.line_end(first)?;
        let first_bottom = layout.line_bottom(first, true)?;
        add_selection(layout, first, TextRange { start: range.start, end: first_end }, [top, first_bottom], consumer)?;
        if layout.paragraph_direction(first)? == -1 {
            consumer([layout.line_left(first)?, top as f32, 0.0, layout.line_bottom(first, true)? as f32], 0)?;
        } else {
            consumer([layout.line_right(first)?, top as f32, width, layout.line_bottom(first, true)? as f32], 1)?;
        }
        let mut line = first.wrapping_add(1);
        while line < last {
            top = layout.line_top(line)?;
            bottom = layout.line_bottom(line, true)?;
            let direction = if layout.paragraph_direction(line)? == -1 { 0 } else { 1 };
            consumer([0.0, top as f32, width, bottom as f32], direction)?;
            line = line.wrapping_add(1);
        }
        top = layout.line_top(last)?;
        bottom = layout.line_bottom(last, false)?;
        add_selection(layout, last, TextRange { start: layout.line_start(last)?, end: range.end }, [top, bottom], consumer)?;
        if layout.paragraph_direction(last)? == -1 {
            consumer([width, top as f32, layout.line_right(last)?, bottom as f32], 0)?;
        } else {
            consumer([0.0, top as f32, layout.line_left(last)?, bottom as f32], 1)?;
        }
        Ok(())
    })();
    result
}
unsafe fn add_selection(layout: &LayoutRead<'_>, line: i32, range: TextRange,
    vertical: [i32; 2], consumer: &mut dyn FnMut([f32; 4], i32) -> Result<(), CallbackFailure>)
    -> Result<(), CallbackFailure> {
    let start = layout.line_start(line)?;
    let mut end = layout.line_end(line)?;
    let directions = required_directions(layout.layout.as_ref(), line)?;
    let text = required_text(layout)?;
    if end > start && text.text().char_at(end.wrapping_sub(1))? == 10 { end = end.wrapping_sub(1); }
    for run in 0..directions.run_count() {
        let here = start.wrapping_add(directions.run_start(run));
        let there = here.wrapping_add(directions.run_length(run)).min(end);
        if range.start <= there && range.end >= here {
            let start = range.start.max(here); let end = range.end.min(there);
            if start != end {
                let first = super::geometry::horizontal_at_line(layout, start, false, line, false)?;
                let second = super::geometry::horizontal_at_line(layout, end, true, line, false)?;
                consumer([java_min(first, second), vertical[0] as f32,
                    java_max(first, second), vertical[1] as f32], if directions.is_run_rtl(run) { 0 } else { 1 })?;
            }
        }
    }
    Ok(())
}
fn java_min(first: f32, second: f32) -> f32 {
    if first.is_nan() { first } else if second.is_nan() { second }
    else if first == 0.0 && second == 0.0 { f32::from_bits(first.to_bits() | second.to_bits()) }
    else if first <= second { first } else { second }
}
fn java_max(first: f32, second: f32) -> f32 {
    if first.is_nan() { first } else if second.is_nan() { second }
    else if first == 0.0 && second == 0.0 { f32::from_bits(first.to_bits() & second.to_bits()) }
    else if first >= second { first } else { second }
}
