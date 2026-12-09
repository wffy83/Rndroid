// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! java.text.BreakIterator.getWordInstance(Locale)'s original IcuIteratorWrapper.
//! The same ICU4J logical owner and shared ICU4C peer retain all iterator state.
use native_core_icu4j::native_icu_break_iterator;
use native_handler_runtime::CallbackFailure;
/// Original Java IcuIteratorWrapper retaining the same ICU iterator peer.
pub struct BreakIterator { _iterator: native_icu_break_iterator::BreakIterator }
impl BreakIterator {
    /// Creates the original word iterator for this actual nullable Locale,
    /// preserving the shared ICU owner's validation, failure and cleanup.
    pub fn word(locale: Option<&native_locale_client::LocaleValue>) -> Result<Self, CallbackFailure> {
        native_icu_break_iterator::BreakIterator::word(locale).map(|iterator| Self { _iterator: iterator })
    }
}
