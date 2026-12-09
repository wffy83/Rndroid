// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/Paint.java
// Copyright (C) 2006 The Android Open Source Project

//! Paint's original CharSequence measurement/caret overloads. Virtual text reads
//! stay in this owner, with no Paint-to-Spannable/Canvas dependency.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{lock_paint, FontMetricsInt};
use crate::native_graphics_paint::Paint as PaintReference;
use crate::native_graphics_temporary_buffer::{self as temporary, CharacterArray};
use native_handler_runtime::CallbackFailure;
use native_throwable_sdk as throwable;
use std::sync::Arc;

/// Original concrete string-family facts, not Java reflection/class loading.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PaintStringKind {
    /// Original String.
    String,
    /// Original immutable SpannedString.
    SpannedString,
    /// Original mutable markup with immutable text.
    SpannableString,
    /// Other CharSequence, including GraphicsOperations.
    Other,
}

/// Paint's original GraphicsOperations.getTextRunCursor parameter family.
pub struct SequenceCursor {
    /// Original context start/end, not start/count.
    pub context: [i32; 2],
    /// Original run direction.
    pub rtl: bool,
    /// Original absolute caret offset.
    pub offset: i32,
    /// Original CURSOR_AFTER through CURSOR_AT.
    pub option: i32,
}

/// Measurement facet of the SAME original GraphicsOperations receiver. Canvas
/// projects this same object; this is not a second text owner or copied body.
pub trait PaintGraphicsCursor {
    /// Original GraphicsOperations.getTextRunCursor virtual invocation.
    /// # Safety
    /// Same actual source/Paint and component/code survive call and failure;
    /// caller serializes the original UI/text owner and any native arrays.
    unsafe fn text_run_cursor(&self, request: SequenceCursor, paint: Option<&mut PaintReference>)
        -> Result<i32, CallbackFailure>;
}

/// Original CharSequence/GetChars/string-family projection on the same object.
pub trait PaintText {
    /// Original class-family fact; no virtual text getter is evaluated here.
    fn string_kind(&self) -> PaintStringKind;
    /// Original virtual length at EACH requested evaluation point.
    fn len(&self) -> Result<i32, CallbackFailure>;
    /// Original emptiness query through that same virtual length getter.
    fn is_empty(&self) -> Result<bool, CallbackFailure> { self.len().map(|length| length == 0) }
    /// Original string-family toString with its actual shared String result.
    fn string_value(&self) -> Result<Arc<Vec<u16>>, CallbackFailure>;
    /// Original TextUtils.getChars into the SAME destination char[] alias.
    /// Implementations do not hold its element mutex across virtual source reads.
    fn get_chars_into(&self, range: [i32; 2], destination: &CharacterArray)
        -> Result<(), CallbackFailure>;
    /// Actual original GraphicsOperations class projection, without invoking it.
    fn graphics_cursor(&self) -> Option<&dyn PaintGraphicsCursor>;
}

fn iae(message: &str) -> CallbackFailure {
    throwable::illegal_argument_message(Some(&message.to_utf16_vec()))
}
fn index(message: String) -> CallbackFailure {
    throwable::index_out_of_bounds_message(Some(&message.to_utf16_vec()))
}

/// Original getRunCharacterAdvance(CharSequence) arguments.
pub struct SequenceAdvance<'a> {
    /// Same original nullable source, retained by the synchronous caller.
    pub text: Option<&'a dyn PaintText>,
    /// Original run start/end.
    pub run: [i32; 2],
    /// Original context start/end.
    pub context: [i32; 2],
    /// Original direction.
    pub rtl: bool,
    /// Original absolute caret offset.
    pub offset: i32,
    /// Nullable original output advances.
    pub advances: Option<&'a mut [f32]>,
    /// Original output offset.
    pub advances_index: i32,
}

