// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/text/TextUtils.java
// Copyright (C) 2006 The Android Open Source Project

//! Original TextUtils substring/equals. Shared sTemp stays in the one
//! android.text owner; callbacks never run under an array/field guard.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::appendable::BuilderText;
use native_handler_runtime::CallbackFailure;
use crate::native_spannable::{PlainText, Text, TextRange, TextRef};
use std::sync::Arc;

static ELLIPSIS: std::sync::Mutex<Option<Arc<Vec<u16>>>> = std::sync::Mutex::new(None);
static ELLIPSIS_TWO_DOTS: std::sync::Mutex<Option<Arc<Vec<u16>>>> = std::sync::Mutex::new(None);

/// Original getCapsMode over UTF-16 characters and Unicode punctuation categories.
pub(crate) fn caps_mode(text: &dyn Text, offset: i32, requested: i32) -> Result<i32, CallbackFailure> {
    const CHARACTERS: i32 = 0x1000;
    const WORDS: i32 = 0x2000;
    const SENTENCES: i32 = 0x4000;
    const START_PUNCTUATION: i32 = 21;
    const END_PUNCTUATION: i32 = 22;
    if offset < 0 { return Ok(0); }
    let mode = requested & CHARACTERS;
    if requested & (WORDS | SENTENCES) == 0 { return Ok(mode); }
    let is_quote = |ch: u16| matches!(ch, 0x22 | 0x27);
    let mut opening = offset;
    while opening > 0 {
        let ch = text.char_at(opening - 1)?;
        if !is_quote(ch) && crate::native_character_client::get_type(i32::from(ch)) != START_PUNCTUATION { break; }
        opening -= 1;
    }
    let mut space = opening;
    while space > 0 && matches!(text.char_at(space - 1)?, 0x20 | 0x09) { space -= 1; }
    if space == 0 || text.char_at(space - 1)? == 0x0a { return Ok(mode | WORDS); }
    if requested & SENTENCES == 0 { return Ok(mode | if opening != space { WORDS } else { 0 }); }
    if opening == space { return Ok(mode); }
    while space > 0 {
        let ch = text.char_at(space - 1)?;
        if !is_quote(ch) && crate::native_character_client::get_type(i32::from(ch)) != END_PUNCTUATION { break; }
        space -= 1;
    }
    if space == 0 { return Ok(mode); }
    match text.char_at(space - 1)? {
        0x3f | 0x21 => Ok(mode | SENTENCES),
        0x2e => {
            let mut word = space - 2;
            while word >= 0 {
                let ch = text.char_at(word)?;
                if ch == 0x2e { return Ok(mode); }
                if !crate::native_character_client::is_letter(i32::from(ch)) { break; }
                word -= 1;
            }
            Ok(mode | SENTENCES)
        }
        _ => Ok(mode),
    }
}
/// Original TextUtils shared ellipsis String constants. Null and every method
/// other than END_SMALL select U+2026; these are not newly built per query.
pub fn ellipsis_string(method: Option<crate::native_spannable::TruncateAt>) -> Arc<Vec<u16>> {
    let (field, unit) = if method == Some(crate::native_spannable::TruncateAt::EndSmall) {
        (&ELLIPSIS_TWO_DOTS, 0x2025)
    } else { (&ELLIPSIS, 0x2026) };
    field.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
        .get_or_insert_with(|| Arc::new(vec![unit])).clone()
}

/// Original non-styled String result, with actual String/StringBuilder fast
/// paths and the shared obtain→virtual GetChars→String→normal-only recycle.
pub fn substring(source: Option<&TextRef>, range: TextRange)
    -> Result<Arc<Vec<u16>>, CallbackFailure> {
    // Native roots represent the original ordinary strong argument. Actual
    // class inspection/null dereference still occurs at the original point.
    unsafe { substring_borrowed(source.map(TextRef::text), range) }
}
/// Same original implementation for the synchronous InputFilter/TextUtils
/// internal call, where the actual dispatch already holds its whole TextLease.
/// # Safety
/// Retain the original text/span/source roots for the complete call and attach
/// that guard to any returned CF. A resident TextRef alone is not this guard.
pub unsafe fn substring_borrowed(source: Option<&dyn Text>, range: TextRange)
    -> Result<Arc<Vec<u16>>, CallbackFailure> {
        if let Some(source) = source {
            if source.as_any().is::<PlainText>() {
                let substring = source.sub_sequence(range)?;
                return substring.text().string_value();
            }
            if let Some(builder) = source.as_any().downcast_ref::<BuilderText>() {
                return builder.substring(range);
            }
        }
        let count = range.end.wrapping_sub(range.start);
        let temporary = crate::native_spannable::text_utils::obtain(count)?;
        source.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .get_chars_into(range, &temporary, 0)?;
        let output = {
            let elements = temporary.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            // Original StringFactory range check happens AFTER GetChars. A
            // custom GetChars may accept a negative or oversized range.
            if count < 0 || count as usize > elements.len() {
                return Err(native_throwable_sdk::string_index_out_of_bounds_message(Some(
                    &format!("length={}; regionStart=0; regionLength={count}", elements.len())
                        .to_utf16_vec())));
            }
            let mut output = Vec::new();
            output.try_reserve_exact(count as usize).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            output.extend_from_slice(&elements[..count as usize]);
            Arc::new(output)
        };
        // No finally: failure above does not return the used array to sTemp.
        crate::native_spannable::text_utils::recycle(temporary);
        Ok(output)
}

/// Original reference-identity/null/length/CharAt ordering. Exact immutable
/// String pairs compare their real string fields; generic virtual callbacks
/// remain live, left before right, with no bulk snapshot or lock across them.
pub fn equals(left: Option<&TextRef>, right: Option<&TextRef>) -> Result<bool, CallbackFailure> {
    match (left, right) {
        (None, None) => return Ok(true),
        (Some(left), Some(right)) if left.same_object(right) => return Ok(true),
        _ => {},
    }
    let (left, right) = match (left, right) { (Some(left), Some(right)) => (left.text(), right.text()),
        _ => return Ok(false) };
    let length = left.len()?;
    if length != right.len()? { return Ok(false); }
    if left.as_any().is::<PlainText>() && right.as_any().is::<PlainText>() {
        return Ok(left.string_value()? == right.string_value()?);
    }
    for index in 0..length {
        if left.char_at(index)? != right.char_at(index)? { return Ok(false); }
    }
    Ok(true)
}
