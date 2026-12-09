// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/text/Spannable.java
// Copyright (C) 2006 The Android Open Source Project

//! Canonical original CharSequence/Spannable API object. The lease retains
//! the SAME actual buffer/span data. Escaping Span callbacks acquire targets
//! separately; a text alias does not implicitly keep its former UI owner alive.
use super::{TextLease, TextRange, SpannableString, SpannableStringBuilder, Span, SpanLease};
use native_application_abi::Reference;
#[path="subsequence_sdk.rs"] mod subsequence;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::Arc};
// API: C:android.text.SpannableString#<init>(CharSequence), M:android.widget.TextView#getText(), M:android.widget.TextView#getHint()
unsafe extern "C" fn retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<TextLease>()); }
// API: C:android.text.SpannableString#<init>(CharSequence), M:android.widget.TextView#getText(), M:android.widget.TextView#getHint()
unsafe extern "C" fn release(data: *const c_void) { drop(Arc::from_raw(data.cast::<TextLease>())); }
/// Transfers this same original text/source lease into its canonical API reference.
pub fn reference(text: TextLease) -> Reference {
    unsafe { Reference::from_class_parts(Arc::into_raw(Arc::new(text)).cast(), retain, release, REFERENCE_CLASS.identity()) }
}
/// Original resident CharSequence field, retaining the actual text allocation.
/// Framework owners use this Rust projection internally rather than forwarding
/// through a second C SDK call or copying a possibly mutable/spanned sequence.
pub fn resident_from_reference(value: &Reference) -> Result<super::TextRef, CallbackFailure> {
    if !value.has_class(REFERENCE_CLASS.identity()) {
        return Err(native_throwable_sdk::illegal_argument_message(Some(
            &"Reference is not the allocating CharSequence owner".encode_utf16().collect::<Vec<_>>())));
    }
    Ok(unsafe { &*value.as_ptr().cast::<TextLease>() }.resident())
}
// API: M:android.text.Spannable#setSpan(Object,int,int,int)
unsafe extern "C" fn retain_span(data: *const c_void) { Arc::increment_strong_count(data.cast::<SpanLease>()); }
// API: M:android.text.Spannable#setSpan(Object,int,int,int)
unsafe extern "C" fn release_span(data: *const c_void) { drop(Arc::from_raw(data.cast::<SpanLease>())); }
/// Transfers this same original span/source lease into its canonical API reference.
pub fn span_reference(value: SpanLease) -> Reference {
    unsafe { Reference::from_class_parts(Arc::into_raw(Arc::new(value)).cast(), retain_span, release_span, SPAN_REFERENCE_CLASS.identity()) }
}
/// # Safety
/// Same issuing original Span API reference borrowed through this call.
pub unsafe fn acquire_span(value: &Reference) -> Result<SpanLease, CallbackFailure> {
    if !value.has_class(SPAN_REFERENCE_CLASS.identity()) {
        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData, "same original Span issuer required")));
    }
    Ok((*value.as_ptr().cast::<SpanLease>()).clone())
}
/// # Safety
/// Same original Spannable/span and complete callback roots through RETURN.
// API: M:android.text.Spannable#setSpan(Object,int,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_spannable_sdk_set_span(text: *const Reference, value: *const Reference,
    start: i32, end: i32, flags: i32) -> *mut c_void {
    finish((|| { let text = acquire(text.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let value = value.as_ref().map(|value| acquire_span(value)).transpose()?;
        let result = text.text().spannable().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .set_span(value.as_ref().map_or_else(Span::null, |value| value.span().clone()), TextRange { start, end }, flags);
        result })())
}
/// # Safety
/// The synchronous borrowed API object was issued by this original owner.
pub unsafe fn acquire(value: &Reference) -> Result<TextLease, CallbackFailure> {
    if !value.has_class(REFERENCE_CLASS.identity()) {
        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
            "same original CharSequence issuer required")));
    }
    Ok((*value.as_ptr().cast::<TextLease>()).clone())
}
/// # Safety
/// Same actual CharSequence/source and writable selection result. This tests
/// the original concrete builder first, before its real SuggestionSpan query.
// API: M:android.text.Spanned#getSpans(int,int,Class<T>)
#[no_mangle]
pub unsafe extern "C" fn native_spannable_sdk_builder_suggestions(value: *const Reference, present: *mut bool) -> *mut c_void {
    finish((|| { let text = acquire(value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let result = (|| { if text.text().as_any().is::<SpannableStringBuilder>() {
            let spans = text.text().spannable().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .get_spans_rooted(TextRange { start: 0, end: text.text().len()? }, Some(super::SpanKind::Suggestion), true)?;
            present.write(!spans.is_empty());
        } else { present.write(false); } Ok(()) })();
        result })())
}
fn finish(result: Result<(), CallbackFailure>) -> *mut c_void {
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
// API: M:java.lang.CharSequence#toString()
unsafe extern "C" fn retain_string(data: *const c_void) { Arc::increment_strong_count(data.cast::<Vec<u16>>()); }
// API: M:java.lang.CharSequence#toString()
unsafe extern "C" fn release_string(data: *const c_void) { drop(Arc::from_raw(data.cast::<Vec<u16>>())); }
/// # Safety
/// Same original CharSequence and writable original immutable String result.
// API: M:java.lang.CharSequence#toString()
#[no_mangle]
pub unsafe extern "C" fn native_spannable_sdk_string(value: *const Reference, output: *mut super::string_abi::TextString) -> *mut c_void {
    finish((|| { let text = acquire(value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let string = text.text().string_value()?;
        output.write(super::string_abi::TextString { data: string.as_ptr(), length: string.len(),
            source: unsafe { Reference::from_raw_parts(Arc::into_raw(string).cast(), retain_string, release_string) } });
        Ok(()) })())
}
/// # Safety
/// Original UTF16 String argument and writable canonical result.
// API: C:android.text.SpannableString#<init>(CharSequence)
#[no_mangle]
pub unsafe extern "C" fn native_spannable_string_sdk_new(text: *const u16, length: usize, output: *mut Reference) -> *mut c_void {
    finish((|| {
        let units = if length == 0 { &[] } else { std::slice::from_raw_parts(text, length) };
        let mut copied = Vec::new(); copied.try_reserve_exact(length).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        copied.extend_from_slice(units);
        let source = super::PlainText::from_owned(copied).rooted();
        let text = SpannableString::from_range_rooted(source.text(), TextRange { start: 0, end: length as i32 }, false)?;
        output.write(reference(text)); Ok(())
    })())
}
/// # Safety
/// Writable result on the original caller; this is the real empty builder.
// API: C:android.text.SpannableStringBuilder#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_spannable_builder_sdk_new(output: *mut Reference) -> *mut c_void {
    finish((|| { let empty = super::PlainText::from_owned(Vec::new());
        let text = SpannableStringBuilder::new_rooted(empty.text())?; output.write(reference(text)); Ok(()) })())
}
/// # Safety
/// Same original sequence and writable primitive result, source lives to RETURN.
// API: M:java.lang.CharSequence#length()
#[no_mangle]
pub unsafe extern "C" fn native_spannable_sdk_length(value: *const Reference, output: *mut i32) -> *mut c_void {
    finish((|| { let text = acquire(value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let result = text.text().len(); output.write(result?); Ok(()) })())
}
/// # Safety
/// Same actual mutable Spannable, including original span callback failures.
// API: M:android.text.Selection#setSelection(android.text.Spannable,int)
#[no_mangle]
pub unsafe extern "C" fn native_spannable_sdk_set_selection(value: *const Reference, offset: i32) -> *mut c_void {
    finish((|| { let text = acquire(value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let result = super::selection::set_selection(text.text().spannable().ok_or_else(native_throwable_sdk::null_pointer_failure)?, offset);
        result })())
}
/// # Safety
/// Same original Editable and source throughout real watcher/span callbacks.
// API: M:android.text.Editable#clear(), M:android.text.Editable#clearSpans()
#[no_mangle]
pub unsafe extern "C" fn native_spannable_sdk_clear(value: *const Reference, spans: bool) -> *mut c_void {
    finish((|| { let text = acquire(value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let result = (|| { let editable = text.text().editable().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if spans { editable.clear_spans() } else { editable.clear() } })();
        result })())
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

static SPAN_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
