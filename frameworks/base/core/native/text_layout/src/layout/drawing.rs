// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Layout.drawText/drawBackground. Paragraph callbacks receive the
//! actual shared Paint allocation, with no native monitor across user code.
use super::{LayoutRead, Layout, Set, TextLine, TabStops, Alignment, CallbackFailure,
    TextRange, TextRef, SpanKind, SpanLease, Arc, Mutex, required_text,
    paragraph_spans, visible_end, extent, copy_work_paint, configure_hyphens,
    justification_required};
use crate::native_render_node::canvas::DrawingCanvas;
use crate::native_text_paint::TextPaintReference;
use crate::native_text_style_interfaces::{LeadingMarginDraw, LineBackgroundDraw};

// Original Layout.sTempRect monitor, shared by actual Layout subclasses.
static TEMP_RECT: Mutex<[i32; 4]> = Mutex::new([0; 4]);

pub(super) unsafe fn line_range_for_draw<L: Layout + ?Sized>(layout: &L,
    canvas: &DrawingCanvas<'_>) -> Result<[i32; 2], CallbackFailure> {
    let (top, bottom) = {
        let mut rect = TEMP_RECT.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !canvas.get_clip_bounds(&mut rect)? { return Ok([0, -1]); }
        (rect[1], rect[3])
    };
    let top = top.max(0);
    let bottom = layout.line_top(layout.line_count()?)?.min(bottom);
    if top >= bottom { return Ok([0, -1]); }
    Ok([layout.line_for_vertical(top)?, layout.line_for_vertical(bottom)?])
}

