// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/text/StaticLayout.java
// Copyright (C) 2006 The Android Open Source Project

//! Original StaticLayout Builder/line table. Paragraph breaking remains in
//! the original shared LineBreaker/MeasuredParagraph/Minikin owners.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod builder;
mod generate;
mod output;
use super::{Alignment, Layout, TextDirection, SpanSet, android_bidi::Directions,
    ellipsizer::Ellipsizer};
use native_handler_runtime::CallbackFailure;
use crate::native_line_break_config::LineBreakConfig;
use crate::native_line_breaker::Indents;
use crate::native_spannable::{TextRange, TextRef, TruncateAt};
use crate::native_text_paint::TextPaint;
use std::sync::{Arc, Mutex};
pub use builder::Builder;

/// Original deprecated constructor arguments, folded without validating or
/// normalizing their nullable values before the original superclass reads.
pub struct LegacyArguments {
    /// Same original source and range; the source is not copied.
    pub source: Option<TextRef>,
    /// Original buffer start/end.
    pub range: TextRange,
    /// Same nullable TextPaint allocation.
    pub paint: Option<Arc<Mutex<TextPaint>>>,
    /// Original outer width.
    pub width: i32,
    /// Original nullable alignment.
    pub alignment: Option<Alignment>,
    /// Original nullable direction heuristic.
    pub direction: Option<TextDirection>,
    /// Original multiplier followed by addition.
    pub spacing: [f32; 2],
    /// Original padding flag.
    pub include_pad: bool,
    /// Original nullable ellipsize and its width.
    pub ellipsize: Option<TruncateAt>,
    /// Original ellipsized width, including its zero default.
    pub ellipsized_width: i32,
    /// Original maximum line count.
    pub maximum_lines: i32,
}
type LineArray = Arc<Mutex<Box<[i32]>>>;
type DirectionArray = Arc<Mutex<Box<[Option<Arc<Directions>>]>>>;
struct Fields {
    width: i32, alignment: Option<Alignment>, direction: Option<TextDirection>,
    spacing_mult: f32, spacing_add: f32, paint: Option<Arc<Mutex<TextPaint>>>,
    columns: usize, ellipsized_width: i32, maximum_lines: i32, justification: i32,
    left_indents: Option<Indents>, right_indents: Option<Indents>,
    line_count: i32, top_padding: i32, bottom_padding: i32, fallback: bool,
    ellipsized: bool, max_line_height: i32, lines: Option<LineArray>,
    directions: Option<DirectionArray>,
}
/// Actual StaticLayout with its own original line table and original superclass
/// Paint/text. No second selection, span store or line-break authority.
pub struct StaticLayout {
    fields: Mutex<Fields>, source: Option<TextRef>, ellipsizer: Option<Arc<Ellipsizer>>,
    work_paint: Arc<Mutex<TextPaint>>, background_spans: Mutex<Option<Arc<SpanSet>>>
}
impl StaticLayout {
    unsafe fn construct(builder: &Builder) -> Result<Arc<Self>, CallbackFailure> {
        let settings = builder.snapshot();
        let layout = Self::superclass(settings.text, settings.paint, settings.width, settings.alignment,
            settings.direction, [settings.spacing_mult, settings.spacing_add], settings.ellipsize)?;
        let settings = builder.snapshot();
        layout.initialize(settings.ellipsized_width, settings.ellipsize, settings.width, settings.max_lines)?;
        {
            let mut fields = layout.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.left_indents = settings.left_indents; fields.right_indents = settings.right_indents;
            fields.justification = settings.justification;
        }
        // Original generate reads the Builder again after construction.
        layout.generate(builder, builder.snapshot().include_pad, builder.snapshot().include_pad)?;
        Ok(layout)
    }
    unsafe fn superclass(source: Option<TextRef>, paint: Option<Arc<Mutex<TextPaint>>>, width: i32,
        alignment: Option<Alignment>, direction: Option<TextDirection>, spacing: [f32; 2],
        ellipsize: Option<TruncateAt>) -> Result<Arc<Self>, CallbackFailure> {
        let ellipsizer = ellipsize.map(|_| Ellipsizer::new(source.clone()));
        // Original Ellipsizer argument is created before Layout's field initializer.
        let work_paint = Arc::new(Mutex::new(TextPaint::new(1)?));
        if width < 0 { return Err(native_throwable_sdk::illegal_argument_message(Some(
            &format!("Layout: {width} < 0").to_utf16_vec()))); }
        if let Some(paint) = &paint {
            let mut paint = paint.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            paint.background_color = 0; paint.baseline_shift = 0;
        }
        let layout = Arc::new(Self { source, ellipsizer,
            fields: Mutex::new(Fields { width, alignment, direction, spacing_mult: spacing[0],
                spacing_add: spacing[1], paint, columns: 0,
                ellipsized_width: 0, maximum_lines: i32::MAX, justification: 0,
                left_indents: None, right_indents: None, line_count: 0, top_padding: 0,
                bottom_padding: 0, fallback: false, ellipsized: false, max_line_height: -1,
                lines: None, directions: None }), work_paint,
            background_spans: Mutex::new(None) });
        Ok(layout)
    }
    fn initialize(self: &Arc<Self>, ellipsized_width: i32, ellipsize: Option<TruncateAt>, width: i32,
        maximum_lines: i32) -> Result<(), CallbackFailure> {
        if let Some(ellipsizer) = &self.ellipsizer {
            let actual: Arc<dyn Layout> = self.clone();
            ellipsizer.attach(Arc::downgrade(&actual), ellipsized_width, ellipsize);
        }
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.ellipsized_width = if ellipsize.is_some() { ellipsized_width } else { width };
            fields.columns = if ellipsize.is_some() { 7 } else { 5 };
            fields.directions = Some(array(2)?);
            fields.lines = Some(array(fields.columns * 2)?);
            fields.maximum_lines = maximum_lines;
        }
        Ok(())
    }
    /// Original deprecated whole-text constructor, including source.length
    /// BEFORE superclass construction and the original zero ellipsized width.
    /// # Safety
    /// The actual text/Paint owner serializes layout and holds original roots.
    pub unsafe fn from_text(source: Option<TextRef>, paint: Option<Arc<Mutex<TextPaint>>>, width: i32,
        alignment: Option<Alignment>, spacing: [f32; 2], include_pad: bool)
        -> Result<crate::native_text_layout::LayoutLease, CallbackFailure> {
        let end = source.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.text().len()?;
        Self::from_legacy(LegacyArguments { source, range: TextRange { start: 0, end }, paint,
            width, alignment, direction: Some(TextDirection::FirstStrongLtr), spacing, include_pad,
            ellipsize: None, ellipsized_width: 0, maximum_lines: i32::MAX })
    }
    /// Original complete deprecated constructor. It does NOT call Builder.build
    /// or reviseLineBreakConfig, nor copy any Builder indent/justification state.
    /// # Safety
    /// Original layout owner keeps the same text/Paint/targets through callbacks.
    pub unsafe fn from_legacy(arguments: LegacyArguments) -> Result<crate::native_text_layout::LayoutLease, CallbackFailure> {
        let layout = Self::superclass(arguments.source.clone(), arguments.paint.clone(), arguments.width,
            arguments.alignment, arguments.direction, arguments.spacing, arguments.ellipsize)?;
        let builder = Builder::obtain(arguments.source, arguments.range, arguments.paint, arguments.width)?;
        builder.set_alignment(arguments.alignment).set_text_direction(arguments.direction)
            .set_line_spacing(arguments.spacing[1], arguments.spacing[0]).set_include_pad(arguments.include_pad)
            .set_ellipsized_width(arguments.ellipsized_width).set_ellipsize(arguments.ellipsize)
            .set_max_lines(arguments.maximum_lines);
        layout.initialize(arguments.ellipsized_width, arguments.ellipsize, arguments.width, arguments.maximum_lines)?;
        layout.generate(&builder, builder.snapshot().include_pad, builder.snapshot().include_pad)?;
        let result = crate::native_text_layout::LayoutLease::new(layout);
        builder.recycle()?;
        Ok(result)
    }
    /// Original package-private empty line-table constructor, used by the SAME
    /// DynamicLayout cache object. It has null Paint and no generated lines.
    pub(in crate::native_text_layout) unsafe fn for_dynamic(text: Option<TextRef>) -> Result<Arc<Self>, CallbackFailure> {
        let layout = Self::superclass(text, None, 0, None, Some(TextDirection::FirstStrongLtr), [0.0, 0.0], None)?;
        {
            let mut fields = layout.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.columns = 7;
            fields.directions = Some(array(2)?);
            fields.lines = Some(array(14)?);
        }
        Ok(layout)
    }
    fn line_value(&self, line: i32, column: usize) -> Result<i32, CallbackFailure> {
        let (index, lines) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let index = line.wrapping_mul(fields.columns as i32).wrapping_add(column as i32);
            (index, fields.lines.as_ref().expect("original constructed line array").clone())
        };
        let (length, value) = {
            let lines = lines.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (lines.len(), lines.get(index as usize).copied())
        };
        value.ok_or_else(|| array_index_error(length, index))
    }
    fn total_insets(&self, line: i32) -> Result<f32, CallbackFailure> {
        let (left, right) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.left_indents.clone(), fields.right_indents.clone())
        };
        let mut total = indent_at(left.as_ref(), line)?;
        total = total.wrapping_add(indent_at(right.as_ref(), line)?);
        Ok(total as f32)
    }
}
impl Layout for StaticLayout {
    fn resident_text(&self) -> Option<TextRef> {
        match &self.ellipsizer { Some(ellipsizer) => Some(ellipsizer.reference()), None => self.source.clone() }
    }
    fn paint(&self) -> Option<Arc<Mutex<TextPaint>>> { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).paint.clone() }
    fn work_paint(&self) -> Arc<Mutex<TextPaint>> { self.work_paint.clone() }
    fn style_layout(&self) -> &dyn crate::native_text_style_interfaces::StyleLayout { self }
    fn line_background_spans(&self) -> Arc<SpanSet> {
        self.background_spans.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_or_insert_with(|| Arc::new(SpanSet::new(crate::native_spannable::SpanKind::LineBackground))).clone()
    }
    fn width(&self) -> i32 { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).width }
    fn increase_width_to(&self, width: i32) -> Result<(), CallbackFailure> {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if width < fields.width { return Err(native_throwable_sdk::runtime_exception_message(Some(
            &"attempted to reduce Layout width".to_utf16_vec()))); }
        fields.width = width; Ok(())
    }
    fn alignment(&self) -> Option<Alignment> { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).alignment }
    fn spacing_multiplier(&self) -> f32 { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).spacing_mult }
    fn spacing_add(&self) -> f32 { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).spacing_add }
    fn text_direction(&self) -> Option<TextDirection> { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).direction }
    fn is_spanned_text(&self) -> bool { self.source.as_ref().map_or(false, |source| source.text().spanned().is_some()) }
    fn justification_mode(&self) -> i32 { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).justification }
    fn line_count(&self) -> Result<i32, CallbackFailure> { Ok(self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).line_count) }
    fn line_for_vertical(&self, vertical: i32) -> Result<i32, CallbackFailure> {
        // Original Static override captures the current line array once and
        // reads its own final column count; it does not dispatch line_top.
        let (mut high, columns, lines) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.line_count, fields.columns as i32,
                fields.lines.as_ref().expect("original constructed line array").clone())
        };
        let mut low = -1_i32;
        while high.wrapping_sub(low) > 1 {
            let guess = high.wrapping_add(low) >> 1;
            let index = columns.wrapping_mul(guess).wrapping_add(1);
            let (length, top) = {
                let lines = lines.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                (lines.len(), lines.get(index as usize).copied())
            };
            if top.ok_or_else(|| array_index_error(length, index))? > vertical { high = guess; }
            else { low = guess; }
        }
        Ok(low.max(0))
    }
    fn line_top(&self, line: i32) -> Result<i32, CallbackFailure> { self.line_value(line, 1) }
    fn line_descent(&self, line: i32) -> Result<i32, CallbackFailure> { self.line_value(line, 2) }
    fn line_extra(&self, line: i32) -> Result<i32, CallbackFailure> { self.line_value(line, 3) }
    fn line_start(&self, line: i32) -> Result<i32, CallbackFailure> { Ok(self.line_value(line, 0)? & 0x1fff_ffff) }
    fn paragraph_direction(&self, line: i32) -> Result<i32, CallbackFailure> { Ok(self.line_value(line, 0)? >> 30) }
    fn line_contains_tab(&self, line: i32) -> Result<bool, CallbackFailure> { Ok(self.line_value(line, 0)? & 0x2000_0000 != 0) }
    fn line_directions(&self, line: i32) -> Result<Option<Arc<Directions>>, CallbackFailure> {
        if line > self.line_count()? { return Err(array_error()); }
        let directions = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .directions.as_ref().expect("original constructed direction array").clone();
        let (length, value) = {
            let directions = directions.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (directions.len(), directions.get(line as usize).cloned())
        };
        value.ok_or_else(|| array_index_error(length, line))
    }
    fn top_padding(&self) -> Result<i32, CallbackFailure> { Ok(self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).top_padding) }
    fn bottom_padding(&self) -> Result<i32, CallbackFailure> { Ok(self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).bottom_padding) }
    fn ellipsis_start(&self, line: i32) -> Result<i32, CallbackFailure> {
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).columns < 7 { Ok(0) } else { self.line_value(line, 5) }
    }
    fn ellipsis_count(&self, line: i32) -> Result<i32, CallbackFailure> {
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).columns < 7 { Ok(0) } else { self.line_value(line, 6) }
    }
    fn ellipsized_width(&self) -> i32 { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ellipsized_width }
    fn fallback_line_spacing_enabled(&self) -> Result<bool, CallbackFailure> { Ok(self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).fallback) }
    fn start_hyphen_edit(&self, line: i32) -> Result<i32, CallbackFailure> { Ok((self.line_value(line, 4)? & 0x18) >> 3) }
    fn end_hyphen_edit(&self, line: i32) -> Result<i32, CallbackFailure> { Ok(self.line_value(line, 4)? & 7) }
    fn indent_adjust(&self, line: i32, alignment: Alignment) -> Result<i32, CallbackFailure> {
        let (left, right) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.left_indents.clone(), fields.right_indents.clone())
        };
        match alignment {
            Alignment::Left => indent_at(left.as_ref(), line),
            Alignment::Right => Ok(indent_at(right.as_ref(), line)?.wrapping_neg()),
            Alignment::Center => Ok(indent_at(left.as_ref(), line)?.wrapping_sub(indent_at(right.as_ref(), line)?) >> 1),
            _ => {
                let name = if alignment == Alignment::Normal { "ALIGN_NORMAL" } else { "ALIGN_OPPOSITE" };
                let message = format!("unhandled alignment {name}").to_utf16_vec();
                Err(unsafe { native_core_oj::native_throwable_sdk::constructor_failure(
                    native_core_oj::native_throwable_sdk_owner::assertion_error_string(&message)) })
            }
        }
    }
    fn height_with_cap(&self, cap: bool) -> Result<i32, CallbackFailure> {
        let (count, maximum, height) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.line_count, fields.maximum_lines, fields.max_line_height)
        };
        if cap && count > maximum && height == -1 && crate::native_log_output::is_loggable("StaticLayout", 5) {
            crate::native_log_output::warning(0, "StaticLayout", &format!("maxLineHeight should not be -1.  maxLines:{maximum} lineCount:{count}"));
        }
        if cap && count > maximum && height != -1 { Ok(height) } else { self.height() }
    }
}
impl crate::native_text_style_interfaces::StyleLayout for StaticLayout {
    fn line_for_offset(&self, offset: i32) -> Result<i32, CallbackFailure> { Layout::line_for_offset(self, offset) }
    fn line_top(&self, line: i32) -> Result<i32, CallbackFailure> { Layout::line_top(self, line) }
    fn line_bottom(&self, line: i32, spacing: bool) -> Result<i32, CallbackFailure> { Layout::line_bottom(self, line, spacing) }
    fn line_extra(&self, line: i32) -> Result<i32, CallbackFailure> { Layout::line_extra(self, line) }
}

