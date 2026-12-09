// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! TextLine's original text/replacement/decorations draws. A line's language
//! arguments retain the same source/char array, never a text-content snapshot.
use super::{Decoration, Run, TextLine, merge};
use crate::native_graphics_paint::{FontMetricsInt, FontMetricsIntReference};
use native_handler_runtime::CallbackFailure;
use crate::native_render_node::canvas::DrawingCanvas;
use crate::native_spannable::{SpanLease, TextRange};
use crate::native_text_paint::TextPaint;

impl TextLine {
    pub(super) unsafe fn handle_replacement(&mut self, run: &mut Run<'_>, replacement: &SpanLease,
        range: TextRange, need_width: bool) -> Result<f32, CallbackFailure> {
        let text = self.text.clone();
        let text = text.as_ref().map(|text| text.text().as_style_text());
        let absolute = [self.start.wrapping_add(range.start), self.start.wrapping_add(range.end)];
        let mut width = 0.0;
        if need_width || (run.canvas.is_some() && run.rtl) {
            let previous = run.metrics.map(|metrics| metrics.with_fields(|metrics| *metrics));
            width = replacement.call(|span| span.replacement_span().expect("actual replacement facet")
                .size(&mut self.work_paint.paint, text, absolute, run.metrics))? as f32;
            if let (Some(metrics), Some(previous)) = (run.metrics, previous) {
                metrics.with_fields(|metrics| merge(metrics, previous));
            }
        }
        if let Some(canvas) = run.canvas {
            let x = if run.rtl { run.x - width } else { run.x };
            replacement.call(|span| span.replacement_span().expect("actual replacement facet")
                .draw(canvas, text, absolute, x, run.vertical, &mut self.work_paint.paint))?;
        }
        Ok(if run.rtl { -width } else { width })
    }
    pub(super) unsafe fn handle_work_text(&mut self, run: &mut Run<'_>, range: TextRange,
        context: TextRange, offset: i32, decorations: Option<&[Decoration]>)
        -> Result<f32, CallbackFailure> {
        // Same original Paint allocation is borrowed, not cloned. Temporarily
        // borrow the disjoint line arguments so no field monitor crosses calls.
        let input = Input { text: self.text.clone(), chars: self.chars.clone(),
            computed: self.computed.clone(),
            array: self.chars_valid, start: self.start, justify: self.justifying,
            word_spacing: self.added_width, fallback: self.use_fallback_extent };
        handle_text(&input, &mut self.work_paint, run, range, context, offset, decorations)
    }
    pub(super) unsafe fn handle_active_text(&mut self, run: &mut Run<'_>, range: TextRange,
        context: TextRange, offset: i32, need_width: bool, advances_index: i32)
        -> Result<f32, CallbackFailure> {
        let input = Input { text: self.text.clone(), chars: self.chars.clone(),
            computed: self.computed.clone(),
            array: self.chars_valid, start: self.start, justify: self.justifying,
            word_spacing: self.added_width, fallback: self.use_fallback_extent };
        let mut local = Run { start: run.start, measure_limit: run.measure_limit, limit: run.limit,
            rtl: run.rtl, canvas: run.canvas, x: run.x, vertical: run.vertical,
            metrics: run.metrics, need_width, advances: run.advances.as_deref_mut(), advances_index };
        handle_text(&input, &mut self.active_paint, &mut local, range, context, offset, Some(&self.decorations))
    }
}

