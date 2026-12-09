// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original TextUtils character search. Temporary char[] is a bounded Native
//! language array, not a new process cache or Java object implementation.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{PlainText, Span, SpanKind, Spanned, Spannable, Text, TextRange};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex};

// Original TextUtils.sTemp, distinct from android.graphics.TemporaryBuffer.
// This same array can be retained by GetChars: no stack slice/snapshot replaces it.
static TEMPORARY: Mutex<Option<super::CharacterArray>> = Mutex::new(None);
/// Original TextUtils.obtain. Publication is cleared before allocation; an
/// allocation failure does not restore a too-small previous array to sTemp.
pub fn obtain(length: i32) -> Result<super::CharacterArray, CallbackFailure> {
    let old = TEMPORARY.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
    if let Some(old) = old {
        if old.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len() >= length.max(0) as usize {
            return Ok(old);
        }
    }
    if length < 0 { return Err(native_throwable_sdk::negative_array_size_message(Some(
        &length.to_string().to_utf16_vec()))); }
    let mut array = Vec::new();
    array.try_reserve_exact(length as usize).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    array.resize(length as usize, 0);
    Ok(Arc::new(Mutex::new(array.into_boxed_slice())))
}
/// Original recycle is normal-return only at its callers (not a finally). The
/// actual shared array survives any independently retained GetChars argument.
pub fn recycle(array: super::CharacterArray) {
    if array.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len() > 1000 { return; }
    let retired = TEMPORARY.lock().unwrap_or_else(std::sync::PoisonError::into_inner).replace(array);
    drop(retired);
}
fn temporary_char(array: &super::CharacterArray, index: i32) -> Result<u16, CallbackFailure> {
    let array = array.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    array.get(index as usize).copied().ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds_message(
        Some(&format!("length={}; index={index}", array.len()).to_utf16_vec())))
}

/// Original indexOf(CharSequence,char), including the exact String fast path.
pub fn index_of(source: Option<&dyn Text>, needle: u16) -> Result<i32, CallbackFailure> {
    index_of_from(source, needle, 0)
}
/// Original three-argument search: class fact first; actual String.indexOf
/// clamps negative fromIndex without invoking getChars's range failure.
pub fn index_of_from(source: Option<&dyn Text>, needle: u16, start: i32)
    -> Result<i32, CallbackFailure> {
    let source = source.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if source.as_any().is::<PlainText>() {
        let units = source.string_value()?;
        let start = start.max(0) as usize;
        return Ok(units.get(start..).and_then(|units| units.iter().position(|unit| *unit == needle))
            .map_or(-1, |offset| (start + offset) as i32));
    }
    index_of_range(Some(source), needle, TextRange { start, end: source.len()? })
}
/// Original four-argument search. There is no new whole-range precheck: the
/// actual selected getChars/charAt operation supplies its original errors.
pub fn index_of_range(source: Option<&dyn Text>, needle: u16, range: TextRange)
    -> Result<i32, CallbackFailure> {
    // Original s.getClass() occurs even for an empty/invalid search interval.
    let source = source.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let mut start = range.start;
    if source.bulk_chars() {
        let temporary = obtain(500)?;
        while start < range.end {
            let mut end = start.wrapping_add(500);
            if end > range.end { end = range.end; }
            source.get_chars_into(TextRange { start, end }, &temporary, 0)?;
            let count = end.wrapping_sub(start);
            for index in 0..count {
                let value = temporary_char(&temporary, index)?;
                if value == needle { recycle(temporary); return Ok(start.wrapping_add(index)); }
            }
            start = end;
        }
        recycle(temporary);
    } else {
        while start < range.end {
            if source.char_at(start)? == needle {
                return Ok(start);
            }
            start = start.wrapping_add(1);
        }
    }
    Ok(-1)
}

