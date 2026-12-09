// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original BoringLayout constructor/reuse, rich text, ellipsizing and metrics.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{Alignment, TextDirection, android_bidi, text_line::{Set, TextLine}};
use crate::native_graphics_paint::FontMetricsInt;
use native_handler_runtime::CallbackFailure;
use crate::native_spannable::{TextRef, TruncateAt};
use crate::native_text_paint::TextPaint;
use std::sync::{Arc, Mutex};

/// Original BoringLayout.Metrics, including its inherited FontMetricsInt values.
#[derive(Clone, Copy, Default)]
pub struct Metrics {
    /// Same base/fallback font extent and original metric rounding.
    pub font: FontMetricsInt,
    /// Original ceil-rounded full-line advance.
    pub width: i32,
}

/// Existing original String call, projected onto the same CharSequence owner.
/// # Safety
/// The actual Paint/metrics are serialized by the original View caller.
pub unsafe fn is_boring(text: Arc<Vec<u16>>, paint: Arc<Mutex<TextPaint>>,
    direction: TextDirection, fallback: bool, reuse: Option<Arc<Mutex<Metrics>>>)
    -> Result<Option<Arc<Mutex<Metrics>>>, CallbackFailure> {
    is_boring_text(Some(crate::native_spannable::PlainText::from_value(text)), Some(paint), Some(direction), fallback, reuse)
}
/// Original complete isBoring CharSequence path, including GetChars finally,
/// nullable heuristic, ParagraphStyle rejection and SAME Metrics output.
/// # Safety
/// Same serialized actual Paint/text/metrics and full callback sources.
pub unsafe fn is_boring_text(text: Option<crate::native_spannable::TextRef>, paint: Option<Arc<Mutex<TextPaint>>>,
    direction: Option<TextDirection>, fallback: bool, reuse: Option<Arc<Mutex<Metrics>>>)
    -> Result<Option<Arc<Mutex<Metrics>>>, CallbackFailure> {
    let text = text.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    // Same original read supplies its qualification. isBoring does not return
    // text or create another subscriber for this ordinary synchronous query.
    let length = text.text().len()?;
    let buffer = crate::native_spannable::text_utils::obtain(500)?;
    let interesting: Result<bool, CallbackFailure> = (|| {
        let mut start = 0_i32;
        while start < length {
            let end = start.wrapping_add(500).min(length);
            text.text().get_chars_into(crate::native_spannable::TextRange { start, end }, &buffer, 0)?;
            let values = buffer.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            for index in 0..end.wrapping_sub(start) {
                let ch = *values.get(index as usize)
                    .ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds_message(None))?;
                if ch == 10 || ch == 9 || could_affect_rtl(ch) { return Ok(true); }
            }
            drop(values);
            start = start.wrapping_add(500);
        }
        Ok(false)
    })();
    // Unlike TextLine recycling below, original hasAnyInterestingChars
    // returns its temporary in a finally even on virtual getChars failure.
    crate::native_spannable::text_utils::recycle(buffer);
    if interesting? { return Ok(None); }
    if let Some(direction) = direction {
        if direction.is_rtl_text(Some(text.text()), 0, length)? { return Ok(None); }
    }
    if let Some(spanned) = text.text().spanned() {
        let styles = spanned.get_spans_rooted(crate::native_spannable::TextRange { start: 0, end: length },
            Some(crate::native_spannable::SpanKind::ParagraphStyle), true)?;
        if !styles.is_empty() { return Ok(None); }
    }
    let metrics = match reuse { Some(metrics) => {
        *metrics.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Metrics::default(); metrics
    }, None => Arc::new(Mutex::new(Metrics::default())) };
    let font = crate::native_graphics_paint::FontMetricsIntReference::from_inherited(metrics.clone(), |metrics| &mut metrics.font);
    let mut line = TextLine::obtain()?;
    line.set(Set { paint, text: Some(text.clone()),
        range: crate::native_spannable::TextRange { start: 0, end: length }, direction: 1,
        directions: Some(android_bidi::all_ltr()), has_tabs: false, tabs: None,
        ellipsis: crate::native_spannable::TextRange { start: 0, end: 0 }, fallback })?;
    let width = line.metrics(Some(&font))?.ceil() as i32;
    metrics.lock().unwrap_or_else(std::sync::PoisonError::into_inner).width = width;
    TextLine::recycle(line);
    Ok(Some(metrics))
}
use crate::native_text_utils_characters::could_affect_rtl;

