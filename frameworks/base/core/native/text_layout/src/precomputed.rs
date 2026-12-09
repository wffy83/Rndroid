// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original PrecomputedText and its paragraph measurements. The mutable markup
//! remains one real SpannableString; shaping stays in MeasuredParagraph/Minikin.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{TextDirection, measured_paragraph::{MeasuredParagraph, StaticMeasurement}};
use native_handler_runtime::CallbackFailure;
use crate::native_line_break_config::LineBreakConfig;
use crate::native_spannable::{Span, SpanKind, Spanned, Spannable,
    SpannableString, Text, TextLease, TextRange, TextRef};
use crate::native_text_paint::TextPaint;
use crate::native_text_style_interfaces::{StyleText, StyleSpanned};
use std::{ops::{Deref, DerefMut}, sync::{Arc, Mutex, MutexGuard}};

/// Original PrecomputedText.Params; its Paint is the caller's SAME reference.
pub struct Params {
    paint: Option<Arc<Mutex<TextPaint>>>, direction: Option<TextDirection>,
    strategy: i32, frequency: i32, line_break: Option<Arc<LineBreakConfig>>,
}
impl Params {
    /// Original hidden assignment-only constructor, including nullable fields.
    pub fn new(paint: Option<Arc<Mutex<TextPaint>>>, line_break: Option<Arc<LineBreakConfig>>,
        direction: Option<TextDirection>, strategy: i32, frequency: i32) -> Arc<Self> {
        Arc::new(Self { paint, direction, strategy, frequency, line_break })
    }
    /// Same caller-supplied TextPaint, not a copy made by Params.
    pub fn paint(&self) -> Option<Arc<Mutex<TextPaint>>> { self.paint.clone() }
    /// Original text-direction field.
    pub fn text_direction(&self) -> Option<TextDirection> { self.direction }
    /// Original break-strategy field.
    pub fn break_strategy(&self) -> i32 { self.strategy }
    /// Original hyphenation-frequency field.
    pub fn hyphenation_frequency(&self) -> i32 { self.frequency }
    /// SAME original final LineBreakConfig allocation; null is not replaced.
    pub fn line_break_config(&self) -> Option<Arc<LineBreakConfig>> { self.line_break.clone() }
    /// Original ordered break/config/Paint tests: 0=unusable, 1=recompute,
    /// 2=usable. Direction is the built-in same-heuristic identity value.
    /// # Safety
    /// The actual owner serializes both original Paint objects during Native use.
    pub unsafe fn check_usable(&self, paint: Option<&Arc<Mutex<TextPaint>>>,
        direction: Option<TextDirection>, strategy: i32, frequency: i32,
        line_break: Option<&LineBreakConfig>) -> Result<i32, CallbackFailure> {
        if self.strategy != strategy || self.frequency != frequency { return Ok(0); }
        let original_config = self.line_break.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !original_config.equals(line_break) { return Ok(0); }
        if !self.measurement_paint_equal(paint)? { return Ok(0); }
        Ok(if self.direction == direction { 2 } else { 1 })
    }
    /// Original Params.equals tests same allocation before dereferencing any
    /// nullable field; other Params use the ordered usable-result comparison.
    /// # Safety
    /// Same original serialized Paint objects as check_usable.
    pub unsafe fn equals(&self, other: Option<&Self>) -> Result<bool, CallbackFailure> {
        let other = match other { Some(other) => other, None => return Ok(false) };
        if std::ptr::eq(self, other) { return Ok(true); }
        Ok(self.check_usable(other.paint.as_ref(), other.direction, other.strategy,
            other.frequency, other.line_break.as_deref())? == 2)
    }
    pub(super) unsafe fn measurement_paint_equal(&self, paint: Option<&Arc<Mutex<TextPaint>>>)
        -> Result<bool, CallbackFailure> {
        let left = self.paint.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let right = paint.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let left_handle = left.lock().unwrap_or_else(std::sync::PoisonError::into_inner).paint.as_native_handle();
        let right_handle = right.lock().unwrap_or_else(std::sync::PoisonError::into_inner).paint.as_native_handle();
        Ok(crate::native_graphics_paint::equals_for_text_measurement(left_handle, right_handle))
    }
}
/// Original Params.Builder, retaining the same nullable reference fields.
pub struct ParamsBuilder {
    paint: Option<Arc<Mutex<TextPaint>>>, direction: Option<TextDirection>,
    strategy: i32, frequency: i32, line_break: Option<Arc<LineBreakConfig>>,
}
impl ParamsBuilder {
    /// Original Paint constructor; no guard is added for the NonNull annotation.
    pub fn new(paint: Option<Arc<Mutex<TextPaint>>>) -> Self {
        Self { paint, direction: Some(TextDirection::FirstStrongLtr), strategy: 1,
            frequency: 1, line_break: Some(LineBreakConfig::none()) }
    }
    /// Original constructor from Params dereferences it before copying fields.
    pub fn from_params(params: Option<&Params>) -> Result<Self, CallbackFailure> {
        let params = params.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(Self { paint: params.paint.clone(), direction: params.direction, strategy: params.strategy,
            frequency: params.frequency, line_break: params.line_break.clone() })
    }
    /// Original assignment-only setter.
    pub fn set_break_strategy(&mut self, strategy: i32) -> &mut Self { self.strategy = strategy; self }
    /// Original assignment-only setter.
    pub fn set_hyphenation_frequency(&mut self, frequency: i32) -> &mut Self { self.frequency = frequency; self }
    /// Original assignment-only nullable heuristic setter.
    pub fn set_text_direction(&mut self, direction: Option<TextDirection>) -> &mut Self { self.direction = direction; self }
    /// Original assignment-only nullable config setter.
    pub fn set_line_break_config(&mut self, config: Option<Arc<LineBreakConfig>>) -> &mut Self { self.line_break = config; self }
    /// Each build creates a Params allocation but never clones the Paint object.
    pub fn build(&self) -> Arc<Params> {
        Params::new(self.paint.clone(), self.line_break.clone(), self.direction, self.strategy, self.frequency)
    }
}