pub(super) unsafe fn draw_text(layout: &LayoutRead<'_>,
    canvas: &DrawingCanvas<'_>, range: [i32; 2]) -> Result<(), CallbackFailure> {
    let [first, last] = range;
    let mut previous_bottom = layout.line_top(first)?;
    let mut previous_end = layout.line_start(first)?;
    let mut spans: Vec<SpanLease> = Vec::new();
    let mut span_end = 0;
    let paint = layout.work_paint();
    copy_work_paint(layout, &paint)?;
    let source = layout.resident_text();
    let mut alignment = layout.alignment();
    let mut tabs: Option<Arc<TabStops>> = None;
    let mut tabs_initialized = false;
    let mut text_line = TextLine::obtain()?;
    let paint_reference = TextPaintReference::from_shared(paint.clone());
    {
        let mut line = first;
        while line <= last {
            let start = previous_end;
            previous_end = layout.line_start(line.wrapping_add(1))?;
            let justify = justification_required(layout, line)?;
            let end = visible_end(layout, line, start, previous_end)?;
            configure_hyphens(layout, &paint, line)?;
            let top = previous_bottom;
            let bottom = layout.line_top(line.wrapping_add(1))?;
            previous_bottom = bottom;
            let baseline = bottom.wrapping_sub(layout.line_descent(line)?);
            let direction = layout.paragraph_direction(line)?;
            let mut left = 0_i32;
            let mut right = layout.width();
            if layout.is_spanned_text() {
                let text = source.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.text();
                let spanned = text.spanned().expect("actual mSpannedText");
                let text_length = text.len()?;
                let first_paragraph_line = start == 0 || text.char_at(start.wrapping_sub(1))? == 10;
                if start >= span_end && (line == first || first_paragraph_line) {
                    span_end = spanned.next_span_transition(start, text_length, Some(SpanKind::ParagraphStyle))?;
                    spans = paragraph_spans(text, TextRange { start, end: span_end }, SpanKind::ParagraphStyle)?;
                    alignment = layout.alignment();
                    for span in spans.iter().rev() {
                        if let Some(alignment_span) = span.span().object().alignment_span() {
                            alignment = span.call(|_| alignment_span.alignment())?;
                            break;
                        }
                    }
                    tabs_initialized = false;
                }
                let mut first_margin = first_paragraph_line;
                for span in &spans {
                    if let Some(margin) = span.span().object().leading_margin_span().filter(|margin| margin.is_span2()) {
                        let count = span.call(|_| margin.leading_margin_line_count())?.expect("actual Span2 int");
                        let start_line = layout.line_for_offset(spanned.span_start(span.span())?)?;
                        if line < start_line.wrapping_add(count) { first_margin = true; break; }
                    }
                }
                for span in &spans {
                    if let Some(margin) = span.span().object().leading_margin_span() {
                        let horizontal = if direction == -1 { right } else { left };
                        span.call(|_| margin.draw_leading_margin(canvas, Some(&paint_reference), LeadingMarginDraw {
                            horizontal: [horizontal, direction], vertical: [top, baseline, bottom],
                            text: text.as_style_text(), range: [start, end], first: first_paragraph_line,
                            layout: Some(layout.style_layout()),
                        }))?;
                        let width = span.call(|_| margin.leading_margin(first_margin))?;
                        if direction == -1 { right = right.wrapping_sub(width); }
                        else { left = left.wrapping_add(width); }
                    }
                }
            }
            let has_tabs = layout.line_contains_tab(line)?;
            if has_tabs && !tabs_initialized {
                match tabs.as_ref() {
                    Some(tabs) => tabs.reset(20.0, Some(&spans))?,
                    None => tabs = Some(Arc::new(TabStops::new(20.0, Some(&spans))?)),
                }
                tabs_initialized = true;
            }
            let alignment = match alignment {
                Some(Alignment::Left) => Some(if direction == 1 { Alignment::Normal } else { Alignment::Opposite }),
                Some(Alignment::Right) => Some(if direction == 1 { Alignment::Opposite } else { Alignment::Normal }),
                alignment => alignment,
            };
            let indent;
            let x;
            if alignment == Some(Alignment::Normal) {
                if direction == 1 {
                    indent = layout.indent_adjust(line, Alignment::Left)?;
                    x = left.wrapping_add(indent);
                } else {
                    indent = layout.indent_adjust(line, Alignment::Right)?.wrapping_neg();
                    x = right.wrapping_sub(indent);
                }
            } else {
                let maximum = extent(layout, line, false, Some(tabs.clone()))? as i32;
                if alignment == Some(Alignment::Opposite) {
                    if direction == 1 {
                        indent = layout.indent_adjust(line, Alignment::Right)?.wrapping_neg();
                        x = right.wrapping_sub(maximum).wrapping_sub(indent);
                    } else {
                        indent = layout.indent_adjust(line, Alignment::Left)?;
                        x = left.wrapping_sub(maximum).wrapping_add(indent);
                    }
                } else {
                    indent = layout.indent_adjust(line, Alignment::Center)?;
                    x = (right.wrapping_add(left).wrapping_sub(maximum & !1) >> 1).wrapping_add(indent);
                }
            }
            let directions = layout.line_directions(line)?;
            let all_ltr = directions.as_ref().map_or(false, |directions|
                Arc::ptr_eq(directions, &super::android_bidi::all_ltr()));
            if all_ltr && !layout.is_spanned_text() && !has_tabs && !justify {
                draw_plain(canvas, source.as_ref(), [start, end], [x as f32, baseline as f32], &paint_reference)?;
            } else {
                text_line.set(Set { paint: Some(paint.clone()), text: source.clone(),
                    range: TextRange { start, end }, direction, directions, has_tabs, tabs: tabs.clone(),
                    ellipsis: TextRange { start: layout.ellipsis_start(line)?,
                        end: layout.ellipsis_start(line)?.wrapping_add(layout.ellipsis_count(line)?) },
                    fallback: layout.fallback_line_spacing_enabled()? })?;
                if justify { text_line.justify(right.wrapping_sub(left).wrapping_sub(indent) as f32)?; }
                text_line.draw(canvas, x as f32, [top, baseline, bottom])?;
            }
            line = line.wrapping_add(1);
        }
    }
    // AOSP has no finally here: a virtual/native failure does not recycle tl.
    TextLine::recycle(text_line);
    Ok(())
}

