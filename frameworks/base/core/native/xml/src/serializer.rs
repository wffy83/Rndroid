// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/util/FastXmlSerializer.java
//   Copyright (C) 2006 The Android Open Source Project

//! Xml.resolveSerializer's original binary/text selection, sharing the class property snapshot.
#[cfg(native_framework_libcore)]
use crate::native_floating_decimal as native_float_client;

#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_file_output_stream::Error as CanonicalFileOutputError;
#[cfg(not(native_framework_libcore))]
use native_file_output_stream_client::Error as CanonicalFileOutputError;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::android_binary_xml::Writer;
use crate::native_fast_xml_serializer::{FastXmlSerializer,Utf8Serializer};
use std::io::{self, Write};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
extern "C" { fn native_xml_binary_default() -> bool; }
pub(crate) fn initialize() -> bool { unsafe { native_xml_binary_default() } }
enum Format<'a> { Binary(Writer<&'a mut dyn Write>), Text(Utf8Serializer<'a>) }

/// Original serializer throw-site classification for a platform caller's IOException-only
/// catch. Preserve actual stream errors; newly produced null/allocation/coding failures are
/// constructed here at their XML owner, not guessed or recaptured by the service catch.
#[cfg(target_os = "android")]
pub enum OriginalFailure {
    /// Actual owned FOS/File carrier, including original policy roots.
    Io(io::Error),
    /// This serializer's actual original Throwable and its declared IOException membership.
    Throwable {
        /// Same Throwable constructed by this original serializer throw site.
        failure: native_handler_runtime::CallbackFailure,
        /// Producer-declared IOException catch membership, never inferred from text.
        io: bool,
    },
    /// An unpaired upstream Native condition is neither converted to IOException nor swallowed.
    Native(Box<dyn std::error::Error + Send + Sync>),
}
#[cfg(target_os = "android")]
/// Classifies the original serializer/stream failure for its caller's IOException-only catch,
/// preserving the producer's owned Throwable or unpaired Native error.
pub fn original_failure(error: Box<dyn std::error::Error + Send + Sync>) -> OriginalFailure {
    use native_throwable_sdk as throwable;
    let error = match error.downcast::<io::Error>() {
        Ok(error) => return original_io_failure(*error), Err(error) => error,
    };
    let error = match error.downcast::<crate::android_binary_xml::StringAttributeError>() {
        Ok(error) => return match *error {
            crate::android_binary_xml::StringAttributeError::Io(error) => original_io_failure(error),
            crate::android_binary_xml::StringAttributeError::Null =>
                OriginalFailure::Throwable { failure: throwable::null_pointer_failure(), io: false },
        }, Err(error) => error,
    };
    let error = match error.downcast::<crate::native_fast_xml_serializer::Error>() {
        Ok(error) => return match *error {
            crate::native_fast_xml_serializer::Error::Io(error) => original_io_failure(error),
            crate::native_fast_xml_serializer::Error::Original(failure) => {
                let io=throwable::has_catch_membership(&failure,throwable::CatchMembership::IOException);
                OriginalFailure::Throwable{failure,io}
            },
        }, Err(error) => error,
    };
    // Do not classify an unknown producer as an IOException or replace an opaque failure with
    // a made-up exception. The actual source survives to the caller's uncaught boundary.
    OriginalFailure::Native(error)
}
#[cfg(target_os = "android")]
fn original_io_failure(error: io::Error) -> OriginalFailure {
    let error = super::capture_binary_exception(error);
    if let Some(original) = error.get_ref().and_then(|source| source.downcast_ref::<native_handler_runtime::CallbackFailure>()) {
        return OriginalFailure::Throwable { failure: original.clone(),
            io: native_throwable_sdk::has_catch_membership(original, native_throwable_sdk::CatchMembership::IOException) };
    }
    if stream_io_error(&error) { OriginalFailure::Io(error) }
    else { OriginalFailure::Native(Box::new(error)) }
}

/// A serializer instance owns its formatting state, not the process-wide Xml feature flag.
///
/// Holding table: Format's serializer / member / the same output and formatting
/// state / final instance release; output close stays with its original caller.
/// XmlUtils' former ForcedTypedXmlSerializer/XmlSerializerWrapper invokes this
/// delegate directly. No forwarding allocation or additional output owner is
/// needed. Nullable wrapper construction uses xml_serializer_wrapper; existing
/// Rust owners/borrows are already non-null. Calls retain the delegate's actual
/// result/failure and do not add a close or flush.
pub struct ResolvedSerializer<'a>(Format<'a>);
impl<'a> ResolvedSerializer<'a> {
    /// Original setOutput(UTF-8) after selecting the shared immutable default.
    pub fn new(output: &'a mut dyn Write) -> Result<Self> {
        Ok(Self(if initialize() {
            #[cfg(target_os="android")]
            let writer = Writer::new_art(output)?;
            #[cfg(not(target_os="android"))]
            let writer = Writer::new(output)?;
            Format::Binary(writer)
        } else { Format::Text(FastXmlSerializer::utf8(output)?) }))
    }
    /// startDocument(null, true), then the original indent-output feature.
    pub fn start_document(&mut self) -> Result<()> {
        self.start_document_with_indent(true)
    }
    /// startDocument(null, true); indentation is an independent caller-selected feature.
    pub fn start_document_with_indent(&mut self, indent: bool) -> Result<()> {
        match &mut self.0 {
            Format::Binary(writer) => writer.start_document()?,
            Format::Text(writer) => { writer.start_document(Some(true))?; writer.set_indent_output(indent); },
        } Ok(())
    }
    /// Original no-namespace tag.
    pub fn start_tag(&mut self, name: &str) -> Result<()> {
        match &mut self.0 { Format::Binary(w) => w.start_tag(name)?, Format::Text(w) => w.start_tag(None, name)? } Ok(())
    }
    /// Original String attribute, not a typed-number coercion.
    pub fn attribute(&mut self, name: &str, value: &str) -> Result<()> {
        match &mut self.0 { Format::Binary(w) => w.attribute_string(name, value)?,
            Format::Text(w) => w.attribute(None, name, &value.to_utf16_vec())? } Ok(())
    }
    /// Original String attribute when the caller retains Java UTF-16 code units, including
    /// unpaired surrogates. Keep the selected ABX or text writer's own encoding/error boundary.
    pub fn attribute_utf16(&mut self, name: &str, value: &[u16]) -> Result<()> {
        match &mut self.0 {
            Format::Binary(writer) => writer.attribute_string_utf16(name, value)?,
            Format::Text(writer) => writer.attribute(None, name, value)?,
        }
        Ok(())
    }
    /// Nullable ordinary String attribute. Each selected writer retains its own partial
    /// output and null/error boundary; null is not a TYPE_NULL attribute or an IOException.
    pub fn attribute_optional_utf16(&mut self, name: &str, value: Option<&[u16]>) -> Result<()> {
        match &mut self.0 {
            Format::Binary(writer) => writer.attribute_optional_string_utf16(name, value)?,
            Format::Text(writer) => writer.attribute_optional(None, name, value)?,
        }
        Ok(())
    }
    /// TypedXmlSerializer.attributeInt: signed binary integer or decimal text fallback.
    pub fn attribute_int(&mut self, name: &str, value: i32) -> Result<()> {
        match &mut self.0 {
            Format::Binary(w) => w.attribute_int(name, value)?,
            Format::Text(w) => w.attribute(None, name, &value.to_string().to_utf16_vec())?,
        } Ok(())
    }
    /// Original attributeIntHex: ABX retains its distinct presentation type;
    /// text uses Integer.toHexString's unsigned spelling of the same bits.
    pub fn attribute_int_hex(&mut self, name: &str, value: i32) -> Result<()> {
        match &mut self.0 {
            Format::Binary(writer) => writer.attribute_int_hex(name, value)?,
            Format::Text(writer) => writer.attribute(None, name,
                &format!("{:x}", value as u32).to_utf16_vec())?,
        }
        Ok(())
    }
    /// TypedXmlSerializer.attributeLong, retaining the binary long type when ABX is selected.
    pub fn attribute_long(&mut self, name: &str, value: i64) -> Result<()> {
        match &mut self.0 {
            Format::Binary(w) => w.attribute_long(name, value)?,
            Format::Text(w) => w.attribute(None, name, &value.to_string().to_utf16_vec())?,
        } Ok(())
    }
    /// TypedXmlSerializer.attributeBoolean, not a String attribute in binary XML.
    pub fn attribute_boolean(&mut self, name: &str, value: bool) -> Result<()> {
        match &mut self.0 {
            Format::Binary(w) => w.attribute_boolean(name, value)?,
            Format::Text(w) => w.attribute(None, name, &value.to_string().to_utf16_vec())?,
        } Ok(())
    }
    /// TypedXmlSerializer.attributeDouble, used by PersistableBundle's original XML map.
    pub fn attribute_double(&mut self, name: &str, value: f64) -> Result<()> {
        match &mut self.0 {
            Format::Binary(w) => w.attribute_double(name, value)?,
            Format::Text(w) => w.attribute(None, name, &value.to_string().to_utf16_vec())?,
        } Ok(())
    }
    /// TypedXmlSerializer.attributeFloat preserves the ABX float type and
    /// Float.toString spelling selected by the original text serializer.
    pub fn attribute_float(&mut self, name: &str, value: f32) -> Result<()> {
        match &mut self.0 {
            Format::Binary(w) => w.attribute_float(name, value)?,
            Format::Text(w) => w.attribute(None, name,
                &native_float_client::to_string(value).to_utf16_vec())?,
        } Ok(())
    }
    /// String text, including an empty value distinct from omitting text().
    pub fn text(&mut self, value: &str) -> Result<()> {
        match &mut self.0 { Format::Binary(w) => w.text(value)?,
            Format::Text(w) => w.text(&value.to_utf16_vec())? } Ok(())
    }
    /// Original no-namespace end tag.
    pub fn end_tag(&mut self, name: &str) -> Result<()> {
        match &mut self.0 { Format::Binary(w) => w.end_tag(name)?, Format::Text(w) => w.end_tag(None, name)? } Ok(())
    }
    /// Both original endDocument implementations flush before returning.
    pub fn end_document(&mut self) -> Result<()> {
        match &mut self.0 { Format::Binary(w) => w.end_document()?, Format::Text(w) => w.end_document()? } Ok(())
    }
}
/// Distinguishes serializer IOException from allocation/charset failures for original catches.
pub fn is_io_error(error: &(dyn std::error::Error + 'static)) -> bool {
    #[cfg(target_os="android")]
    if let Some(original) = error.downcast_ref::<native_handler_runtime::CallbackFailure>() {
        return native_throwable_sdk::has_catch_membership(original,
            native_throwable_sdk::CatchMembership::IOException);
    }
    if let Some(error) = error.downcast_ref::<io::Error>() { return stream_io_error(error); }
    if let Some(crate::android_binary_xml::StringAttributeError::Io(error)) =
        error.downcast_ref::<crate::android_binary_xml::StringAttributeError>() {
        return stream_io_error(error);
    }
    match error.downcast_ref::<crate::native_fast_xml_serializer::Error>() {
        Some(crate::native_fast_xml_serializer::Error::Io(error))=>stream_io_error(error),
        #[cfg(target_os="android")]
        Some(crate::native_fast_xml_serializer::Error::Original(error))=>native_throwable_sdk::has_catch_membership(
            error,native_throwable_sdk::CatchMembership::IOException),
        _=>false,
    }
}
fn stream_io_error(error: &io::Error) -> bool {
    if let Some(source) = error.get_ref().and_then(|e| e.downcast_ref::<CanonicalFileOutputError>()) {
        return source.is_io();
    }
    #[cfg(target_os="android")]
    if let Some(original) = error.get_ref().and_then(|source| source.downcast_ref::<native_handler_runtime::CallbackFailure>()) {
        return native_throwable_sdk::has_catch_membership(original,
            native_throwable_sdk::CatchMembership::IOException);
    }
    // Every throwing branch owned by BinaryXmlSerializer is unchecked. FastData
    // separately produces real EOF/UTFDataFormat/encoded-length IOExceptions.
    if crate::android_binary_xml::serializer_failure(error).is_some() { return false; }
    if let Some(failure) = crate::android_binary_xml::fast_data_failure(error) {
        return matches!(failure, crate::android_binary_xml::FastDataFailure::Eof
            | crate::android_binary_xml::FastDataFailure::UtfDataFormat(_)
            | crate::android_binary_xml::FastDataFailure::EncodedStringTooLong(_));
    }
    // PersistableBundle uses this same catch query on its parser path.
    if let Some(kind) = super::file_exception(error) { return kind == super::FileException::Io; }
    // std::fs transports a real OS error directly. An unpaired Native payload
    // (including ErrorKind::Other) has no asserted Android catch membership.
    error.raw_os_error().is_some()
}
