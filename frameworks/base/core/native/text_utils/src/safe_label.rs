// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/text/TextUtils.java
// Copyright (C) 2006 The Android Open Source Project

//! TextUtils.makeSafeForPresentation's narrowly proven plain Latin-label branch.
//! HTML/entity processing and ellipsis remain explicit unfinished consumers.
#![deny(missing_docs)]
#![deny(warnings)]

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
extern "C" {
    fn native_hwui_text_paint_measure_safe_label(
        text: *const u16, length: usize, width: *mut f32,
    ) -> bool;
}

/// Applies the exact unchanged-output branch for plain ASCII/Latin-1 labels whose original
/// TextPaint(42) whole-width is at most 1000 px. Other strings must take the full
/// Html.fromHtml/TextUtils/ellipsis path before they can be accepted.
pub fn make_safe_plain_label(input: &str) -> Result<String, String> {
    // HtmlToSpannedConverter.characters copies these characters unchanged, and its only
    // whitespace transformation leaves an isolated ASCII space unchanged. The real LatinIME
    // label's parentheses are ordinary text too, not tags/entities/controls. Latin letters have
    // a first-strong LTR direction, matching the HWUI bridge's original Minikin LTR run.
    let plain_latin = |character: char| character.is_ascii_alphanumeric()
        || matches!(character, ' ' | '-' | '(' | ')')
        || ('\u{00C0}'..='\u{00D6}').contains(&character)
        || ('\u{00D8}'..='\u{00F6}').contains(&character)
        || ('\u{00F8}'..='\u{00FF}').contains(&character);
    if input.encode_utf16().count() > 1000
        || input.starts_with(' ')
        || input.ends_with(' ')
        || input.as_bytes().windows(2).any(|pair| pair == b"  ")
        || !input.chars().all(plain_latin)
    {
        return Err("TextUtils.makeSafeForPresentation HTML/complex-script branch is unfinished".to_owned());
    }
    // This alphabet contains no tags, entities, controls, newlines or removable whitespace.
    // TagSoup/Html and TextUtils therefore leave it unchanged.
    let utf16: Vec<u16> = input.to_utf16_vec();
    let mut width = 0.0;
    let measured = unsafe {
        native_hwui_text_paint_measure_safe_label(utf16.as_ptr(), utf16.len(), &mut width)
    };
    if !measured || !width.is_finite() {
        return Err("Original TextPaint label measurement failed".to_owned());
    }
    if width > 1000.0 {
        return Err("TextUtils.ellipsize label branch is unfinished".to_owned());
    }
    Ok(input.to_owned())
}