/// Original ParagraphInfo final fields, including a constructor-accepted null.
pub struct ParagraphInfo {
    /// Exclusive original-text paragraph end (including a newline).
    pub paragraph_end: i32,
    /// Same measured paragraph allocation, not a rebuilt measurement snapshot.
    pub measured: Option<Arc<MeasuredParagraph>>,
}
/// Same original ParagraphInfo[] allocation. Entries can change, physical
/// length cannot; no element monitor spans a text/Style/Native callback.
pub struct ParagraphArray { elements: Mutex<Box<[Option<Arc<ParagraphInfo>>]>> }
/// Bounded array element access without a replaceable backing-Box guard.
pub struct ParagraphElements<'a>(MutexGuard<'a, Box<[Option<Arc<ParagraphInfo>>]>>);
impl Deref for ParagraphElements<'_> {
    type Target = [Option<Arc<ParagraphInfo>>];
    fn deref(&self) -> &Self::Target { &self.0 }
}
impl DerefMut for ParagraphElements<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target { &mut self.0 }
}
impl ParagraphArray {
    fn from_owned(values: Vec<Option<Arc<ParagraphInfo>>>) -> Arc<Self> {
        Arc::new(Self { elements: Mutex::new(values.into_boxed_slice()) })
    }
    /// Same actual element array; never hold this guard across another call.
    pub fn elements(&self) -> ParagraphElements<'_> {
        ParagraphElements(self.elements.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
    }
    /// Original fixed array length.
    pub fn len(&self) -> usize { self.elements().len() }
    /// Original empty-array fact.
    pub fn is_empty(&self) -> bool { self.len() == 0 }
    pub(super) fn get(&self, index: i32) -> Result<Option<Arc<ParagraphInfo>>, CallbackFailure> {
        let (length, value) = {
            let elements = self.elements(); (elements.len(), elements.get(index as usize).cloned())
        };
        value.ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds_message(Some(
            &format!("length={length}; index={index}").to_utf16_vec())))
    }
}

