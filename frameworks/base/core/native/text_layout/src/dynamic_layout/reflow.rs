// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original paragraph/wrap expansion -> shared StaticLayout -> packed splice.
//! The process-shared cache is the original DynamicLayout sStaticLayout/sBuilder,
//! not a second pool, paragraph snapshot or incremental layout engine.
use super::*;
use crate::native_text_layout::{precomputed::PrecomputedText, static_layout::{StaticLayout, Builder as StaticBuilder}};

struct Cache { layout: Option<Arc<StaticLayout>>, builder: Option<Arc<StaticBuilder>> }
static CACHE: Mutex<Cache> = Mutex::new(Cache { layout: None, builder: None });

impl DynamicLayout {
    /// Original same-base identity guard and full paragraph-aligned update.
    /// # Safety
    /// The original UI owner retains the same Layout/base/display/targets/code
    /// through callbacks and any returned original failure. No array/Paint/
    /// field/Rect monitor may span the virtual text/style operations below.
    pub unsafe fn reflow(&self, source: Option<&dyn Text>, mut where_: i32,
        mut before: i32, mut after: i32) -> Result<(), CallbackFailure> {
        let base = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).base.clone();
        let same = match (source, &base) { (None, None) => true,
            (Some(source), Some(base)) => source.object_identity() == base.text().object_identity(), _ => false };
        if !same { return Ok(()); }
        let display = self.display();
        let display = display.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let length = display.text().len()?;
        let mut found = crate::native_text_utils::last_index_of_from(Some(display.text()), 10, where_.wrapping_sub(1))?;
        found = if found < 0 { 0 } else { found.wrapping_add(1) };
        let delta = where_.wrapping_sub(found);
        before = before.wrapping_add(delta); after = after.wrapping_add(delta); where_ = where_.wrapping_sub(delta);
        let mut look = crate::native_text_utils::index_of_from(Some(display.text()), 10, where_.wrapping_add(after))?;
        look = if look < 0 { length } else { look.wrapping_add(1) };
        let change = look.wrapping_sub(where_.wrapping_add(after));
        before = before.wrapping_add(change); after = after.wrapping_add(change);
        if let Some(spanned) = display.text().spanned() {
            loop {
                let mut again = false;
                let force = spanned.get_spans_rooted(TextRange { start: where_, end: where_.wrapping_add(after) },
                    Some(SpanKind::WrapTogether), true)?;
                for span in &force {
                    let start = spanned.span_start(span.span())?;
                    let end = spanned.span_end(span.span())?;
                    if start < where_ {
                        again = true; let delta = where_.wrapping_sub(start);
                        before = before.wrapping_add(delta); after = after.wrapping_add(delta);
                        where_ = where_.wrapping_sub(delta);
                    }
                    if end > where_.wrapping_add(after) {
                        again = true; let delta = end.wrapping_sub(where_.wrapping_add(after));
                        before = before.wrapping_add(delta); after = after.wrapping_add(delta);
                    }
                }
                if !again { break; }
            }
        }
        let start_line = self.line_for_offset(where_)?;
        let start_vertical = self.line_top(start_line)?;
        let mut end_line = self.line_for_offset(where_.wrapping_add(before))?;
        if where_.wrapping_add(after) == length { end_line = self.line_count()?; }
        let end_vertical = self.line_top(end_line)?;
        let last = end_line == self.line_count()?;
        let (mut reflowed, mut builder) = {
            let mut cache = CACHE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (cache.layout.take(), cache.builder.take())
        };
        if reflowed.is_none() {
            reflowed = Some(StaticLayout::for_dynamic(None)?);
            builder = Some(StaticBuilder::obtain(Some(display.clone()), TextRange { start: where_, end: where_.wrapping_add(after) }, self.paint(), self.width())?);
        }
        let reflowed = reflowed.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let builder = builder.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        {
            builder.set_text_range(Some(display.clone()), TextRange { start: where_, end: where_.wrapping_add(after) })?;
            builder.set_paint(self.paint());
            builder.set_width(self.width());
            builder.set_text_direction(self.text_direction());
            builder.set_line_spacing(self.spacing_add(), self.spacing_multiplier());
            let fallback = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).fallback;
            builder.set_use_line_spacing_from_fallbacks(fallback);
            builder.set_ellipsized_width(self.ellipsized_width());
            let ellipsize = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ellipsize_at;
            builder.set_ellipsize(ellipsize);
            let strategy = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).strategy;
            builder.set_break_strategy(strategy);
            let frequency = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).frequency;
            builder.set_hyphenation_frequency(frequency);
            builder.set_justification_mode(self.justification_mode());
            builder.set_add_last_line_line_spacing(!last);
            reflowed.generate(&builder, false, true)?;
            let mut count = reflowed.line_count()?;
            if where_.wrapping_add(after) != length && reflowed.line_start(count.wrapping_sub(1))? == where_.wrapping_add(after) {
                count = count.wrapping_sub(1);
            }
            self.with_ints_mut(|ints| ints.delete(start_line, end_line.wrapping_sub(start_line)))?;
            self.with_objects_mut(|objects| objects.delete(start_line, end_line.wrapping_sub(start_line)))?;
            let mut height = reflowed.line_top(count)?;
            let mut top_padding = 0_i32; let mut bottom_padding = 0_i32;
            if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).include_pad && start_line == 0 {
                top_padding = reflowed.top_padding()?;
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).top_padding = top_padding;
                height = height.wrapping_sub(top_padding);
            }
            if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).include_pad && last {
                bottom_padding = reflowed.bottom_padding()?;
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).bottom_padding = bottom_padding;
                height = height.wrapping_add(bottom_padding);
            }
            self.with_ints_mut(|ints| ints.adjust(start_line, 0, after.wrapping_sub(before)))?;
            self.with_ints_mut(|ints| ints.adjust(start_line, 1, start_vertical.wrapping_sub(end_vertical).wrapping_add(height)))?;
            let ellipsized = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ellipsized;
            let mut values = zeroes(if ellipsized { 7 } else { 5 })?;
            if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ellipsized { values[5] = i32::MIN; }
            let mut objects = [None];
            for index in 0..count {
                let start = reflowed.line_start(index)?;
                values[0] = start;
                values[0] |= reflowed.paragraph_direction(index)? << 30;
                values[0] |= if reflowed.line_contains_tab(index)? { 0x2000_0000 } else { 0 };
                let mut top = reflowed.line_top(index)?.wrapping_add(start_vertical);
                if index > 0 { top = top.wrapping_sub(top_padding); }
                values[1] = top;
                let mut descent = reflowed.line_descent(index)?;
                if index == count.wrapping_sub(1) { descent = descent.wrapping_add(bottom_padding); }
                values[2] = descent; values[3] = reflowed.line_extra(index)?;
                objects[0] = reflowed.line_directions(index)?;
                let end = if index == count.wrapping_sub(1) { where_.wrapping_add(after) } else { reflowed.line_start(index.wrapping_add(1))? };
                values[4] = (reflowed.start_hyphen_edit(index)? << 3) | reflowed.end_hyphen_edit(index)?;
                values[4] |= if self.content_may_protrude(display, TextRange { start, end })? { 0x100 } else { 0 };
                if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ellipsized {
                    values[5] = reflowed.ellipsis_start(index)?; values[6] = reflowed.ellipsis_count(index)?;
                }
                self.with_ints_mut(|ints| ints.insert(start_line.wrapping_add(index), Some(&values)))?;
                self.with_objects_mut(|table| table.insert(start_line.wrapping_add(index), Some(&objects)))?;
            }
            self.update_blocks(start_line, end_line.wrapping_sub(1), count)?;
            builder.finish();
        }
        let retired = {
            let mut cache = CACHE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (cache.layout.replace(reflowed), cache.builder.replace(builder))
        };
        // Original normal-only cache put; no retry/rollback/finally on a
        // failed native generation, callback, splice or block update.
        drop(retired);
        Ok(())
    }
    unsafe fn content_may_protrude(&self, text: &TextRef, range: TextRange) -> Result<bool, CallbackFailure> {
        if let Some(spanned) = text.text().spanned() {
            let replacements = spanned.get_spans_rooted(range, Some(SpanKind::Replacement), true)?;
            if !replacements.is_empty() { return Ok(true); }
        }
        let paint = self.paint();
        if let Some(precomputed) = text.text().as_any().downcast_ref::<PrecomputedText>() {
            // This is native returned data, not a snapshot of mTempRect.
            // All original PP guards/CFs precede its first output write.
            let mut bounds = [0_i32; 4]; precomputed.bounds(range, Some(&mut bounds))?;
            let mut output = self.temp_rect.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            output.left = bounds[0]; output.top = bounds[1]; output.right = bounds[2]; output.bottom = bounds[3];
        } else {
            let paint = paint.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let reference = crate::native_text_paint::TextPaintReference::from_shared(paint.clone());
            crate::native_graphics_paint::sequence_text_bounds(reference.paint_handle(),
                Some(&crate::native_spannable::PaintTextBorrow::new(text.text())),
                [range.start, range.end], Some(&self.temp_rect))?;
        }
        let paint = paint.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let reference = crate::native_text_paint::TextPaintReference::from_shared(paint.clone());
        let metrics = crate::native_graphics_paint::font_metrics_int(reference.paint_handle(), None);
        let rectangle = self.temp_rect.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(rectangle.top < metrics.top || rectangle.bottom > metrics.bottom)
    }
}
