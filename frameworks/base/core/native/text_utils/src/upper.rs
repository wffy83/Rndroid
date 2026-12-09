// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/text/TextUtils.java
// Copyright (C) 2006 The Android Open Source Project

//! Original TextUtils.toUpperCase: actual CoreICU live CaseMap/Edits and
//! SAME mutable destination/source allocations, followed by live span mapping.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::appendable::BuilderText;
use native_core_icu4j::native_icu_case_map::{self as case_map, live_source::{self, Appendable, Failure, Source}, Edits, EditsError, FineIterator, MappingString};
use native_handler_runtime::CallbackFailure;
use native_locale_client::LocaleValue;
use crate::native_spannable::{PlainText, SpanKind, SpannableStringBuilder,
    Text, TextLease, TextRange, TextRef};
use std::sync::Arc;

enum Destination { Plain(Arc<BuilderText>), Spanned(TextLease) }
impl Destination {
    fn new(copy_spans: bool) -> Result<Self, CallbackFailure> {
        if copy_spans {
            let empty = PlainText::from_owned(Vec::new());
            Ok(Self::Spanned(SpannableStringBuilder::new_rooted(empty.text())?))
        } else { BuilderText::new().map(Self::Plain) }
    }
    fn append_source(&self, source: &dyn Text, range: TextRange) -> Result<(), CallbackFailure> {
        match self {
            Self::Plain(destination) => destination.append_sequence(source, range),
            Self::Spanned(destination) => destination.text().as_any().downcast_ref::<SpannableStringBuilder>()
                .expect("actual newly constructed destination Builder").append(source, range),
        }
    }
    fn len(&self) -> Result<i32, CallbackFailure> {
        match self { Self::Plain(value) => Text::len(value.as_ref()),
            Self::Spanned(value) => value.text().len() }
    }
    fn text(&self) -> TextRef {
        match self { Self::Plain(value) => TextRef::new(value.clone()),
            Self::Spanned(value) => value.resident() }
    }
}
struct ActualSource<'a>(&'a dyn Text);
impl Source<CallbackFailure> for ActualSource<'_> {
    fn length(&self) -> Result<i32, CallbackFailure> { self.0.len() }
    fn char_at(&self, index: i32) -> Result<u16, CallbackFailure> { self.0.char_at(index) }
}
struct ActualDestination<'a> { destination: &'a Destination, source: &'a dyn Text }
impl Appendable<CallbackFailure> for ActualDestination<'_> {
    fn append_char(&self, unit: u16) -> Result<(), CallbackFailure> {
        match self.destination {
            Destination::Plain(value) => value.append_char(unit),
            Destination::Spanned(value) => {
                // Original Builder.append(char) uses a single-character String;
                // not a generic source snapshot or replacement of its buffer.
                let source = PlainText::from_owned(vec![unit]);
                value.text().as_any().downcast_ref::<SpannableStringBuilder>()
                    .expect("actual newly constructed destination Builder")
                    .append(source.text(), TextRange { start: 0, end: 1 })
            }
        }
    }
    fn append_mapping(&self, mapping: MappingString) -> Result<(), CallbackFailure> {
        // Share the actual complete exceptions/Armenian value. The filter sees
        // the original whole buffer and range, never a copied substring. This
        // native text projection does not manufacture a Java String identity.
        let source = PlainText::from_value(mapping.string_value().map_err(|error| match error {
            case_map::Error::Allocation => native_throwable_sdk::out_of_memory_failure(),
            other => CallbackFailure::new(other),
        })?);
        let [start, end] = mapping.range();
        self.destination.append_source(source.text(), TextRange { start, end })
    }
    fn append_sequence(&self, range: [i32;2]) -> Result<(), CallbackFailure> {
        // This is the SAME source borrowed by ActualSource, with all real
        // Spanned/GetChars capability and callback order retained by the owner.
        self.destination.append_source(self.source, TextRange { start: range[0], end: range[1] })
    }
}
/// Original nullable Locale/default and exact changed-result identity. All
/// source reads/append callbacks use the live CoreICU adapter, not bulk casing.
/// Returned CharSequence keeps its entire original span/filter/enclosing graph
/// through the caller's full next consumption; mText stores only resident().
pub fn to_upper_case(locale: Option<&LocaleValue>, source: Option<&TextRef>, copy_spans: bool)
    -> Result<TextLease, CallbackFailure> {
    // ORIGINAL order: Edits first, then actual destination constructor, THEN
    // CaseMap.apply Locale default/getLanguage and original source dereference.
    let mut edits = Edits::new().map_err(edits_error)?;
    let destination = Destination::new(copy_spans)?;
    let default;
    let locale = match locale { Some(locale) => locale, None => {
        default = LocaleValue::default_value().map_err(default_failure)?; &default
    } };
    let language = locale.language().map_err(|error| match error {
        native_locale_client::FieldsError::Allocation => native_throwable_sdk::out_of_memory_failure(),
        other => CallbackFailure::new(other),
    })?;
    let source = source.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let object = source.text();
    let actual = ActualSource(object);
    let output = ActualDestination { destination: &destination, source: object };
    live_source::uppercase(&language, &actual, &output, &mut edits, &mut wrap_io).map_err(edits_failure)?;
    if !edits.has_changes() { return Ok(source.rooted()); }
    if !copy_spans { return Ok(destination.text().rooted()); }
    let mut iterator = edits.fine_iterator().map_err(edits_error)?;
    let source_length = object.len()?;
    let spanned = object.spanned().ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
    let snapshot = spanned.get_spans_rooted(TextRange { start: 0, end: source_length },
        Some(SpanKind::All), true)?;
    for rooted in &snapshot {
        rooted.call(|_| {
            let span = rooted.span();
            let start = spanned.span_start(span)?;
            let end = spanned.span_end(span)?;
            let flags = spanned.span_flags(span)?;
            let destination_start = if start == source_length { destination.len()? }
                else { map_to_dest(&mut iterator, start)? };
            let destination_end = if end == source_length { destination.len()? }
                else { map_to_dest(&mut iterator, end)? };
            match &destination {
                Destination::Spanned(destination) => destination.text().spannable()
                    .expect("actual original destination is Spannable").set_span(span.clone(),
                    TextRange { start: destination_start, end: destination_end }, flags),
                Destination::Plain(_) => unreachable!("original copySpans destination"),
            }
        })?;
    }
    match &destination {
        Destination::Spanned(destination) => Ok(destination.clone()),
        Destination::Plain(_) => Ok(destination.text().rooted()),
    }
}
fn wrap_io(error: CallbackFailure) -> CallbackFailure {
    if native_throwable_sdk::has_catch_membership(&error, native_throwable_sdk::CatchMembership::IOException) {
        native_throwable_sdk::runtime_exception_declared_cause("android.icu.util.ICUUncheckedIOException", &error)
    } else { error }
}
fn edits_failure(error: Failure<CallbackFailure>) -> CallbackFailure {
    match error {
        Failure::Callback(error) => error,
        Failure::Allocation => native_throwable_sdk::out_of_memory_failure(),
        Failure::NegativeLength(message) => native_throwable_sdk::illegal_argument_message(Some(&message.to_utf16_vec())),
        Failure::IndexOverflow => native_throwable_sdk::index_out_of_bounds_failure(),
        Failure::BufferOverflow => native_throwable_sdk::runtime_exception_declared_message("java.nio.BufferOverflowException", None),
        Failure::Icu(code) => CallbackFailure::new(case_map::Error::Icu(code)),
    }
}
fn default_failure(mut error: native_locale_client::DefaultError) -> CallbackFailure {
    if let Some(readout) = error.exception_readout() {
        if let Some(original) = error.take_original_failure() {
            return unsafe { CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
                error: native_thread_abi::Failure { payload: original.payload, destroy: original.destroy,
                    describe: original.describe }, thread_death: readout.operations.thread_death,
                print_stack: readout.operations.print_stack, readout,
            }) };
        }
    }
    CallbackFailure::new(error)
}
fn edits_error(error: EditsError) -> CallbackFailure { edits_failure(error.into()) }
fn map_to_dest(iterator: &mut FineIterator<'_>, index: i32) -> Result<i32, CallbackFailure> {
    // Original TextUtils ignores the find result and reads the ACTUAL current
    // fields. In particular a negative failed search retains its prior window.
    iterator.find_source_index(index).map_err(edits_error)?;
    let window = iterator.window();
    Ok(if index == window.source { window.destination }
        else if window.changed { window.destination.wrapping_add(window.new_length) }
        else { window.destination.wrapping_add(index.wrapping_sub(window.source)) })
}
