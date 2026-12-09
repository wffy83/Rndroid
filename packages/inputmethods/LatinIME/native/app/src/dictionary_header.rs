// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: packages/inputmethods/LatinIME/java/src/com/android/inputmethod/latin/makedict/DictionaryHeader.java
// Copyright (C) 2014 The Android Open Source Project

//! Original BinaryDictionary.getHeader / DictionaryHeader and its local checked catch.
//! The existing C++ HeaderPolicy, not an APP format parser, supplies the actual fields.
use super::{binary_dictionary::{BinaryDictionary, file_failure}, latin_ime::LatinContext};
use native_handler_runtime::CallbackFailure;
use native_file_path_client::FilePath;

/// Concrete original producers, used only by this same APP's getHeader/hack catch.
/// The owned Throwable remains unchanged; no catch class is inferred from its text.
pub(crate) enum HeaderFailure {
    Io(CallbackFailure),
    UnsupportedFormat(CallbackFailure),
    Other(CallbackFailure),
}
impl From<CallbackFailure> for HeaderFailure {
    fn from(failure: CallbackFailure) -> Self { Self::Other(failure) }
}
pub(crate) struct DictionaryHeader {
    // Original returned header fields remain in this same object. The current
    // cached-file consumer reads its attributes; the other header consumers are
    // not enabled merely to satisfy this language's dead-field lint.
    #[allow(dead_code)]
    pub(crate) body_offset: i32,
    #[allow(dead_code)]
    pub(crate) format_version: i32,
    #[allow(dead_code)]
    pub(crate) has_timestamp: bool,
    attributes: Vec<(Vec<u16>, Vec<u16>)>,
    #[allow(dead_code)]
    pub(crate) locale_string: Vec<u16>,
    #[allow(dead_code)]
    pub(crate) version_string: Vec<u16>,
    #[allow(dead_code)]
    pub(crate) id_string: Vec<u16>,
}
impl DictionaryHeader {
    pub(crate) fn from_code_points(size: i32, version: i32,
        entries: Vec<(Vec<i32>, Vec<i32>)>)
        -> Result<Self, HeaderFailure> {
        let mut attributes: Vec<(Vec<u16>, Vec<u16>)> = Vec::new();
        for (key, value) in entries {
            // Original getHeader: convert the key, then the value, then HashMap.put.
            // Distinct native keys may collapse after their first null code point.
            let key = string_from_code_points(&key)?;
            let value = string_from_code_points(&value)?;
            if let Some(entry) = attributes.iter_mut().find(|entry| entry.0 == key) {
                entry.1 = value;
            } else { attributes.push((key, value)); }
        }
        let value = |name: &str| {
            let name: Vec<u16> = name.encode_utf16().collect();
            attributes.iter().find(|entry| entry.0 == name).map(|entry| entry.1.clone())
        };
        let has_timestamp = value("HAS_HISTORICAL_INFO").as_deref() == Some(&['1' as u16]);
        // FormatOptions stores these values without validation. DictionaryHeader
        // computes the body offset before its three ordered mandatory-key checks.
        let body_offset = if version < 403 { size } else { 0 };
        let locale_string = value("locale").ok_or_else(|| unsupported(
            "Cannot create a FileHeader without a locale"))?;
        let version_string = value("version").ok_or_else(|| unsupported(
            "Cannot create a FileHeader without a version"))?;
        let id_string = value("dictionary").ok_or_else(|| unsupported(
            "Cannot create a FileHeader without an ID"))?;
        Ok(Self { body_offset, format_version: version, has_timestamp,
            attributes, locale_string, version_string, id_string })
    }
    pub(crate) fn attribute(&self, name: &[u16]) -> Option<&[u16]> {
        self.attributes.iter().find(|entry| entry.0 == name).map(|entry| entry.1.as_slice())
    }
}
fn string_from_code_points(points: &[i32]) -> Result<Vec<u16>, CallbackFailure> {
    let count = points.iter().position(|point| *point == 0).unwrap_or(points.len());
    let mut text = Vec::new();
    for &point in &points[..count] {
        // Original StringFactory.newStringFromCodePoints -> Character.toChars.
        // Surrogate-valued code points remain single UTF-16 units, not replacement text.
        if (0..=0xffff).contains(&point) { text.push(point as u16); }
        else if (0x10000..=0x10ffff).contains(&point) {
            let point = (point - 0x10000) as u32;
            text.push((0xd800 + (point >> 10)) as u16);
            text.push((0xdc00 + (point & 0x3ff)) as u16);
        } else {
            return Err(native_throwable_sdk::illegal_argument_message(Some(&
                format!("Not a valid Unicode code point: 0x{:X}", point as u32)
                    .encode_utf16().collect::<Vec<_>>())));
        }
    }
    Ok(text)
}
fn unsupported(message: &str) -> HeaderFailure {
    use native_throwable_print_abi::{leaf, BorrowedException, LocalExceptionReadout};
    use native_throwable_text_abi::{Description, CatchMembership};
    use native_throwable_sdk::{ConstructorResult, ThrowableReference};
    extern "C" { fn native_stack_trace_capture() -> *mut std::ffi::c_void; }
    // The actual final APP exception calls Exception(String). Only its class
    // identity belongs to this APP; all inherited fields/capture/printing stay
    // in the existing shared Throwable allocation, as for the other APP leaf.
    let trace = unsafe { native_stack_trace_capture() };
    let root = unsafe { leaf::native_throwable_leaf_create(Description::utf16(
        "com.android.inputmethod.latin.makedict.UnsupportedFormatException",
        Some(&message.encode_utf16().collect::<Vec<_>>()))
            .with_catch_membership(CatchMembership::Other).with_parcel_exception_code(0), trace) };
    let readout = BorrowedException { context: root, operations: LocalExceptionReadout { print_no_args: None,
        describe: None, print_stack: Some(leaf::native_throwable_leaf_print),
        leaf_view: Some(leaf::native_throwable_leaf_view), root_view: None, get_cause: None,
        unknown_host: false, dead_system: false, thread_death: false,
        runtime_exception: false, java_error: false,
    } };
    let failure = unsafe { native_throwable_sdk::constructor_failure(ConstructorResult {
        reference: ThrowableReference { data: root, retain: leaf::native_throwable_leaf_retain,
            release: leaf::native_throwable_leaf_release, readout }, failure: std::ptr::null_mut(),
    }) };
    HeaderFailure::UnsupportedFormat(failure)
}
/// Original BinaryDictionaryUtils.getHeader(file). length is evaluated before
/// entering the method that evaluates absolutePath and constructs the real engine.
pub(crate) fn read_file(file: &FilePath, context: &LatinContext)
    -> Result<DictionaryHeader, HeaderFailure> {
    // Original getHeader(file) evaluates length before getHeaderWithOffsetAndLength.
    let length = file.length().map_err(|error| file_failure(error.into()))?;
    read_file_range(file, 0, length, context)
}
/// Original ranged header reader also used for an uncompressed APK resource.
pub(crate) fn read_file_range(file: &FilePath, offset: i64, length: i64,
    context: &LatinContext) -> Result<DictionaryHeader, HeaderFailure> {
    let _source = context.source();
    let result = (|| {
        let path = file.absolute_file().map_err(|error| file_failure(error.into()))?;
        let binary = BinaryDictionary::open(path.as_utf16().to_vec(), offset, length, true,
            None, "", false)?;
        let header = binary.header()?;
        // Deliberately normal-only close, not a new finally around getHeader.
        // The native Engine's eventual Drop replaces the original finalize path.
        binary.close();
        header.ok_or_else(|| HeaderFailure::Io(native_throwable_sdk::io_message(None)))
    })();
    result.map_err(|failure| match failure {
        HeaderFailure::Io(error) => HeaderFailure::Io(error),
        HeaderFailure::UnsupportedFormat(error) => HeaderFailure::UnsupportedFormat(error),
        HeaderFailure::Other(error) => HeaderFailure::Other(error),
    })
}