struct Fields {
    text: Option<TextRef>,
    paint: Option<Arc<Mutex<TextPaint>>>,
    drawing_paint: Option<Arc<Mutex<TextPaint>>>,
    width: i32,
    alignment: Option<Alignment>,
    _spacing_multiplier: f32,
    _spacing_add: f32,
    ellipsized_width: i32,
    direct: Option<Arc<Vec<u16>>>,
    bottom: i32,
    descent: i32,
    max: f32,
    top_padding: i32,
    bottom_padding: i32,
    ellipsized_start: i32, ellipsized_count: i32, fallback: bool, spanned: bool,
}
/// Original optional ellipsizing constructor's width/method/fallback arguments.
pub struct Ellipsis {
    /// Nullable original TruncateAt reference.
    pub method: Option<TruncateAt>,
    /// Original requested ellipsized width.
    pub width: i32,
    /// Original fallback-font line spacing flag.
    pub fallback: bool,
}
/// Original BoringLayout constructor/reuse arguments, without flattening text
/// or copying its inherited Metrics. None ellipsis means the legacy no-ellipsis
/// overload; Some retains the original overload even when its method is null.
pub struct Arguments {
    /// Same nullable CharSequence.
    pub text: Option<TextRef>,
    /// Same nullable TextPaint.
    pub paint: Option<Arc<Mutex<TextPaint>>>,
    /// Original outer width.
    pub width: i32,
    /// Nullable original alignment.
    pub alignment: Option<Alignment>,
    /// Multiplier then addition, retained by the legacy constructor.
    pub spacing: [f32; 2],
    /// SAME nullable Metrics object, including inherited font fields.
    pub metrics: Option<Arc<Mutex<Metrics>>>,
    /// Original extra-font-padding flag.
    pub include_pad: bool,
    /// Actual constructor overload and its additional arguments.
    pub ellipsis: Option<Ellipsis>,
}
/// Same one-line BoringLayout with its original shared Paint and private work Paint.
pub struct BoringLayout { fields: Mutex<Fields>, work_paint: Arc<Mutex<TextPaint>>,
    line_background_spans: Mutex<Option<Arc<super::SpanSet>>> }

