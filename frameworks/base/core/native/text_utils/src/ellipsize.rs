// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/text/TextUtils.java
// Copyright (C) 2006 The Android Open Source Project

//! Original TextUtils.ellipsize. Measurement remains the one shared original
//! MeasuredParagraph; source callbacks, span copying and original finally stay
//! in this TextUtils owner rather than being duplicated in BoringLayout.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use crate::native_spannable::{PlainText, SpanKind, SpannableString,
    SpannableStringBuilder, TextLease, TextRange, TextRef, TruncateAt};
use crate::native_text_measured_paragraph::{measured_paragraph::MeasuredParagraph, TextDirection};
use crate::native_text_paint::TextPaint;
use std::sync::{Arc, Mutex};

/// Original synchronous EllipsizeCallback, borrowing the actual callback object.
pub trait EllipsizeCallback: Send + Sync {
    /// Original removed interval, including (0,0) for a fully fitting source.
    fn ellipsized(&self, start: i32, end: i32) -> Result<(), CallbackFailure>;
}
/// Original argument family; nullable values fail only at their original use.
pub struct Ellipsize<'a> {
    /// Same live CharSequence.
    pub text: Option<TextRef>,
    /// Same original TextPaint, not an appearance snapshot.
    pub paint: Option<Arc<Mutex<TextPaint>>>,
    /// Original float width, including NaN or negative values.
    pub available: f32,
    /// Original enum reference; null follows the original equality branches.
    pub method: Option<TruncateAt>,
    /// Original filler/offset-preserving mode.
    pub preserve_length: bool,
    /// Same nullable synchronous callback.
    pub callback: Option<&'a dyn EllipsizeCallback>,
    /// Nullable original heuristic.
    pub direction: Option<TextDirection>,
    /// Same nullable immutable ellipsis String.
    pub ellipsis: Option<Arc<Vec<u16>>>,
}
static EMPTY: Mutex<Option<TextRef>> = Mutex::new(None);
fn empty_string() -> TextRef {
    EMPTY.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
        .get_or_insert_with(|| PlainText::from_owned(Vec::new())).clone()
}
/// Original public overload uses FIRSTSTRONG_LTR and the class ellipsis constant.
/// # Safety
/// Original serialized Paint/measurement caller; callback and actual whole
/// source/code roots survive the full call and any owned returned failure.
pub unsafe fn ellipsize(text: Option<TextRef>, paint: Option<Arc<Mutex<TextPaint>>>,
    available: f32, method: Option<TruncateAt>, preserve_length: bool,
    callback: Option<&dyn EllipsizeCallback>) -> Result<TextLease, CallbackFailure> {
    ellipsize_with(Ellipsize { text, paint, available, method, preserve_length, callback,
        direction: Some(TextDirection::FirstStrongLtr), ellipsis: Some(super::ellipsis_string(method)) })
}
/// Original hidden overload, preserving the second live length and finally.
/// # Safety
/// Same serialized measurement/argument/callback root contract as ellipsize.
pub unsafe fn ellipsize_with(request: Ellipsize<'_>) -> Result<TextLease, CallbackFailure> {
    let text = request.text.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let length = text.text().len()?;
    let mut measured: Option<Box<MeasuredParagraph>> = None;
    let result: Result<TextLease, CallbackFailure> = (|| {
        // Java evaluates the second virtual length BEFORE the static factory
        // obtains/builds a paragraph. Failed build never assigns local mt, so
        // the outer finally must not recycle it as though it had returned.
        let end = text.text().len()?;
        let mut paragraph = MeasuredParagraph::obtain()?;
        paragraph.build_for_measurement(request.paint.clone(), Some(text.clone()), TextRange { start: 0, end }, request.direction)?;
        measured = Some(paragraph);
        let paragraph = measured.as_ref().expect("original returned measured paragraph");
        let width = paragraph.whole_width();
        if width <= request.available {
            if let Some(callback) = request.callback { callback.ellipsized(0, 0)?; }
            return Ok(text.rooted());
        }
        let paint = request.paint.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let reference = crate::native_text_paint::TextPaintReference::from_shared(paint.clone());
        let ellipse = request.ellipsis.as_ref();
        let ellipse_width = crate::native_graphics_paint::measure_text(reference.paint_handle(),
            ellipse.map(|value| value.as_slice()), [0, ellipse.map_or(0, |value| value.len() as i32)])?;
        let mut available = request.available - ellipse_width;
        let (mut left, mut right) = (0_i32, length);
        if available < 0.0 {
            // Original all-removed interval; no enum or array precheck.
        } else if request.method == Some(TruncateAt::Start) {
            right = length.wrapping_sub(paragraph.break_text(length, false, available)?);
        } else if matches!(request.method, Some(TruncateAt::End | TruncateAt::EndSmall)) {
            left = paragraph.break_text(length, true, available)?;
        } else {
            right = length.wrapping_sub(paragraph.break_text(length, false, available / 2.0)?);
            available -= paragraph.measure(TextRange { start: right, end: length })?;
            left = paragraph.break_text(right, true, available)?;
        }
        if let Some(callback) = request.callback { callback.ellipsized(left, right)?; }
        let buffer = paragraph.chars().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let spanned = text.text().spanned();
        let removed = right.wrapping_sub(left);
        let remaining = length.wrapping_sub(removed);
        if request.preserve_length {
            // Null ellipsis was already evaluated by Paint.measureText. Keep
            // its actual String reference through the callback, no substring.
            let ellipse = ellipse.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if remaining > 0 && removed >= ellipse.len() as i32 {
                copy_ellipse(ellipse, &buffer, left)?;
                left = left.wrapping_add(ellipse.len() as i32);
            }
            for index in left..right { put_char(&buffer, index, 0xfeff)?; }
            let string = copied_string(&buffer, TextRange { start: 0, end: length })?;
            if spanned.is_none() { return Ok(string.rooted()); }
            let output = SpannableString::new_rooted(string.text(), false)?;
            let changed = super::copy_spans_from(spanned.expect("actual Spanned class"),
                TextRange { start: 0, end: length }, Some(SpanKind::All),
                output.text().spannable().expect("actual SpannableString"), 0);
            changed?;
            return Ok(output);
        }
        if remaining == 0 { return Ok(empty_string().rooted()); }
        let ellipse = ellipse.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if spanned.is_none() {
            let builder = native_core_oj::native_string_builder::StringBuilder::with_capacity(
                remaining.wrapping_add(ellipse.len() as i32)).map_err(super::appendable::carrier_failure)?;
            append_chars(&builder, &buffer, TextRange { start: 0, end: left })?;
            builder.append_utf16(Some(ellipse)).map_err(super::appendable::carrier_failure)?;
            append_chars(&builder, &buffer, TextRange { start: right, end: length })?;
            return Ok(PlainText::from_value(builder.string_value().map_err(super::appendable::carrier_failure)?).rooted());
        }
        let empty = empty_string();
        let output = SpannableStringBuilder::new_rooted(empty.text())?;
        let append = (|| {
            let builder = output.text().as_any().downcast_ref::<SpannableStringBuilder>().expect("actual Builder");
            builder.append(text.text(), TextRange { start: 0, end: left })?;
            let ellipse = PlainText::from_value(ellipse.clone());
            builder.append(ellipse.text(), TextRange { start: 0, end: ellipse.text().len()? })?;
            builder.append(text.text(), TextRange { start: right, end: length })
        })();
        append?;
        Ok(output)
    })();
    // Original finally, on fitting/callback/span/error/success alike. A failed
    // static build above never assigned mt and is deliberately not recycled.
    if let Some(paragraph) = measured { MeasuredParagraph::recycle(paragraph); }
    result
}
fn put_char(buffer: &crate::native_measured_text::CharArray, index: i32, unit: u16) -> Result<(), CallbackFailure> {
    let stored = {
        let mut values = buffer.elements_mut();
        match values.get_mut(index as usize) { Some(slot) => { *slot = unit; true }, None => false }
    };
    if stored { Ok(()) } else { Err(native_throwable_sdk::array_index_out_of_bounds_message(None)) }
}
fn copy_ellipse(ellipse: &[u16], buffer: &crate::native_measured_text::CharArray, offset: i32)
    -> Result<(), CallbackFailure> {
    // Original Android String.getChars checks the complete destination before
    // its native copy, unlike the later individual filler-array assignments.
    let length = buffer.elements().len() as i32;
    let message = if offset < 0 { Some(format!("dstBegin < 0. dstBegin={offset}")) }
        else if offset > length { Some(format!("dstBegin > dst.length. dstBegin={offset}, dst.length={length}")) }
        else if ellipse.len() as i32 > length.wrapping_sub(offset) {
            Some(format!("n > dst.length - dstBegin. n={}, dst.length={length}dstBegin={offset}", ellipse.len()))
        } else { None };
    if let Some(message) = message { return Err(native_throwable_sdk::array_index_out_of_bounds_message(Some(
        &message.to_utf16_vec()))); }
    buffer.elements_mut()[offset as usize..offset as usize + ellipse.len()].copy_from_slice(ellipse);
    Ok(())
}
fn copied_string(buffer: &crate::native_measured_text::CharArray, range: TextRange) -> Result<TextRef, CallbackFailure> {
    let count = range.end.wrapping_sub(range.start);
    let length = buffer.elements().len();
    if range.start < 0 || count < 0 || i64::from(range.start) + i64::from(count) > length as i64 {
        return Err(native_throwable_sdk::string_index_out_of_bounds_message(Some(
            &format!("length={length}; regionStart={}; regionLength={count}", range.start)
                .to_utf16_vec())));
    }
    let mut string = Vec::new();
    string.try_reserve_exact(count as usize).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    string.extend_from_slice(&buffer.elements()[range.start as usize..range.end as usize]);
    Ok(PlainText::from_owned(string))
}
fn append_chars(builder: &native_core_oj::native_string_builder::StringBuilder,
    buffer: &crate::native_measured_text::CharArray, range: TextRange) -> Result<(), CallbackFailure> {
    let count = range.end.wrapping_sub(range.start);
    let length = buffer.elements().len();
    if range.start < 0 || count < 0 || i64::from(range.start) + i64::from(count) > length as i64 {
        return Err(native_throwable_sdk::index_out_of_bounds_message(Some(
            &format!("start {}, end {}, length {length}", range.start, range.end)
                .to_utf16_vec())));
    }
    let result = builder.append_utf16(Some(&buffer.elements()[range.start as usize..range.end as usize]));
    result.map_err(super::appendable::carrier_failure)
}
