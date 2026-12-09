// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/text/method/WordIterator.java
// Copyright (C) 2011 The Android Open Source Project

//! WordIterator's bounded text window over Android's shared ICU break rules.
use native_core_icu4j::native_icu_break_iterator::BreakIterator;
use native_handler_runtime::CallbackFailure;
use crate::native_spannable::{selection::PositionIterator, Text, TextRange};
use native_throwable_sdk as throwable;
use std::cell::RefCell;

const WINDOW_WIDTH: i32 = 50;

extern "C" {
    fn u_isalnum(codepoint: i32) -> i8;
}

/// Original (code point, UTF-16 length) at offset, including unpaired surrogates.
pub(super) fn character_at(text: &dyn Text, offset: i32, length: i32) -> Result<(i32, i32), CallbackFailure> {
    let first = text.char_at(offset)?;
    if (0xd800..=0xdbff).contains(&first) && offset + 1 < length {
        let second = text.char_at(offset + 1)?;
        if (0xdc00..=0xdfff).contains(&second) {
            return Ok((supplementary(first, second), 2));
        }
    }
    Ok((i32::from(first), 1))
}

/// Original Character.codePointBefore; an unpaired low surrogate is one unit.
pub(super) fn character_before(text: &dyn Text, offset: i32) -> Result<(i32, i32), CallbackFailure> {
    let last = text.char_at(offset - 1)?;
    if (0xdc00..=0xdfff).contains(&last) && offset >= 2 {
        let first = text.char_at(offset - 2)?;
        if (0xd800..=0xdbff).contains(&first) {
            return Ok((supplementary(first, last), 2));
        }
    }
    Ok((i32::from(last), 1))
}

fn supplementary(high: u16, low: u16) -> i32 {
    0x10000 + ((i32::from(high) - 0xd800) << 10) + (i32::from(low) - 0xdc00)
}

pub(super) struct WordIterator<'text> {
    text: &'text dyn Text,
    length: i32,
    start: i32,
    end: i32,
    iterator: RefCell<BreakIterator>,
}

impl<'text> WordIterator<'text> {
    pub(super) fn new(text: &'text dyn Text, range: TextRange) -> Result<Self, CallbackFailure> {
        let length = text.len()?;
        if range.start < 0 || range.end > length {
            return Err(throwable::index_out_of_bounds_message(Some(
                &"input indexes are outside the CharSequence".encode_utf16().collect::<Vec<_>>())));
        }
        let start = (range.start - WINDOW_WIDTH).max(0);
        let end = range.end.saturating_add(WINDOW_WIDTH).min(length);
        let size = usize::try_from(end - start).map_err(|_| throwable::index_out_of_bounds_failure())?;
        let mut window = Vec::new();
        window.try_reserve_exact(size).map_err(|_| throwable::out_of_memory_failure())?;
        window.resize(size, 0);
        text.get_chars(TextRange { start, end }, &mut window, 0)?;
        // The actual text-services locale cache is empty on these Native editors.
        // Follow TextView's ordinary Locale.getDefault branch.
        let locale = native_locale_client::LocaleValue::default_value()
            .map_err(|mut error| {
                if let Some(readout) = error.exception_readout() {
                    if let Some(original) = error.take_original_failure() {
                        return unsafe { CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
                            error: native_thread_abi::Failure {
                                payload: original.payload, destroy: original.destroy, describe: original.describe,
                            },
                            thread_death: readout.operations.thread_death,
                            print_stack: readout.operations.print_stack,
                            readout,
                        }) };
                    }
                }
                CallbackFailure::new(error)
            })?;
        let iterator = BreakIterator::word_with_text(Some(&locale), window)?;
        Ok(Self { text, length, start, end, iterator: RefCell::new(iterator) })
    }

    fn check_offset(&self, offset: i32) -> Result<(), CallbackFailure> {
        if !(self.start..=self.end).contains(&offset) {
            return Err(throwable::illegal_argument_message(Some(&format!(
                "Invalid offset: {offset}. Valid range is [{}, {}]", self.start, self.end
            ).encode_utf16().collect::<Vec<_>>())));
        }
        Ok(())
    }
}

impl PositionIterator for WordIterator<'_> {
    fn preceding(&self, mut offset: i32) -> Result<i32, CallbackFailure> {
        self.check_offset(offset)?;
        loop {
            let boundary = self.iterator.borrow_mut().preceding(offset - self.start);
            if boundary == -1 {
                return Ok(-1);
            }
            offset = self.start + boundary;
            if offset < self.end && unsafe { u_isalnum(character_at(self.text, offset, self.length)?.0) != 0 } {
                return Ok(offset);
            }
        }
    }

    fn following(&self, mut offset: i32) -> Result<i32, CallbackFailure> {
        self.check_offset(offset)?;
        loop {
            let boundary = self.iterator.borrow_mut().following(offset - self.start);
            if boundary == -1 {
                return Ok(-1);
            }
            offset = self.start + boundary;
            if offset > self.start && unsafe { u_isalnum(character_before(self.text, offset)?.0) != 0 } {
                return Ok(offset);
            }
        }
    }
}
