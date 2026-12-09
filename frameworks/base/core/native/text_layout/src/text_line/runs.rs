// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! TextLine.handleRun metric boundaries, character runs and decorations.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{Decoration, Run, TextLine};
use native_handler_runtime::CallbackFailure;
use crate::native_spannable::{SpanLease, TextRange};
use std::sync::Arc;

impl TextLine {
    pub(super) unsafe fn handle_run(&mut self, mut run: Run<'_>) -> Result<f32, CallbackFailure> {
        if run.measure_limit < run.start || run.measure_limit > run.limit {
            return Err(native_throwable_sdk::index_out_of_bounds_message(Some(&format!(
                "measureLimit ({}) is out of start ({}) and limit ({}) bounds",
                run.measure_limit, run.start, run.limit).to_utf16_vec())));
        }
        if run.advances.as_ref().map_or(false, |advances|
            (advances.len() as i32).wrapping_sub(run.advances_index) < run.measure_limit.wrapping_sub(run.start)) {
            return Err(native_throwable_sdk::index_out_of_bounds_message(Some(
                &"advances doesn't have enough space to receive the result".to_utf16_vec())));
        }
        if run.start == run.measure_limit {
            self.copy_base_paint()?;
            if let Some(metrics) = run.metrics {
                let current = crate::native_graphics_paint::font_metrics_int(self.work_paint.paint.as_native_handle(), None);
                metrics.with_fields(|metrics| super::merge(metrics, current));
            }
            return Ok(0.0);
        }
        let text = self.spanned.clone();
        let (metric_roots, character_roots) = match text.as_ref() {
            None => (Vec::new(), Vec::new()),
            Some(text) => {
                let spanned = text.text().spanned().expect("actual Spanned field");
                let range = TextRange { start: self.start.wrapping_add(run.start), end: self.start.wrapping_add(run.limit) };
                let metrics = self.metric_spans.init(spanned, range)?;
                let characters = match self.character_spans.init(spanned, range) {
                    Ok(roots) => roots,
                    Err(error) => return Err(error),
                };
                (metrics, characters)
            }
        };
        let needs_spans = text.is_some()
            && (self.metric_spans.number_of_spans() != 0 || self.character_spans.number_of_spans() != 0);
        if needs_spans { self.handle_spanned_run(&mut run, &metric_roots, &character_roots) }
        else {
            self.copy_base_paint()?;
            self.adjust_work_hyphens(run.start, run.limit);
            let range = TextRange { start: run.start, end: run.limit };
            let offset = run.measure_limit;
            self.handle_work_text(&mut run, range, range, offset, None)
        }
    }
    unsafe fn handle_spanned_run(&mut self, run: &mut Run<'_>, _metric_roots: &[SpanLease],
        _character_roots: &[SpanLease]) -> Result<f32, CallbackFailure> {
        let original_x = run.x;
        let mut start = run.start;
        while start < run.measure_limit {
            self.copy_base_paint()?;
            let next = self.metric_spans.next_transition(self.start.wrapping_add(start), self.start.wrapping_add(run.limit))?
                .wrapping_sub(self.start);
            let measured_end = next.min(run.measure_limit);
            let mut replacement = None;
            for index in 0..self.metric_spans.number_of_spans() {
                if self.metric_spans.start(index)? >= self.start.wrapping_add(measured_end)
                    || self.metric_spans.end(index)? <= self.start.wrapping_add(start) { continue; }
                let inside_ellipsis = self.start.wrapping_add(self.ellipsis.start) <= self.metric_spans.start(index)?
                    && self.metric_spans.end(index)? <= self.start.wrapping_add(self.ellipsis.end);
                let span = self.metric_spans.span(index)?.expect("initialized metric span");
                if span.object().replacement_span().is_some() {
                    replacement = if inside_ellipsis { None } else { Some(span) };
                } else {
                    span.rooted()?.call(|span| span.metric_affecting_span().expect("metric facet")
                        .as_character_style().update_draw_state(&mut self.work_paint))?;
                }
            }
            if let Some(replacement) = replacement {
                let replacement = replacement.rooted()?;
                let need_width = run.need_width || measured_end < run.measure_limit;
                let width = self.handle_replacement(run, &replacement,
                    TextRange { start, end: measured_end }, need_width)?;
                run.x += width;
                if let Some(advances) = run.advances.as_deref_mut() {
                    let index = run.advances_index.wrapping_add(start).wrapping_sub(run.start);
                    store(advances, index, if run.rtl { -width } else { width })?;
                    for at in start.wrapping_add(1)..measured_end {
                        store(advances, run.advances_index.wrapping_add(at).wrapping_sub(run.start), 0.0)?;
                    }
                }
                start = next; continue;
            }
            let base = self.paint.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            self.active_paint.set(&base.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
            let mut active_start = start;
            let mut active_end = measured_end;
            self.decorations.clear();
            let mut at = start;
            while at < measured_end {
                let char_end = self.character_spans.next_transition(self.start.wrapping_add(at), self.start.wrapping_add(next))?
                    .wrapping_sub(self.start);
                let offset = char_end.min(measured_end);
                self.copy_base_paint()?;
                for index in 0..self.character_spans.number_of_spans() {
                    if self.character_spans.start(index)? >= self.start.wrapping_add(offset)
                        || self.character_spans.end(index)? <= self.start.wrapping_add(at) { continue; }
                    let span = self.character_spans.span(index)?.expect("initialized character span");
                    span.rooted()?.call(|span| span.character_style().expect("character facet")
                        .update_draw_state(&mut self.work_paint))?;
                }
                self.extract_decoration();
                if at == start { self.active_paint.set(&self.work_paint); }
                else if !self.attributes_equal()? {
                    self.adjust_active_hyphens(active_start, active_end)?;
                    let need_width = run.need_width || active_end < run.measure_limit;
                    let index = run.advances_index.wrapping_add(active_start).wrapping_sub(run.start);
                    let width = self.handle_active_text(run, TextRange { start: active_start, end: active_end },
                        TextRange { start, end: next }, active_end.min(measured_end), need_width, index)?;
                    run.x += width;
                    active_start = at; self.active_paint.set(&self.work_paint); self.decorations.clear();
                }
                active_end = char_end;
                if self.decoration.has_decoration() {
                    let mut decoration: Decoration = self.decoration.clone();
                    decoration.range = TextRange { start: at, end: char_end };
                    self.decorations.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                    self.decorations.push(decoration);
                }
                at = char_end;
            }
            self.adjust_active_hyphens(active_start, active_end)?;
            let need_width = run.need_width || active_end < run.measure_limit;
            let index = run.advances_index.wrapping_add(active_start).wrapping_sub(run.start);
            let width = self.handle_active_text(run, TextRange { start: active_start, end: active_end },
                TextRange { start, end: next }, active_end.min(measured_end), need_width, index)?;
            run.x += width;
            start = next;
        }
        Ok(run.x - original_x)
    }
    unsafe fn adjust_work_hyphens(&mut self, start: i32, limit: i32) {
        let paint = self.work_paint.paint.as_native_handle();
        let begin = crate::native_graphics_paint::start_hyphen_edit(paint);
        let end = crate::native_graphics_paint::end_hyphen_edit(paint);
        crate::native_graphics_paint::set_hyphen_edits(paint, if start > 0 { 0 } else { begin }, if limit < self.length { 0 } else { end });
    }
    unsafe fn adjust_active_hyphens(&mut self, start: i32, limit: i32) -> Result<(), CallbackFailure> {
        let base = self.paint.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let base = base.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let begin = crate::native_graphics_paint::start_hyphen_edit(base.paint.as_borrowed_native_handle());
        let end = crate::native_graphics_paint::end_hyphen_edit(base.paint.as_borrowed_native_handle());
        crate::native_graphics_paint::set_hyphen_edits(self.active_paint.paint.as_native_handle(),
            if start > 0 { 0 } else { begin }, if limit < self.length { 0 } else { end });
        Ok(())
    }
    unsafe fn extract_decoration(&mut self) {
        let paint = self.work_paint.paint.as_native_handle();
        let mut flags = crate::native_graphics_paint::flags(paint);
        self.decoration.strike = flags & 0x10 != 0;
        if self.decoration.strike { flags &= !0x10; crate::native_graphics_paint::set_flags(paint, flags); }
        self.decoration.underline = flags & 0x8 != 0;
        if self.decoration.underline { flags &= !0x8; crate::native_graphics_paint::set_flags(paint, flags); }
        self.decoration.color = self.work_paint.underline_color;
        self.decoration.thickness = self.work_paint.underline_thickness;
        self.work_paint.underline_color = 0; self.work_paint.underline_thickness = 0.0;
    }
    unsafe fn attributes_equal(&self) -> Result<bool, CallbackFailure> {
        let left = &self.work_paint;
        let right = &self.active_paint;
        let lp = left.paint.as_borrowed_native_handle();
        let rp = right.paint.as_borrowed_native_handle();
        // Original && chain: reference-valued fields compare actual original
        // allocations, NOT equal native peers/modes. No getter below an unequal
        // earlier operand is evaluated and getNativeInstance is never called.
        if !same_optional(crate::native_graphics_paint::color_filter(lp), crate::native_graphics_paint::color_filter(rp),
                |left, right| left.same_instance(right))
            || !same_optional(crate::native_graphics_paint::mask_filter(lp), crate::native_graphics_paint::mask_filter(rp), Arc::ptr_eq)
            || !same_optional(crate::native_graphics_paint::shader(lp), crate::native_graphics_paint::shader(rp), Arc::ptr_eq)
            || !same_optional(crate::native_graphics_paint::typeface_value(lp), crate::native_graphics_paint::typeface_value(rp), Arc::ptr_eq)
            || !same_optional(crate::native_graphics_paint::xfermode(lp), crate::native_graphics_paint::xfermode(rp), Arc::ptr_eq) {
            return Ok(false);
        }
        // Java invokes equals on the LEFT list after reading the RIGHT list;
        // nullable right is false, nullable left throws at that invocation.
        let left_locales = crate::native_graphics_paint::text_locales(lp);
        let right_locales = crate::native_graphics_paint::text_locales(rp);
        let left_locales = left_locales.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if right_locales.as_ref() != Some(&left_locales) { return Ok(false); }
        Ok(crate::native_graphics_paint::font_feature_settings_value(lp) == crate::native_graphics_paint::font_feature_settings_value(rp)
            && crate::native_graphics_paint::font_variation_settings_value(lp) == crate::native_graphics_paint::font_variation_settings_value(rp)
            && crate::native_graphics_paint::shadow_layer(lp).radius == crate::native_graphics_paint::shadow_layer(rp).radius
            && crate::native_graphics_paint::shadow_layer(lp).dx == crate::native_graphics_paint::shadow_layer(rp).dx
            && crate::native_graphics_paint::shadow_layer(lp).dy == crate::native_graphics_paint::shadow_layer(rp).dy
            && crate::native_graphics_paint::shadow_layer(lp).color == crate::native_graphics_paint::shadow_layer(rp).color
            && crate::native_graphics_paint::flags(lp) == crate::native_graphics_paint::flags(rp)
            && crate::native_graphics_paint::hinting(lp) == crate::native_graphics_paint::hinting(rp)
            && crate::native_graphics_paint::style(lp) == crate::native_graphics_paint::style(rp)
            && left.paint.color() == right.paint.color()
            && crate::native_graphics_paint::stroke_width(lp) == crate::native_graphics_paint::stroke_width(rp)
            && crate::native_graphics_paint::stroke_miter(lp) == crate::native_graphics_paint::stroke_miter(rp)
            && crate::native_graphics_paint::stroke_cap(lp) == crate::native_graphics_paint::stroke_cap(rp)
            && crate::native_graphics_paint::stroke_join(lp) == crate::native_graphics_paint::stroke_join(rp)
            && crate::native_graphics_paint::text_align(lp) == crate::native_graphics_paint::text_align(rp)
            && crate::native_graphics_paint::elegant_text_height(lp) == crate::native_graphics_paint::elegant_text_height(rp)
            && left.paint.text_size() == right.paint.text_size()
            && crate::native_graphics_paint::text_scale_x(lp) == crate::native_graphics_paint::text_scale_x(rp)
            && crate::native_graphics_paint::text_skew_x(lp) == crate::native_graphics_paint::text_skew_x(rp)
            && crate::native_graphics_paint::letter_spacing(lp) == crate::native_graphics_paint::letter_spacing(rp)
            && crate::native_graphics_paint::word_spacing(lp) == crate::native_graphics_paint::word_spacing(rp)
            && crate::native_graphics_paint::start_hyphen_edit(lp) == crate::native_graphics_paint::start_hyphen_edit(rp)
            && crate::native_graphics_paint::end_hyphen_edit(lp) == crate::native_graphics_paint::end_hyphen_edit(rp)
            && left.background_color == right.background_color
            && left.baseline_shift == right.baseline_shift
            && left.link_color == right.link_color
            && same_optional(left.drawable_state.as_ref(), right.drawable_state.as_ref(), |left, right| Arc::ptr_eq(left, right))
            && left.density == right.density
            && left.underline_color == right.underline_color
            && left.underline_thickness == right.underline_thickness)
    }
}
fn same_optional<T>(left: Option<T>, right: Option<T>, same: impl FnOnce(&T, &T) -> bool) -> bool {
    match (left, right) { (None, None) => true, (Some(left), Some(right)) => same(&left, &right), _ => false }
}
fn store(values: &mut [f32], index: i32, value: f32) -> Result<(), CallbackFailure> {
    let destination = values.get_mut(index as usize)
        .ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds_message(None))?;
    *destination = value; Ok(())
}
