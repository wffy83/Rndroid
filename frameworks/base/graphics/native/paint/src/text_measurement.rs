// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/Paint.java
// Copyright (C) 2006 The Android Open Source Project

//! Paint's original run measurement, caret and font-extent parameter families.
//! Measurement reads mNativePaint directly, without the drawing Shader getter.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{lock_paint, FontMetricsInt};
use native_handler_runtime::CallbackFailure;
use native_throwable_sdk as throwable;
use std::ffi::c_void;

extern "C" {
    // ABI-INTEROP: PaintGlue::doRunAdvance
    fn native_hwui_paint_run_character_advance(paint: *const c_void, context: *const u16,
        start: i32, count: i32, context_count: i32, rtl: bool, offset: i32,
        scratch: *mut f32, distribute: bool) -> f32;
    // ABI-INTEROP: PaintGlue::doOffsetForAdvance
    fn native_hwui_paint_offset_for_advance(paint: *const c_void, context: *const u16,
        start: i32, count: i32, context_count: i32, rtl: bool, advance: f32,
        scratch: *mut f32) -> i32;
    // ABI-INTEROP: PaintGlue::doTextRunCursor
    fn native_hwui_paint_text_run_cursor(paint: *const c_void, text: *const u16,
        start: i32, count: i32, rtl: bool, offset: i32, option: i32, scratch: *mut f32) -> i32;
    // ABI-INTEROP: PaintGlue::doFontExtent
    pub(super) fn native_hwui_paint_font_metrics_run(paint: *mut c_void, context: *const u16,
        start: i32, count: i32, context_count: i32, rtl: bool, output: *mut i32);
    // ABI-INTEROP: PaintGlue::doTextAdvances
    fn native_hwui_paint_text_advances_bidi(paint: *const c_void, text: *const u16,
        start: i32, count: i32, context_count: i32, bidi: i32, advances: *mut f32) -> f32;
    // ABI-INTEROP: PaintGlue::getWordSpacing
    fn native_hwui_paint_get_word_spacing(paint: *const c_void) -> f32;
    // ABI-INTEROP: PaintGlue::setWordSpacing
    fn native_hwui_paint_set_word_spacing(paint: *mut c_void, value: f32);
    // ABI-INTEROP: PaintGlue::getStartHyphenEdit
    fn native_hwui_paint_get_start_hyphen_edit(paint: *const c_void) -> u32;
    // ABI-INTEROP: PaintGlue::getEndHyphenEdit
    fn native_hwui_paint_get_end_hyphen_edit(paint: *const c_void) -> u32;
    // ABI-INTEROP: PaintGlue::getUnderlinePosition
    fn native_hwui_paint_get_underline_position(paint: *mut c_void) -> f32;
    // ABI-INTEROP: PaintGlue::getUnderlineThickness
    fn native_hwui_paint_get_underline_thickness(paint: *mut c_void) -> f32;
    // ABI-INTEROP: PaintGlue::getStrikeThruPosition
    fn native_hwui_paint_get_strike_through_position(paint: *const c_void) -> f32;
    // ABI-INTEROP: PaintGlue::getStrikeThruThickness
    fn native_hwui_paint_get_strike_through_thickness(paint: *const c_void) -> f32;
}

fn iae(message: &str) -> CallbackFailure {
    throwable::illegal_argument_message(Some(&message.to_utf16_vec()))
}
fn index_message(message: String) -> CallbackFailure {
    throwable::index_out_of_bounds_message(Some(&message.to_utf16_vec()))
}
fn scratch(count: i32) -> Result<Vec<f32>, CallbackFailure> {
    let mut values = Vec::new();
    values.try_reserve_exact(count as usize).map_err(|_| throwable::out_of_memory_failure())?;
    values.resize(count as usize, 0.0);
    Ok(values)
}

