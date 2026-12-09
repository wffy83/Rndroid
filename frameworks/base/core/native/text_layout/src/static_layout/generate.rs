// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original StaticLayout.generate paragraph/span/native result loop.
use super::*;
use crate::native_text_layout::{measured_paragraph::MeasuredParagraph, precomputed::{Params, PrecomputedText}};
use crate::native_line_breaker::{LineBreaker, ParagraphConstraints, TabStopArray};
use crate::native_spannable::{SpanKind, TextLease};

impl StaticLayout {
    pub(in crate::native_text_layout) unsafe fn generate(&self, builder: &Builder, include_pad: bool, track_pad: bool)
        -> Result<(), CallbackFailure> {
        let settings = builder.snapshot();
        let recomputed: Option<TextLease>;
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.line_count = 0; fields.ellipsized = false;
            fields.max_line_height = if fields.maximum_lines < 1 { 0 } else { -1 };
            fields.fallback = settings.fallback;
        }
        let mut vertical = 0_i32;
        let multiply = settings.spacing_mult != 1.0 || settings.spacing_add != 0.0;
        let mut height_positions: Vec<i32> = Vec::new();
        let (left, right) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.left_indents.clone(), fields.right_indents.clone())
        };
        let indents = if left.is_some() || right.is_some() {
            let left_count = left.as_ref().map_or(0, |array| array.elements().len());
            let right_count = right.as_ref().map_or(0, |array| array.elements().len());
            let mut indents: Vec<i32> = zeroes(left_count.max(right_count))?;
            if let Some(left) = left { indents[..left_count].copy_from_slice(&left.elements()); }
            if let Some(right) = right {
                let right = right.elements();
                for index in 0..right_count { indents[index] = indents[index].wrapping_add(right[index]); }
            }
            Some(crate::native_line_breaker::IndentArray::from_owned_elements(indents.into_boxed_slice()))
        } else { None };
        let mut breaker = crate::native_line_breaker::Builder::new();
        breaker.set_break_strategy(settings.strategy).set_hyphenation_frequency(base_hyphenation(settings.frequency))
            .set_justification_mode(settings.justification).set_indents(indents);
        let breaker: LineBreaker = breaker.build()?;
        let mut constraints = ParagraphConstraints::new();
        let source = settings.text.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let spanned = source.text().spanned();
        let mut paragraphs = None;
        if let Some(precomputed) = source.text().as_any().downcast_ref::<PrecomputedText>() {
            match precomputed.check_usable(settings.range, settings.direction, settings.paint.as_ref(),
                settings.strategy, settings.frequency, settings.line_break.as_deref())? {
                1 => {
                    let params = Params::new(settings.paint.clone(), settings.line_break.clone(),
                        settings.direction, settings.strategy, settings.frequency);
                    recomputed = Some(PrecomputedText::create(Some(source.clone()), Some(params))?);
                    paragraphs = Some(recomputed.as_ref().expect("assigned same PP result").text().as_any()
                        .downcast_ref::<PrecomputedText>().expect("original PP result").paragraph_info());
                }
                2 => paragraphs = Some(precomputed.paragraph_info()),
                _ => (),
            }
        }
        let paragraphs = match paragraphs { Some(paragraphs) => paragraphs, None => {
            let params = Params::new(settings.paint.clone(), settings.line_break.clone(),
                settings.direction, settings.strategy, settings.frequency);
            PrecomputedText::create_measured_paragraphs(Some(source.clone()), Some(&params), settings.range, false)?
        } };
        let mut break_capacity = 0;
        let mut breaks: Vec<i32> = Vec::new(); let mut widths: Vec<f32> = Vec::new();
        let mut ascents: Vec<f32> = Vec::new(); let mut descents: Vec<f32> = Vec::new();
        let mut tabs: Vec<bool> = Vec::new(); let mut hyphens: Vec<i32> = Vec::new();
        let mut paragraph_index = 0;
        while paragraph_index < paragraphs.len() as i32 {
            let start = if paragraph_index == 0 { settings.range.start } else {
                paragraphs.get(paragraph_index - 1)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?.paragraph_end };
            let end = paragraphs.get(paragraph_index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?.paragraph_end;
            let range = TextRange { start, end };
            let mut first_count = 1;
            let mut first_width = settings.width; let mut rest_width = settings.width;
            let mut height_spans = Vec::new();
            if let Some(spanned) = spanned {
                let margins = crate::native_text_layout::layout::paragraph_spans(source.text(), range, SpanKind::LeadingMargin)?;
                for margin in &margins {
                    let span = margin.span().object().leading_margin_span().expect("actual margin class");
                    first_width = first_width.wrapping_sub(margin.call(|_| span.leading_margin(true))?);
                    rest_width = rest_width.wrapping_sub(margin.call(|_| span.leading_margin(false))?);
                    if span.is_span2() {
                        first_count = first_count.max(margin.call(|_| span.leading_margin_line_count())?
                            .expect("actual Span2 int result"));
                    }
                }
                height_spans = crate::native_text_layout::layout::paragraph_spans(source.text(), range, SpanKind::LineHeight)?;
                if !height_spans.is_empty() {
                    if height_positions.len() < height_spans.len() { height_positions = zeroes(height_spans.len())?; }
                    for (index, span) in height_spans.iter().enumerate() {
                        let at = spanned.span_start(span.span())?;
                        height_positions[index] = if at < start { self.line_top(self.line_for_offset(at)?)? } else { vertical };
                    }
                }
            }
            let result: Result<bool, CallbackFailure> = (|| {
                let mut tab_stops = None;
                if spanned.is_some() {
                    let spans = crate::native_text_layout::layout::paragraph_spans(source.text(), range, SpanKind::TabStop)?;
                    if !spans.is_empty() {
                        let mut values: Vec<f32> = zeroes(spans.len())?;
                        for (index, span) in spans.iter().enumerate() {
                            values[index] = span.call(|object| object.tab_stop_span().expect("actual tab span").tab_stop())? as f32;
                        }
                        values.sort_by(f32::total_cmp);
                        tab_stops = Some(TabStopArray::from_owned_elements(values.into_boxed_slice()));
                    }
                }
                // Re-read the actual ParagraphInfo entry after all preceding
                // callbacks, just as the original mutable array access does.
                let measured = paragraphs.get(paragraph_index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .measured.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let span_ends = measured.span_end_cache().lock().unwrap_or_else(std::sync::PoisonError::into_inner).raw_array();
                let metrics = measured.font_metrics_cache().lock().unwrap_or_else(std::sync::PoisonError::into_inner).raw_array();
                constraints.set_width(rest_width as f32);
                constraints.set_indent(first_width as f32, first_count);
                constraints.set_tab_stops(tab_stops, 20.0);
                let result = breaker.compute_line_breaks(measured.measured_text().as_deref(), Some(&constraints), self.line_count()?)?;
                let mut count = result.line_count();
                if break_capacity < count {
                    break_capacity = count;
                    breaks = zeroes(count as usize)?; widths = zeroes(count as usize)?;
                    ascents = zeroes(count as usize)?; descents = zeroes(count as usize)?;
                    tabs = zeroes(count as usize)?; hyphens = zeroes(count as usize)?;
                }
                for index in 0..count {
                    let at = index as usize;
                    breaks[at] = result.line_offset(index); widths[at] = result.line_width(index);
                    ascents[at] = result.line_ascent(index); descents[at] = result.line_descent(index);
                    tabs[at] = result.has_line_tab(index);
                    hyphens[at] = (result.start_hyphen_edit(index) << 3) | result.end_hyphen_edit(index);
                }
                let maximum = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).maximum_lines;
                let remaining = maximum.wrapping_sub(self.line_count()?);
                let may_ellipsize = settings.ellipsize.is_some() && (settings.ellipsize == Some(TruncateAt::End)
                    || (maximum == 1 && settings.ellipsize != Some(TruncateAt::Marquee)));
                if remaining > 0 && remaining < count && may_ellipsize {
                    let mut width = 0.0; let mut has_tab = false;
                    for index in remaining - 1..count {
                        let at = index as usize;
                        if index == count - 1 { width += widths[at]; } else {
                            let mut character = if index == 0 { 0 } else { breaks[at - 1] };
                            while character < breaks[at] { width += measured.char_width(character)?; character += 1; }
                        }
                        has_tab |= tabs[at];
                    }
                    breaks[remaining as usize - 1] = breaks[count as usize - 1];
                    widths[remaining as usize - 1] = width; tabs[remaining as usize - 1] = has_tab; count = remaining;
                }
                let mut here = start; let mut span_start = start;
                let (mut top, mut bottom, mut ascent, mut descent) = (0_i32, 0_i32, 0_i32, 0_i32);
                let mut metrics_index = 0; let mut span_index = 0; let mut break_index = 0;
                while span_start < end {
                    let span_end = cache_value(&span_ends, span_index)?;
                    span_index += 1;
                    // Each original array read precedes its individual FMI
                    // assignment. A later malformed-cache failure retains
                    // the already written top/bottom/ascent prefix.
                    let at = metrics_index * 4;
                    let span_top = cache_value(&metrics, at)?;
                    settings.metrics.lock().unwrap_or_else(std::sync::PoisonError::into_inner).top = span_top;
                    let span_bottom = cache_value(&metrics, at + 1)?;
                    settings.metrics.lock().unwrap_or_else(std::sync::PoisonError::into_inner).bottom = span_bottom;
                    let span_ascent = cache_value(&metrics, at + 2)?;
                    settings.metrics.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ascent = span_ascent;
                    let span_descent = cache_value(&metrics, at + 3)?;
                    settings.metrics.lock().unwrap_or_else(std::sync::PoisonError::into_inner).descent = span_descent;
                    metrics_index += 1;
                    top = top.min(span_top); ascent = ascent.min(span_ascent);
                    descent = descent.max(span_descent); bottom = bottom.max(span_bottom);
                    while break_index < count && start.wrapping_add(breaks[break_index as usize]) < span_start { break_index += 1; }
                    while break_index < count && start.wrapping_add(breaks[break_index as usize]) <= span_end {
                        let at = break_index as usize; let end_position = start.wrapping_add(breaks[at]);
                        let fallback = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).fallback;
                        let actual_ascent = if fallback { ascent.min(crate::native_java_math_sdk::round_float(ascents[at])) } else { ascent };
                        let actual_descent = if fallback { descent.max(crate::native_java_math_sdk::round_float(descents[at])) } else { descent };
                        if fallback { top = top.min(actual_ascent); bottom = bottom.max(actual_descent); }
                        vertical = self.output_line(&settings, source, &measured, (&height_spans, &height_positions),
                            output::Line { range: TextRange { start: here, end: end_position }, above: actual_ascent,
                                below: actual_descent, top, bottom, vertical, has_tab: tabs[at], hyphen: hyphens[at],
                                multiply, width_start: start, text_width: widths[at], more_chars: end_position < settings.range.end },
                            [include_pad, track_pad])?;
                        // chooseHeight may have changed the same original
                        // builder FMI object; preserve that actual result.
                        if end_position < span_end {
                            let fm = settings.metrics.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                            top = fm.top; bottom = fm.bottom; ascent = fm.ascent; descent = fm.descent;
                        } else { top = 0; bottom = 0; ascent = 0; descent = 0; }
                        here = end_position; break_index += 1;
                        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                        if fields.line_count >= fields.maximum_lines && fields.ellipsized { return Ok(true); }
                    }
                    span_start = span_end;
                }
                Ok(false)
            })();
            match result? {
                true => return Ok(()), false => (),
            }
            if end == settings.range.end { break; }
            paragraph_index += 1;
        }
        if (settings.range.end == settings.range.start || source.text().char_at(settings.range.end.wrapping_sub(1))? == 10)
            && self.line_count()? < self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).maximum_lines {
            let mut measured = MeasuredParagraph::obtain()?;
            measured.build_for_bidi(Some(source.clone()), TextRange { start: settings.range.end, end: settings.range.end }, settings.direction)?;
            let fm = {
                let paint = settings.paint.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let handle = paint.lock().unwrap_or_else(std::sync::PoisonError::into_inner).paint.as_native_handle();
                crate::native_graphics_paint::font_metrics_int(handle, None)
            };
            *settings.metrics.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = fm;
            self.output_line(&settings, source, &measured, (&[], &[]), output::Line {
                range: TextRange { start: settings.range.end, end: settings.range.end },
                above: fm.ascent, below: fm.descent, top: fm.top, bottom: fm.bottom, vertical,
                has_tab: false, hyphen: 0, multiply, width_start: settings.range.start,
                text_width: 0.0, more_chars: false }, [include_pad, track_pad])?;
            // The original final buildForBidi is not returned to the pool.
        }
        Ok(())
    }
}
fn base_hyphenation(frequency: i32) -> i32 { match frequency { 2 | 4 => 2, 1 | 3 => 1, _ => 0 } }
fn cache_value(values: &crate::native_text_layout::auto_grow::PrimitiveArray<i32>, index: usize) -> Result<i32, CallbackFailure> {
    let (length, value) = {
        let values = values.elements(); (values.len(), values.get(index).copied())
    };
    value.ok_or_else(|| array_index_error(length, index as i32))
}
