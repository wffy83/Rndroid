// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/TextView.java
// Copyright (C) 2006 The Android Open Source Project

//! Original TextView input-filter array and live setText loop. The resident
//! field never stores an outward lease; actual source roots cover dispatch/CF.
use super::{TextView, empty_text, unpaired};
use native_handler_runtime::CallbackFailure;
use crate::native_spannable::{FilterArrayLease, InputFilter, SpannedString, TextLease, TextRange, TextRef};
use std::sync::{Arc, Mutex};

pub(super) type FilterArray = Arc<[Option<Arc<dyn InputFilter>>]>;
static NO_FILTERS: Mutex<Option<FilterArray>> = Mutex::new(None);
static EMPTY_SPANNED: Mutex<Option<TextRef>> = Mutex::new(None);
pub(super) fn no_filters() -> FilterArray {
    NO_FILTERS.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
        .get_or_insert_with(|| Arc::from(Vec::new().into_boxed_slice())).clone()
}
// The original TextView class field is constructed before any instance body,
// and then every filter receives this SAME empty SpannedString allocation.
pub(super) fn initialize_empty_spanned() -> Result<(), CallbackFailure> {
    let mut field = EMPTY_SPANNED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if field.is_none() {
        *field = Some(TextRef::new(SpannedString::new(empty_text().text(), false)?));
    }
    Ok(())
}
fn empty_spanned() -> TextRef {
    EMPTY_SPANNED.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_ref().expect("original TextView class field before constructor").clone()
}
// A setter's already accepted argument or its qualified ordinary mText read.
// This is only a value choice within this synchronous owner call: it never
// issues support, escapes into a field, or turns metadata into an API lease.
#[derive(Clone)]
pub(super) enum TextInput {
    Accepted(TextLease),
    Borrowed(TextRef),
}
impl TextInput {
    pub(super) fn text(&self) -> &dyn crate::native_spannable::Text {
        match self { Self::Accepted(text) => text.text(), Self::Borrowed(text) => text.text() }
    }
    pub(super) fn resident(&self) -> TextRef {
        match self { Self::Accepted(text) => text.resident(), Self::Borrowed(text) => text.clone() }
    }
}
impl TextView {
    // Original removeSuggestionSpans is also reached by a noneditable widget.
    // The factory copy is NOT conditional on finding a suggestion: getSpans
    // happens only after that copy and a fresh length() of the original source.
    pub(super) fn remove_suggestion_spans(&self, source: &TextInput) -> Result<TextInput, CallbackFailure> {
        if source.text().spanned().is_none() { return Ok(source.clone()); }
        let prepared = if source.text().spannable().is_some() {
            Some(source.clone())
        } else {
            let factory = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .spannable_factory.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            factory.new_spannable(Some(source.text()))?.map(TextInput::Accepted)
        };
        let end = source.text().len()?;
        let target = prepared.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let spannable = target.text().spannable()
            .ok_or_else(|| unpaired("Spannable.Factory original return-type protocol"))?;
        let spans = spannable.get_spans_rooted(TextRange { start: 0, end },
            Some(crate::native_spannable::SpanKind::Suggestion), true)?;
        if spans.is_empty() { return Ok(source.clone()); }
        for span in &spans { spannable.remove_span(span.span(), 0)?; }
        Ok(target.clone())
    }
    /// Original setFilters rejects only a null ARRAY, not null entries. The
    /// field commit precedes the original Editable/Editor propagation branch.
    pub fn set_filters(&self, filters: Option<FilterArray>, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        let filters = filters.ok_or_else(|| native_throwable_sdk::illegal_argument_message(None))?;
        let old = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::replace(&mut fields.filters, filters.clone())
        };
        drop(old);
        let text = self.read_fields(|fields| fields.text.clone());
        if let Some(editable) = text.text().editable() {
            self.set_editable_filters(editable, filters, read)?;
        }
        Ok(())
    }
    /// Original same-array getFilters; all actual filter/enclosing/code roots
    /// remain alive through the caller's complete consumption and final drop.
    pub fn filters(&self) -> Result<FilterArrayLease, CallbackFailure> {
        self.view.reference()?.with_read(|read| self.filters_in_read(read))
    }
    pub(super) fn filters_in_read(&self, _read: &crate::native_view::ViewReadLoan<'_>) -> Result<FilterArrayLease, CallbackFailure> {
        let filters = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).filters.clone();
        FilterArrayLease::new(filters)
    }
    pub(super) fn filter_text_in_read(&self, input: &TextInput, _read: &crate::native_view::ViewReadLoan<'_>)
        -> Result<TextInput, CallbackFailure> {
        let count = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).filters.len();
        let mut text = input.clone();
        for index in 0..count {
            // The original n is fixed; each iteration chooses the current
            // array at the same field read, before evaluating text.length().
            let filters = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).filters.clone();
            let replacement = {
                let filter = filters.get(index).cloned().ok_or_else(||
                    native_throwable_sdk::array_index_out_of_bounds_message(None))?;
                let end = text.text().len()?;
                let destination = empty_spanned();
                let filter = filter.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let call = |filter: &Arc<dyn InputFilter>, borrow: &native_application_abi::fields::CallbackBorrow<'_>| {
                    filter.filter_in_borrow(text.text(), TextRange { start: 0, end }, destination.text().spanned()
                        .expect("original static empty SpannedString"), TextRange { start: 0, end: 0 }, borrow)
                };
                FilterArrayLease::call_filter(&filter, call)?
            };
            if let Some(replacement) = replacement { text = TextInput::Accepted(replacement); }
        }
        Ok(text)
    }

}