/// Original getRunCharacterAdvance char[] arguments, with start/end pairs.
pub struct TextRunCharacterAdvance<'a> {
    /// Original nullable UTF-16 array; no immutable text copy is made.
    pub chars: Option<&'a [u16]>,
    /// Original run start/end.
    pub run: [i32; 2],
    /// Original shaping context start/end.
    pub context: [i32; 2],
    /// Original direction of the single run.
    pub rtl: bool,
    /// Original caret offset in the same array.
    pub offset: i32,
    /// Nullable original output array; other elements are not replaced.
    pub advances: Option<&'a mut [f32]>,
    /// Original output position, including its native-stage failure behavior.
    pub advances_index: i32,
}
/// Original Java guards, native doRunAdvance, distributeAdvances and output
/// copy. There is deliberately no compatibility-size transformation here.
/// # Safety
/// Same live serialized Paint API allocation; arrays are bounded Android arrays
/// and remain synchronously borrowed through the mature Minikin operation.
pub unsafe fn run_character_advance(paint: *mut c_void, request: TextRunCharacterAdvance<'_>)
    -> Result<f32, CallbackFailure> {
    let text = request.chars.ok_or_else(|| iae("text cannot be null"))?;
    let [start, end] = request.run;
    let [context_start, context_end] = request.context;
    if context_start < 0 || context_end > text.len() as i32 {
        return Err(index_message(format!("Invalid Context Range: {context_start}, {context_end} must be in 0, {}", text.len())));
    }
    if start < context_start || context_end < end {
        return Err(index_message(format!("Invalid start/end range: {start}, {end} must be in {context_start}, {context_end}")));
    }
    if request.offset < start || end < request.offset {
        return Err(index_message(format!("Invalid offset position: {} must be in {start}, {end}", request.offset)));
    }
    let count = end.wrapping_sub(start);
    let output_end = request.advances_index.wrapping_add(count);
    if request.advances.as_ref().map_or(false, |values| (values.len() as i32) < output_end) {
        return Err(index_message(format!("Given array doesn't have enough space to receive the result, advances.length: {} advanceIndex: {} needed space: {}",
            request.advances.as_ref().unwrap().len(), request.advances_index, request.offset.wrapping_sub(start))));
    }
    if end == start { return Ok(0.0); }
    // Original JNI doRunAdvance checks the output capacity before allocating
    // or measuring; a negative SetFloatArrayRegion index fails only afterwards.
    if request.advances.as_ref().map_or(false, |values| output_end as usize > values.len()) {
        return Err(throwable::array_index_out_of_bounds_message(None));
    }
    let mut widths = if request.offset == end && request.advances.is_none() {
        Vec::new()
    } else { scratch(count)? };
    let paint = lock_paint(paint);
    let native = paint.native.0.as_ptr();
    let result = native_hwui_paint_run_character_advance(native,
        text.as_ptr().add(context_start as usize), start - context_start, count,
        context_end - context_start, request.rtl, request.offset - context_start,
        if widths.is_empty() { std::ptr::null_mut() } else { widths.as_mut_ptr() }, request.advances.is_some());
    if let Some(output) = request.advances {
        if request.advances_index < 0 { return Err(throwable::array_index_out_of_bounds_message(None)); }
        output[request.advances_index as usize..output_end as usize].copy_from_slice(&widths);
    }
    Ok(result)
}

/// Original getOffsetForAdvance char[] arguments.
pub struct TextOffsetForAdvance<'a> {
    /// Original nullable text array.
    pub chars: Option<&'a [u16]>,
    /// Original run start/end.
    pub run: [i32; 2],
    /// Original context start/end.
    pub context: [i32; 2],
    /// Original single-run direction.
    pub rtl: bool,
    /// Original target advance, without clamp or rounding.
    pub advance: f32,
}
/// Original run shaping and Minikin's closest grapheme offset calculation.
/// # Safety
/// Same serialized live Paint; the bounded original text survives this call.
pub unsafe fn offset_for_advance(paint: *mut c_void, request: TextOffsetForAdvance<'_>)
    -> Result<i32, CallbackFailure> {
    let text = request.chars.ok_or_else(|| iae("text cannot be null"))?;
    let [start, end] = request.run;
    let [context_start, context_end] = request.context;
    if (context_start | start | end | context_end | start.wrapping_sub(context_start)
        | end.wrapping_sub(start) | context_end.wrapping_sub(end)
        | (text.len() as i32).wrapping_sub(context_end)) < 0 {
        return Err(throwable::index_out_of_bounds_failure());
    }
    let mut widths = scratch(end - start)?;
    let paint = lock_paint(paint);
    let native = paint.native.0.as_ptr();
    Ok(native_hwui_paint_offset_for_advance(native, text.as_ptr().add(context_start as usize),
        start - context_start, end - start, context_end - context_start, request.rtl,
        request.advance, widths.as_mut_ptr()).wrapping_add(context_start))
}

/// Original getTextRunCursor char[] family uses context start/count.
pub struct TextRunCursor<'a> {
    /// Original nullable text; text.length dereference throws NPE.
    pub chars: Option<&'a [u16]>,
    /// Context start/count in UTF-16 code units.
    pub context: [i32; 2],
    /// Original single-run direction.
    pub rtl: bool,
    /// Original absolute offset.
    pub offset: i32,
    /// Original CURSOR_AFTER through CURSOR_AT ordinal, 0 through 4.
    pub option: i32,
}
/// Original complete cursor guards and GraphemeBreak::getTextRunCursor call.
/// # Safety
/// The same Paint and bounded original array remain serialized and live.
pub unsafe fn text_run_cursor(paint: *mut c_void, request: TextRunCursor<'_>)
    -> Result<i32, CallbackFailure> {
    let text = request.chars.ok_or_else(throwable::null_pointer_failure)?;
    let [start, count] = request.context;
    let end = start.wrapping_add(count);
    if (start | end | request.offset | end.wrapping_sub(start)
        | request.offset.wrapping_sub(start) | end.wrapping_sub(request.offset)
        | (text.len() as i32).wrapping_sub(end) | request.option) < 0 || request.option > 4 {
        return Err(throwable::index_out_of_bounds_failure());
    }
    let mut widths = scratch(count)?;
    let paint = lock_paint(paint);
    let native = paint.native.0.as_ptr();
    Ok(native_hwui_paint_text_run_cursor(native, text.as_ptr(), start, count,
        request.rtl, request.offset, request.option, widths.as_mut_ptr()))
}

/// Original getFontMetricsInt char[] range/context/direction family.
pub struct TextRunMetrics<'a> {
    /// Original nullable UTF-16 array.
    pub chars: Option<&'a [u16]>,
    /// Original start/count, not start/end.
    pub run: [i32; 2],
    /// Original contextStart/contextCount.
    pub context: [i32; 2],
    /// Original direction for fallback font selection.
    pub rtl: bool,
}
/// Original ordered public guards, zero-count base metrics and nonzero
/// doFontExtent. No extra run-in-context guard is imposed by Native.
/// # Safety
/// Same serialized Paint and bounded original arrays. In the nonzero branch,
/// ranges must also satisfy original Minikin's native valid-run contract (the
/// Java entry does not validate their mutual containment).
pub unsafe fn text_run_font_metrics_int(paint: *mut c_void, request: TextRunMetrics<'_>,
    output: Option<&mut FontMetricsInt>) -> Result<(), CallbackFailure> {
    let text = request.chars.ok_or_else(|| iae("text must not be null"))?;
    let [start, count] = request.run;
    let [context_start, context_count] = request.context;
    if start < 0 || start >= text.len() as i32 { return Err(iae("start argument is out of bounds.")); }
    if count < 0 || start.wrapping_add(count) > text.len() as i32 { return Err(iae("count argument is out of bounds.")); }
    if context_start < 0 || context_start >= text.len() as i32 { return Err(iae("ctxStart argument is out of bounds.")); }
    if context_count < 0 || context_start.wrapping_add(context_count) > text.len() as i32 {
        return Err(iae("ctxCount argument is out of bounds."));
    }
    let output = output.ok_or_else(|| iae("outMetrics must not be null."))?;
    if count == 0 { *output = super::font_metrics_int(paint, None); return Ok(()); }
    let mut fields = [0; 5];
    native_hwui_paint_font_metrics_run(lock_paint(paint).native.0.as_ptr(),
        text.as_ptr().add(context_start as usize), start - context_start, count,
        context_count, request.rtl, fields.as_mut_ptr());
    *output = FontMetricsInt { top: fields[0], ascent: fields[1], descent: fields[2],
        bottom: fields[3], leading: fields[4] };
    Ok(())
}

