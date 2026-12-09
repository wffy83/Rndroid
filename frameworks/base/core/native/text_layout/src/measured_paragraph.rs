// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/text/MeasuredParagraph.java
// Copyright (C) 2010 The Android Open Source Project

//! Original android.text.MeasuredParagraph, its one-slot pool and native/text run builders.
//! This owner does not cache a second font engine, manufacture spans or flatten styled text.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{android_bidi, auto_grow::AutoGrowArray, TextDirection};
use crate::native_graphics_paint::FontMetricsInt;
use native_handler_runtime::CallbackFailure;
use crate::native_line_break_config::LineBreakConfig;
use crate::native_measured_text::{Builder, CharArray, MeasuredText};
use crate::native_spannable::{SpanKind, TextRange, TextRef};
use crate::native_text_paint::TextPaint;
use std::sync::{Arc, Mutex};

static POOL: Mutex<Option<Box<MeasuredParagraph>>> = Mutex::new(None);

/// Original StaticLayout measurement configuration and the actual reusable hint.
pub struct StaticMeasurement<'a> {
    /// Original NONE/NORMAL/FAST hyphenation mode.
    pub hyphenation: i32,
    /// Original full-layout computation flag.
    pub compute_layout: bool,
    /// Same original hint paragraph, not a new equivalent measured result.
    pub hint: Option<&'a MeasuredParagraph>,
}

