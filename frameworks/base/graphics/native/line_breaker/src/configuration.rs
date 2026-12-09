// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/text/LineBreaker.java
// Copyright (C) 2018 The Android Open Source Project

//! Original immutable android.graphics.text.LineBreakConfig and its Builder.
//! A separate same-product leaf keeps the original parameter shared without a
//! LineBreaker -> MeasuredText -> LineBreaker dependency cycle.

#[cfg(not(native_framework_libcore))]
extern crate self as native_line_break_config;

use std::sync::{Arc, Mutex};

/// Original line-break style with no additional runtime enum validation.
pub const LINE_BREAK_STYLE_NONE: i32 = 0;
/// Original least-restrictive style.
pub const LINE_BREAK_STYLE_LOOSE: i32 = 1;
/// Original normal style.
pub const LINE_BREAK_STYLE_NORMAL: i32 = 2;
/// Original strict style.
pub const LINE_BREAK_STYLE_STRICT: i32 = 3;
/// Original no-word-style value.
pub const LINE_BREAK_WORD_STYLE_NONE: i32 = 0;
/// Original phrase word-style value.
pub const LINE_BREAK_WORD_STYLE_PHRASE: i32 = 1;

static NONE: Mutex<Option<Arc<LineBreakConfig>>> = Mutex::new(None);

/// One actual immutable configuration allocation. Equality includes the auto
/// phrase field, even though the original hash deliberately omits that field.
#[derive(PartialEq, Eq)]
pub struct LineBreakConfig { style: i32, word_style: i32, auto_phrase: bool }
impl LineBreakConfig {
    /// Original two-argument factory creates a new configuration each time.
    pub fn new(style: i32, word_style: i32) -> Arc<Self> {
        Self::with_auto_phrase(style, word_style, false)
    }
    /// Original three-argument factory; annotations do not add range guards.
    pub fn with_auto_phrase(style: i32, word_style: i32, auto_phrase: bool) -> Arc<Self> {
        Arc::new(Self { style, word_style, auto_phrase })
    }
    /// Same original class-static NONE object on every read.
    pub fn none() -> Arc<Self> {
        let mut none = NONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        none.get_or_insert_with(|| Self::new(LINE_BREAK_STYLE_NONE,
            LINE_BREAK_WORD_STYLE_NONE)).clone()
    }
    /// Original final line-break style field.
    pub fn line_break_style(&self) -> i32 { self.style }
    /// Original final word-style field.
    pub fn line_break_word_style(&self) -> i32 { self.word_style }
    /// Original final experimental auto-phrase field, not a derived word style.
    pub fn auto_phrase_breaking(&self) -> bool { self.auto_phrase }
    /// Original nullable equals; all three values participate.
    pub fn equals(&self, other: Option<&Self>) -> bool { other == Some(self) }
    /// Original Objects.hash(style, wordStyle), intentionally excluding auto.
    pub fn hash_code(&self) -> i32 {
        31_i32.wrapping_add(self.style).wrapping_mul(31).wrapping_add(self.word_style)
    }
}

/// Original mutable assignment-only LineBreakConfig.Builder.
#[derive(Default)]
pub struct LineBreakConfigBuilder { style: i32, word_style: i32, auto_phrase: bool }
impl LineBreakConfigBuilder {
    /// Original NONE/NONE/false initial fields.
    pub fn new() -> Self { Self::default() }
    /// Original setter accepts the complete i32 language value domain.
    pub fn set_line_break_style(&mut self, style: i32) -> &mut Self { self.style = style; self }
    /// Original setter does not validate its annotation.
    pub fn set_line_break_word_style(&mut self, word_style: i32) -> &mut Self {
        self.word_style = word_style; self
    }
    /// Original hidden auto-phrase setter.
    pub fn set_auto_phrase_breaking(&mut self, auto_phrase: bool) -> &mut Self {
        self.auto_phrase = auto_phrase; self
    }
    /// Each build publishes a new immutable allocation, not the NONE singleton
    /// or a cached equivalent configuration.
    pub fn build(&self) -> Arc<LineBreakConfig> {
        LineBreakConfig::with_auto_phrase(self.style, self.word_style, self.auto_phrase)
    }
}