/// Original lastIndexOf(CharSequence,char,last), including the String fast path.
pub fn last_index_of_from(source: Option<&dyn Text>, needle: u16, last: i32)
    -> Result<i32, CallbackFailure> {
    let source = source.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if source.as_any().is::<PlainText>() {
        let text = source.string_value()?;
        if last < 0 { return Ok(-1); }
        let end = (last as usize).saturating_add(1).min(text.len());
        return Ok(text[..end].iter().rposition(|value| *value == needle).map_or(-1, |index| index as i32));
    }
    last_index_of_range(Some(source), needle, 0, last)
}
/// Original four-argument lastIndexOf. last<0 returns BEFORE null/length read.
pub fn last_index_of_range(source: Option<&dyn Text>, needle: u16, start: i32, mut last: i32)
    -> Result<i32, CallbackFailure> {
    if last < 0 { return Ok(-1); }
    let source = source.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if last >= source.len()? { last = source.len()?.wrapping_sub(1); }
    let mut end = last.wrapping_add(1);
    if source.bulk_chars() {
        let temporary = obtain(500)?;
        while start < end {
            let segment = end.wrapping_sub(500).max(start);
            source.get_chars_into(TextRange { start: segment, end }, &temporary, 0)?;
            for index in (0..end.wrapping_sub(segment)).rev() {
                let value = temporary_char(&temporary, index)?;
                if value == needle { recycle(temporary); return Ok(index.wrapping_add(segment)); }
            }
            end = segment;
        }
        recycle(temporary);
    } else {
        let mut index = end.wrapping_sub(1);
        while index >= start {
            if source.char_at(index)? == needle { return Ok(index); }
            index = index.wrapping_sub(1);
        }
    }
    Ok(-1)
}
/// Original copySpansFrom. The old full span array is rooted before any virtual
/// endpoint read or destination callback can remove a later array target.
pub fn copy_spans_from(source: &dyn Spanned, range: TextRange, kind: Option<SpanKind>,
    destination: &dyn Spannable, offset: i32) -> Result<(), CallbackFailure> {
    let snapshot = source.get_spans_rooted(range, Some(kind.unwrap_or(SpanKind::All)), true)?;
    for span in &snapshot {
        let start = source.span_start(span.span())?;
        let end = source.span_end(span.span())?;
        let flags = source.span_flags(span.span())?;
        destination.set_span(span.span().clone(), TextRange {
            start: start.max(range.start).wrapping_sub(range.start).wrapping_add(offset),
            end: end.min(range.end).wrapping_sub(range.start).wrapping_add(offset) }, flags)?;
    }
    Ok(())
}
/// Original getOffsetBefore. The offset 0/1 returns precede source dereference.
pub fn offset_before(source: Option<&dyn Text>, mut offset: i32) -> Result<i32, CallbackFailure> {
    if offset == 0 || offset == 1 { return Ok(0); }
    let source = source.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let last = source.char_at(offset.wrapping_sub(1))?;
    if (0xdc00..=0xdfff).contains(&last)
        && (0xd800..=0xdbff).contains(&source.char_at(offset.wrapping_sub(2))?) { offset = offset.wrapping_sub(2); }
    else { offset = offset.wrapping_sub(1); }
    if let Some(spanned) = source.spanned() {
        let snapshot = spanned.get_spans_rooted(TextRange { start: offset, end: offset }, Some(SpanKind::Replacement), true)?;
        for span in &snapshot {
            let start = spanned.span_start(span.span())?; let end = spanned.span_end(span.span())?;
            if start < offset && end > offset { offset = start; }
        }
    }
    Ok(offset)
}
/// Original getOffsetAfter, with length read before either terminal early return.
pub fn offset_after(source: Option<&dyn Text>, mut offset: i32) -> Result<i32, CallbackFailure> {
    let source = source.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let length = source.len()?;
    if offset == length || offset == length.wrapping_sub(1) { return Ok(length); }
    let first = source.char_at(offset)?;
    if (0xd800..=0xdbff).contains(&first)
        && (0xdc00..=0xdfff).contains(&source.char_at(offset.wrapping_add(1))?) { offset = offset.wrapping_add(2); }
    else { offset = offset.wrapping_add(1); }
    if let Some(spanned) = source.spanned() {
        let snapshot = spanned.get_spans_rooted(TextRange { start: offset, end: offset }, Some(SpanKind::Replacement), true)?;
        for span in &snapshot {
            let start = spanned.span_start(span.span())?; let end = spanned.span_end(span.span())?;
            if start < offset && end > offset { offset = end; }
        }
    }
    Ok(offset)
}
/// Original String.hashCode over all UTF-16 code units, including surrogates.
pub fn string_hash(units: &[u16]) -> i32 {
    units.iter().fold(0i32, |hash, value| hash.wrapping_mul(31).wrapping_add(i32::from(*value)))
}
/// The original identical Internal/Builder hash algorithm. The owner supplies
/// its LIVE mSpanCount and raw array order, not priority getSpans ordering.
#[doc(hidden)]
pub fn hash_spanned(source: &dyn Spanned, identity: usize, mut count: impl FnMut() -> usize,
    mut raw_span: impl FnMut(usize) -> Result<Span, CallbackFailure>) -> Result<i32, CallbackFailure> {
    let mut hash = string_hash(&source.string_value()?);
    hash = hash.wrapping_mul(31).wrapping_add(count() as i32);
    let mut index = 0;
    while index < count() {
        let rooted = raw_span(index)?.rooted()?;
        let span = rooted.span();
        if span.identity() != identity { hash = hash.wrapping_mul(31).wrapping_add(rooted.call(|object| object.object_hash())?); }
        hash = hash.wrapping_mul(31).wrapping_add(source.span_start(span)?);
        hash = hash.wrapping_mul(31).wrapping_add(source.span_end(span)?);
        hash = hash.wrapping_mul(31).wrapping_add(source.span_flags(span)?);
        index += 1;
    }
    Ok(hash)
}
/// Original Spanned content/ordered-span equality. Both original getSpans arrays
/// remain alive for the WHOLE comparison, including virtual span.equals errors.
#[doc(hidden)]
pub fn equals_spanned(source: &dyn Spanned, identity: usize, other: Option<&dyn super::SpanObject>,
    mut count: impl FnMut() -> usize) -> Result<bool, CallbackFailure> {
    let Some(other) = other.and_then(super::SpanObject::text_value).and_then(Text::spanned) else { return Ok(false); };
    if source.string_value()?.as_slice() != other.string_value()?.as_slice() { return Ok(false); }
    let right = other.get_spans_rooted(TextRange { start: 0, end: other.len()? }, Some(SpanKind::All), true)?;
    let left = source.get_spans_rooted(TextRange { start: 0, end: source.len()? }, Some(SpanKind::All), true)?;
    if count() != right.len() { return Ok(false); }
    let mut index = 0;
    while index < count() {
        let first = left.get(index).ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds_message(Some(
            &format!("length={}; index={index}", left.len()).to_utf16_vec())))?;
        let second = right.get(index).ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds_message(Some(
            &format!("length={}; index={index}", right.len()).to_utf16_vec())))?;
        let same = if first.span().identity() == identity { second.span().identity() == other.object_identity() }
            else { first.call(|first| first.object_equals(second.span().object_argument()))? };
        if !same || source.span_start(first.span())? != other.span_start(second.span())?
            || source.span_end(first.span())? != other.span_end(second.span())?
            || source.span_flags(first.span())? != other.span_flags(second.span())? { return Ok(false); }
        index += 1;
    }
    Ok(true)
}