/// Original virtual guards, temporary/getChars, char[] overload and normal-only
/// recycle. Neither String nor GraphicsOperations skips this overload's copy.
/// # Safety
/// Same live serialized Paint and actual rooted text/callback/image; ranges
/// passed to Minikin satisfy its original valid-run native preconditions.
pub unsafe fn sequence_run_character_advance(paint: &mut PaintReference,
    request: SequenceAdvance<'_>) -> Result<f32, CallbackFailure> {
    let text = request.text.ok_or_else(|| iae("text cannot be null"))?;
    let [start, end] = request.run;
    let [context_start, context_end] = request.context;
    if context_start < 0 || context_end > text.len()? {
        return Err(index(format!("Invalid Context Range: {context_start}, {context_end} must be in 0, {}", text.len()?)));
    }
    if start < context_start || context_end < end {
        return Err(index(format!("Invalid start/end range: {start}, {end} must be in {context_start}, {context_end}")));
    }
    if request.offset < start || end < request.offset {
        return Err(index(format!("Invalid offset position: {} must be in {start}, {end}", request.offset)));
    }
    if request.advances.as_ref().map_or(false,
        |values| (values.len() as i32) < request.advances_index.wrapping_sub(start).wrapping_add(end)) {
        return Err(index(format!("Given array doesn't have enough space to receive the result, advances.length: {} advanceIndex: {} needed space: {}",
            request.advances.as_ref().unwrap().len(), request.advances_index, request.offset.wrapping_sub(start))));
    }
    if end == start { return Ok(0.0); }
    let count = context_end.wrapping_sub(context_start);
    let array = temporary::obtain(count)?;
    text.get_chars_into([context_start, context_end], &array)?;
    let elements = array.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let result = super::run_character_advance(paint.as_native_handle(), super::TextRunCharacterAdvance {
        chars: Some(&elements), run: [start.wrapping_sub(context_start), end.wrapping_sub(context_start)],
        context: [0, count], rtl: request.rtl, offset: request.offset.wrapping_sub(context_start),
        advances: request.advances, advances_index: request.advances_index,
    });
    drop(elements);
    let result = result?;
    temporary::recycle(array);
    Ok(result)
}

/// Original getFontMetricsInt(CharSequence, start/count, contextStart/count).
pub struct SequenceMetrics<'a> {
    /// Nullable same actual source.
    pub text: Option<&'a dyn PaintText>,
    /// Original run start/count.
    pub run: [i32; 2],
    /// Original context start/count.
    pub context: [i32; 2],
    /// Original direction.
    pub rtl: bool,
}

/// Original live length calls/guards, String-only native fast path and finally
/// recycling of the same temporary array. No new run-in-context guard is added.
/// # Safety
/// Same serialized actual Paint/text/output and whole sources; native nonzero
/// runs meet original Minikin preconditions beyond Java's independent guards.
pub unsafe fn sequence_font_metrics_int(paint: &mut PaintReference,
    request: SequenceMetrics<'_>, output: Option<&super::FontMetricsIntReference>) -> Result<(), CallbackFailure> {
    let text = request.text.ok_or_else(|| iae("text must not be null"))?;
    let [start, count] = request.run;
    let [context_start, context_count] = request.context;
    if start < 0 || start >= text.len()? { return Err(iae("start argument is out of bounds.")); }
    if count < 0 || start.wrapping_add(count) > text.len()? { return Err(iae("count argument is out of bounds.")); }
    if context_start < 0 || context_start >= text.len()? { return Err(iae("ctxStart argument is out of bounds.")); }
    if context_count < 0 || context_start.wrapping_add(context_count) > text.len()? { return Err(iae("ctxCount argument is out of bounds.")); }
    let output = output.ok_or_else(|| iae("outMetrics must not be null."))?;
    if count == 0 {
        let measured = unsafe { super::font_metrics_int(paint.as_native_handle(), None) };
        unsafe { output.with_fields(|output| *output = measured) };
        return Ok(());
    }
    let measure = |paint: &mut PaintReference, chars: &[u16], context_index: i32| {
        let mut fields = [0; 5];
        super::text_measurement::native_hwui_paint_font_metrics_run(
            lock_paint(paint.as_native_handle()).native.0.as_ptr(),
            chars.as_ptr().add(context_index as usize),
            start.wrapping_sub(context_start), count, context_count, request.rtl, fields.as_mut_ptr());
        FontMetricsInt { top: fields[0], ascent: fields[1], descent: fields[2],
            bottom: fields[3], leading: fields[4] }
    };
    if text.string_kind() == PaintStringKind::String {
        let string = text.string_value()?;
        let measured = measure(paint, &string, context_start);
        unsafe { output.with_fields(|output| *output = measured) };
        return Ok(());
    }
    let array = temporary::obtain(context_count)?;
    let result: Result<(), CallbackFailure> = (|| {
        text.get_chars_into([context_start, context_start.wrapping_add(context_count)], &array)?;
        let elements = array.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let measured = measure(paint, &elements, 0);
        drop(elements);
        unsafe { output.with_fields(|output| *output = measured) };
        Ok(())
    })();
    temporary::recycle(array);
    result
}

