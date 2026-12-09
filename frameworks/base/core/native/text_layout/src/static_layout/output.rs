// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original StaticLayout.out/calculateEllipsis; line state commits in the
//! original order and no field monitor spans a text/span/Paint callback.
use super::*;
use crate::native_text_layout::measured_paragraph::MeasuredParagraph;
use crate::native_spannable::SpanLease;

pub(super) struct Line {
    pub range: TextRange, pub above: i32, pub below: i32, pub top: i32, pub bottom: i32,
    pub vertical: i32, pub has_tab: bool, pub hyphen: i32, pub multiply: bool,
    pub width_start: i32, pub text_width: f32, pub more_chars: bool,
}
impl StaticLayout {
    unsafe fn choose_heights(&self, settings: &builder::Settings, text: &TextRef,
        heights: &[SpanLease], positions: &[i32], line: &mut Line) -> Result<(), CallbackFailure> {
        let metrics = crate::native_graphics_paint::FontMetricsIntReference::from_shared(settings.metrics.clone());
        metrics.with_fields(|metrics| {
            metrics.ascent = line.above; metrics.descent = line.below;
            metrics.top = line.top; metrics.bottom = line.bottom;
        });
        let paint = settings.paint.as_ref().map(|paint|
            crate::native_text_paint::TextPaintReference::from_shared(paint.clone()));
        for (index, span) in heights.iter().enumerate() {
            let start_vertical = *positions.get(index).ok_or_else(array_error)?;
            span.call(|object| {
                let height = object.line_height_span().expect("actual LineHeightSpan");
                height.choose_height(text.text().as_style_text(), [line.range.start, line.range.end],
                    [start_vertical, line.vertical], &metrics, if height.with_density() { paint.as_ref() } else { None })
            })?;
        }
        metrics.with_fields(|metrics| {
            line.above = metrics.ascent; line.below = metrics.descent;
            line.top = metrics.top; line.bottom = metrics.bottom;
        });
        Ok(())
    }
    pub(super) unsafe fn output_line(&self, settings: &builder::Settings, text: &TextRef,
        measured: &MeasuredParagraph, height_spans: (&[SpanLease], &[i32]), mut line: Line,
        padding: [bool; 2]) -> Result<i32, CallbackFailure> {
        // Borrow the same span/vertical arrays; keep the two original padding
        // controls independent without adding state or changing their reads.
        let (heights, height_positions) = height_spans;
        let [include_pad, track_pad] = padding;
        let (index, columns, mut lines) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.line_count, fields.columns,
                fields.lines.as_ref().expect("original constructed line array").clone())
        };
        let direction = measured.paragraph_direction();
        let want = index.wrapping_mul(columns as i32).wrapping_add(columns as i32).wrapping_add(1);
        let line_length = lines.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
        if want as usize >= line_length {
            let grow = grown_array(grow_size(want))?;
            grow.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[..line_length]
                .copy_from_slice(&lines.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).lines = Some(grow.clone());
            lines = grow;
        }
        let directions = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .directions.as_ref().expect("original constructed direction array").clone();
        let direction_length = directions.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
        if index as usize >= direction_length {
            let grow = grown_array(grow_size(index))?;
            grow.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[..direction_length]
                .clone_from_slice(&directions.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).directions = Some(grow);
        }
        if !heights.is_empty() {
            self.choose_heights(settings, text, heights, height_positions, &mut line)?;
        }
        let maximum = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).maximum_lines;
        let first = index == 0; let last_visible = index.wrapping_add(1) == maximum;
        if let Some(method) = settings.ellipsize {
            let force = line.more_chars && self.line_count()?.wrapping_add(1) == maximum;
            let apply = (((maximum == 1 && line.more_chars) || (first && !line.more_chars)) && method != TruncateAt::Marquee)
                || (!first && (last_visible || !line.more_chars) && method == TruncateAt::End);
            if apply { self.calculate_ellipsis(settings, measured, &line, index, method, force)?; }
            else {
                // Original ellipsis writes use the CURRENT mLines, whereas
                // the ordinary line output below keeps its pre-callback array.
                self.set_ellipsis(index, 0, 0, false)?;
            }
        }
        let last = if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ellipsized { true }
        else {
            let ends_in_lf = line.width_start != settings.range.end && settings.range.end > 0
                && text.text().char_at(settings.range.end.wrapping_sub(1))? == 10;
            (line.range.end == settings.range.end && !ends_in_lf)
                || (line.range.start == settings.range.end && ends_in_lf)
        };
        if first {
            if track_pad { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).top_padding = line.top.wrapping_sub(line.above); }
            if include_pad { line.above = line.top; }
        }
        if last {
            if track_pad { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).bottom_padding = line.bottom.wrapping_sub(line.below); }
            if include_pad { line.below = line.bottom; }
        }
        let extra = if line.multiply && (settings.add_last_spacing || !last) {
            // All operands of the Java expression are float; widen only the
            // completed expression to double before its +/-0.5 cast.
            let value = (line.below.wrapping_sub(line.above) as f32 * (settings.spacing_mult - 1.0)
                + settings.spacing_add) as f64;
            if value >= 0.0 { (value + 0.5) as i32 } else { ((-value + 0.5) as i32).wrapping_neg() }
        } else { 0 };
        let at = index.wrapping_mul(columns as i32);
        {
            let mut values = lines.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            put(&mut values, at, line.range.start)?;
            put(&mut values, at.wrapping_add(1), line.vertical)?;
            put(&mut values, at.wrapping_add(2), line.below.wrapping_add(extra))?;
            put(&mut values, at.wrapping_add(3), extra)?;
        }
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if !fields.ellipsized && last_visible {
                let below = if include_pad { line.bottom } else { line.below };
                fields.max_line_height = line.vertical.wrapping_add(below.wrapping_sub(line.above));
            }
            line.vertical = line.vertical.wrapping_add(line.below.wrapping_sub(line.above).wrapping_add(extra));
            let hyphen = if fields.ellipsized { match settings.ellipsize {
                Some(TruncateAt::Start) => line.hyphen & 7,
                Some(TruncateAt::End) => line.hyphen & 0x18,
                _ => 0,
            } } else { line.hyphen };
            drop(fields);
            let mut values = lines.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            put(&mut values, at.wrapping_add(columns as i32), line.range.end)?;
            put(&mut values, at.wrapping_add(columns as i32).wrapping_add(1), line.vertical)?;
            let flags = get(&values, at)? | if line.has_tab { 0x2000_0000 } else { 0 };
            put(&mut values, at, flags)?;
            put(&mut values, at.wrapping_add(4), hyphen)?;
            let flags = get(&values, at)? | (direction << 30);
            put(&mut values, at, flags)?;
        }
        let directions = measured.directions(TextRange {
            start: line.range.start.wrapping_sub(line.width_start), end: line.range.end.wrapping_sub(line.width_start) });
        let target = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .directions.as_ref().expect("original constructed direction array").clone();
        *target.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_mut(index as usize).ok_or_else(array_error)? = Some(directions);
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.line_count = fields.line_count.wrapping_add(1);
        Ok(line.vertical)
    }
    unsafe fn calculate_ellipsis(&self, settings: &builder::Settings, measured: &MeasuredParagraph,
        line: &Line, index: i32, method: TruncateAt, force: bool) -> Result<(), CallbackFailure> {
        let available = settings.ellipsized_width as f32 - self.total_insets(index)?;
        if line.text_width <= available && !force { return self.set_ellipsis(index, 0, 0, false); }
        let paint = settings.paint.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let handle = paint.lock().unwrap_or_else(std::sync::PoisonError::into_inner).paint.as_native_handle();
        let string = crate::native_text_utils::ellipsis_string(Some(method));
        let ellipsis_width = crate::native_graphics_paint::measure_text(handle, Some(&string), [0, string.len() as i32])?;
        let length = line.range.end.wrapping_sub(line.range.start);
        let maximum = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).maximum_lines;
        let mut ellipsis_start = 0; let mut count = 0;
        let width = |offset: i32| measured.char_width(offset.wrapping_add(line.range.start).wrapping_sub(line.width_start));
        match method {
            TruncateAt::Start => {
                if maximum == 1 {
                    let mut sum = 0.0; let mut at = length;
                    while at > 0 {
                        let next = width(at - 1)?;
                        if next + sum + ellipsis_width > available {
                            while at < length && width(at)? == 0.0 { at += 1; } break;
                        }
                        sum += next; at -= 1;
                    }
                    count = at;
                } else { warn_ellipsis("Start Ellipsis only supported with one line"); }
            }
            TruncateAt::End | TruncateAt::Marquee | TruncateAt::EndSmall => {
                let mut sum = 0.0; let mut at = 0;
                while at < length {
                    let next = width(at)?;
                    if next + sum + ellipsis_width > available { break; }
                    sum += next; at += 1;
                }
                ellipsis_start = at; count = length.wrapping_sub(at);
                if force && count == 0 && length > 0 { ellipsis_start = length - 1; count = 1; }
            }
            TruncateAt::Middle => {
                if maximum == 1 {
                    let mut left_sum = 0.0; let mut right_sum = 0.0; let mut right = length;
                    let right_available = (available - ellipsis_width) / 2.0;
                    while right > 0 {
                        let next = width(right - 1)?;
                        if next + right_sum > right_available {
                            while right < length && width(right)? == 0.0 { right += 1; } break;
                        }
                        right_sum += next; right -= 1;
                    }
                    let left_available = available - ellipsis_width - right_sum;
                    let mut left = 0;
                    while left < right {
                        let next = width(left)?;
                        if next + left_sum > left_available { break; }
                        left_sum += next; left += 1;
                    }
                    ellipsis_start = left; count = right.wrapping_sub(left);
                } else { warn_ellipsis("Middle Ellipsis only supported with one line"); }
            }
        }
        self.set_ellipsis(index, ellipsis_start, count, true)
    }
    fn set_ellipsis(&self, line: i32, start: i32, count: i32, applied: bool) -> Result<(), CallbackFailure> {
        let (lines, at) = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if applied { fields.ellipsized = true; }
            (fields.lines.as_ref().expect("original constructed line array").clone(), line.wrapping_mul(fields.columns as i32))
        };
        let mut lines = lines.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        put(&mut lines, at.wrapping_add(5), start)?;
        put(&mut lines, at.wrapping_add(6), count)
    }
}
fn grow_size(size: i32) -> i32 { if size <= 4 { 8 } else { size.wrapping_mul(2) } }
fn get(values: &[i32], index: i32) -> Result<i32, CallbackFailure> { values.get(index as usize).copied().ok_or_else(array_error) }
fn put(values: &mut [i32], index: i32, value: i32) -> Result<(), CallbackFailure> {
    *values.get_mut(index as usize).ok_or_else(array_error)? = value; Ok(())
}
fn warn_ellipsis(message: &str) {
    if crate::native_log_output::is_loggable("StaticLayout", 5) { crate::native_log_output::warning(0, "StaticLayout", message); }
}