/// Borrowed original fields evaluated for one TextLine call. Both Arc members
/// are aliases of the SAME original allocations; no String conversion occurs.
pub(super) struct Input {
    pub(super) text: Option<crate::native_spannable::TextRef>,
    pub(super) chars: Option<std::sync::Arc<crate::native_measured_text::CharArray>>,
    computed: Option<crate::native_spannable::TextRef>,
    pub(super) array: bool, pub(super) start: i32,
    justify: bool, word_spacing: f32, fallback: bool,
}
struct Advance<'a> {
    range: TextRange, context: TextRange, rtl: bool, offset: i32,
    advances: Option<&'a mut [f32]>, advances_index: i32,
}
unsafe fn handle_text(input: &Input, paint: &mut TextPaint, run: &mut Run<'_>,
    range: TextRange, context: TextRange, offset: i32, decorations: Option<&[Decoration]>)
    -> Result<f32, CallbackFailure> {
    if input.justify { crate::native_graphics_paint::set_word_spacing(paint.paint.as_native_handle(), input.word_spacing); }
    if let Some(metrics) = run.metrics {
        let current = crate::native_graphics_paint::font_metrics_int(paint.paint.as_native_handle(), None);
        metrics.with_fields(|metrics| merge(metrics, current));
    }
    if range.start == range.end { return Ok(0.0); }
    let count = decorations.map_or(0, <[Decoration]>::len);
    let mut width = 0.0;
    if run.need_width || (run.canvas.is_some() && (paint.background_color != 0 || count != 0 || run.rtl)) {
        width = input.advance(paint, Advance { range, context, rtl: run.rtl, offset,
            advances: run.advances.as_deref_mut(), advances_index: run.advances_index })?;
    }
    let (left, right) = if run.rtl { (run.x - width, run.x) } else { (run.x, run.x + width) };
    if input.fallback {
        if let Some(metrics) = run.metrics {
            let previous = metrics.with_fields(|metrics| *metrics);
            input.font_metrics(paint, range, context, run.rtl, metrics)?;
            metrics.with_fields(|metrics| merge(metrics, previous));
        }
    }
    if let Some(canvas) = run.canvas {
        if paint.background_color != 0 {
            let color = paint.paint.color();
            let style = crate::native_graphics_paint::style(paint.paint.as_borrowed_native_handle());
            paint.paint.set_color(paint.background_color);
            crate::native_graphics_paint::set_style(paint.paint.as_native_handle(), 0);
            canvas.draw_rect_with_owner_paint(left, run.vertical[0] as f32, right, run.vertical[2] as f32,
                paint.paint.as_native_handle())?;
            // Original restoration is normal-only; draw failure retains prefix.
            crate::native_graphics_paint::set_style(paint.paint.as_native_handle(), style);
            paint.paint.set_color(color);
        }
        input.draw(canvas, paint, range, context, run.rtl,
            [left, run.vertical[1].wrapping_add(paint.baseline_shift) as f32])?;
        if let Some(decorations) = decorations {
            for decoration in decorations {
                let start = decoration.range.start.max(range.start);
                let end = decoration.range.end.min(offset);
                let begin = input.advance(paint, Advance { range, context, rtl: run.rtl, offset: start,
                    advances: None, advances_index: 0 })?;
                let finish = input.advance(paint, Advance { range, context, rtl: run.rtl, offset: end,
                    advances: None, advances_index: 0 })?;
                let horizontal = if run.rtl { [right - finish, right - begin] } else { [left + begin, left + finish] };
                if decoration.color != 0 {
                    let position = crate::native_graphics_paint::underline_position(paint.paint.as_native_handle());
                    stroke(paint, canvas, decoration.color, position, decoration.thickness, horizontal, run.vertical[1] as f32)?;
                }
                if decoration.underline {
                    let thickness = stroke_thickness(crate::native_graphics_paint::underline_thickness(paint.paint.as_native_handle()));
                    let color = paint.paint.color();
                    let position = crate::native_graphics_paint::underline_position(paint.paint.as_native_handle());
                    stroke(paint, canvas, color, position, thickness, horizontal, run.vertical[1] as f32)?;
                }
                if decoration.strike {
                    let thickness = stroke_thickness(crate::native_graphics_paint::strike_through_thickness(paint.paint.as_borrowed_native_handle()));
                    let color = paint.paint.color();
                    let position = crate::native_graphics_paint::strike_through_position(paint.paint.as_borrowed_native_handle());
                    stroke(paint, canvas, color, position, thickness, horizontal, run.vertical[1] as f32)?;
                }
            }
        }
    }
    Ok(if run.rtl { -width } else { width })
}
unsafe fn stroke(paint: &mut TextPaint, canvas: &DrawingCanvas<'_>, color: u32,
    position: f32, thickness: f32, horizontal: [f32; 2], baseline: f32)
    -> Result<(), CallbackFailure> {
    let top = baseline + paint.baseline_shift as f32 + position;
    let previous_color = paint.paint.color();
    let previous_style = crate::native_graphics_paint::style(paint.paint.as_borrowed_native_handle());
    let previous_aa = crate::native_graphics_paint::flags(paint.paint.as_borrowed_native_handle()) & 1 != 0;
    crate::native_graphics_paint::set_style(paint.paint.as_native_handle(), 0);
    let flags = crate::native_graphics_paint::flags(paint.paint.as_borrowed_native_handle());
    crate::native_graphics_paint::set_flags(paint.paint.as_native_handle(), flags | 1);
    paint.paint.set_color(color);
    canvas.draw_rect_with_owner_paint(horizontal[0], top, horizontal[1], top + thickness, paint.paint.as_native_handle())?;
    crate::native_graphics_paint::set_style(paint.paint.as_native_handle(), previous_style);
    paint.paint.set_color(previous_color);
    let flags = crate::native_graphics_paint::flags(paint.paint.as_borrowed_native_handle());
    crate::native_graphics_paint::set_flags(paint.paint.as_native_handle(), if previous_aa { flags | 1 } else { flags & !1 });
    Ok(())
}
fn stroke_thickness(value: f32) -> f32 {
    // Math.max(value, 1.0f) propagates its first NaN; Rust f32::max does not.
    if value.is_nan() || value >= 1.0 { value } else { 1.0 }
}