/// Same original temporary paragraph. Mutable borrowing enforces its documented non-thread-safety.
pub struct MeasuredParagraph {
    spanned: Option<TextRef>,
    text_start: i32,
    text_length: i32,
    copied: Option<Arc<CharArray>>,
    paragraph_direction: i32,
    ltr_without_bidi: bool,
    levels: Arc<Mutex<AutoGrowArray<u8>>>,
    whole_width: f32,
    widths: Arc<Mutex<AutoGrowArray<f32>>>,
    span_ends: Arc<Mutex<AutoGrowArray<i32>>>,
    font_metrics: Arc<Mutex<AutoGrowArray<i32>>>,
    measured: Option<Arc<MeasuredText>>,
    // Construction/reuse owns &mut Self; get_mut never holds a native monitor
    // across span callbacks. After publication, all &self queries are readonly
    // and never expose this private scratch Paint. Mutex supplies that exact
    // Rust Send/Sync representation, not a new Android lock or Paint copy.
    cached_paint: Mutex<TextPaint>,
    cached_metrics: Option<Arc<Mutex<FontMetricsInt>>>,
}
impl MeasuredParagraph {
    /// Original acquire-or-construct, releasing the pool monitor before field construction.
    pub fn obtain() -> Result<Box<Self>, CallbackFailure> {
        if let Some(paragraph) = POOL.lock().unwrap_or_else(|e| e.into_inner()).take() {
            return Ok(paragraph);
        }
        Ok(Box::new(Self { spanned: None, text_start: 0, text_length: 0, copied: None,
            paragraph_direction: 0, ltr_without_bidi: false,
            levels: AutoGrowArray::new(10)?, whole_width: 0.0, widths: AutoGrowArray::new(10)?,
            span_ends: AutoGrowArray::new(4)?, font_metrics: AutoGrowArray::new(16)?,
            measured: None, cached_paint: Mutex::new(TextPaint::new(1)?),
            cached_metrics: None }))
    }
    fn reset(&mut self) {
        self.spanned = None;
        self.copied = None;
        self.whole_width = 0.0;
        self.levels.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.widths.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.font_metrics.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.span_ends.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.measured = None;
    }
    /// Original release, retaining the actual small AutoGrowArray objects and raw storage.
    pub fn release(&mut self) {
        self.reset();
        self.levels.lock().unwrap_or_else(|e| e.into_inner()).clear_releasing_large_array();
        self.widths.lock().unwrap_or_else(|e| e.into_inner()).clear_releasing_large_array();
        self.font_metrics.lock().unwrap_or_else(|e| e.into_inner()).clear_releasing_large_array();
        self.span_ends.lock().unwrap_or_else(|e| e.into_inner()).clear_releasing_large_array();
    }
    /// Original release then one-slot SynchronizedPool admission; rejected object drops lock-free.
    pub fn recycle(mut paragraph: Box<Self>) {
        paragraph.release();
        let mut pool = POOL.lock().unwrap_or_else(|e| e.into_inner());
        if pool.is_none() { *pool = Some(paragraph); } else { drop(pool); }
    }
    /// Original getTextLength, including retained fields after release.
    pub fn text_length(&self) -> i32 { self.text_length }
    /// Same original nullable char-array field; no copied getter result.
    pub fn chars(&self) -> Option<Arc<CharArray>> { self.copied.clone() }
    /// Original getParagraphDir.
    pub fn paragraph_direction(&self) -> i32 { self.paragraph_direction }
    /// Same original width carrier, not a cloned list of element values.
    pub fn widths(&self) -> Arc<Mutex<AutoGrowArray<f32>>> { self.widths.clone() }
    /// Same original transition cache carrier.
    pub fn span_end_cache(&self) -> Arc<Mutex<AutoGrowArray<i32>>> { self.span_ends.clone() }
    /// Same original top/bottom/ascent/descent cache carrier.
    pub fn font_metrics_cache(&self) -> Arc<Mutex<AutoGrowArray<i32>>> { self.font_metrics.clone() }
    /// Original getMeasuredText, preserving the actual nullable field.
    pub fn measured_text(&self) -> Option<Arc<MeasuredText>> { self.measured.clone() }
    /// Original whole width is zero for bidi-only and static-layout builds.
    pub fn whole_width(&self) -> f32 { self.whole_width }
    /// Original getDirections on a live paragraph/range.
    /// # Safety
    /// The hidden Layout caller supplies the original valid measured range.
    pub unsafe fn directions(&self, range: TextRange) -> Arc<android_bidi::Directions> {
        if self.ltr_without_bidi { return android_bidi::all_ltr(); }
        let levels = self.levels.lock().unwrap_or_else(|e| e.into_inner());
        let chars = self.copied.as_ref().expect("original measured chars").elements();
        let direction = self.paragraph_direction;
        let level_values = levels.raw();
        android_bidi::directions(direction, &level_values, range.start as usize,
            &chars, range.start as usize, range.end.wrapping_sub(range.start) as usize)
    }
    /// Original width uses native runs when built, otherwise sums the same raw widths.
    /// # Safety
    /// Original hidden caller supplies a valid range for the selected build mode.
    pub unsafe fn width(&self, range: TextRange) -> Result<f32, CallbackFailure> {
        if let Some(measured) = self.measured.as_ref() {
            return measured.width(range.start, range.end);
        }
        let widths = self.widths.lock().unwrap_or_else(|e| e.into_inner());
        let mut width = 0.0;
        for index in range.start..range.end { width += widths.raw()[index as usize]; }
        Ok(width)
    }
    /// Original getBounds dereferences the measured field before its range/output checks.
    pub fn bounds(&self, range: TextRange, output: Option<&mut [i32; 4]>) -> Result<(), CallbackFailure> {
        self.measured.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .bounds(range.start, range.end, output)
    }
    /// Original getFontMetricsInt delegation, preserving the output's leading field.
    pub fn font_metrics(&self, range: TextRange, output: Option<&mut FontMetricsInt>) -> Result<(), CallbackFailure> {
        self.measured.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .font_metrics(range.start, range.end, output)
    }
    /// Original char-width delegation with the MeasuredText validation/error ordering.
    pub fn char_width(&self, offset: i32) -> Result<f32, CallbackFailure> {
        self.measured.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.char_width(offset)
    }
    /// Original native memory accounting, dereferencing the actual measured field.
    pub fn memory_usage(&self) -> Result<i32, CallbackFailure> {
        Ok(self.measured.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.memory_usage())
    }
    /// Original buildForBidi, with mutations committed to the same reusable paragraph on failure.
    pub fn build_for_bidi(&mut self, text: Option<TextRef>, range: TextRange,
        direction: Option<TextDirection>) -> Result<(), CallbackFailure> {
        self.reset_and_analyze(text, range, direction)
    }
    fn reset_and_analyze(&mut self, text: Option<TextRef>, range: TextRange,
        direction: Option<TextDirection>) -> Result<(), CallbackFailure> {
        self.reset();
        self.spanned = text.as_ref().filter(|text| text.text().spanned().is_some()).cloned();
        self.text_start = range.start;
        self.text_length = range.end.wrapping_sub(range.start);
        if self.text_length < 0 {
            return Err(native_throwable_sdk::negative_array_size_message(Some(
                &self.text_length.to_string().to_utf16_vec())));
        }
        let mut elements = Vec::new();
        elements.try_reserve_exact(self.text_length as usize)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        elements.resize(self.text_length as usize, 0);
        let copied = unsafe { CharArray::from_owned_elements(elements.into_boxed_slice()) };
        self.copied = Some(copied.clone());
        // Clone only the SAME fixed-array reference before calling the original
        // virtual GetChars implementation. No destination element monitor may
        // span that callback; a source may read/write the same published array.
        let destination = unsafe { copied.shared_elements() };
        text.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.text()
            .get_chars_into(range, &destination, 0)?;
        if let Some(spanned) = self.spanned.as_ref().and_then(|text| text.text().spanned()) {
            let spans = spanned.get_spans(range, Some(SpanKind::Replacement), true)?
                .into_iter().map(|span| span.rooted()).collect::<Result<Vec<_>, _>>()?;
            let result = (|| { for span in &spans {
                let start = spanned.span_start(span.span())?.wrapping_sub(range.start).max(0);
                let end = spanned.span_end(span.span())?.wrapping_sub(range.start).min(self.text_length);
                let mut chars = copied.elements_mut();
                // Original Arrays.fill range checks, not Rust's slice panic.
                if start > end {
                    return Err(native_throwable_sdk::illegal_argument_message(Some(&format!(
                        "fromIndex({start}) > toIndex({end})").to_utf16_vec())));
                }
                if start < 0 || end as usize > chars.len() {
                    let index = if start < 0 { start } else { end };
                    return Err(native_throwable_sdk::array_index_out_of_bounds_message(Some(&format!(
                        "Array index out of range: {index}").to_utf16_vec())));
                }
                chars[start as usize..end as usize].fill(0xfffc);
            } Ok(()) })();
            result?;
        }
        if matches!(direction, Some(TextDirection::Ltr | TextDirection::FirstStrongLtr | TextDirection::AnyRtlLtr))
            && !copied.elements().iter().copied().any(crate::native_text_utils_characters::could_affect_rtl) {
            self.levels.lock().unwrap_or_else(|e| e.into_inner()).clear();
            self.paragraph_direction = 1;
            self.ltr_without_bidi = true;
        } else {
            let request = match direction {
                Some(TextDirection::Ltr) => 1, Some(TextDirection::Rtl) => -1,
                Some(TextDirection::FirstStrongLtr) => 2, Some(TextDirection::FirstStrongRtl) => -2,
                other => if other.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .is_rtl_array(Some(&copied), 0, self.text_length)? { -1 } else { 1 },
            };
            let mut levels = self.levels.lock().unwrap_or_else(|e| e.into_inner());
            levels.resize(self.text_length as usize)?;
            let chars = copied.elements();
            self.paragraph_direction = android_bidi::bidi(request, Some(&chars), Some(&mut levels.raw_mut()))?;
            self.ltr_without_bidi = false;
        }
        Ok(())
    }
    /// Original full static-layout measurement, including same hint/char-array ownership.
    /// # Safety
    /// Original serialized Paint and resolved span callbacks are rooted for this build.
    pub unsafe fn build_for_static_layout(&mut self, paint: Option<Arc<Mutex<TextPaint>>>, config: Option<Arc<LineBreakConfig>>,
        text: Option<TextRef>, range: TextRange, direction: Option<TextDirection>,
        options: StaticMeasurement<'_>) -> Result<(), CallbackFailure> {
        self.reset_and_analyze(text, range, direction)?;
        let mut builder = match options.hint {
            None => {
                let mut builder = Builder::new(self.copied.clone())?;
                builder.set_hyphenation_mode(options.hyphenation).set_compute_layout(options.compute_layout);
                builder
            }
            Some(hint) => Builder::from_hint(hint.measured.clone())?,
        };
        if self.text_length != 0 {
            match self.spanned.clone() {
                None => {
                    self.apply_metrics(paint.as_ref(), config.as_deref(), None, range, Some(&mut builder))?;
                    self.span_ends.lock().unwrap_or_else(|e| e.into_inner()).append(range.end)?;
                }
                Some(text) => {
                    let spanned = text.text().spanned().expect("original spanned field");
                    let mut start = range.start;
                    while start < range.end {
                        let end = spanned.next_span_transition(start, range.end, Some(SpanKind::MetricAffecting))?;
                        let spans = spanned.get_spans(TextRange { start, end }, Some(SpanKind::MetricAffecting), true)?;
                        let spans = non_empty_spans(spanned, spans)?;
                        self.apply_metrics(paint.as_ref(), config.as_deref(), Some(&spans), TextRange { start, end }, Some(&mut builder))?;
                        self.span_ends.lock().unwrap_or_else(|e| e.into_inner()).append(end)?;
                        start = end;
                    }
                }
            }
        }
        self.measured = Some(builder.build()?);
        Ok(())
    }
    /// Original measurement build: the same primitive widths, not a MeasuredText approximation.
    /// # Safety
    /// Original serialized Paint and resolved span callbacks are rooted for this build.
    pub unsafe fn build_for_measurement(&mut self, paint: Option<Arc<Mutex<TextPaint>>>, text: Option<TextRef>,
        range: TextRange, direction: Option<TextDirection>) -> Result<(), CallbackFailure> {
        self.reset_and_analyze(text, range, direction)?;
        self.widths.lock().unwrap_or_else(|e| e.into_inner()).resize(self.text_length as usize)?;
        if self.text_length == 0 { return Ok(()); }
        match self.spanned.clone() {
            None => self.apply_metrics(paint.as_ref(), None, None, range, None)?,
            Some(text) => {
                let spanned = text.text().spanned().expect("original spanned field");
                let mut start = range.start;
                while start < range.end {
                    let end = spanned.next_span_transition(start, range.end, Some(SpanKind::MetricAffecting))?;
                    let spans = spanned.get_spans(TextRange { start, end }, Some(SpanKind::MetricAffecting), true)?;
                    let spans = non_empty_spans(spanned, spans)?;
                    let result = self.apply_metrics(paint.as_ref(), None, Some(&spans), TextRange { start, end }, None);
                    result?;
                    start = end;
                }
            }
        }
        Ok(())
    }
    unsafe fn apply_metrics(&mut self, paint: Option<&Arc<Mutex<TextPaint>>>, config: Option<&LineBreakConfig>,
        spans: Option<&[crate::native_spannable::SpanLease]>, range: TextRange, mut builder: Option<&mut Builder>)
        -> Result<(), CallbackFailure> {
        {
            let paint = paint.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            self.cached_paint.get_mut().unwrap_or_else(std::sync::PoisonError::into_inner)
                .set(&paint.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        }
        self.cached_paint.get_mut().unwrap_or_else(std::sync::PoisonError::into_inner).baseline_shift = 0;
        let need_metrics = builder.is_some();
        if need_metrics && self.cached_metrics.is_none() {
            self.cached_metrics = Some(Arc::new(Mutex::new(FontMetricsInt::default())));
        }
        let mut replacement = None;
        if let Some(spans) = spans {
            for (index, span) in spans.iter().enumerate() {
                if span.span().object().replacement_span().is_some() { replacement = Some(index); }
                else { span.call(|span| span.metric_affecting_span().expect("original metric facet")
                    .update_measure_state(self.cached_paint.get_mut().unwrap_or_else(std::sync::PoisonError::into_inner)))?; }
            }
        }
        let start = range.start.wrapping_sub(self.text_start);
        let end = range.end.wrapping_sub(self.text_start);
        if need_metrics {
            let current = crate::native_graphics_paint::font_metrics_int(self.cached_paint.get_mut()
                .unwrap_or_else(std::sync::PoisonError::into_inner).paint.as_native_handle(), None);
            *self.cached_metrics.as_ref().expect("original cached metrics").lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = current;
        }
        if let Some(index) = replacement {
            let original = self.spanned.as_ref().expect("original replacement span text").clone();
            let metrics = self.cached_metrics.as_ref().map(|metrics|
                crate::native_graphics_paint::FontMetricsIntReference::from_shared(metrics.clone()));
            let width = spans.expect("original replacement snapshot")[index].call(|span| {
                span.replacement_span().expect("original replacement facet").size(&mut self.cached_paint.get_mut()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).paint,
                    Some(original.text().as_style_text()), [range.start, range.end], metrics.as_ref())
            })? as f32;
            if let Some(builder) = builder.as_deref_mut() {
                builder.append_replacement(Some(&mut self.cached_paint.get_mut()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).paint), end.wrapping_sub(start), width)?;
            } else {
                let widths = self.widths.lock().unwrap_or_else(|e| e.into_inner());
                widths.raw_mut()[start as usize] = width;
                if end > start + 1 { widths.raw_mut()[start as usize + 1..end as usize].fill(0.0); }
                self.whole_width += width;
            }
        } else { self.apply_style(start, end, config, builder)?; }
        if !need_metrics { return Ok(()); }
        let baseline_shift = self.cached_paint.get_mut().unwrap_or_else(std::sync::PoisonError::into_inner).baseline_shift;
        let values = {
            let mut metrics = self.cached_metrics.as_ref().expect("original cached metrics").lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if baseline_shift < 0 {
                metrics.ascent = metrics.ascent.wrapping_add(baseline_shift);
                metrics.top = metrics.top.wrapping_add(baseline_shift);
            } else {
                metrics.descent = metrics.descent.wrapping_add(baseline_shift);
                metrics.bottom = metrics.bottom.wrapping_add(baseline_shift);
            }
            [metrics.top, metrics.bottom, metrics.ascent, metrics.descent]
        };
        let mut font = self.font_metrics.lock().unwrap_or_else(|e| e.into_inner());
        for value in values { font.append(value)?; }
        Ok(())
    }
    unsafe fn apply_style(&mut self, start: i32, end: i32, config: Option<&LineBreakConfig>, mut builder: Option<&mut Builder>)
        -> Result<(), CallbackFailure> {
        if self.ltr_without_bidi {
            self.apply_style_segment(start, end, false, config, builder)?;
            return Ok(());
        }
        let mut level = self.levels.lock().unwrap_or_else(|e| e.into_inner()).raw()[start as usize];
        let mut level_start = start;
        let mut level_end = start.wrapping_add(1);
        loop {
            if level_end == end || self.levels.lock().unwrap_or_else(|e| e.into_inner()).raw()[level_end as usize] != level {
                self.apply_style_segment(level_start, level_end, level & 1 != 0, config, builder.as_deref_mut())?;
                if level_end == end { break; }
                level_start = level_end;
                level = self.levels.lock().unwrap_or_else(|e| e.into_inner()).raw()[level_end as usize];
            }
            level_end += 1;
        }
        Ok(())
    }
    unsafe fn apply_style_segment(&mut self, start: i32, end: i32, rtl: bool,
        config: Option<&LineBreakConfig>, builder: Option<&mut Builder>) -> Result<(), CallbackFailure> {
        let count = end.wrapping_sub(start);
        if let Some(builder) = builder {
            builder.append_style(Some(&mut self.cached_paint.get_mut()
                .unwrap_or_else(std::sync::PoisonError::into_inner).paint), config, count, rtl)?;
        } else {
            let chars = self.copied.as_ref().expect("original copied chars").elements();
            let widths = self.widths.lock().unwrap_or_else(|e| e.into_inner());
            self.whole_width += crate::native_graphics_paint::text_run_advances(self.cached_paint.get_mut()
                .unwrap_or_else(std::sync::PoisonError::into_inner).paint.as_native_handle(),
                crate::native_graphics_paint::TextRunAdvances { chars: Some(&chars), run: [start, count],
                    context: [start, count], rtl, advances: Some(&mut widths.raw_mut()), advances_index: start })?;
        }
        Ok(())
    }
    /// Original measurement-only breakText; no native width substituted for its original array.
    /// # Safety
    /// Original serialized measurement-only caller. No annotation-derived
    /// logical-limit precheck is added; real physical array reads retain CF.
    pub unsafe fn break_text(&self, limit: i32, forwards: bool, mut width: f32) -> Result<i32, CallbackFailure> {
        let widths = self.widths.lock().unwrap_or_else(|e| e.into_inner()).raw_array();
        if forwards {
            let mut index = 0_i32;
            while index < limit {
                width -= measurement_width(&widths, index)?;
                if width < 0.0 { break; }
                index = index.wrapping_add(1);
            }
            while index > 0 && self.measurement_char(index.wrapping_sub(1))? == 32 { index = index.wrapping_sub(1); }
            Ok(index)
        } else {
            let mut index = limit.wrapping_sub(1);
            while index >= 0 {
                width -= measurement_width(&widths, index)?;
                if width < 0.0 { break; }
                index = index.wrapping_sub(1);
            }
            while index < limit.wrapping_sub(1) && (self.measurement_char(index.wrapping_add(1))? == 32
                || measurement_width(&widths, index.wrapping_add(1))? == 0.0) {
                index = index.wrapping_add(1);
            }
            Ok(limit.wrapping_sub(index).wrapping_sub(1))
        }
    }
    /// Original measurement-only measure: sum the actual width array even if
    /// a previously selected static build exposes a separate native result.
    /// # Safety
    /// Original serialized buildForMeasurement caller; each physical array
    /// access retains its original error, with no logical range preflight.
    pub unsafe fn measure(&self, range: TextRange) -> Result<f32, CallbackFailure> {
        let widths = self.widths.lock().unwrap_or_else(std::sync::PoisonError::into_inner).raw_array();
        let mut result = 0.0;
        for at in range.start..range.end { result += measurement_width(&widths, at)?; }
        Ok(result)
    }
    fn measurement_char(&self, index: i32) -> Result<u16, CallbackFailure> {
        let chars = self.copied.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let value = chars.elements().get(index as usize).copied();
        value.ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds_message(None))
    }
}
fn measurement_width(widths: &Arc<super::auto_grow::PrimitiveArray<f32>>, index: i32)
    -> Result<f32, CallbackFailure> {
    let value = widths.elements().get(index as usize).copied();
    value.ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds_message(None))
}
fn non_empty_spans(spanned: &dyn crate::native_spannable::Spanned, spans: Vec<crate::native_spannable::Span>)
    -> Result<Vec<crate::native_spannable::SpanLease>, CallbackFailure> {
    let snapshot = spans.into_iter().map(|span| span.rooted()).collect::<Result<Vec<_>, _>>()?;
    let mut result = Vec::new();
    let filtered: Result<(), CallbackFailure> = (|| { for span in &snapshot {
        if spanned.span_start(span.span())? != spanned.span_end(span.span())? { result.push(span.clone()); }
    } Ok(()) })();
    filtered?;
    Ok(result)
}