unsafe fn draw_plain(canvas: &DrawingCanvas<'_>, source: Option<&TextRef>,
    range: [i32; 2], position: [f32; 2], paint: &TextPaintReference) -> Result<(), CallbackFailure> {
    let text = source.ok_or_else(native_throwable_sdk::null_pointer_failure)?.text();
    let copy = |start, end, destination: &crate::native_spannable::CharacterArray|
        text.get_chars_into(TextRange { start, end }, destination, 0);
    let immutable = text.as_any().is::<crate::native_spannable::PlainText>()
        || text.as_any().is::<crate::native_spannable::SpannedString>()
        || text.as_any().is::<crate::native_spannable::SpannableString>();
    let string = if immutable { Some(text.string_value()?) } else { None };
    let argument = match &string {
        Some(string) => crate::native_canvas::text::CanvasText::Utf16(string),
        None => match text.graphics_operations() {
            Some(operations) => crate::native_canvas::text::CanvasText::Graphics { length: text.len()?, operations },
            None => crate::native_canvas::text::CanvasText::Copy { length: text.len()?, copy: &copy },
        },
    };
    crate::native_canvas::text::draw_text_argument_with_owner_paint(canvas, Some(&argument), range, position, paint.paint_handle())
}

pub(super) unsafe fn draw_background(layout: &LayoutRead<'_>,
    canvas: &DrawingCanvas<'_>, range: [i32; 2]) -> Result<(), CallbackFailure> {
    if !layout.is_spanned_text() { return Ok(()); }
    let cache = layout.line_background_spans();
    let text = required_text(layout)?;
    let mut _roots = Vec::new();
    let mut spans: Vec<Option<crate::native_spannable::Span>> = Vec::new();
    let mut _draw_roots = Vec::new();
    let spanned = text.text().spanned().expect("actual mSpannedText");
    let text_length = text.text().len()?;
    _roots = cache.init(spanned, TextRange { start: 0, end: text_length })?;
    if cache.number_of_spans() > 0 {
        let [first, last] = range;
        let mut previous_bottom = layout.line_top(first)?;
        let mut previous_end = layout.line_start(first)?;
        let mut spans_length = 0;
        let paint = layout.paint();
        let mut span_end = 0;
        let width = layout.width();
        let mut line = first;
        while line <= last {
            let start = previous_end;
            let end = layout.line_start(line.wrapping_add(1))?;
            previous_end = end;
            let top = previous_bottom;
            let bottom = layout.line_top(line.wrapping_add(1))?;
            previous_bottom = bottom;
            let baseline = bottom.wrapping_sub(layout.line_descent(line)?);
            if end >= span_end {
                span_end = cache.next_transition(start, text_length)?;
                spans_length = 0;
                if start != end || start == 0 {
                    let mut index = 0;
                    while index < cache.number_of_spans() {
                        if cache.start(index)? < end && cache.end(index)? > start {
                            append_span(&mut spans, spans_length, cache.span(index)?)?;
                            spans_length += 1;
                        }
                        index += 1;
                    }
                }
                // Java's whole local spans array, including unused stale
                // entries, retains every target through subsequent calls.
                // Root the full replacement array before invoking any one
                // callback; never consume the leases target by target.
                _draw_roots = rooted_array(&spans)?;
            }
            let paint = paint.as_ref().map(|paint| TextPaintReference::from_shared(paint.clone()));
            for span in &spans[..spans_length] {
                let span = span.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let root = span.rooted()?;
                root.call(|object| object.line_background_span().expect("actual LineBackgroundSpan")
                    .draw_background(canvas, paint.as_ref(), LineBackgroundDraw {
                        horizontal: [0, width], vertical: [top, baseline, bottom],
                        text: text.text().as_style_text(), range: [start, end], line_number: line,
                    }))?;
            }
            line = line.wrapping_add(1);
        }
    }
    // Original normal-only recycle. Callback failure leaves cache prefix.
    cache.recycle();
    Ok(())
}

fn rooted_array(array: &[Option<crate::native_spannable::Span>]) -> Result<Vec<SpanLease>, CallbackFailure> {
    let mut result = Vec::new();
    result.try_reserve_exact(array.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    for span in array.iter().flatten() {
        match span.rooted() {
            Ok(root) => result.push(root),
            Err(error) => return Err(error),
        }
    }
    Ok(result)
}

fn append_span(array: &mut Vec<Option<crate::native_spannable::Span>>, index: usize,
    span: Option<crate::native_spannable::Span>) -> Result<(), CallbackFailure> {
    if index.wrapping_add(1) > array.len() {
        let length = if index <= 4 { 8 } else { index.wrapping_mul(2) };
        let mut grown = Vec::new();
        grown.try_reserve_exact(length).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        grown.resize(length, None);
        grown[..index].clone_from_slice(&array[..index]);
        *array = grown;
    }
    array[index] = span;
    Ok(())
}
