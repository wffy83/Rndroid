// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Layout's original bidi horizontal measurement and physical cursor queries.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{LayoutRead, TextLine, TextRange, Set, required_text, required_directions,
    paragraph_spans, tabs_for, extent, android_bidi, Alignment};
use native_handler_runtime::CallbackFailure;
use crate::native_spannable::SpanKind;
use std::sync::Arc;

pub(super) fn trailing_previous_all_offsets(layout: &LayoutRead<'_>, line: i32)
    -> Result<Vec<bool>, CallbackFailure> {
    let start = layout.line_start(line)?; let end = layout.line_end(line)?;
    let directions = required_directions(layout.layout.as_ref(), line)?;
    let length = end.wrapping_sub(start).wrapping_add(1);
    let mut trailing = array(length, false)?;
    let mut levels = array(length, 0_u8)?;
    for run in 0..directions.run_count() {
        let here = start.wrapping_add(directions.run_start(run));
        let limit = here.wrapping_add(directions.run_length(run)).min(end);
        if here != limit { *slot(&mut levels, limit.wrapping_sub(start).wrapping_sub(1))? = directions.run_level(run) as u8; }
    }
    for run in 0..directions.run_count() {
        let here = start.wrapping_add(directions.run_start(run));
        let current = directions.run_level(run) as u8;
        let previous = if here == start { u8::from(layout.paragraph_direction(line)? != 1) }
            else { value(&levels, here.wrapping_sub(start).wrapping_sub(1))? };
        *slot(&mut trailing, here.wrapping_sub(start))? = current > previous;
    }
    Ok(trailing)
}
pub(super) unsafe fn horizontal(layout: &LayoutRead<'_>, offset: i32,
    trailing: bool, clamped: bool) -> Result<f32, CallbackFailure> {
    let line = layout.line_for_offset(offset)?;
    horizontal_at_line(layout, offset, trailing, line, clamped)
}
pub(super) unsafe fn horizontal_at_line(layout: &LayoutRead<'_>, offset: i32,
    trailing: bool, line: i32, clamped: bool) -> Result<f32, CallbackFailure> {
    let start = layout.line_start(line)?; let end = layout.line_end(line)?;
    let direction = layout.paragraph_direction(line)?;
    let has_tabs = layout.line_contains_tab(line)?;
    let directions = layout.line_directions(line)?;
    let tabs = tabs_for(layout, has_tabs, TextRange { start, end })?;
    let mut text_line = TextLine::obtain()?;
    let mut width = {
        text_line.set(Set { paint: layout.paint(), text: layout.resident_text(),
            range: TextRange { start, end }, direction, directions, has_tabs, tabs,
            ellipsis: TextRange { start: layout.ellipsis_start(line)?,
                end: layout.ellipsis_start(line)?.wrapping_add(layout.ellipsis_count(line)?) },
            fallback: layout.fallback_line_spacing_enabled()? })?;
        text_line.measure(offset.wrapping_sub(start), trailing, None)?
    };
    TextLine::recycle(text_line);
    if clamped && width > layout.width() as f32 { width = layout.width() as f32; }
    let left = layout.paragraph_left(line)?; let right = layout.paragraph_right(line)?;
    Ok(line_start_position(layout, line, left, right)? as f32 + width)
}
pub(super) unsafe fn fill_character_bounds(layout: &LayoutRead<'_>, range: TextRange,
    output: Option<&mut [f32]>, offset: i32) -> Result<(), CallbackFailure> {
    let text = layout.read_text()?;
    if range.start < 0 || range.end < range.start || range.end > text.as_ref()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?.text().len()? {
        let length = text.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.text().len()?;
        return Err(native_throwable_sdk::index_out_of_bounds_message(Some(&format!(
            "given range: {}, {} is out of the text range: 0, {length}", range.start, range.end)
            .to_utf16_vec())));
    }
    let output = output.ok_or_else(|| native_throwable_sdk::illegal_argument_message(Some(
        &"bounds can't be null.".to_utf16_vec())))?;
    let needed = range.end.wrapping_sub(range.start).wrapping_mul(4);
    let available = (output.len() as i32).wrapping_sub(offset);
    if needed > available { return Err(native_throwable_sdk::index_out_of_bounds_message(Some(
        &format!("bounds doesn't have enough space to store the result, needed: {needed} had: {available}")
            .to_utf16_vec()))); }
    if range.start == range.end { return Ok(()); }
    let first = layout.line_for_offset(range.start)?;
    let last = layout.line_for_offset(range.end.wrapping_sub(1))?;
    let mut horizontal = Vec::new();
    let mut line = first;
    while line <= last {
        let start = layout.line_start(line)?;
        let end = layout.line_end(line)?;
        let length = end.wrapping_sub(start).wrapping_mul(2);
        if (horizontal.len() as i32) < length { horizontal = array(length, 0.0)?; }
        fill_horizontal_bounds(layout, line, Some(&mut horizontal))?;
        let left = layout.paragraph_left(line)?;
        let right = layout.paragraph_right(line)?;
        let position = line_start_position(layout, line, left, right)?;
        let top = layout.line_top(line)?;
        let bottom = layout.line_bottom(line, true)?;
        for index in range.start.max(start)..range.end.min(end) {
            let relative = index.wrapping_sub(start);
            let left = value(&horizontal, relative.wrapping_mul(2))? + position as f32;
            let right = value(&horizontal, relative.wrapping_mul(2).wrapping_add(1))? + position as f32;
            let target = offset.wrapping_add(index.wrapping_sub(range.start).wrapping_mul(4));
            *slot(output, target)? = left;
            *slot(output, target.wrapping_add(1))? = top as f32;
            *slot(output, target.wrapping_add(2))? = right;
            *slot(output, target.wrapping_add(3))? = bottom as f32;
        }
        line = line.wrapping_add(1);
    }
    Ok(())
}
unsafe fn fill_horizontal_bounds(layout: &LayoutRead<'_>, line: i32,
    output: Option<&mut [f32]>) -> Result<(), CallbackFailure> {
    let start = layout.line_start(line)?;
    let end = layout.line_end(line)?;
    let length = end.wrapping_sub(start);
    let direction = layout.paragraph_direction(line)?;
    let directions = layout.line_directions(line)?;
    let has_tabs = layout.line_contains_tab(line)?;
    let tabs = tabs_for(layout, has_tabs, TextRange { start, end })?;
    let mut line_object = TextLine::obtain()?;
    {
        line_object.set(Set { paint: layout.paint(), text: layout.resident_text(),
            range: TextRange { start, end }, direction, directions, has_tabs, tabs,
            ellipsis: TextRange { start: layout.ellipsis_start(line)?,
                end: layout.ellipsis_start(line)?.wrapping_add(layout.ellipsis_count(line)?) },
            fallback: layout.fallback_line_spacing_enabled()? })?;
        let mut temporary;
        let output = match output {
            Some(output) if output.len() as i32 >= length.wrapping_mul(2) => output,
            _ => { temporary = array(length.wrapping_mul(2), 0.0)?; &mut temporary },
        };
        line_object.measure_all_bounds(Some(output), None)?;
    }
    TextLine::recycle(line_object);
    Ok(())
}
unsafe fn all_horizontals(layout: &LayoutRead<'_>, line: i32, clamped: bool,
    primary: bool) -> Result<Vec<f32>, CallbackFailure> {
    let start = layout.line_start(line)?; let end = layout.line_end(line)?;
    let direction = layout.paragraph_direction(line)?;
    let has_tabs = layout.line_contains_tab(line)?;
    let directions = layout.line_directions(line)?;
    let tabs = tabs_for(layout, has_tabs, TextRange { start, end })?;
    let mut text_line = TextLine::obtain()?;
    let mut widths = {
        text_line.set(Set { paint: layout.paint(), text: layout.resident_text(),
            range: TextRange { start, end }, direction, directions, has_tabs, tabs,
            ellipsis: TextRange { start: layout.ellipsis_start(line)?,
                end: layout.ellipsis_start(line)?.wrapping_add(layout.ellipsis_count(line)?) },
            fallback: layout.fallback_line_spacing_enabled()? })?;
        let mut trailing = layout.trailing_previous_all_offsets(line)?;
        if !primary { for value in &mut trailing { *value = !*value; } }
        text_line.measure_all_offsets(Some(&trailing), None)?
    };
    TextLine::recycle(text_line);
    if clamped { for width in &mut widths {
        if *width > layout.width() as f32 { *width = layout.width() as f32; }
    } }
    let left = layout.paragraph_left(line)?; let right = layout.paragraph_right(line)?;
    let start_position = line_start_position(layout, line, left, right)?;
    let mut result = array(end.wrapping_sub(start).wrapping_add(1), 0.0)?;
    for (index, position) in result.iter_mut().enumerate() { *position = start_position as f32 + widths[index]; }
    Ok(result)
}
pub(super) unsafe fn line_start_position(layout: &LayoutRead<'_>, line: i32,
    left: i32, right: i32) -> Result<i32, CallbackFailure> {
    let mut alignment = layout.paragraph_alignment(line)?;
    let direction = layout.paragraph_direction(line)?;
    alignment = match alignment {
        Some(Alignment::Left) => Some(if direction == 1 { Alignment::Normal } else { Alignment::Opposite }),
        Some(Alignment::Right) => Some(if direction == 1 { Alignment::Opposite } else { Alignment::Normal }),
        other => other,
    };
    if alignment == Some(Alignment::Normal) {
        return if direction == 1 { Ok(left.wrapping_add(layout.indent_adjust(line, Alignment::Left)?)) }
            else { Ok(right.wrapping_add(layout.indent_adjust(line, Alignment::Right)?)) };
    }
    let tabs = if layout.is_spanned_text() && layout.line_contains_tab(line)? {
        let text = required_text(layout)?;
        let result = (|| {
            let spanned = text.text().spanned().expect("original mSpannedText");
            let start = layout.line_start(line)?;
            let end = spanned.next_span_transition(start, text.text().len()?, Some(SpanKind::TabStop))?;
            let spans = paragraph_spans(text.text(), TextRange { start, end }, SpanKind::TabStop)?;
            let result = if spans.is_empty() { Ok(None) } else {
                super::TabStops::new(20.0, Some(&spans)).map(|tabs| Some(Arc::new(tabs)))
            };
            result
        })();
        result?
    } else { None };
    let maximum = extent(layout, line, false, Some(tabs))? as i32;
    if alignment == Some(Alignment::Opposite) {
        if direction == 1 { Ok(right.wrapping_sub(maximum).wrapping_add(layout.indent_adjust(line, Alignment::Right)?)) }
        else { Ok(left.wrapping_sub(maximum).wrapping_add(layout.indent_adjust(line, Alignment::Left)?)) }
    } else {
        // Original precedence is `(left+right-evenMax) >> (1+indent)`, not
        // an algebraically rewritten `(sum>>1)+indent`.
        let shift = 1_i32.wrapping_add(layout.indent_adjust(line, Alignment::Center)?) as u32;
        Ok(left.wrapping_add(right).wrapping_sub(maximum & !1).wrapping_shr(shift))
    }
}
pub(super) unsafe fn offset_left_right(layout: &LayoutRead<'_>, mut caret: i32,
    mut left: bool) -> Result<i32, CallbackFailure> {
    let mut line = layout.line_for_offset(caret)?;
    let mut start = layout.line_start(line)?; let mut end = layout.line_end(line)?;
    let mut direction = layout.paragraph_direction(line)?;
    let advance = left == (direction == -1); let mut changed = false;
    if advance {
        if caret == end { if line < layout.line_count()?.wrapping_sub(1) { changed = true; line = line.wrapping_add(1); }
            else { return Ok(caret); } }
    } else if caret == start {
        if line > 0 { changed = true; line = line.wrapping_sub(1); } else { return Ok(caret); }
    }
    if changed {
        start = layout.line_start(line)?; end = layout.line_end(line)?;
        let new_direction = layout.paragraph_direction(line)?;
        if new_direction != direction { left = !left; direction = new_direction; }
    }
    let directions = layout.line_directions(line)?;
    let mut text_line = TextLine::obtain()?;
    let result = {
        text_line.set(Set { paint: layout.paint(), text: layout.resident_text(),
            range: TextRange { start, end }, direction, directions, has_tabs: false, tabs: None,
            ellipsis: TextRange { start: layout.ellipsis_start(line)?,
                end: layout.ellipsis_start(line)?.wrapping_add(layout.ellipsis_count(line)?) },
            fallback: layout.fallback_line_spacing_enabled()? })?;
        caret = start.wrapping_add(text_line.offset_to_left_right_of(caret.wrapping_sub(start), left)?);
        caret
    };
    TextLine::recycle(text_line); Ok(result)
}
pub(super) unsafe fn offset_for_horizontal(layout: &LayoutRead<'_>, line: i32,
    horizontal: f32, primary: bool) -> Result<i32, CallbackFailure> {
    let end = layout.line_end(line)?; let start = layout.line_start(line)?;
    let directions = layout.line_directions(line)?;
    let mut text_line = TextLine::obtain()?;
    let result = (|| {
        text_line.set(Set { paint: layout.paint(), text: layout.resident_text(),
            range: TextRange { start, end }, direction: layout.paragraph_direction(line)?,
            directions: directions.clone(), has_tabs: false, tabs: None,
            ellipsis: TextRange { start: layout.ellipsis_start(line)?,
                end: layout.ellipsis_start(line)?.wrapping_add(layout.ellipsis_count(line)?) },
            fallback: layout.fallback_line_spacing_enabled()? })?;
        // Original provider construction queries Directions again and only
        // precomputes for non-singleton LTR arrays. Preserve that read point.
        let provider_directions = required_directions(layout.layout.as_ref(), line)?;
        let precomputed = if Arc::ptr_eq(&provider_directions, &android_bidi::all_ltr()) { None }
            else { let values = all_horizontals(layout, line, false, primary)?;
                Some((values, layout.line_start(line)?)) };
        let position = |offset: i32| -> Result<f32, CallbackFailure> {
            if let Some((values, start)) = precomputed.as_ref() {
                let index = offset.wrapping_sub(*start);
                if index >= 0 && (index as usize) < values.len() { return Ok(values[index as usize]); }
            }
            if primary { layout.primary_horizontal(offset, false) } else { layout.secondary_horizontal(offset, false) }
        };
        let maximum = if line == layout.line_count()?.wrapping_sub(1) { end } else {
            text_line.offset_to_left_right_of(end.wrapping_sub(start),
                !layout.is_rtl_char_at(end.wrapping_sub(1))?)?.wrapping_add(start)
        };
        let mut best = start; let mut best_distance = (position(start)? - horizontal).abs();
        let directions = directions.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        for run in 0..directions.run_count() {
            let here = start.wrapping_add(directions.run_start(run));
            let there = here.wrapping_add(directions.run_length(run)).min(maximum);
            let rtl = directions.is_run_rtl(run); let swap = if rtl { -1.0 } else { 1.0 };
            let mut high = there; let mut low = here;
            while high.wrapping_sub(low) > 1 {
                let guess = high.wrapping_add(low) / 2;
                let adjusted = offset_at_start_of(layout, guess)?;
                if position(adjusted)? * swap >= horizontal * swap { high = guess; } else { low = guess; }
            }
            if low < here.wrapping_add(1) { low = here.wrapping_add(1); }
            if low < there {
                let after = text_line.offset_to_left_right_of(low.wrapping_sub(start), rtl)?.wrapping_add(start);
                low = text_line.offset_to_left_right_of(after.wrapping_sub(start), !rtl)?.wrapping_add(start);
                if low >= here && low < there {
                    let mut distance = (position(low)? - horizontal).abs();
                    if after < there { let other = (position(after)? - horizontal).abs();
                        if other < distance { distance = other; low = after; } }
                    if distance < best_distance { best_distance = distance; best = low; }
                }
            }
            let distance = (position(here)? - horizontal).abs();
            if distance < best_distance { best_distance = distance; best = here; }
        }
        if (position(maximum)? - horizontal).abs() <= best_distance { best = maximum; }
        Ok(best)
    })();
    let result = result?;
    TextLine::recycle(text_line); Ok(result)
}
fn offset_at_start_of(layout: &LayoutRead<'_>, mut offset: i32) -> Result<i32, CallbackFailure> {
    if offset == 0 { return Ok(0); }
    let text = required_text(layout)?;
    let current = text.text().char_at(offset)?;
    if (0xdc00..=0xdfff).contains(&current) {
        let previous = text.text().char_at(offset.wrapping_sub(1))?;
        if (0xd800..=0xdbff).contains(&previous) { offset = offset.wrapping_sub(1); }
    }
    if layout.is_spanned_text() {
        let spanned = text.text().spanned().expect("original mSpannedText");
        let spans = spanned.get_spans_rooted(TextRange { start: offset, end: offset }, Some(SpanKind::Replacement), true)?;
        let result = (|| {
            for span in &spans {
                let start = spanned.span_start(span.span())?; let end = spanned.span_end(span.span())?;
                if start < offset && end > offset { offset = start; }
            }
            Ok(offset)
        })();
        return result;
    }
    Ok(offset)
}
fn array<T: Clone>(length: i32, initial: T) -> Result<Vec<T>, CallbackFailure> {
    if length < 0 { return Err(native_throwable_sdk::negative_array_size_message(Some(
        &length.to_string().to_utf16_vec()))); }
    let mut result = Vec::new();
    result.try_reserve_exact(length as usize).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    result.resize(length as usize, initial); Ok(result)
}
fn value<T: Copy>(array: &[T], index: i32) -> Result<T, CallbackFailure> {
    array.get(index as usize).copied().ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds_message(None))
}
fn slot<T>(array: &mut [T], index: i32) -> Result<&mut T, CallbackFailure> {
    array.get_mut(index as usize).ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds_message(None))
}
