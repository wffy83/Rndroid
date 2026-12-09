// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: packages/inputmethods/LatinIME/java/src/com/android/inputmethod/latin/DictionaryCollection.java
// Copyright (C) 2011 The Android Open Source Project

//! Original DictionaryCollection's immutable selected main dictionary list.
use super::dictionary_facilitator::Dictionary;
use native_handler_runtime::CallbackFailure;
use native_locale_client::LocaleValue;
use std::sync::Arc;

pub(crate) struct DictionaryCollection {
    // Original base Dictionary locale for suggestion consumers; close retains
    // the same collection and never discards its constructor-owned Locale.
    #[allow(dead_code)]
    pub(crate) locale: Option<LocaleValue>,
    dictionaries: Vec<Arc<dyn Dictionary>>,
}
impl DictionaryCollection {
    pub(crate) fn new(locale: Option<LocaleValue>, dictionaries: Vec<Arc<dyn Dictionary>>) -> Self {
        Self { locale, dictionaries }
    }
}
impl Dictionary for DictionaryCollection {
    fn is_initialized(&self) -> bool { !self.dictionaries.is_empty() }
    fn close(&self) -> Result<(), CallbackFailure> {
        // Close doesn't mutate the original collection/list. A failed virtual
        // close stops at that element, and repeated close reaches it again.
        for dictionary in &self.dictionaries { dictionary.close()?; }
        Ok(())
    }
}