/// Original Spannable PrecomputedText. The inner markup/roots are shared by
/// all its inherited text projections, not copied into a second span authority.
pub struct PrecomputedText {
    text: Arc<SpannableString>, start: i32, end: i32,
    params: Arc<Params>, paragraphs: Arc<ParagraphArray>,
}
impl PrecomputedText {
    /// Original create; a fully compatible PrecomputedText returns SAME object.
    /// # Safety
    /// The original caller serializes Paint and measurement/span callbacks.
    pub unsafe fn create(source: Option<TextRef>, params: Option<Arc<Params>>) -> Result<TextLease, CallbackFailure> {
        let mut paragraphs = None;
        if let Some(previous) = source.as_ref().and_then(|text| text.text().as_any().downcast_ref::<Self>()) {
            let params = params.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            match previous.params.check_usable(params.paint.as_ref(), params.direction,
                params.strategy, params.frequency, params.line_break.as_deref())? {
                2 => return Ok(source.as_ref().expect("actual PrecomputedText").rooted()),
                1 => {
                    if params.strategy == previous.params.strategy && params.frequency == previous.params.frequency {
                        paragraphs = Some(previous.recompute_paragraphs(source.as_ref().expect("actual source"), params, true)?);
                    }
                }
                _ => (),
            }
        }
        if paragraphs.is_none() {
            let text = source.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.text();
            let end = text.len()?;
            paragraphs = Some(Self::create_measured_paragraphs(source.clone(), params.as_deref(), TextRange { start: 0, end }, true)?);
        }
        // Java evaluates this second live length before entering the ctor.
        let source = source.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let end = source.text().len()?;
        let (text, _source) = SpannableString::new_with_source(source.text(), true)?;
        let output = TextRef::new(Arc::new(Self { text, start: 0, end,
            params: params.ok_or_else(native_throwable_sdk::null_pointer_failure)?,
            paragraphs: paragraphs.expect("original paragraphs assigned") }));
        Ok(output.rooted())
    }
    /// Original shared paragraph creation used by StaticLayout too. Empty text
    /// creates an empty array rather than a fabricated zero-width paragraph.
    /// # Safety
    /// Same actual Paint/source/span objects survive the original build calls.
    pub unsafe fn create_measured_paragraphs(source: Option<TextRef>, params: Option<&Params>,
        range: TextRange, compute_layout: bool) -> Result<Arc<ParagraphArray>, CallbackFailure> {
        let source = source.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let params = params.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let hyphenation = hyphenation_mode(params);
        let mut paragraphs = Vec::new();
        let mut start = range.start;
        while start < range.end {
            let mut end = crate::native_text_utils::index_of_range(Some(source.text()), 10,
                TextRange { start, end: range.end })?;
            end = if end < 0 { range.end } else { end.wrapping_add(1) };
            let mut measured = MeasuredParagraph::obtain()?;
            measured.build_for_static_layout(params.paint.clone(), params.line_break.clone(), Some(source.clone()),
                TextRange { start, end }, params.direction, StaticMeasurement { hyphenation, compute_layout, hint: None })?;
            paragraphs.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            paragraphs.push(Some(Arc::new(ParagraphInfo { paragraph_end: end, measured: Some(Arc::from(measured)) })));
            start = end;
        }
        Ok(ParagraphArray::from_owned(paragraphs))
    }
    unsafe fn recompute_paragraphs(&self, source: &TextRef, params: &Params, compute_layout: bool)
        -> Result<Arc<ParagraphArray>, CallbackFailure> {
        let hyphenation = hyphenation_mode(params);
        let mut result = Vec::new();
        let mut index = 0;
        while index < self.paragraph_count() {
            let start = self.paragraph_start(index)?;
            let end = self.paragraph_end(index)?;
            let hint = self.measured_paragraph(index)?;
            let mut measured = MeasuredParagraph::obtain()?;
            measured.build_for_static_layout(params.paint.clone(), params.line_break.clone(), Some(source.clone()),
                TextRange { start, end }, params.direction, StaticMeasurement { hyphenation, compute_layout, hint: hint.as_deref() })?;
            result.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            result.push(Some(Arc::new(ParagraphInfo { paragraph_end: end, measured: Some(Arc::from(measured)) })));
            index += 1;
        }
        Ok(ParagraphArray::from_owned(result))
    }
    /// Original getText returns the actual mutable underlying markup object.
    pub fn text(&self) -> Result<TextLease, CallbackFailure> {
        let text = TextRef::new(self.text.clone());
        Ok(text.rooted())
    }
    /// Original inclusive measurement start.
    pub fn start(&self) -> i32 { self.start }
    /// Original exclusive measurement end.
    pub fn end(&self) -> i32 { self.end }
    /// Same Params allocation.
    pub fn params(&self) -> Arc<Params> { self.params.clone() }
    /// Original current paragraph-info array length.
    pub fn paragraph_count(&self) -> i32 { self.paragraphs.len() as i32 }
    /// Original inclusive-upper Preconditions, followed by its actual access.
    pub fn paragraph_start(&self, index: i32) -> Result<i32, CallbackFailure> {
        self.check_paragraph_index(index)?;
        if index == 0 { Ok(self.start) } else { self.paragraph_end(index.wrapping_sub(1)) }
    }
    /// Original inclusive-upper Preconditions does not suppress array AIOOB at
    /// index==count; that is a different observable error from the range guard.
    pub fn paragraph_end(&self, index: i32) -> Result<i32, CallbackFailure> {
        self.check_paragraph_index(index)?;
        Ok(self.paragraphs.get(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?.paragraph_end)
    }
    /// Original unchecked array/member reads, preserving null measured fields.
    pub fn measured_paragraph(&self, index: i32) -> Result<Option<Arc<MeasuredParagraph>>, CallbackFailure> {
        Ok(self.paragraphs.get(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?.measured.clone())
    }
    /// Same exposed original ParagraphInfo[] allocation, not an equal snapshot.
    pub fn paragraph_info(&self) -> Arc<ParagraphArray> { self.paragraphs.clone() }
    /// Original range checks precede parameter comparison.
    /// # Safety
    /// Same serialized Paint/Params objects as Params.check_usable.
    pub unsafe fn check_usable(&self, range: TextRange, direction: Option<TextDirection>,
        paint: Option<&Arc<Mutex<TextPaint>>>, strategy: i32, frequency: i32,
        config: Option<&LineBreakConfig>) -> Result<i32, CallbackFailure> {
        if self.start != range.start || self.end != range.end { return Ok(0); }
        self.params.check_usable(paint, direction, strategy, frequency, config)
    }
    /// Original linear paragraph lookup, including last-array access on failure.
    pub fn find_paragraph(&self, position: i32) -> Result<i32, CallbackFailure> {
        let mut index = 0;
        while index < self.paragraph_count() {
            if position < self.paragraphs.get(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?.paragraph_end { return Ok(index); }
            index += 1;
        }
        let end = self.paragraphs.get(self.paragraph_count().wrapping_sub(1))?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.paragraph_end;
        Err(native_throwable_sdk::index_out_of_bounds_message(Some(
            &format!("pos must be less than {end}, gave {position}").to_utf16_vec())))
    }
    /// Original ordered guards, zero-width shortcut, then SAME measured result.
    /// # Safety
    /// Hidden measured range calls remain serialized with the original owner.
    pub unsafe fn width(&self, range: TextRange) -> Result<f32, CallbackFailure> {
        self.check_range(range)?;
        if range.start == range.end { return Ok(0.0); }
        let (measured, start) = self.paragraph_for_range(range)?;
        measured.ok_or_else(native_throwable_sdk::null_pointer_failure)?.width(
            TextRange { start: range.start.wrapping_sub(start), end: range.end.wrapping_sub(start) })
    }
    /// Original bounds guards then output-null guard before its zero-range write.
    pub fn bounds(&self, range: TextRange, output: Option<&mut [i32; 4]>) -> Result<(), CallbackFailure> {
        self.check_range(range)?;
        let output = output.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if range.start == range.end { *output = [0; 4]; return Ok(()); }
        let (measured, start) = self.paragraph_for_range(range)?;
        measured.ok_or_else(native_throwable_sdk::null_pointer_failure)?.bounds(
            TextRange { start: range.start.wrapping_sub(start), end: range.end.wrapping_sub(start) }, Some(output))
    }
    /// Original empty-range Paint metrics and nonempty actual paragraph metrics.
    /// # Safety
    /// Same serialized Paint/native paragraph references.
    pub unsafe fn font_metrics(&self, range: TextRange, output: Option<&crate::native_graphics_paint::FontMetricsIntReference>) -> Result<(), CallbackFailure> {
        self.check_range(range)?;
        let output = output.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if range.start == range.end {
            let paint = self.params.paint.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let handle = paint.lock().unwrap_or_else(std::sync::PoisonError::into_inner).paint.as_native_handle();
            let current = crate::native_graphics_paint::font_metrics_int(handle, None);
            output.with_fields(|output| *output = current);
            return Ok(());
        }
        let (measured, start) = self.paragraph_for_range(range)?;
        let measured = measured.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // MeasuredText extent is a pure native return value. Its guards/native
        // read complete before committing the SAME output object; no output
        // snapshot is carried across virtual queries or restored over them.
        let mut fields = crate::native_graphics_paint::FontMetricsInt::default();
        measured.font_metrics(TextRange {
            start: range.start.wrapping_sub(start), end: range.end.wrapping_sub(start) }, Some(&mut fields))?;
        output.with_fields(|output| {
            // MeasuredText.getFontMetricsInt changes these four fields only;
            // leading remains the actual live field, not the temporary's zero.
            output.ascent = fields.ascent; output.descent = fields.descent;
            output.top = fields.top; output.bottom = fields.bottom;
        });
        Ok(())
    }
    /// Original getCharWidthAt checks the exclusive text limit.
    pub fn char_width(&self, offset: i32) -> Result<f32, CallbackFailure> {
        require(offset >= 0 && offset < Text::len(self.text.as_ref())?, "invalid offset")?;
        let index = self.find_paragraph(offset)?;
        let start = self.paragraph_start(index)?;
        let _end = self.paragraph_end(index)?;
        self.measured_paragraph(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?.char_width(offset.wrapping_sub(start))
    }
    /// Original sum of SAME measured allocation accounting, including null errors.
    pub fn memory_usage(&self) -> Result<i32, CallbackFailure> {
        let mut total = 0_i32; let mut index = 0;
        while index < self.paragraph_count() {
            total = total.wrapping_add(self.measured_paragraph(index)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?.memory_usage()?);
            index += 1;
        }
        Ok(total)
    }
    fn check_paragraph_index(&self, index: i32) -> Result<(), CallbackFailure> {
        let count = self.paragraph_count();
        if index >= 0 && index <= count { return Ok(()); }
        let pattern = if index < 0 { "paraIndex is out of range of [%d, %d] (too low)" }
            else { "paraIndex is out of range of [%d, %d] (too high)" };
        let message = native_core_oj::native_formatter_string_argument::format_default_integers(
            &pattern.to_utf16_vec(), &[Some(0), Some(count)])?;
        Err(native_throwable_sdk::illegal_argument_message(Some(&message)))
    }
    fn check_range(&self, range: TextRange) -> Result<(), CallbackFailure> {
        require(range.start >= 0 && range.start <= Text::len(self.text.as_ref())?, "invalid start offset")?;
        require(range.end >= 0 && range.end <= Text::len(self.text.as_ref())?, "invalid end offset")?;
        require(range.start <= range.end, "start offset can not be larger than end offset")
    }
    fn paragraph_for_range(&self, range: TextRange) -> Result<(Option<Arc<MeasuredParagraph>>, i32), CallbackFailure> {
        let index = self.find_paragraph(range.start)?;
        let start = self.paragraph_start(index)?;
        let end = self.paragraph_end(index)?;
        if range.start < start || end < range.end {
            return Err(native_throwable_sdk::illegal_argument_message(Some(&format!(
                "Cannot measured across the paragraph:para: ({start}, {end}), request: ({}, {})",
                range.start, range.end).to_utf16_vec())));
        }
        Ok((self.measured_paragraph(index)?, start))
    }
}
fn require(condition: bool, message: &str) -> Result<(), CallbackFailure> {
    if condition { Ok(()) } else { Err(native_throwable_sdk::illegal_argument_message(Some(
        &message.to_utf16_vec()))) }
}
fn hyphenation_mode(params: &Params) -> i32 {
    if params.strategy == 0 || params.frequency == 0 { 0 }
    else if params.frequency == 3 || params.frequency == 4 { 2 } else { 1 }
}

impl StyleText for PrecomputedText {
    fn len(&self) -> Result<i32, CallbackFailure> { Text::len(self.text.as_ref()) }
    fn char_at(&self, offset: i32) -> Result<u16, CallbackFailure> { Text::char_at(self.text.as_ref(), offset) }
    fn style_spans(&self) -> Option<&dyn StyleSpanned> { Some(self) }
}
impl StyleSpanned for PrecomputedText {
    fn span_start_by_identity(&self, identity: usize) -> Result<i32, CallbackFailure> {
        self.text.as_style_text().style_spans().expect("actual SpannableString").span_start_by_identity(identity)
    }
    fn span_end_by_identity(&self, identity: usize) -> Result<i32, CallbackFailure> {
        self.text.as_style_text().style_spans().expect("actual SpannableString").span_end_by_identity(identity)
    }
}
impl Text for PrecomputedText {
    fn as_any(&self) -> &dyn std::any::Any { self }
    fn as_style_text(&self) -> &dyn StyleText { self }
    fn len(&self) -> Result<i32, CallbackFailure> { Text::len(self.text.as_ref()) }
    fn char_at(&self, index: i32) -> Result<u16, CallbackFailure> { Text::char_at(self.text.as_ref(), index) }
    fn get_chars(&self, range: TextRange, destination: &mut [u16], mut offset: i32) -> Result<(), CallbackFailure> {
        // PrecomputedText implements Spannable, NOT GetChars. TextUtils's
        // generic CharSequence loop keeps each actual charAt/store point.
        for index in range.start..range.end {
            let ch = Text::char_at(self.text.as_ref(), index)?;
            let target = destination.get_mut(offset as usize).ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds_message(None))?;
            *target = ch; offset = offset.wrapping_add(1);
        }
        Ok(())
    }
    fn to_utf16(&self) -> Result<Vec<u16>, CallbackFailure> { self.text.to_utf16() }
    fn string_value(&self) -> Result<Arc<Vec<u16>>, CallbackFailure> { self.text.string_value() }
    fn sub_sequence(&self, range: TextRange) -> Result<TextLease, CallbackFailure> {
        let sub = self.text.sub_sequence(range)?;
        // The original Params and nonmetric markup remain same references;
        // create performs fresh measured paragraphs for this new subsequence.
        (|| unsafe { Self::create(Some(sub.resident()), Some(self.params.clone())) })()
    }
    fn spanned(&self) -> Option<&dyn Spanned> { Some(self) }
    fn spannable(&self) -> Option<&dyn Spannable> { Some(self) }
    fn precomputed_text(&self) -> Option<&dyn crate::native_canvas::CanvasPrecomputedText> { Some(self) }
}
impl crate::native_canvas::CanvasPrecomputedText for PrecomputedText {
    fn find_paragraph(&self, start: i32) -> Result<i32, CallbackFailure> { Self::find_paragraph(self, start) }
    fn paragraph_end(&self, paragraph: i32) -> Result<i32, CallbackFailure> { Self::paragraph_end(self, paragraph) }
    fn paragraph_start(&self, paragraph: i32) -> Result<i32, CallbackFailure> { Self::paragraph_start(self, paragraph) }
    fn measured_text(&self, paragraph: i32) -> Result<Option<Arc<dyn crate::native_canvas::CanvasMeasuredText>>, CallbackFailure> {
        let paragraph = self.measured_paragraph(paragraph)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(paragraph.measured_text().map(|text| text as Arc<dyn crate::native_canvas::CanvasMeasuredText>))
    }
}
impl Spanned for PrecomputedText {
    fn as_text(&self) -> &dyn Text { self }
    fn get_spans(&self, range: TextRange, kind: Option<SpanKind>, insertion_order: bool) -> Result<Vec<Span>, CallbackFailure> {
        self.text.get_spans(range, kind, insertion_order)
    }
    fn span_start(&self, what: &Span) -> Result<i32, CallbackFailure> { self.text.span_start(what) }
    fn span_end(&self, what: &Span) -> Result<i32, CallbackFailure> { self.text.span_end(what) }
    fn span_flags(&self, what: &Span) -> Result<i32, CallbackFailure> { self.text.span_flags(what) }
    fn next_span_transition(&self, start: i32, limit: i32, kind: Option<SpanKind>) -> Result<i32, CallbackFailure> {
        self.text.next_span_transition(start, limit, kind)
    }
}
impl Spannable for PrecomputedText {
    fn as_spanned(&self) -> &dyn Spanned { self }
    fn set_span(&self, what: Span, range: TextRange, flags: i32) -> Result<(), CallbackFailure> {
        require(what.object().metric_affecting_span().is_none(), "MetricAffectingSpan can not be set to PrecomputedText.")?;
        self.text.set_span(what, range, flags)
    }
    fn remove_span(&self, what: &Span, flags: i32) -> Result<(), CallbackFailure> {
        require(what.object().metric_affecting_span().is_none(), "MetricAffectingSpan can not be removed from PrecomputedText.")?;
        self.text.remove_span(what, flags)
    }
}
