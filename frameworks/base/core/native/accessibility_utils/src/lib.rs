// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original com.android.internal.accessibility.util.AccessibilityUtils text
//! change classification. No accessibility service/state is held here.
#![deny(warnings)]
#![deny(missing_docs)]

use native_handler_runtime::CallbackFailure;
use crate::native_spannable::{SpanKind, TextRange, TextRef};

/// Original no readable-text or ParcelableSpan change.
pub const NONE: i32 = 0;
/// Original readable sequence change.
pub const TEXT: i32 = 1;
/// Original ParcelableSpan class/range/flags change with equal readable text.
pub const PARCELABLE_SPAN: i32 = 2;

/// Original textOrSpanChanged/parcelableSpansEquals over the same nullable
/// CharSequences. Actual span arrays remain fully rooted through all later
/// virtual getters and an escaping failure; no field lock spans a callback.
pub fn text_or_span_changed(before: Option<&TextRef>, after: Option<&TextRef>)
    -> Result<i32, CallbackFailure> {
    // These are the original invocation's strong CharSequence arguments, not
    // new text copies or persistent fields of an accessibility owner.
    let mut spans_a = Vec::new();
    let mut spans_b = Vec::new();
    if !crate::native_text_utils::equals(before, after)? { return Ok(TEXT); }
    let a = before.and_then(|text| text.text().spanned());
    let b = after.and_then(|text| text.text().spanned());
    if a.is_none() && b.is_none() { return Ok(NONE); }
    if let Some(a) = a {
        spans_a = a.get_spans_rooted(TextRange { start: 0, end: a.len()? },
            Some(SpanKind::Parcelable), true)?;
    }
    if let Some(b) = b {
        spans_b = b.get_spans_rooted(TextRange { start: 0, end: b.len()? },
            Some(SpanKind::Parcelable), true)?;
    }
    if spans_a.len() != spans_b.len() { return Ok(PARCELABLE_SPAN); }
    for (this_span, other_span) in spans_a.iter().zip(&spans_b) {
        let this_span = this_span.span();
        let other_span = other_span.span();
        // A custom getSpans may return a null even for this interface
        // query. Java dereferences left.getClass before right.getClass.
        if this_span.is_null() { return Err(native_throwable_sdk::null_pointer_failure()); }
        let this_class = this_span.object().as_any().type_id();
        if other_span.is_null() { return Err(native_throwable_sdk::null_pointer_failure()); }
        let other_class = other_span.object().as_any().type_id();
        if this_class != other_class { return Ok(PARCELABLE_SPAN); }
        // An absent Spanned produces only the original empty array, so a
        // nonempty equal-length pair has both actual receivers here.
        let a = a.expect("nonempty spans require original Spanned receiver");
        let b = b.expect("nonempty spans require original Spanned receiver");
        if a.span_start(this_span)? != b.span_start(other_span)?
            || a.span_end(this_span)? != b.span_end(other_span)?
            || a.span_flags(this_span)? != b.span_flags(other_span)? {
            return Ok(PARCELABLE_SPAN);
        }
    }
    Ok(NONE)
}
