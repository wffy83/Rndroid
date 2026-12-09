// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/text/TextLine.java
// Copyright (C) 2010 The Android Open Source Project

//! Original TextLine visual runs, metrics, drawing and caret movement.
//! Paint/Canvas/Minikin retain shaping and mature native allocations.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod runs;
mod caret;
mod measurements;
mod painting;
use super::{android_bidi::Directions, span_set::SpanSet, tab_stops::TabStops};
use crate::native_graphics_paint::{FontMetricsInt, FontMetricsIntReference};
use native_handler_runtime::CallbackFailure;
use crate::native_measured_text::CharArray;
use crate::native_render_node::canvas::DrawingCanvas;
use crate::native_spannable::{SpanKind, TextRange, TextRef};
use crate::native_text_paint::TextPaint;
use std::sync::{Arc, Mutex};
static CACHED: Mutex<[Option<Box<TextLine>>; 3]> = Mutex::new([None, None, None]);

/// Original set argument family, with the same nullable text/Paint/directions.
pub(super) struct Set {
    pub paint: Option<Arc<Mutex<TextPaint>>>, pub text: Option<TextRef>,
    pub range: TextRange, pub direction: i32, pub directions: Option<Arc<Directions>>,
    pub has_tabs: bool, pub tabs: Option<Arc<TabStops>>, pub ellipsis: TextRange,
    pub fallback: bool,
}
#[derive(Clone)]
struct Decoration { strike: bool, underline: bool, color: u32, thickness: f32, range: TextRange }
impl Default for Decoration {
    fn default() -> Self { Self { strike: false, underline: false, color: 0,
        thickness: 0.0, range: TextRange { start: -1, end: -1 } } }
}
impl Decoration { fn has_decoration(&self) -> bool { self.strike || self.underline || self.color != 0 } }
/// Original handleRun parameters. All indices remain line-relative.
struct Run<'a> {
    start: i32, measure_limit: i32, limit: i32, rtl: bool,
    canvas: Option<&'a DrawingCanvas<'a>>, x: f32, vertical: [i32; 3],
    metrics: Option<&'a FontMetricsIntReference>, need_width: bool,
    advances: Option<&'a mut [f32]>, advances_index: i32,
}
pub(super) struct TextLine {
    paint: Option<Arc<Mutex<TextPaint>>>, text: Option<TextRef>, source: Option<native_application_abi::SourceLease>,
    start: i32, length: i32, direction: i32, directions: Option<Arc<Directions>>,
    has_tabs: bool, tabs: Option<Arc<TabStops>>, chars: Option<Arc<CharArray>>,
    chars_valid: bool, spanned: Option<TextRef>, computed: Option<TextRef>, use_fallback_extent: bool,
    ellipsis: TextRange, added_width: f32, justifying: bool,
    work_paint: TextPaint, active_paint: TextPaint,
    metric_spans: SpanSet, character_spans: SpanSet, replacement_spans: SpanSet,
    decoration: Decoration, decorations: Vec<Decoration>,
}
impl TextLine {
    pub(super) fn obtain() -> Result<Box<Self>, CallbackFailure> {
        {
            let mut cache = CACHED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            for index in (0..cache.len()).rev() {
                if let Some(line) = cache[index].take() { return Ok(line); }
            }
        }
        let work_paint = TextPaint::new(1)?;
        let active_paint = TextPaint::new(1)?;
        Ok(Box::new(Self { paint: None, text: None, source: None, start: 0, length: 0,
            direction: 0, directions: None, has_tabs: false, tabs: None,
            chars: None, chars_valid: false, spanned: None, computed: None, use_fallback_extent: false,
            ellipsis: TextRange { start: 0, end: 0 }, added_width: 0.0, justifying: false,
            work_paint, active_paint, metric_spans: SpanSet::new(SpanKind::MetricAffecting),
            character_spans: SpanSet::new(SpanKind::Character),
            replacement_spans: SpanSet::new(SpanKind::Replacement),
            decoration: Decoration::default(), decorations: Vec::new() }))
    }
    pub(super) fn set(&mut self, args: Set) -> Result<(), CallbackFailure> {
        self.paint = args.paint; self.text = args.text; self.start = args.range.start;
        self.length = args.range.end.wrapping_sub(args.range.start);
        self.direction = args.direction; self.directions = args.directions;
        self.use_fallback_extent = args.fallback;
        if self.directions.is_none() { return Err(native_throwable_sdk::illegal_argument_message(Some(
            &"Directions cannot be null".to_utf16_vec()))); }
        self.has_tabs = args.has_tabs; self.spanned = None;
        let _replacement_roots = match self.text.clone().filter(|text| text.text().spanned().is_some()) {
            None => Vec::new(),
            Some(text) => {
                self.spanned = Some(text.clone());
                self.replacement_spans.init(text.text().spanned().expect("actual Spanned class"), args.range)?
            }
        };
        self.computed = None;
        if let Some(source) = self.text.as_ref().filter(|text|
            text.text().as_any().is::<super::precomputed::PrecomputedText>()) {
            self.computed = Some(source.clone());
            let computed = source.text().as_any().downcast_ref::<super::precomputed::PrecomputedText>()
                .expect("actual PrecomputedText");
            if !unsafe { computed.params().measurement_paint_equal(self.paint.as_ref())? } {
                self.computed = None;
            }
        }
        self.chars_valid = self.spanned.is_some() && self.replacement_spans.number_of_spans() > 0;
        if self.chars_valid {
            let old_length = self.chars.as_ref().map(|chars| chars.elements().len());
            if old_length.map_or(true, |length| (length as i32) < self.length) {
                if self.length < 0 { return Err(native_throwable_sdk::negative_array_size_message(Some(
                    &self.length.to_string().to_utf16_vec()))); }
                let mut chars = Vec::new();
                chars.try_reserve_exact(self.length as usize).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                chars.resize(self.length as usize, 0);
                self.chars = Some(unsafe { CharArray::from_owned_elements(chars.into_boxed_slice()) });
            }
            let chars = self.chars.as_ref().expect("original replacement char array").clone();
            let destination = unsafe { chars.shared_elements() };
            self.text()?.get_chars_into(args.range, &destination, 0)?;
            let mut index = args.range.start;
            while index < args.range.end {
                let next = self.replacement_spans.next_transition(index, args.range.end)?;
                if self.replacement_spans.intersects(TextRange { start: index, end: next })?
                    && (index.wrapping_sub(args.range.start) >= args.ellipsis.end
                        || next.wrapping_sub(args.range.start) <= args.ellipsis.start) {
                    let mut chars = chars.elements_mut();
                    let start = index.wrapping_sub(args.range.start) as usize;
                    let end = next.wrapping_sub(args.range.start) as usize;
                    chars[start] = 0xfffc; chars[start + 1..end].fill(0xfeff);
                }
                index = next;
            }
        }
        self.tabs = args.tabs; self.added_width = 0.0; self.justifying = false;
        self.ellipsis = if args.ellipsis.start != args.ellipsis.end { args.ellipsis }
            else { TextRange { start: 0, end: 0 } };
        Ok(())
    }
    fn text(&self) -> Result<&dyn crate::native_spannable::Text, CallbackFailure> {
        self.text.as_ref().map(TextRef::text).ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn char_at(&self, index: i32) -> Result<u16, CallbackFailure> {
        if self.chars_valid {
            let chars = self.chars.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.elements();
            chars.get(index as usize).copied().ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds_message(None))
        } else { self.text()?.char_at(index.wrapping_add(self.start)) }
    }
    fn directions(&self) -> Result<Arc<Directions>, CallbackFailure> {
        self.directions.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn copy_base_paint(&mut self) -> Result<(), CallbackFailure> {
        let paint = self.paint.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { self.work_paint.set(&paint.lock().unwrap_or_else(std::sync::PoisonError::into_inner)) };
        Ok(())
    }
    pub(super) unsafe fn justify(&mut self, width: f32) -> Result<(), CallbackFailure> {
        let mut end = self.length;
        while end > 0 && is_line_end_space(self.text()?.char_at(self.start.wrapping_add(end).wrapping_sub(1))?) { end -= 1; }
        let mut spaces = 0;
        for index in 0..end { if self.char_at(index)? == 0x20 { spaces += 1; } }
        if spaces == 0 { return Ok(()); }
        let actual = self.measure(end, false, None)?.abs();
        self.added_width = (width - actual) / spaces as f32; self.justifying = true; Ok(())
    }
    pub(super) unsafe fn draw(&mut self, canvas: &DrawingCanvas<'_>, x: f32, vertical: [i32; 3])
        -> Result<(), CallbackFailure> {
        let directions = self.directions()?;
        let mut horizontal = 0.0;
        for index in 0..directions.run_count() {
            let start = directions.run_start(index);
            if start > self.length { break; }
            let limit = start.wrapping_add(directions.run_length(index)).min(self.length);
            let rtl = directions.is_run_rtl(index);
            let mut segment = start;
            let mut at = if self.has_tabs { start } else { limit };
            while at <= limit {
                if at == limit || self.char_at(at)? == 9 {
                    let need_width = index != directions.run_count() - 1 || at != self.length;
                    if (self.direction == 1) == rtl {
                        let width = -self.measure_run(TextRange { start: segment, end: at }, at, rtl, None, None, 0)?;
                        self.handle_run(Run { start: segment, measure_limit: at, limit: at, rtl,
                            canvas: Some(canvas), x: x + horizontal + width, vertical, metrics: None,
                            need_width: false, advances: None, advances_index: 0 })?;
                        horizontal += width;
                    } else {
                        horizontal += self.handle_run(Run { start: segment, measure_limit: at, limit: at, rtl,
                            canvas: Some(canvas), x: x + horizontal, vertical, metrics: None,
                            need_width, advances: None, advances_index: 0 })?;
                    }
                    if at != limit { horizontal = self.direction as f32 * self.next_tab(horizontal * self.direction as f32); }
                    segment = at.wrapping_add(1);
                }
                at = at.wrapping_add(1);
            }
        }
        Ok(())
    }
    pub(super) unsafe fn metrics(&mut self, metrics: Option<&FontMetricsIntReference>) -> Result<f32, CallbackFailure> {
        self.measure(self.length, false, metrics)
    }
    pub(super) unsafe fn measure(&mut self, offset: i32, trailing: bool, metrics: Option<&FontMetricsIntReference>)
        -> Result<f32, CallbackFailure> {
        if offset > self.length { return Err(native_throwable_sdk::index_out_of_bounds_message(Some(
            &format!("offset({offset}) should be less than line limit({})", self.length).to_utf16_vec()))); }
        let target = if trailing { offset.wrapping_sub(1) } else { offset };
        if target < 0 { return Ok(0.0); }
        let directions = self.directions()?;
        let mut horizontal = 0.0;
        for index in 0..directions.run_count() {
            let start = directions.run_start(index);
            if start > self.length { break; }
            let limit = start.wrapping_add(directions.run_length(index)).min(self.length);
            let rtl = directions.is_run_rtl(index);
            let mut segment = start;
            let mut at = if self.has_tabs { start } else { limit };
            while at <= limit {
                if at == limit || self.char_at(at)? == 9 {
                    let contains = target >= segment && target < at;
                    let same = (self.direction == -1) == rtl;
                    if contains && same {
                        return Ok(horizontal + self.measure_run(TextRange { start: segment, end: at }, offset, rtl, metrics, None, 0)?);
                    }
                    let width = self.measure_run(TextRange { start: segment, end: at }, at, rtl, metrics, None, 0)?;
                    horizontal += if same { width } else { -width };
                    if contains { return Ok(horizontal + self.measure_run(TextRange { start: segment, end: at }, offset, rtl, None, None, 0)?); }
                    if at != limit {
                        if offset == at { return Ok(horizontal); }
                        horizontal = self.direction as f32 * self.next_tab(horizontal * self.direction as f32);
                        if target == at { return Ok(horizontal); }
                    }
                    segment = at.wrapping_add(1);
                }
                at = at.wrapping_add(1);
            }
        }
        Ok(horizontal)
    }
    unsafe fn measure_run(&mut self, range: TextRange, offset: i32, rtl: bool,
        metrics: Option<&FontMetricsIntReference>, advances: Option<&mut [f32]>, advances_index: i32)
        -> Result<f32, CallbackFailure> {
        self.handle_run(Run { start: range.start, measure_limit: offset, limit: range.end, rtl, canvas: None, x: 0.0,
            vertical: [0; 3], metrics, need_width: true, advances, advances_index })
    }
    fn next_tab(&self, horizontal: f32) -> f32 {
        self.tabs.as_ref().map_or_else(|| TabStops::next_default_stop(horizontal, 20.0), |tabs| tabs.next_tab(horizontal))
    }
    pub(super) fn recycle(mut line: Box<Self>) {
        line.text = None; line.paint = None; line.directions = None; line.spanned = None;
        line.tabs = None; line.chars = None; line.computed = None; line.use_fallback_extent = false;
        line.metric_spans.recycle(); line.character_spans.recycle(); line.replacement_spans.recycle();
        line.source = None;
        let mut cache = CACHED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        for slot in cache.iter_mut() { if slot.is_none() { *slot = Some(line); return; } }
        drop(cache);
    }
}
pub(super) fn is_line_end_space(ch: u16) -> bool {
    ch == 0x20 || ch == 9 || ch == 0x1680 || ((0x2000..=0x200a).contains(&ch) && ch != 0x2007)
        || ch == 0x205f || ch == 0x3000
}
fn merge(target: &mut FontMetricsInt, current: FontMetricsInt) {
    target.top = target.top.min(current.top); target.ascent = target.ascent.min(current.ascent);
    target.descent = target.descent.max(current.descent); target.bottom = target.bottom.max(current.bottom);
    target.leading = target.leading.max(current.leading);
}