/// Original Paint.measureText(char[],index,count), including final ceil.
/// # Safety
/// Same serialized live Paint and bounded original array, retained until return.
pub unsafe fn measure_text(paint: *mut c_void, chars: Option<&[u16]>, run: [i32; 2])
    -> Result<f32, CallbackFailure> {
    let text = chars.ok_or_else(|| iae("text cannot be null"))?;
    let [index, count] = run;
    if (index | count) < 0 || index.wrapping_add(count) > text.len() as i32 {
        return Err(throwable::array_index_out_of_bounds_message(None));
    }
    if text.is_empty() || count == 0 { return Ok(0.0); }
    let paint = lock_paint(paint);
    let old_size = super::native_hwui_paint_get_text_size(paint.native.0.as_ptr());
    if paint._has_compat_scaling {
        super::native_hwui_paint_set_text_size(paint.native.0.as_ptr(), old_size * paint._compat_scaling);
    }
    let result = native_hwui_paint_text_advances_bidi(paint.native.0.as_ptr(),
        text.as_ptr().add(index as usize), 0, count, count, paint.bidi_flags, std::ptr::null_mut());
    if paint._has_compat_scaling { super::native_hwui_paint_set_text_size(paint.native.0.as_ptr(), old_size); }
    Ok((if paint._has_compat_scaling { result * paint._inverse_compat_scaling } else { result }).ceil())
}
/// Original Paint.getTextWidths char[] checks, native output then normal-only
/// compatibility restoration. Widths outside the written run are retained.
/// # Safety
/// Same retained serialized Paint and original bounded input/output arrays.
pub unsafe fn text_widths(paint: *mut c_void, chars: Option<&[u16]>, run: [i32; 2],
    widths: Option<&mut [f32]>) -> Result<i32, CallbackFailure> {
    let text = chars.ok_or_else(|| iae("text cannot be null"))?;
    let [index, count] = run;
    // Original Java || short circuit can reject index/count before widths.length.
    if (index | count) < 0 || index.wrapping_add(count) > text.len() as i32 {
        return Err(throwable::array_index_out_of_bounds_message(None));
    }
    let output = widths.ok_or_else(throwable::null_pointer_failure)?;
    if count > output.len() as i32 { return Err(throwable::array_index_out_of_bounds_message(None)); }
    if text.is_empty() || count == 0 { return Ok(0); }
    let paint = lock_paint(paint);
    let old_size = super::native_hwui_paint_get_text_size(paint.native.0.as_ptr());
    if paint._has_compat_scaling {
        super::native_hwui_paint_set_text_size(paint.native.0.as_ptr(), old_size * paint._compat_scaling);
    }
    let mut temporary = scratch(count)?;
    native_hwui_paint_text_advances_bidi(paint.native.0.as_ptr(), text.as_ptr().add(index as usize),
        0, count, count, paint.bidi_flags, temporary.as_mut_ptr());
    output[..count as usize].copy_from_slice(&temporary);
    if paint._has_compat_scaling {
        super::native_hwui_paint_set_text_size(paint.native.0.as_ptr(), old_size);
        for width in &mut output[..count as usize] { *width *= paint._inverse_compat_scaling; }
    }
    Ok(count)
}

