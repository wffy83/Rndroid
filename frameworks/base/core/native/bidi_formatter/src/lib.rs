// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/text/BidiFormatter.java
// Copyright (C) 2013 The Android Open Source Project

//! Original android.text.BidiFormatter's default String wrapping path.
//! Locale/Unicode data and the first-strong heuristic stay with their shared owners.
#![deny(missing_docs)]
use native_handler_runtime::CallbackFailure;
use crate::native_text_measured_paragraph::TextDirection;

/// Default formatter selected from the ORIGINAL Core Locale.getDefault at getInstance.
#[derive(Clone, Copy)]
pub struct BidiFormatter { rtl_context: bool }
impl BidiFormatter {
    /// Original Builder().build(): Locale default, FIRSTSTRONG_LTR, stereo reset enabled.
    pub fn get_instance() -> Result<Self, CallbackFailure> {
        Ok(Self { rtl_context: TextDirection::Locale.is_rtl(&[])? })
    }
    /// Original unicodeWrap(String) with isolate=true, preserving UTF-16 and null.
    /// Builder/HTML/CharSequence-span APIs are not declared by this selected path.
    pub fn unicode_wrap(&self, text: Option<&[u16]>) -> Result<Option<Vec<u16>>, CallbackFailure> {
        let Some(text) = text else { return Ok(None); };
        let rtl = TextDirection::FirstStrongLtr.is_rtl(text)?;
        let mut result = Vec::new();
        result.try_reserve_exact(text.len().saturating_add(4))
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        if !self.rtl_context && (rtl || Estimator::new(text).entry() == 1) {
            result.push(0x200e);
        } else if self.rtl_context && (!rtl || Estimator::new(text).entry() == -1) {
            result.push(0x200f);
        }
        if rtl != self.rtl_context {
            result.push(if rtl { 0x202b } else { 0x202a });
            result.extend_from_slice(text);
            result.push(0x202c);
        } else { result.extend_from_slice(text); }
        if !self.rtl_context && (rtl || Estimator::new(text).exit() == 1) {
            result.push(0x200e);
        } else if self.rtl_context && (!rtl || Estimator::new(text).exit() == -1) {
            result.push(0x200f);
        }
        Ok(Some(result))
    }
}

// isHtml=false is the original default String path. Character directionality
// uses the same mature Core/ICU4C data; no local table or locale default is created.
struct Estimator<'a> { text: &'a [u16], index: usize }
impl<'a> Estimator<'a> {
    fn new(text: &'a [u16]) -> Self { Self { text, index: 0 } }
    fn forward(&mut self) -> i8 {
        let high = self.text[self.index];
        self.index += 1;
        let code = if (0xd800..=0xdbff).contains(&high) && self.index < self.text.len()
            && (0xdc00..=0xdfff).contains(&self.text[self.index]) {
            let low = self.text[self.index]; self.index += 1;
            0x10000 + ((i32::from(high) - 0xd800) << 10) + i32::from(low) - 0xdc00
        } else { i32::from(high) };
        crate::native_character_client::directionality(code)
    }
    fn backward(&mut self) -> i8 {
        self.index -= 1;
        let low = self.text[self.index];
        let code = if (0xdc00..=0xdfff).contains(&low) && self.index > 0
            && (0xd800..=0xdbff).contains(&self.text[self.index - 1]) {
            self.index -= 1;
            0x10000 + ((i32::from(self.text[self.index]) - 0xd800) << 10) + i32::from(low) - 0xdc00
        } else { i32::from(low) };
        crate::native_character_client::directionality(code)
    }
    fn entry(mut self) -> i32 {
        let mut level = 0i32;
        let mut level_dir = 0;
        let mut first_nonempty = 0;
        while self.index < self.text.len() && first_nonempty == 0 {
            match self.forward() {
                14 | 15 => { level = level.wrapping_add(1); level_dir = -1; },
                16 | 17 => { level = level.wrapping_add(1); level_dir = 1; },
                18 => { level = level.wrapping_sub(1); level_dir = 0; },
                9 => {},
                0 => { if level == 0 { return -1; } first_nonempty = level; },
                1 | 2 => { if level == 0 { return 1; } first_nonempty = level; },
                _ => first_nonempty = level,
            }
        }
        if first_nonempty == 0 { return 0; }
        if level_dir != 0 { return level_dir; }
        while self.index > 0 {
            match self.backward() {
                14 | 15 => { if first_nonempty == level { return -1; } level = level.wrapping_sub(1); },
                16 | 17 => { if first_nonempty == level { return 1; } level = level.wrapping_sub(1); },
                18 => level = level.wrapping_add(1),
                _ => {},
            }
        }
        0
    }
    fn exit(mut self) -> i32 {
        self.index = self.text.len();
        let mut level = 0i32;
        let mut last_nonempty = 0;
        while self.index > 0 {
            match self.backward() {
                0 => { if level == 0 { return -1; }
                    if last_nonempty == 0 { last_nonempty = level; } },
                14 | 15 => { if last_nonempty == level { return -1; } level = level.wrapping_sub(1); },
                1 | 2 => { if level == 0 { return 1; }
                    if last_nonempty == 0 { last_nonempty = level; } },
                16 | 17 => { if last_nonempty == level { return 1; } level = level.wrapping_sub(1); },
                18 => level = level.wrapping_add(1),
                9 => {},
                _ => if last_nonempty == 0 { last_nonempty = level; },
            }
        }
        0
    }
}