fn indent_at(array: Option<&Indents>, line: i32) -> Result<i32, CallbackFailure> {
    match array { None => Ok(0), Some(array) => {
        let (length, index, value) = {
            let array = array.elements(); let index = line.min(array.len() as i32 - 1);
            (array.len(), index, array.get(index as usize).copied())
        };
        value.ok_or_else(|| array_index_error(length, index))
    } }
}
fn zeroes<T: Default + Clone>(count: usize) -> Result<Vec<T>, CallbackFailure> {
    let mut values = Vec::new();
    values.try_reserve_exact(count).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    values.resize(count, T::default()); Ok(values)
}
fn array<T: Default + Clone>(count: usize) -> Result<Arc<Mutex<Box<[T]>>>, CallbackFailure> {
    Ok(Arc::new(Mutex::new(zeroes(count)?.into_boxed_slice())))
}
fn grown_array<T: Default + Clone>(size: i32) -> Result<Arc<Mutex<Box<[T]>>>, CallbackFailure> {
    if size < 0 { return Err(native_throwable_sdk::negative_array_size_message(Some(
        &size.to_string().to_utf16_vec()))); }
    array(size as usize)
}
fn array_error() -> CallbackFailure { native_throwable_sdk::array_index_out_of_bounds_message(None) }
fn array_index_error(length: usize, index: i32) -> CallbackFailure {
    native_throwable_sdk::array_index_out_of_bounds_message(Some(
        &format!("length={length}; index={index}").to_utf16_vec()))
}