impl BoringLayout {
    /// Original make/constructor family, retaining whole text and callback
    /// sources through construction and the returned same-object Layout lease.
    /// # Safety
    /// Original UI owner serializes this text/Paint/Metrics and callback use.
    pub unsafe fn make(arguments: Arguments) -> Result<super::LayoutLease, CallbackFailure> {
        let work_paint = Arc::new(Mutex::new(TextPaint::new(1)?));
        check_width(arguments.width)?;
        if let Some(paint) = &arguments.paint {
            let mut paint = paint.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            paint.background_color = 0; paint.baseline_shift = 0;
        }
        let spanned = arguments.text.as_ref().map_or(false, |text| text.text().spanned().is_some());
        let layout = Arc::new(Self { fields: Mutex::new(Fields { text: arguments.text.clone(),
            paint: arguments.paint.clone(), drawing_paint: None, width: arguments.width, alignment: arguments.alignment,
            _spacing_multiplier: arguments.spacing[0], _spacing_add: arguments.spacing[1],
            ellipsized_width: 0, direct: None, bottom: 0, descent: 0, max: 0.0,
            top_padding: 0, bottom_padding: 0, ellipsized_start: 0, ellipsized_count: 0,
            fallback: false, spanned }), work_paint, line_background_spans: Mutex::new(None) });
        layout.complete(&arguments, false)?;
        Ok(super::LayoutLease::new(layout))
    }
    /// Original replaceOrMake uses SAME Layout, preserving no-pad old values
    /// and not resetting the Paint extras as superclass construction does.
    /// # Safety
    /// The original caller has exclusive serial reuse, retaining all sources.
    pub unsafe fn replace_or_make(self: &Arc<Self>, arguments: Arguments)
        -> Result<super::LayoutLease, CallbackFailure> {
        self.complete(&arguments, true)?;
        Ok(super::LayoutLease::new(self.clone()))
    }
    fn replace_with(&self, text: Option<TextRef>, arguments: &Arguments, spacing: [f32; 2])
        -> Result<(), CallbackFailure> {
        check_width(arguments.width)?;
        let spanned = text.as_ref().map_or(false, |text| text.text().spanned().is_some());
        self.publish_text(text, Some((arguments, spacing, spanned)))
    }
    fn publish_text(&self, text: Option<TextRef>, replacement: Option<(&Arguments, [f32; 2], bool)>)
        -> Result<(), CallbackFailure> {
        if let Some((arguments, spacing, spanned)) = replacement {
            let retired = {
                let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let old = (std::mem::replace(&mut fields.text, text),
                    std::mem::replace(&mut fields.paint, arguments.paint.clone()));
                fields.width = arguments.width; fields.alignment = arguments.alignment;
                fields._spacing_multiplier = spacing[0]; fields._spacing_add = spacing[1];
                fields.spanned = spanned;
                old
            };
            drop(retired);
        }
        Ok(())
    }
    unsafe fn complete(&self, arguments: &Arguments, reuse: bool) -> Result<Option<crate::native_spannable::TextLease>, CallbackFailure> {
        let mut transformed = None;
        let result: Result<(), CallbackFailure> = (|| {
            let trust = match &arguments.ellipsis {
                None => {
                    if reuse { self.replace_with(arguments.text.clone(), arguments, arguments.spacing)?; }
                    let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    fields.ellipsized_width = arguments.width;
                    fields.ellipsized_start = 0; fields.ellipsized_count = 0;
                    true
                }
                Some(ellipse) if matches!(ellipse.method, None | Some(TruncateAt::Marquee)) => {
                    if reuse { self.replace_with(arguments.text.clone(), arguments, [1.0, 0.0])?; }
                    let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    fields.ellipsized_width = arguments.width;
                    fields.ellipsized_start = 0; fields.ellipsized_count = 0;
                    true
                }
                Some(ellipse) => {
                    transformed = Some(crate::native_text_utils::ellipsize(arguments.text.clone(), arguments.paint.clone(), ellipse.width as f32, ellipse.method, true, Some(self))?);
                    let output = transformed.as_ref().expect("actual returned ellipsis text").resident();
                    self.replace_with(Some(output), arguments, if reuse { [1.0, 0.0] } else { arguments.spacing })?;
                    self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ellipsized_width = ellipse.width;
                    false
                }
            };
            let fallback = arguments.ellipsis.as_ref().map_or(false, |ellipse| ellipse.fallback);
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).fallback = fallback;
            let text = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).text.clone();
            match &transformed {
                Some(_source) => self.init(text, arguments, trust, fallback),
                None => self.init(text, arguments, trust, fallback),
            }
        })();
        match result {
            Ok(()) => Ok(transformed),
            Err(error) => Err(error),
        }
    }
    unsafe fn init(&self, source: Option<TextRef>, arguments: &Arguments, trust: bool, fallback: bool)
        -> Result<(), CallbackFailure> {
        let direct = match source.as_ref() {
            Some(source) if source.text().as_any().is::<crate::native_spannable::PlainText>()
                && arguments.alignment == Some(Alignment::Normal) => Some(source.text().string_value()?),
            _ => None,
        };
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).direct = direct;
        let retired = std::mem::replace(&mut self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).drawing_paint,
            arguments.paint.clone());
        drop(retired);
        let metrics = arguments.metrics.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let spacing = {
            let metrics = metrics.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if arguments.include_pad { metrics.font.bottom.wrapping_sub(metrics.font.top) }
            else { metrics.font.descent.wrapping_sub(metrics.font.ascent) }
        };
        let descent = {
            let metrics = metrics.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if arguments.include_pad { metrics.font.bottom } else { metrics.font.descent }
        };
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).descent = descent;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).bottom = spacing;
        if trust {
            let width = metrics.lock().unwrap_or_else(std::sync::PoisonError::into_inner).width;
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).max = width as f32;
        } else {
            let mut line = TextLine::obtain()?;
            let length = source.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.text().len()?;
            let (start, count) = {
                let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                (fields.ellipsized_start, fields.ellipsized_count)
            };
            line.set(Set { paint: arguments.paint.clone(), text: source.clone(),
                range: crate::native_spannable::TextRange { start: 0, end: length }, direction: 1,
                directions: Some(android_bidi::all_ltr()), has_tabs: false, tabs: None,
                ellipsis: crate::native_spannable::TextRange { start, end: start.wrapping_add(count) }, fallback })?;
            let width = line.metrics(None)?.ceil() as i32;
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).max = width as f32;
            TextLine::recycle(line);
        }
        if arguments.include_pad {
            let top = { let metrics = metrics.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                metrics.font.top.wrapping_sub(metrics.font.ascent) };
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).top_padding = top;
            let bottom = { let metrics = metrics.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                metrics.font.bottom.wrapping_sub(metrics.font.descent) };
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).bottom_padding = bottom;
        }
        Ok(())
    }
    /// Original Layout width.
    pub fn width(&self) -> i32 { self.fields.lock().unwrap_or_else(|e| e.into_inner()).width }
    /// Original non-ellipsizing width, not recomputed from the line extent.
    pub fn ellipsized_width(&self) -> i32 { self.fields.lock().unwrap_or_else(|e| e.into_inner()).ellipsized_width }
    /// Original one-line height from getLineTop(1).
    pub fn height(&self) -> i32 { self.line_top(1) }
    /// Original BoringLayout line count, including an empty String.
    pub fn line_count(&self) -> i32 { 1 }
    /// Original zero first-line top; every nonzero line index returns mBottom.
    pub fn line_top(&self, line: i32) -> i32 {
        if line == 0 { 0 } else { self.fields.lock().unwrap_or_else(|e| e.into_inner()).bottom }
    }
    /// Original maximum line advance cached by init.
    pub fn line_max(&self) -> f32 { self.fields.lock().unwrap_or_else(|e| e.into_inner()).max }
    /// Same Layout.Alignment value saved by construction/reuse.
    pub fn alignment(&self) -> Option<Alignment> { self.fields.lock().unwrap_or_else(|e| e.into_inner()).alignment }
    /// Original increaseWidthTo, including the RuntimeException on a reduction.
    pub fn increase_width_to(&self, width: i32) -> Result<(), CallbackFailure> {
        let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
        if width < fields.width { return Err(native_throwable_sdk::runtime_exception_message(Some(
            &"attempted to reduce Layout width".to_utf16_vec()))); }
        fields.width = width;
        Ok(())
    }
    /// Actual Layout.draw six-argument overload used by TextView. Empty current
    /// highlight lists/no spans still take getLineRange/drawWithoutText/drawText,
    /// not BoringLayout's unrelated four-argument direct-String override.
    /// # Safety
    /// Same serialized Layout/View/Canvas source survives all callbacks/errors.
    pub unsafe fn draw(self: &Arc<Self>, canvas: &crate::native_render_node::canvas::DrawingCanvas<'_>) -> Result<(), CallbackFailure> {
        super::LayoutRead::new(&(self.clone() as Arc<dyn super::Layout>)).draw(canvas, &super::Highlights::none())
    }
    /// Original BoringLayout four-argument draw override. This is distinct from
    /// TextView's actual six-argument superclass draw entry above.
    /// # Safety
    /// Same actual Canvas/Path/Paint/layout sources remain live and serialized.
    pub unsafe fn draw_with_selection(self: &Arc<Self>, canvas: &crate::native_render_node::canvas::DrawingCanvas<'_>,
        selection: Option<Arc<Mutex<crate::native_graphics_path::Path>>>,
        selection_paint: Option<super::HighlightPaint>, offset: i32) -> Result<(), CallbackFailure> {
        let direct = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).direct.clone();
        if let Some(direct) = direct.filter(|_| selection.is_none()) {
            let (paint, baseline) = {
                let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                (fields.drawing_paint.clone(), fields.bottom.wrapping_sub(fields.descent))
            };
            let paint = paint.map(|paint| crate::native_text_paint::TextPaintReference::from_shared(paint));
            let handle = paint.as_ref().map_or(std::ptr::null_mut(), |paint| paint.paint_handle());
            let result = canvas.draw_text_with_owner_paint(&direct, 0.0, baseline as f32, handle);
            return result;
        }
        super::LayoutRead::new(&(self.clone() as Arc<dyn super::Layout>)).draw(canvas, &super::Highlights { paths: None, paints: None,
            selection, selection_paint, cursor_offset: offset })
    }
}
impl crate::native_text_utils::EllipsizeCallback for BoringLayout {
    fn ellipsized(&self, start: i32, end: i32) -> Result<(), CallbackFailure> {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.ellipsized_start = start;
        fields.ellipsized_count = end.wrapping_sub(start);
        Ok(())
    }
}
fn check_width(width: i32) -> Result<(), CallbackFailure> {
    if width < 0 {
        Err(native_throwable_sdk::illegal_argument_message(Some(
            &format!("Layout: {} < 0", width).to_utf16_vec())))
    } else { Ok(()) }
}