/// Original word spacing in pixels, not scaled letter spacing.
/// # Safety
/// Same serialized live Paint API allocation.
pub unsafe fn word_spacing(paint: *const c_void) -> f32 {
    native_hwui_paint_get_word_spacing(lock_paint(paint).native.0.as_ptr())
}
/// Original setWordSpacing; float values are passed through unchanged.
/// # Safety
/// Same exclusively serialized live Paint API allocation.
pub unsafe fn set_word_spacing(paint: *mut c_void, value: f32) {
    native_hwui_paint_set_word_spacing(lock_paint(paint).native.0.as_ptr(), value);
}
/// Original start-hyphen edit ordinal from the shared mature Paint.
/// # Safety
/// Same serialized live Paint API allocation.
pub unsafe fn start_hyphen_edit(paint: *const c_void) -> u32 {
    native_hwui_paint_get_start_hyphen_edit(lock_paint(paint).native.0.as_ptr())
}
/// Original end-hyphen edit ordinal from the shared mature Paint.
/// # Safety
/// Same serialized live Paint API allocation.
pub unsafe fn end_hyphen_edit(paint: *const c_void) -> u32 {
    native_hwui_paint_get_end_hyphen_edit(lock_paint(paint).native.0.as_ptr())
}
/// Original base-font underline position with the mature font's optional metric.
/// # Safety
/// Same exclusively serialized Paint during temporary font fakery.
pub unsafe fn underline_position(paint: *mut c_void) -> f32 {
    native_hwui_paint_get_underline_position(lock_paint(paint).native.0.as_ptr())
}
/// Original underline thickness and standard fallback.
/// # Safety
/// Same exclusively serialized Paint during temporary font fakery.
pub unsafe fn underline_thickness(paint: *mut c_void) -> f32 {
    native_hwui_paint_get_underline_thickness(lock_paint(paint).native.0.as_ptr())
}
/// Original strike-through position from text size, without a font query.
/// # Safety
/// Same serialized live Paint API allocation.
pub unsafe fn strike_through_position(paint: *const c_void) -> f32 {
    native_hwui_paint_get_strike_through_position(lock_paint(paint).native.0.as_ptr())
}
/// Original strike-through thickness from text size, without a font query.
/// # Safety
/// Same serialized live Paint API allocation.
pub unsafe fn strike_through_thickness(paint: *const c_void) -> f32 {
    native_hwui_paint_get_strike_through_thickness(lock_paint(paint).native.0.as_ptr())
}
