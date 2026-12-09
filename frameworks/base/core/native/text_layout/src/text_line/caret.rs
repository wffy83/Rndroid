// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original TextLine visual-run caret resolution, with logical cluster queries
//! delegated to the same Paint/GraphemeBreak and actual ReplacementSpan runs.
use super::TextLine;
use native_handler_runtime::CallbackFailure;
use crate::native_spannable::{SpanKind, TextRange};

impl TextLine {
    pub(in crate::native_text_layout) unsafe fn offset_to_left_right_of(&mut self, cursor: i32, left: bool)
        -> Result<i32, CallbackFailure> {
        let directions = self.directions()?;
        let runs = directions.runs();
        let line_end = self.length;
        let paragraph_rtl = self.direction == -1;
        let mut run_index = 0_i32;
        let mut run_level = 0;
        let mut run_start = 0;
        let mut run_limit = line_end;
        let mut next_caret = -1;
        let mut trailing = false;
        if cursor == 0 { run_index = -2; }
        else if cursor == line_end { run_index = runs.len() as i32; }
        else {
            while run_index < runs.len() as i32 {
                run_start = runs[run_index as usize];
                if cursor >= run_start {
                    run_limit = run_start.wrapping_add(runs[run_index as usize + 1] & 0x03ff_ffff).min(line_end);
                    if cursor < run_limit {
                        run_level = ((runs[run_index as usize + 1] as u32 >> 26) & 0x3f) as i32;
                        if cursor == run_start {
                            let position = cursor.wrapping_sub(1);
                            for previous in (0..runs.len()).step_by(2) {
                                let start = runs[previous];
                                if position < start { continue; }
                                let limit = start.wrapping_add(runs[previous + 1] & 0x03ff_ffff).min(line_end);
                                if position >= limit { continue; }
                                let level = ((runs[previous + 1] as u32 >> 26) & 0x3f) as i32;
                                if level < run_level {
                                    run_index = previous as i32; run_level = level;
                                    run_start = start; run_limit = limit; trailing = true; break;
                                }
                            }
                        }
                        break;
                    }
                }
                run_index += 2;
            }
            if run_index != runs.len() as i32 {
                let rtl = run_level & 1 != 0;
                let advance = left == rtl;
                if cursor != (if advance { run_limit } else { run_start }) || advance != trailing {
                    next_caret = self.offset_before_after(run_index, TextRange { start: run_start, end: run_limit },
                        rtl, cursor, advance)?;
                    if next_caret != (if advance { run_limit } else { run_start }) { return Ok(next_caret); }
                }
            }
        }
        loop {
            let mut advance = left == paragraph_rtl;
            let other = run_index.wrapping_add(if advance { 2 } else { -2 });
            if other >= 0 && other < runs.len() as i32 {
                let start = runs[other as usize];
                let limit = start.wrapping_add(runs[other as usize + 1] & 0x03ff_ffff).min(line_end);
                let level = ((runs[other as usize + 1] as u32 >> 26) & 0x3f) as i32;
                let rtl = level & 1 != 0;
                advance = left == rtl;
                if next_caret == -1 {
                    next_caret = self.offset_before_after(other, TextRange { start, end: limit }, rtl,
                        if advance { start } else { limit }, advance)?;
                    if next_caret == (if advance { limit } else { start }) {
                        run_index = other; run_level = level; continue;
                    }
                    break;
                }
                if level < run_level { next_caret = if advance { start } else { limit }; }
                break;
            }
            if next_caret == -1 {
                next_caret = if advance { self.length.wrapping_add(1) } else { -1 }; break;
            }
            if next_caret <= line_end { next_caret = if advance { line_end } else { 0 }; }
            break;
        }
        Ok(next_caret)
    }
    unsafe fn offset_before_after(&mut self, run_index: i32, run: TextRange,
        rtl: bool, offset: i32, after: bool) -> Result<i32, CallbackFailure> {
        if run_index < 0 || offset == if after { self.length } else { 0 } {
            let absolute = offset.wrapping_add(self.start);
            let result = if after { crate::native_text_utils::offset_after(Some(self.text()?), absolute)? }
                else { crate::native_text_utils::offset_before(Some(self.text()?), absolute)? };
            return Ok(result.wrapping_sub(self.start));
        }
        self.copy_base_paint()?;
        if self.justifying { crate::native_graphics_paint::set_word_spacing(self.work_paint.paint.as_native_handle(), self.added_width); }
        let mut span_start = run.start;
        let mut span_limit = run.end;
        let text = self.spanned.clone();
        if let Some(spanned) = text.as_ref().filter(|_| run.start != run.end)
            .and_then(|text| text.text().spanned()) {
            let target = if after { offset.wrapping_add(1) } else { offset };
            let limit = self.start.wrapping_add(run.end);
            loop {
                span_limit = spanned.next_span_transition(self.start.wrapping_add(span_start), limit,
                    Some(SpanKind::MetricAffecting))?.wrapping_sub(self.start);
                if span_limit >= target { break; }
                span_start = span_limit;
            }
            let spans = spanned.get_spans_rooted(TextRange { start: self.start.wrapping_add(span_start),
                end: self.start.wrapping_add(span_limit) }, Some(SpanKind::MetricAffecting), true)?;
            let result: Result<Option<i32>, CallbackFailure> = (|| {
                let mut replacement = false;
                // removeEmptySpans' endpoint queries precede every style
                // callback; retain the entire original array during both passes.
                let mut selected = Vec::new();
                selected.try_reserve_exact(spans.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                for span in &spans {
                    if spanned.span_start(span.span())? != spanned.span_end(span.span())? { selected.push(span); }
                }
                for span in &selected {
                    if span.span().object().replacement_span().is_some() { replacement = true; }
                    else { span.call(|span| span.metric_affecting_span().expect("actual metric facet")
                        .update_measure_state(&mut self.work_paint))?; }
                }
                if replacement { return Ok(Some(if after { span_limit } else { span_start })); }
                Ok(None)
            })();
            match result {
                Ok(Some(offset)) => return Ok(offset), Ok(None) => {},
                Err(error) => return Err(error),
            }
        }
        self.run_cursor(TextRange { start: span_start, end: span_limit }, rtl, offset, if after { 0 } else { 2 })
    }
}