impl Input {
    unsafe fn sequence_advance(&self, paint: &mut TextPaint, request: Advance<'_>)
        -> Result<f32, CallbackFailure> {
        let source = self.text.as_ref().map(|text| crate::native_spannable::PaintTextBorrow::new(text.text()));
        let source = source.as_ref().map(|source| source as &dyn crate::native_graphics_paint::PaintText);
        crate::native_graphics_paint::sequence_run_character_advance(&mut paint.paint,
            crate::native_graphics_paint::SequenceAdvance { text: source,
                run: [self.start.wrapping_add(request.range.start), self.start.wrapping_add(request.range.end)],
                context: [self.start.wrapping_add(request.context.start), self.start.wrapping_add(request.context.end)],
                rtl: request.rtl, offset: self.start.wrapping_add(request.offset),
                advances: request.advances, advances_index: request.advances_index })
    }
    unsafe fn sequence_font_metrics(&self, paint: &mut TextPaint, range: TextRange,
        context: TextRange, rtl: bool, output: &FontMetricsIntReference) -> Result<(), CallbackFailure> {
        let source = self.text.as_ref().map(|text| crate::native_spannable::PaintTextBorrow::new(text.text()));
        let source = source.as_ref().map(|source| source as &dyn crate::native_graphics_paint::PaintText);
        crate::native_graphics_paint::sequence_font_metrics_int(&mut paint.paint,
            crate::native_graphics_paint::SequenceMetrics { text: source,
                run: [self.start.wrapping_add(range.start), range.end.wrapping_sub(range.start)],
                context: [self.start.wrapping_add(context.start), context.end.wrapping_sub(context.start)], rtl }, Some(output))
    }
    unsafe fn advance(&self, paint: &mut TextPaint, request: Advance<'_>) -> Result<f32, CallbackFailure> {
        if !self.array {
            if let Some(computed) = self.computed.as_ref().filter(|_| request.advances.is_none()) {
                return computed.text().as_any().downcast_ref::<crate::native_text_layout::precomputed::PrecomputedText>()
                    .expect("actual mComputed").width(TextRange {
                        start: self.start.wrapping_add(request.range.start),
                        end: self.start.wrapping_add(request.range.end),
                    });
            }
            return self.sequence_advance(paint, request);
        }
        let chars = self.chars.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let elements = chars.elements();
        let result = crate::native_graphics_paint::run_character_advance(paint.paint.as_native_handle(),
            crate::native_graphics_paint::TextRunCharacterAdvance { chars: Some(&elements),
                run: [request.range.start, request.range.end], context: [request.context.start, request.context.end],
                rtl: request.rtl, offset: request.offset, advances: request.advances,
                advances_index: request.advances_index });
        drop(elements);
        result
    }
    unsafe fn font_metrics(&self, paint: &mut TextPaint, range: TextRange, context: TextRange,
        rtl: bool, metrics: &FontMetricsIntReference) -> Result<(), CallbackFailure> {
        if !self.array {
            if let Some(computed) = self.computed.as_ref() {
                return computed.text().as_any().downcast_ref::<crate::native_text_layout::precomputed::PrecomputedText>()
                    .expect("actual mComputed").font_metrics(TextRange {
                        start: self.start.wrapping_add(range.start),
                        end: self.start.wrapping_add(range.end),
                    }, Some(metrics));
            }
            return self.sequence_font_metrics(paint, range, context, rtl, metrics);
        }
        let chars = self.chars.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let elements = chars.elements();
        // This original char[] native leaf overwrites all five fields only on
        // success and has no callbacks. Prepare its return fields without
        // nesting the shared character and inherited FMI monitors.
        let mut fields = FontMetricsInt::default();
        let result = crate::native_graphics_paint::text_run_font_metrics_int(paint.paint.as_native_handle(),
            crate::native_graphics_paint::TextRunMetrics { chars: Some(&elements),
                run: [range.start, range.end.wrapping_sub(range.start)],
                context: [context.start, context.end.wrapping_sub(context.start)], rtl }, Some(&mut fields));
        drop(elements);
        result?;
        metrics.with_fields(|metrics| *metrics = fields);
        Ok(())
    }
    unsafe fn draw(&self, canvas: &DrawingCanvas<'_>, paint: &mut TextPaint,
        range: TextRange, context: TextRange, rtl: bool, position: [f32; 2]) -> Result<(), CallbackFailure> {
        if self.array {
            let chars = self.chars.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let length = chars.elements().len() as i32;
            return crate::native_canvas::text::draw_array_with(canvas, length,
                [range.start, range.end.wrapping_sub(range.start), context.start, context.end.wrapping_sub(context.start)],
                position, Some(rtl), Some(&mut paint.paint), &mut |draw| {
                    let elements = chars.elements(); draw(&elements)
                });
        }
        let text = self.text.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.text();
        let range = [self.start.wrapping_add(range.start), self.start.wrapping_add(range.end)];
        let context = [self.start.wrapping_add(context.start), self.start.wrapping_add(context.end)];
        let copy = |start, end, destination: &crate::native_spannable::CharacterArray|
            text.get_chars_into(TextRange { start, end }, destination, 0);
        // Original built-in String/SpannedString/SpannableString class branch.
        // All return their same original immutable String, not a new snapshot.
        let immutable = text.as_any().is::<crate::native_spannable::PlainText>()
            || text.as_any().is::<crate::native_spannable::SpannedString>()
            || text.as_any().is::<crate::native_spannable::SpannableString>();
        let string = if immutable { Some(text.string_value()?) } else { None };
        let argument = match &string {
            Some(string) => crate::native_canvas::text::CanvasText::Utf16(string),
            None => match text.graphics_operations() {
                Some(operations) => crate::native_canvas::text::CanvasText::Graphics { length: text.len()?, operations },
                None => match text.precomputed_text() {
                    Some(precomputed) => crate::native_canvas::text::CanvasText::Precomputed { length: text.len()?, copy: &copy, text: precomputed },
                    None => crate::native_canvas::text::CanvasText::Copy { length: text.len()?, copy: &copy },
                },
            },
        };
        crate::native_canvas::text::draw_text_run_argument(canvas, Some(&argument), range, context, position, rtl, Some(&mut paint.paint))
    }
}

impl TextLine {
    unsafe fn sequence_cursor(&mut self, context: TextRange, rtl: bool, offset: i32, option: i32)
        -> Result<i32, CallbackFailure> {
        let source = self.text.as_ref().map(|text| crate::native_spannable::PaintTextBorrow::new(text.text()));
        let source = source.as_ref().map(|source| source as &dyn crate::native_graphics_paint::PaintText);
        crate::native_graphics_paint::sequence_text_run_cursor(&mut self.work_paint.paint, source,
            crate::native_graphics_paint::SequenceCursor { context: [self.start.wrapping_add(context.start),
                self.start.wrapping_add(context.end)], rtl, offset: self.start.wrapping_add(offset), option })
            .map(|offset| offset.wrapping_sub(self.start))
    }
    pub(super) unsafe fn run_cursor(&mut self, context: TextRange, rtl: bool, offset: i32, option: i32)
        -> Result<i32, CallbackFailure> {
        if !self.chars_valid { return self.sequence_cursor(context, rtl, offset, option); }
        let chars = self.chars.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let elements = chars.elements();
        let result = crate::native_graphics_paint::text_run_cursor(self.work_paint.paint.as_native_handle(),
            crate::native_graphics_paint::TextRunCursor { chars: Some(&elements),
                context: [context.start, context.end.wrapping_sub(context.start)], rtl, offset, option });
        drop(elements);
        result
    }
}