/// Original CharSequence cursor dispatch. Null is dereferenced at getChars,
/// AFTER TemporaryBuffer.obtain, not by a Native eager nonnull guard.
/// # Safety
/// Same serialized Paint and full source/graphics callback leases through return.
pub unsafe fn sequence_text_run_cursor(paint: &mut PaintReference,
    text: Option<&dyn PaintText>, request: SequenceCursor) -> Result<i32, CallbackFailure> {
    if let Some(text) = text {
        if text.string_kind() != PaintStringKind::Other {
            let string = text.string_value()?;
            return super::text_run_cursor(paint.as_native_handle(), super::TextRunCursor {
                chars: Some(&string), context: [request.context[0], request.context[1].wrapping_sub(request.context[0])],
                rtl: request.rtl, offset: request.offset, option: request.option,
            });
        }
        if let Some(graphics) = text.graphics_cursor() {
            return graphics.text_run_cursor(request, Some(paint));
        }
    }
    let [start, end] = request.context;
    let count = end.wrapping_sub(start);
    let array = temporary::obtain(count)?;
    text.ok_or_else(throwable::null_pointer_failure)?.get_chars_into([start, end], &array)?;
    let elements = array.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let result = super::text_run_cursor(paint.as_native_handle(), super::TextRunCursor {
        chars: Some(&elements), context: [0, count], rtl: request.rtl,
        offset: request.offset.wrapping_sub(start), option: request.option,
    });
    drop(elements);
    let result = result?;
    temporary::recycle(array);
    Ok(if result == -1 { -1 } else { result.wrapping_add(start) })
}

/// Original getTextBounds(CharSequence), including its live length evaluation
/// even when start/end already make the bitwise range check negative. The
/// bounds field loan occurs only after all virtual text reads/native work.
/// # Safety
/// `paint` is the SAME Paint API handle (not its HWUI peer); its actual whole
/// TextPaint/Paint owner and rooted text/Rect/component survive call/failure.
/// There is no mutable SDK/field loan across a virtual text read. `bounds` is
/// the SAME concrete Rect storage; caller holds neither field/element guard.
pub unsafe fn sequence_text_bounds(paint: *const std::ffi::c_void,
    text: Option<&dyn PaintText>, range: [i32; 2],
    bounds: Option<&std::sync::Mutex<crate::native_rect::Rect>>) -> Result<(), CallbackFailure> {
    let [start, end] = range;
    // Bitwise | is deliberately not a Rust short-circuiting range predicate.
    let length = text.ok_or_else(throwable::null_pointer_failure)?.len()?;
    if (start | end | end.wrapping_sub(start) | length.wrapping_sub(end)) < 0 {
        return Err(throwable::index_out_of_bounds_failure());
    }
    let bounds = bounds.ok_or_else(|| throwable::null_pointer_message(Some(
        &"need bounds Rect".to_utf16_vec())))?;
    let count = end.wrapping_sub(start);
    let array = temporary::obtain(count)?;
    text.ok_or_else(throwable::null_pointer_failure)?.get_chars_into([start, end], &array)?;
    let elements = array.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    // The delegated char[] overload checks index/count and array.length before
    // its Rect check. Here index=0/count and SAME fixed-length array preserve
    // that exact native-stage family, not the String overload's exception.
    if count < 0 || count > elements.len() as i32 {
        return Err(throwable::array_index_out_of_bounds_message(None));
    }
    let output = super::text_bounds::native_bounds(paint, &elements, 0, count);
    drop(elements);
    {
        let mut fields = bounds.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.left = output[0];
        fields.top = output[1];
        fields.right = output[2];
        fields.bottom = output[3];
    }
    // No finally: source/range/native failure leaves the original sTemp empty.
    temporary::recycle(array);
    Ok(())
}