// Same BoringLayout projected onto its actual Layout superclass. No new text,
// line table, Paint or selection state is installed by any of these facets.
impl super::Layout for BoringLayout {
    fn boring_layout(self: Arc<Self>) -> Option<Arc<Self>> { Some(self) }
    fn boring_value(&self) -> Option<&Self> { Some(self) }
    fn resident_text(&self) -> Option<crate::native_spannable::TextRef> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).text.clone()
    }
    fn paint(&self) -> Option<Arc<Mutex<TextPaint>>> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).paint.clone()
    }
    fn work_paint(&self) -> Arc<Mutex<TextPaint>> { self.work_paint.clone() }
    fn style_layout(&self) -> &dyn crate::native_text_style_interfaces::StyleLayout { self }
    fn line_background_spans(&self) -> Arc<super::SpanSet> {
        self.line_background_spans.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_or_insert_with(|| Arc::new(super::SpanSet::new(crate::native_spannable::SpanKind::LineBackground))).clone()
    }
    fn width(&self) -> i32 { BoringLayout::width(self) }
    fn increase_width_to(&self, width: i32) -> Result<(), CallbackFailure> { BoringLayout::increase_width_to(self, width) }
    fn alignment(&self) -> Option<Alignment> { BoringLayout::alignment(self) }
    fn spacing_multiplier(&self) -> f32 {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)._spacing_multiplier
    }
    fn spacing_add(&self) -> f32 {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)._spacing_add
    }
    fn text_direction(&self) -> Option<TextDirection> { Some(TextDirection::FirstStrongLtr) }
    fn is_spanned_text(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).spanned
    }
    fn justification_mode(&self) -> i32 { 0 }
    fn line_count(&self) -> Result<i32, CallbackFailure> { Ok(1) }
    fn line_top(&self, line: i32) -> Result<i32, CallbackFailure> { Ok(BoringLayout::line_top(self, line)) }
    fn line_descent(&self, _line: i32) -> Result<i32, CallbackFailure> {
        Ok(self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).descent)
    }
    fn line_start(&self, line: i32) -> Result<i32, CallbackFailure> {
        if line == 0 { return Ok(0); }
        let text = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).text.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        text.text().len()
    }
    fn paragraph_direction(&self, _line: i32) -> Result<i32, CallbackFailure> { Ok(1) }
    fn line_contains_tab(&self, _line: i32) -> Result<bool, CallbackFailure> { Ok(false) }
    fn line_directions(&self, _line: i32) -> Result<Option<Arc<android_bidi::Directions>>, CallbackFailure> {
        Ok(Some(android_bidi::all_ltr()))
    }
    fn top_padding(&self) -> Result<i32, CallbackFailure> {
        Ok(self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).top_padding)
    }
    fn bottom_padding(&self) -> Result<i32, CallbackFailure> {
        Ok(self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).bottom_padding)
    }
    fn ellipsis_start(&self, _line: i32) -> Result<i32, CallbackFailure> {
        Ok(self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ellipsized_start)
    }
    fn ellipsis_count(&self, _line: i32) -> Result<i32, CallbackFailure> {
        Ok(self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ellipsized_count)
    }
    fn ellipsized_width(&self) -> i32 { BoringLayout::ellipsized_width(self) }
    fn fallback_line_spacing_enabled(&self) -> Result<bool, CallbackFailure> {
        Ok(self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).fallback)
    }

}
impl crate::native_text_style_interfaces::StyleLayout for BoringLayout {
    fn line_for_offset(&self, offset: i32) -> Result<i32, CallbackFailure> {
        super::Layout::line_for_offset(self, offset)
    }
    fn line_top(&self, line: i32) -> Result<i32, CallbackFailure> { super::Layout::line_top(self, line) }
    fn line_bottom(&self, line: i32, include_spacing: bool) -> Result<i32, CallbackFailure> {
        super::Layout::line_bottom(self, line, include_spacing)
    }
    fn line_extra(&self, line: i32) -> Result<i32, CallbackFailure> { super::Layout::line_extra(self, line) }
}
