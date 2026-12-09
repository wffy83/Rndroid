// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Reader and writer for the Android Binary XML event protocol used by owner persistence.
//!
//! The parser retains its current event consumer surface. Serialization delegates
//! to the complete original modules-utils BinaryXmlSerializer owner; the Art
//! override selects the original Framework codec without copying encoder state.

#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_decimal_parse;

#[cfg(not(native_framework_libcore))]
extern crate self as android_binary_xml;
#[cfg(all(target_os = "android", not(native_framework_libcore)))]
extern crate native_art_fast_data;
#[cfg(not(native_framework_libcore))]
extern crate native_binary_xml;
#[cfg(not(native_framework_libcore))]
extern crate native_fast_data;

use std::collections::BTreeMap;
use std::io::{self, Write};
pub use crate::native_fast_data::{ByteArray, Input, Output};
pub use crate::native_binary_xml::protocol_magic;
#[cfg(target_os = "android")]
pub use crate::native_fast_data::{CoreInput, CoreOutput};
use crate::native_fast_data::{ModifiedUtf8, SharedString, UtfCodec};
use crate::native_binary_xml::BinaryXmlPullParser;
pub use crate::native_binary_xml::{parser_failure, ParserFailure};
use crate::native_binary_xml::BinaryXmlSerializer;
use crate::native_binary_xml::wire::*;
pub use crate::native_fast_data::{failure as fast_data_failure, Failure as FastDataFailure};
pub use crate::native_binary_xml::{failure as serializer_failure, Failure as SerializerFailure};
use std::sync::Arc;

#[cfg(test)]
const MAGIC: [u8; 4] = PROTOCOL_MAGIC_VERSION_0;

#[cfg(test)]
const NEW_INTERNED_STRING: u16 = u16::MAX;
// The parser and serializer both use the original FastData default capacity.
#[cfg(test)]
const OUTPUT_BUFFER_SIZE: usize = crate::native_fast_data::DEFAULT_BUFFER_SIZE;

/// Exception facts at the original BinaryXml reader's producing branch. Consumers must not
/// infer these facts from an io::ErrorKind or from the diagnostic string.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DecodeException {
    /// BinaryXml/FastDataInput's explicit IOException.
    Io,
    /// BinaryXml.resolveEntity's explicit XmlPullParserException.
    XmlPullParser,
}

/// Original FastDataOutput throw-site fact, including ART's signed required length.
pub fn encoded_string_too_long(error: &io::Error) -> Option<i64> {
    match fast_data_failure(error) {
        Some(FastDataFailure::EncodedStringTooLong(length)) => Some(*length), _ => None,
    }
}

/// Reads only a fact carried by this decoder's own throw branch. Stream errors keep their
/// original producing FileInputStream payload and have no decoder fact here.
pub fn decode_exception(error: &io::Error) -> Option<DecodeException> {
    if matches!(fast_data_failure(error), Some(FastDataFailure::Eof | FastDataFailure::UtfDataFormat(_))) {
        return Some(DecodeException::Io);
    }
    if let Some(failure) = parser_failure(error) {
        return match failure { ParserFailure::Io(_) => Some(DecodeException::Io),
            ParserFailure::XmlPullParser(_) => Some(DecodeException::XmlPullParser), _ => None };
    }
    None
}

/// FastDataInput's EOFException, produced only when its required read sees EOF.
pub fn is_decode_eof(error: &io::Error) -> bool {
    crate::native_binary_xml::parser::is_parser_eof(error)
}

/// Writes one Java `DataOutput.writeUTF` value, including its unsigned big-endian byte length.
///
/// Android's binary XML protocol and a small number of framework state fingerprints use this
/// modified UTF-8 encoding. In particular, NUL is encoded as `c0 80` and supplementary code
/// points are encoded as their two UTF-16 surrogate units.
pub fn write_modified_utf8(output: &mut impl Write, value: &str) -> io::Result<()> {
    let bytes = encode_modified_utf8(value)?;
    let length = u16::try_from(bytes.len())
        .map_err(|_| invalid_input("modified UTF-8 value exceeds 65535 bytes"))?;
    let mut encoded = Vec::with_capacity(bytes.len() + 2);
    encoded.extend_from_slice(&length.to_be_bytes());
    encoded.extend_from_slice(&bytes);
    // `DataOutputStream.writeUTF` makes one bulk call containing both the length and payload.
    // That call boundary matters when its destination is Android's `BufferedOutputStream`.
    output.write_all(&encoded)
}

/// Distinguishes output failure from a null ordinary String rejected by writeUTF.
#[derive(Debug)]
pub enum StringAttributeError {
    /// I/O failure, including a length that cannot be represented in ModifiedUtf8.
    Io(io::Error),
    /// Null ordinary String input; callers must not treat this as an I/O rollback condition.
    Null,
}
impl std::fmt::Display for StringAttributeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => error.fmt(f),
            Self::Null => f.write_str("NullPointerException: null String passed to writeUTF"),
        }
    }
}
impl std::error::Error for StringAttributeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self { Self::Io(error) => Some(error), Self::Null => None }
    }
}

#[derive(Clone, Debug, PartialEq)]
/// One typed attribute value emitted by Android's binary XML protocol.
pub enum AttributeValue {
    /// Explicit null attribute.
    Null,
    /// String or interned-string attribute.
    String(String),
    /// ModifiedUtf8 string with non-scalar UTF-16 units, explicitly requested by the caller.
    /// Scalar-string readers reject these instead of silently dropping attributes.
    Utf16(Vec<u16>),
    /// Hexadecimal or base64 byte attribute, decoded to its raw bytes.
    Bytes(Arc<Vec<u8>>),
    /// Signed 32-bit decimal or hexadecimal integer attribute.
    Int(i32),
    /// Signed 64-bit decimal or hexadecimal integer attribute.
    Long(i64),
    /// IEEE-754 32-bit floating-point attribute.
    Float(f32),
    /// IEEE-754 64-bit floating-point attribute.
    Double(f64),
    /// Boolean attribute.
    Boolean(bool),
}

impl AttributeValue {
    /// Preserves the original String code units, including isolated surrogates. Other typed
    /// values use the same string representation as the ordinary attribute getter.
    pub fn as_utf16(&self) -> Option<Vec<u16>> {
        match self {
            Self::Utf16(value) => Some(value.clone()),
            _ => self.as_string().map(|value| value.encode_utf16().collect()),
        }
    }

    /// Converts string-compatible typed values to their text representation.
    pub fn as_string(&self) -> Option<String> {
        match self {
            Self::Null => None,
            Self::String(value) => Some(value.clone()),
            Self::Utf16(value) => String::from_utf16(value).ok(),
            Self::Bytes(value) => Some(to_hex(value)),
            Self::Int(value) => Some(value.to_string()),
            Self::Long(value) => Some(value.to_string()),
            Self::Float(value) => Some(value.to_string()),
            Self::Double(value) => Some(value.to_string()),
            Self::Boolean(value) => Some(value.to_string()),
        }
    }

    /// Returns an integer or parses a legacy text integer.
    pub fn as_i32(&self) -> Option<i32> {
        match self {
            Self::Int(value) => Some(*value),
            Self::String(value) => native_decimal_parse::i32_from_utf16(&value.encode_utf16().collect::<Vec<_>>()),
            Self::Utf16(value) => native_decimal_parse::i32_from_utf16(value),
            _ => None,
        }
    }

    /// Returns a long, widens an integer, or parses a legacy text long.
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Long(value) => Some(*value),
            Self::Int(value) => Some(i64::from(*value)),
            Self::String(value) => native_decimal_parse::i64_from_utf16(&value.encode_utf16().collect::<Vec<_>>()),
            Self::Utf16(value) => native_decimal_parse::i64_from_utf16(value),
            _ => None,
        }
    }

    /// Returns a boolean or parses a legacy text boolean.
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Boolean(value) => Some(*value),
            Self::String(value) if value.eq_ignore_ascii_case("true") => Some(true),
            Self::String(value) if value.eq_ignore_ascii_case("false") => Some(false),
            _ => None,
        }
    }

    /// Returns raw bytes or decodes a legacy hexadecimal string.
    pub fn as_bytes_hex(&self) -> Option<Vec<u8>> {
        match self {
            Self::Bytes(value) => Some(value.as_ref().clone()),
            Self::String(value) => from_hex(value).ok(),
            _ => None,
        }
    }

    /// Immutable encoded bytes for an owner retaining the same decoded value.
    /// The ordinary byte-array getter above still returns an independent array.
    pub fn shared_bytes_hex(&self) -> Option<Arc<Vec<u8>>> {
        match self {
            Self::Bytes(value) => Some(value.clone()),
            Self::String(value) => from_hex(value).ok().map(Arc::new),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
/// One fully decoded start element and its immediately following attributes.
pub struct Element {
    /// Local tag name; Android ABX does not carry namespace or prefix events.
    pub name: String,
    /// Typed attributes keyed by local name.
    pub attributes: BTreeMap<String, AttributeValue>,
    /// Actual ABX wire type, retained for the original typed-getter error message.
    /// Text XML projections have no ABX wire types and leave this map empty.
    pub attribute_types: BTreeMap<String, u8>,
    /// One-based element depth.
    pub depth: usize,
}

impl Element {
    /// Returns one attribute using Android's string conversion behavior.
    pub fn string(&self, name: &str) -> Option<String> {
        self.attributes.get(name)?.as_string()
    }

    /// Returns one signed 32-bit integer attribute.
    pub fn i32(&self, name: &str) -> Option<i32> {
        self.attributes.get(name)?.as_i32()
    }

    /// Returns one signed 64-bit integer attribute.
    pub fn i64(&self, name: &str) -> Option<i64> {
        self.attributes.get(name)?.as_i64()
    }

    /// Returns one boolean attribute.
    pub fn boolean(&self, name: &str) -> Option<bool> {
        self.attributes.get(name)?.as_bool()
    }

    /// Returns one hexadecimal/base64 byte attribute.
    pub fn bytes_hex(&self, name: &str) -> Option<Vec<u8>> {
        self.attributes.get(name)?.as_bytes_hex()
    }
}

#[derive(Clone, Debug, PartialEq)]
/// Decoded Android binary XML event.
pub enum Event {
    /// Start tag with all of its typed attributes.
    Start(Element),
    /// End tag with the local name and the depth of the element being closed.
    End {
        /// Local tag name.
        name: String,
        /// One-based depth before the element is closed.
        depth: usize,
    },
    /// Text, CDATA, entity, whitespace, comment, processing-instruction, or declaration payload.
    Text(String),
    /// End of the document; repeated reads continue to return this sentinel.
    EndDocument,
}

#[derive(Clone, Copy)]
enum AbxCodec {
    Standard,
    #[cfg(target_os = "android")]
    Art,
}
impl UtfCodec for AbxCodec {
    fn is_art(&self) -> bool {
        match self { Self::Standard => false, #[cfg(target_os="android")] Self::Art => true }
    }
    fn count_bytes(&self, value: &[u16]) -> usize {
        match self { Self::Standard => ModifiedUtf8.count_bytes(value),
            #[cfg(target_os="android")] Self::Art => crate::native_art_fast_data::ArtUtf8.count_bytes(value) }
    }
    fn encode(&self, value: &[u16], output: &mut [u8], offset: usize) -> io::Result<i32> {
        match self { Self::Standard => ModifiedUtf8.encode(value, output, offset),
            #[cfg(target_os="android")] Self::Art => crate::native_art_fast_data::ArtUtf8.encode(value, output, offset) }
    }
    fn decode(&self, input: &mut [u8], length: usize) -> io::Result<SharedString> {
        match self { Self::Standard => ModifiedUtf8.decode(input, length),
            #[cfg(target_os="android")] Self::Art => crate::native_art_fast_data::ArtUtf8.decode(input, length) }
    }
}

/// Native facade over the original modules-utils BinaryXmlSerializer owner.
/// state / member / original serializer and same caller output / successful
/// endDocument detachment or owner end; no implicit flush/close on Drop.
/// completed_output / member / Native caller's detached original output /
/// into_inner or owner end. The serializer itself no longer holds that output.
pub struct Writer<W: crate::native_fast_data::Output> {
    state: BinaryXmlSerializer<W, AbxCodec>,
    completed_output: Option<W>,
}
impl<W: crate::native_fast_data::Output> Writer<W> {
    /// Original standard FastDataOutput selection and setOutput(UTF-8).
    pub fn new(output: W) -> io::Result<Self> { Self::with_codec(output, AbxCodec::Standard) }
    /// All declared members of ArtBinaryXmlSerializer.java: its sole protected
    /// obtainFastDataOutput override selects the original ArtFastData codec.
    #[cfg(target_os="android")]
    pub fn new_art(output: W) -> io::Result<Self> { Self::with_codec(output, AbxCodec::Art) }
    fn with_codec(output: W, codec: AbxCodec) -> io::Result<Self> {
        let mut state = BinaryXmlSerializer::with_codec(codec);
        state.set_output(output, None)?;
        Ok(Self { state, completed_output: None })
    }
    /// Accesses the complete original owner, including UTF-16/null/namespace,
    /// output reuse, feature/property and all XmlSerializer event operations.
    pub fn serializer(&mut self) -> &mut BinaryXmlSerializer<W, impl UtfCodec + Clone> { &mut self.state }
    /// Original startDocument(null, true); no event-order restriction is added.
    pub fn start_document(&mut self) -> io::Result<()> { self.state.start_document(None, Some(true)) }
    /// Original no-namespace tag; depth/name changes precede its I/O.
    pub fn start_tag(&mut self, name: &str) -> io::Result<()> {
        self.state.start_tag(None, Some(&name.encode_utf16().collect::<Vec<_>>()))
    }
    /// Original unchecked endTag counter/name behavior.
    pub fn end_tag(&mut self, name: &str) -> io::Result<()> {
        self.state.end_tag(None, Some(&name.encode_utf16().collect::<Vec<_>>()))
    }
    /// Original non-interned String attribute.
    pub fn attribute_string(&mut self, name: &str, value: &str) -> io::Result<()> {
        self.attribute_string_utf16(name, &value.encode_utf16().collect::<Vec<_>>())
    }
    /// Original UTF-16 values, preserving unpaired surrogates.
    pub fn attribute_string_utf16(&mut self, name: &str, value: &[u16]) -> io::Result<()> {
        self.state.attribute(None, Some(&name.encode_utf16().collect::<Vec<_>>()), Some(value))
    }
    /// Original nullable String failure occurs after writing its token/name.
    pub fn attribute_optional_string_utf16(&mut self, name: &str, value: Option<&[u16]>) -> Result<(), StringAttributeError> {
        self.state.attribute(None, Some(&name.encode_utf16().collect::<Vec<_>>()), value)
            .map_err(|error| if matches!(fast_data_failure(&error), Some(FastDataFailure::NullPointer)) {
                StringAttributeError::Null
            } else { StringAttributeError::Io(error) })
    }
    /// Native round-trip of a decoded null attribute.
    pub fn attribute_null(&mut self, name: &str) -> io::Result<()> {
        self.state.attribute_null(None, Some(&name.encode_utf16().collect::<Vec<_>>()))
    }
    /// Original attributeInterned uses the same stream's name/value references.
    pub fn attribute_string_interned(&mut self, name: &str, value: &str) -> io::Result<()> {
        self.state.attribute_interned(None, Some(&name.encode_utf16().collect::<Vec<_>>()),
            Some(&value.encode_utf16().collect::<Vec<_>>()))
    }
    /// Original typed attribute, retaining its wire presentation kind.
    pub fn attribute_int(&mut self, name: &str, value: i32) -> io::Result<()> {
        self.state.attribute_int(None, Some(&name.encode_utf16().collect::<Vec<_>>()), value)
    }
    /// Original typed attribute, retaining its wire presentation kind.
    pub fn attribute_int_hex(&mut self, name: &str, value: i32) -> io::Result<()> {
        self.state.attribute_int_hex(None, Some(&name.encode_utf16().collect::<Vec<_>>()), value)
    }
    /// Original typed attribute, retaining its wire presentation kind.
    pub fn attribute_long(&mut self, name: &str, value: i64) -> io::Result<()> {
        self.state.attribute_long(None, Some(&name.encode_utf16().collect::<Vec<_>>()), value)
    }
    /// Original typed attribute, retaining its wire presentation kind.
    pub fn attribute_long_hex(&mut self, name: &str, value: i64) -> io::Result<()> {
        self.state.attribute_long_hex(None, Some(&name.encode_utf16().collect::<Vec<_>>()), value)
    }
    /// Original typed attribute, retaining its wire presentation kind.
    pub fn attribute_float(&mut self, name: &str, value: f32) -> io::Result<()> {
        self.state.attribute_float(None, Some(&name.encode_utf16().collect::<Vec<_>>()), value)
    }
    /// Original typed attribute, retaining its wire presentation kind.
    pub fn attribute_double(&mut self, name: &str, value: f64) -> io::Result<()> {
        self.state.attribute_double(None, Some(&name.encode_utf16().collect::<Vec<_>>()), value)
    }
    /// Original typed attribute, retaining its wire presentation kind.
    pub fn attribute_boolean(&mut self, name: &str, value: bool) -> io::Result<()> {
        self.state.attribute_boolean(None, Some(&name.encode_utf16().collect::<Vec<_>>()), value)
    }
    /// Original typed attribute, retaining its wire presentation kind.
    pub fn attribute_bytes_hex(&mut self, name: &str, value: &[u8]) -> io::Result<()> {
        let value = ByteArray::from_vec(value.to_vec()).map_err(|_| io::Error::new(io::ErrorKind::Other, FastDataFailure::OutOfMemory))?;
        self.state.attribute_bytes_hex(None, Some(&name.encode_utf16().collect::<Vec<_>>()), Some(&value))
    }
    /// Original typed attribute, retaining its wire presentation kind.
    pub fn attribute_bytes_base64(&mut self, name: &str, value: &[u8]) -> io::Result<()> {
        let value = ByteArray::from_vec(value.to_vec()).map_err(|_| io::Error::new(io::ErrorKind::Other, FastDataFailure::OutOfMemory))?;
        self.state.attribute_bytes_base64(None, Some(&name.encode_utf16().collect::<Vec<_>>()), Some(&value))
    }
    /// Retains the decoded value's original ABX representation.
    pub fn attribute_value(&mut self, name: &str, value: &AttributeValue) -> io::Result<()> {
        match value {
            AttributeValue::Null => self.attribute_null(name),
            AttributeValue::String(value) => self.attribute_string(name, value),
            AttributeValue::Utf16(value) => self.attribute_string_utf16(name, value),
            AttributeValue::Bytes(value) => self.attribute_bytes_hex(name, value),
            AttributeValue::Int(value) => self.attribute_int(name, *value),
            AttributeValue::Long(value) => self.attribute_long(name, *value),
            AttributeValue::Float(value) => self.attribute_float(name, *value),
            AttributeValue::Double(value) => self.attribute_double(name, *value),
            AttributeValue::Boolean(value) => self.attribute_boolean(name, *value),
        }
    }
    /// Original text token, with the selected FastData UTF codec.
    pub fn text(&mut self, value: &str) -> io::Result<()> {
        self.state.text(Some(&value.encode_utf16().collect::<Vec<_>>()))
    }
    /// Original END_DOCUMENT / flush / release sequence, without checking depth.
    pub fn end_document(&mut self) -> io::Result<()> {
        self.completed_output = self.state.end_document()?;
        Ok(())
    }
    /// Original flush is a no-op once the output has been released.
    pub fn flush(&mut self) -> io::Result<()> { self.state.flush() }
    /// Returns the same detached output after successful endDocument.
    pub fn into_inner(self) -> io::Result<W> {
        self.completed_output.ok_or_else(|| invalid_input("ABX writer consumed before END_DOCUMENT"))
    }
}

/// Native structural-event projection of the original complete parser.
/// state / member / the same modules-utils parser and original stream borrow /
/// reader end; END_DOCUMENT does not close or detach its input.
/// preserve_utf16_attributes / value / caller's explicit String projection /
/// reader end. No tag stack, strict-parser mode or separate EOF state remains.
pub struct Reader<R: crate::native_fast_data::Input> {
    state: BinaryXmlPullParser<R, AbxCodec>,
    preserve_utf16_attributes: bool,
}
impl<R: crate::native_fast_data::Input> Reader<R> {
    /// Original BinaryXmlPullParser.setInput, including its eager optional
    /// START_DOCUMENT and IOException-to-parser-exception catch.
    pub fn new(input: R) -> io::Result<Self> { Self::with_codec(input, AbxCodec::Standard) }
    /// All ArtBinaryXmlPullParser.java members: its sole protected
    /// obtainFastDataInput override selects the same original ART codec.
    #[cfg(target_os="android")]
    pub fn new_art(input: R) -> io::Result<Self> { Self::with_codec(input, AbxCodec::Art) }
    fn with_codec(input: R, codec: AbxCodec) -> io::Result<Self> {
        let mut state = BinaryXmlPullParser::with_codec(codec);
        state.set_input(Some(input), None)?;
        Ok(Self { state, preserve_utf16_attributes: false })
    }
    /// Direct access to the complete original owner, including next/nextToken,
    /// UTF-16 getters, signed depth, input replacement and typed conversions.
    pub fn parser(&mut self) -> &mut BinaryXmlPullParser<R, impl UtfCodec + Clone> { &mut self.state }
    /// Original current depth for this existing structural consumer projection.
    /// Complete API callers use parser().get_depth()'s original signed int.
    pub fn depth(&self) -> usize { self.state.get_depth() as usize }
    /// Keeps String attribute code units for existing UTF-16 consumers.
    pub fn with_utf16_attributes(mut self) -> Self { self.preserve_utf16_attributes = true; self }
    fn scalar(value: Option<SharedString>) -> io::Result<String> {
        let value = value.ok_or_else(|| io::Error::new(io::ErrorKind::Other, "null name in scalar XML consumer"))?;
        String::from_utf16(&value).map_err(|_| io::Error::new(io::ErrorKind::Other,
            "unpaired UTF-16 in scalar XML consumer"))
    }
    fn attribute_value(&self, attribute: &crate::native_binary_xml::parser::Attribute) -> io::Result<AttributeValue> {
        Ok(match attribute.ty {
            TYPE_NULL => AttributeValue::Null,
            TYPE_STRING | TYPE_STRING_INTERNED => match &attribute.value_string {
                None => AttributeValue::Null,
                Some(value) => match String::from_utf16(value) {
                    Ok(value) => AttributeValue::String(value),
                    Err(_) if self.preserve_utf16_attributes => AttributeValue::Utf16(value.as_ref().clone()),
                    Err(_) => return Err(io::Error::new(io::ErrorKind::Other, "unpaired UTF-16 in scalar XML consumer")),
                }
            },
            TYPE_BYTES_HEX | TYPE_BYTES_BASE64 => AttributeValue::Bytes(Arc::new(attribute.value_bytes.as_ref()
                .expect("successfully consumed bytes attribute").to_vec()
                .map_err(|_| io::Error::new(io::ErrorKind::Other, FastDataFailure::OutOfMemory))?)),
            TYPE_INT | TYPE_INT_HEX => AttributeValue::Int(attribute.value_int),
            TYPE_LONG | TYPE_LONG_HEX => AttributeValue::Long(attribute.value_long),
            TYPE_FLOAT => AttributeValue::Float(attribute.value_float),
            TYPE_DOUBLE => AttributeValue::Double(attribute.value_double),
            TYPE_BOOLEAN_TRUE => AttributeValue::Boolean(true),
            TYPE_BOOLEAN_FALSE => AttributeValue::Boolean(false),
            _ => unreachable!("original consumeToken rejects unknown attribute types"),
        })
    }
    /// Existing structural projection. Tokenization, detached attributes,
    /// duplicate lookup and EOF/error/partial-state behavior belong only to the
    /// original parser. Complete token consumers call parser().next_token().
    pub fn next_event(&mut self) -> io::Result<Event> {
        loop {
            match self.state.next_token()? {
                START_TAG => {
                    let name = Self::scalar(self.state.get_name())?;
                    let mut attributes = BTreeMap::new();
                    let mut attribute_types = BTreeMap::new();
                    for attribute in self.state.active_attributes() {
                        let name = Self::scalar(attribute.name.clone())?;
                        if attributes.contains_key(&name) { continue; }
                        attribute_types.insert(name.clone(), attribute.ty);
                        attributes.insert(name, self.attribute_value(attribute)?);
                    }
                    return Ok(Event::Start(Element { name, attributes, attribute_types, depth: self.depth() }));
                }
                END_TAG => return Ok(Event::End { name: Self::scalar(self.state.get_name())?, depth: self.depth() }),
                TEXT | CDSECT | ENTITY_REF | IGNORABLE_WHITESPACE =>
                    return Ok(Event::Text(Self::scalar(self.state.get_text())?)),
                END_DOCUMENT => return Ok(Event::EndDocument),
                _ => {},
            }
        }
    }
}

fn encode_modified_utf8(value: &str) -> io::Result<Vec<u8>> {
    encode_modified_utf16(value.encode_utf16())
}

fn encode_modified_utf16(units: impl Iterator<Item = u16>) -> io::Result<Vec<u8>> {
    let units: Vec<u16> = units.collect();
    let length = ModifiedUtf8.count_bytes(&units);
    if length > usize::from(u16::MAX) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, FastDataFailure::EncodedStringTooLong(length as i64)));
    }
    let mut output = vec![0; length];
    ModifiedUtf8.encode(&units, &mut output, 0)?;
    Ok(output)
}
#[cfg(test)]
fn decode_modified_utf16(bytes: &[u8]) -> io::Result<Vec<u16>> {
    let mut source = bytes.to_vec();
    source.push(0);
    ModifiedUtf8.decode(&mut source, bytes.len()).map(|units| units.as_ref().clone())
}

fn to_hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        output.push(char::from(DIGITS[usize::from(byte >> 4)]));
        output.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
    }
    output
}

fn from_hex(value: &str) -> io::Result<Vec<u8>> {
    if value.len() % 2 != 0 {
        return Err(invalid_data("odd-length hexadecimal ABX attribute"));
    }
    value
        .as_bytes()
        .chunks_exact(2)
        .map(|pair| {
            let high = hex_nibble(pair[0])?;
            let low = hex_nibble(pair[1])?;
            Ok((high << 4) | low)
        })
        .collect()
}

fn hex_nibble(value: u8) -> io::Result<u8> {
    match value {
        b'0'..=b'9' => Ok(value - b'0'),
        b'a'..=b'f' => Ok(value - b'a' + 10),
        b'A'..=b'F' => Ok(value - b'A' + 10),
        _ => Err(invalid_data(format!("invalid hexadecimal byte {value:#x}"))),
    }
}

fn invalid_data(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

fn invalid_input(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_utf(output: &mut Vec<u8>, value: &[u8]) {
        output.extend_from_slice(&(value.len() as u16).to_be_bytes());
        output.extend_from_slice(value);
    }

    fn write_new_interned(output: &mut Vec<u8>, value: &str) {
        output.extend_from_slice(&NEW_INTERNED_STRING.to_be_bytes());
        write_utf(output, value.as_bytes());
    }

    #[test]
    fn writes_android_typed_stream_and_round_trips_modified_utf8() {
        // Integer/Long.parseInt/parseLong use UTF-16 Character.digit, not ASCII-only parsing.
        assert_eq!(AttributeValue::String("+١２".to_owned()).as_i32(), Some(12));
        assert_eq!(AttributeValue::Utf16(vec![0x0661, 0xff12]).as_i64(), Some(12));
        assert_eq!(AttributeValue::String("-9223372036854775808".to_owned()).as_i64(), Some(i64::MIN));
        assert_eq!(AttributeValue::String("9223372036854775808".to_owned()).as_i64(), None);
        assert_eq!(AttributeValue::String("-2147483648".to_owned()).as_i32(), Some(i32::MIN));
        assert_eq!(AttributeValue::String("2147483648".to_owned()).as_i32(), None);
        for invalid in [vec![0x2b], vec![0x20, 0x31], vec![0xd835, 0xdfd9], vec![0x00b2]] {
            assert_eq!(AttributeValue::Utf16(invalid).as_i64(), None);
        }
        let mut writer = Writer::new(Vec::new()).unwrap();
        writer.start_document().unwrap();
        writer.start_tag("packages").unwrap();
        writer.attribute_string("text", "nul\0emoji😀").unwrap();
        // P0: substring-truncated channel text must survive the policy write/read boundary.
        writer.attribute_string_utf16("truncated", &[0x61, 0xd800]).unwrap();
        writer
            .attribute_string_interned("interned", "packages")
            .unwrap();
        writer
            .attribute_bytes_hex("hex", &[0xde, 0xad, 0xbe, 0xef])
            .unwrap();
        writer.attribute_bytes_base64("base64", &[1, 2, 3]).unwrap();
        writer.attribute_int("int", -7).unwrap();
        writer.attribute_int_hex("intHex", 0x1020).unwrap();
        writer.attribute_long("long", -9_000_000_000).unwrap();
        writer.attribute_long_hex("longHex", 0x1020_3040).unwrap();
        writer.attribute_float("float", 1.5).unwrap();
        writer.attribute_double("double", -2.25).unwrap();
        writer.attribute_boolean("enabled", true).unwrap();
        writer.attribute_boolean("disabled", false).unwrap();
        writer.text("body\0😀").unwrap();
        writer.end_tag("packages").unwrap();
        writer.end_document().unwrap();
        let output = writer.into_inner().unwrap();

        // Existing scalar consumers must fail explicitly, not receive a missing attribute.
        assert!(Reader::new(output.as_slice()).unwrap().next_event().is_err());
        let mut reader = Reader::new(output.as_slice()).unwrap().with_utf16_attributes();
        let Event::Start(root) = reader.next_event().unwrap() else {
            panic!("missing root");
        };
        assert_eq!(root.string("text").as_deref(), Some("nul\0emoji😀"));
        assert_eq!(root.attributes.get("truncated").and_then(AttributeValue::as_utf16),
            Some(vec![0x61, 0xd800]));
        assert_eq!(root.string("interned").as_deref(), Some("packages"));
        assert_eq!(root.bytes_hex("hex"), Some(vec![0xde, 0xad, 0xbe, 0xef]));
        assert_eq!(root.bytes_hex("base64"), Some(vec![1, 2, 3]));
        assert_eq!(root.i32("int"), Some(-7));
        assert_eq!(root.i32("intHex"), Some(0x1020));
        assert_eq!(root.i64("long"), Some(-9_000_000_000));
        assert_eq!(root.i64("longHex"), Some(0x1020_3040));
        assert_eq!(
            root.attributes.get("float"),
            Some(&AttributeValue::Float(1.5))
        );
        assert_eq!(
            root.attributes.get("double"),
            Some(&AttributeValue::Double(-2.25))
        );
        assert_eq!(root.boolean("enabled"), Some(true));
        assert_eq!(root.boolean("disabled"), Some(false));
        assert_eq!(
            reader.next_event().unwrap(),
            Event::Text("body\0😀".to_owned())
        );
        assert_eq!(
            reader.next_event().unwrap(),
            Event::End {
                name: "packages".to_owned(),
                depth: 1,
            }
        );
        assert_eq!(reader.next_event().unwrap(), Event::EndDocument);
    }

    #[test]
    fn data_output_utf_is_one_exact_modified_utf_packet() {
        let mut output = Vec::new();
        write_modified_utf8(&mut output, "nul\0😀").unwrap();
        assert_eq!(
            output,
            [0x00, 0x0b, b'n', b'u', b'l', 0xc0, 0x80, 0xed, 0xa0, 0xbd, 0xed, 0xb8, 0x80,]
        );
    }

    #[derive(Default)]
    struct OutputCalls {
        writes: Vec<Vec<u8>>,
        flushes: usize,
        fail_write: bool,
        fail_flush: bool,
    }
    struct ObservedOutput(std::rc::Rc<std::cell::RefCell<OutputCalls>>);
    impl Write for ObservedOutput {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            let mut calls = self.0.borrow_mut();
            calls.writes.push(bytes.to_vec());
            if calls.fail_write { return Err(io::Error::new(io::ErrorKind::Other, "write failed")); }
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            let mut calls = self.0.borrow_mut();
            calls.flushes += 1;
            if calls.fail_flush { return Err(io::Error::new(io::ErrorKind::Other, "flush failed")); }
            Ok(())
        }
    }

    #[test]
    fn serializer_buffers_original_wire_until_end_document_and_releases_storage() {
        let calls = std::rc::Rc::new(std::cell::RefCell::new(OutputCalls::default()));
        let mut writer = Writer::new(ObservedOutput(calls.clone())).unwrap();
        writer.start_document().unwrap();
        writer.start_tag("r").unwrap();
        writer.attribute_int("x", 7).unwrap();
        writer.end_tag("r").unwrap();
        assert!(calls.borrow().writes.is_empty());
        writer.end_document().unwrap();
        // BinaryXmlSerializer/FastDataOutput's literal version-0 event bytes.
        assert_eq!(calls.borrow().writes, vec![vec![b'A', b'B', b'X', 0,
            0x10, 0x32, 0xff, 0xff, 0, 1, b'r', 0x6f, 0xff, 0xff, 0, 1, b'x',
            0, 0, 0, 7, 0x33, 0, 0, 0x11]]);
        assert_eq!(calls.borrow().flushes, 1);
        assert!(writer.completed_output.is_some());
    }

    #[test]
    fn fast_data_output_full_buffer_and_large_utf_keep_original_write_boundaries() {
        let calls = std::rc::Rc::new(std::cell::RefCell::new(OutputCalls::default()));
        let mut writer = Writer::new(ObservedOutput(calls.clone())).unwrap();
        // The same former buffer-boundary regression now uses original public
        // events instead of reaching into the withdrawn Framework encoder.
        writer.text(&"x".repeat(OUTPUT_BUFFER_SIZE - MAGIC.len() - 3)).unwrap();
        assert!(calls.borrow().writes.is_empty());
        writer.serializer().comment(None).unwrap();
        assert_eq!(calls.borrow().writes[0].len(), OUTPUT_BUFFER_SIZE);
        writer.text(&"x".repeat(OUTPUT_BUFFER_SIZE + 1)).unwrap();
        assert_eq!(calls.borrow().writes[1], vec![COMMENT | TYPE_NULL, TEXT | TYPE_STRING, 0x80, 0x01]);
        assert_eq!(calls.borrow().writes[2], vec![b'x'; OUTPUT_BUFFER_SIZE + 1]);
        writer.flush().unwrap();
        assert_eq!(calls.borrow().writes.len(), 3);
        assert_eq!(calls.borrow().flushes, 1);
    }

    #[test]
    fn serializer_failed_drain_flush_and_drop_do_not_commit_or_retry() {
        let calls = std::rc::Rc::new(std::cell::RefCell::new(OutputCalls::default()));
        let mut writer = Writer::new(ObservedOutput(calls.clone())).unwrap();
        writer.start_document().unwrap();
        calls.borrow_mut().fail_write = true;
        assert_eq!(writer.end_document().unwrap_err().to_string(), "write failed");
        assert!(writer.completed_output.is_none());
        assert_eq!(calls.borrow().writes[0], [b'A', b'B', b'X', 0, START_DOCUMENT | TYPE_NULL, END_DOCUMENT | TYPE_NULL]);
        assert_eq!(calls.borrow().flushes, 0);
        drop(writer);
        assert_eq!(calls.borrow().writes.len(), 1);

        calls.borrow_mut().fail_write = false;
        calls.borrow_mut().fail_flush = true;
        let mut writer = Writer::new(ObservedOutput(calls.clone())).unwrap();
        writer.start_document().unwrap();
        assert_eq!(writer.end_document().unwrap_err().to_string(), "flush failed");
        assert!(writer.completed_output.is_none());
        drop(writer);
        assert_eq!(calls.borrow().writes.len(), 2);
        assert_eq!(calls.borrow().flushes, 1);

        let mut writer = Writer::new(ObservedOutput(calls.clone())).unwrap();
        writer.start_document().unwrap();
        writer.start_tag("r").unwrap();
        assert!(matches!(writer.attribute_optional_string_utf16("x", None),
            Err(StringAttributeError::Null)));
        drop(writer); // Aborted serializer must not persist a partial document from Drop.
        assert_eq!(calls.borrow().writes.len(), 2);
    }

    // AOSP core/tests/coretests/src/android/util/BinaryXmlTest.java,
    // testLargeInterned_Binary. In particular it intentionally has neither
    // startDocument nor endDocument, and flush does not close the output.
    #[test]
    fn binary_xml_test_large_interned_binary() {
        let count = (1 << 16) - 2;
        let mut output = Vec::new();
        {
            #[cfg(target_os="android")]
            let mut writer = Writer::new_art(&mut output).unwrap();
            #[cfg(not(target_os="android"))]
            let mut writer = Writer::new(&mut output).unwrap();
            writer.start_tag("tag").unwrap();
            for index in 0..count { writer.attribute_string(&format!("name{index}"), "value").unwrap(); }
            writer.end_tag("tag").unwrap();
            writer.flush().unwrap();
        }
        #[cfg(target_os="android")]
        let mut reader = Reader::new_art(output.as_slice()).unwrap();
        #[cfg(not(target_os="android"))]
        let mut reader = Reader::new(output.as_slice()).unwrap();
        let Event::Start(tag) = reader.next_event().unwrap() else { panic!("missing original tag"); };
        assert_eq!(tag.name, "tag");
        assert_eq!(tag.attributes.len(), count);
    }

    // AOSP android/util/XmlTest.java: testLargeValues_Binary / doLargeValues.
    #[test]
    fn xml_test_large_values_binary() {
        let string = "!".repeat(65_534);
        let mut output = Vec::new();
        {
            #[cfg(target_os="android")]
            let mut writer = Writer::new_art(&mut output).unwrap();
            #[cfg(not(target_os="android"))]
            let mut writer = Writer::new(&mut output).unwrap();
            writer.start_tag("tag").unwrap();
            writer.attribute_string("string", &string).unwrap();
            writer.attribute_bytes_base64("bytes", string.as_bytes()).unwrap();
            writer.end_tag("tag").unwrap();
            writer.flush().unwrap();
        }
        #[cfg(target_os="android")]
        let mut reader = Reader::new_art(output.as_slice()).unwrap();
        #[cfg(not(target_os="android"))]
        let mut reader = Reader::new(output.as_slice()).unwrap();
        let Event::Start(tag) = reader.next_event().unwrap() else { panic!("missing original tag"); };
        assert_eq!(tag.name, "tag");
        assert_eq!(tag.attributes.len(), 2);
        assert_eq!(tag.string("string").as_deref(), Some(string.as_str()));
        assert_eq!(tag.bytes_hex("bytes").as_deref(), Some(string.as_bytes()));
    }

    // AOSP android/util/XmlTest.java testVerify_Binary: original doVerifyWrite,
    // event projection and complete doVerifyRead (device codec conversions).
    #[test]
    fn xml_test_verify_binary_serialized_events() {
        #[cfg(target_os="android")]
        let mut writer = Writer::new_art(Vec::new()).unwrap();
        #[cfg(not(target_os="android"))]
        let mut writer = Writer::new(Vec::new()).unwrap();
        let string = "com☃example😀typical☃package😀name";
        let bytes = [0, 1, 2, 3, 4, 3, 2, 1, 0];
        writer.start_document().unwrap();
        writer.start_tag("one").unwrap();
        writer.start_tag("two").unwrap();
        writer.attribute_string("string", string).unwrap();
        writer.attribute_string("stringEmpty", "").unwrap();
        writer.attribute_bytes_hex("bytesHex", &bytes).unwrap();
        writer.attribute_bytes_hex("bytesHexEmpty", &[]).unwrap();
        writer.attribute_bytes_base64("bytesBase64", &bytes).unwrap();
        writer.attribute_bytes_base64("bytesBase64Empty", &[]).unwrap();
        writer.attribute_int("int", 43).unwrap();
        writer.attribute_int_hex("intHex", 44).unwrap();
        writer.attribute_long("long", 45).unwrap();
        writer.attribute_long_hex("longHex", 46).unwrap();
        writer.attribute_float("float", 47.0).unwrap();
        writer.attribute_double("double", 48.0).unwrap();
        writer.attribute_boolean("boolean", true).unwrap();
        writer.attribute_string("stringNumber", "49").unwrap();
        writer.end_tag("two").unwrap();
        writer.start_tag("three").unwrap();
        writer.text("foo").unwrap();
        writer.start_tag("four").unwrap();
        writer.end_tag("four").unwrap();
        writer.text("bar").unwrap();
        writer.text("baz").unwrap();
        writer.end_tag("three").unwrap();
        writer.end_tag("one").unwrap();
        writer.end_document().unwrap();
        writer.flush().unwrap();
        let output = writer.into_inner().unwrap();
        #[cfg(target_os="android")]
        let mut reader = Reader::new_art(output.as_slice()).unwrap();
        #[cfg(not(target_os="android"))]
        let mut reader = Reader::new(output.as_slice()).unwrap();
        let Event::Start(one) = reader.next_event().unwrap() else { panic!("missing one"); };
        assert_eq!((one.name.as_str(), one.depth), ("one", 1));
        let Event::Start(two) = reader.next_event().unwrap() else { panic!("missing two"); };
        assert_eq!((two.name.as_str(), two.depth, two.attributes.len()), ("two", 2, 14));
        assert_eq!(two.string("string").as_deref(), Some(string));
        assert_eq!(two.string("stringEmpty").as_deref(), Some(""));
        assert_eq!(two.bytes_hex("bytesHex").as_deref(), Some(bytes.as_slice()));
        assert_eq!(two.bytes_hex("bytesBase64").as_deref(), Some(bytes.as_slice()));
        assert_eq!(two.bytes_hex("bytesHexEmpty").as_deref(), Some([].as_slice()));
        assert_eq!(two.bytes_hex("bytesBase64Empty").as_deref(), Some([].as_slice()));
        assert_eq!(two.i32("int"), Some(43));
        assert_eq!(two.i32("intHex"), Some(44));
        assert_eq!(two.i64("long"), Some(45));
        assert_eq!(two.i64("longHex"), Some(46));
        assert_eq!(two.attributes.get("float"), Some(&AttributeValue::Float(47.0)));
        assert_eq!(two.attributes.get("double"), Some(&AttributeValue::Double(48.0)));
        assert_eq!(two.boolean("boolean"), Some(true));
        assert_eq!(two.i32("stringNumber"), Some(49));
        for expected in [
            Event::End { name: "two".into(), depth: 2 },
            Event::Start(Element { name: "three".into(), attributes: BTreeMap::new(), attribute_types: BTreeMap::new(), depth: 2 }),
            Event::Text("foo".into()),
            Event::Start(Element { name: "four".into(), attributes: BTreeMap::new(), attribute_types: BTreeMap::new(), depth: 3 }),
            Event::End { name: "four".into(), depth: 3 },
            Event::Text("bar".into()), Event::Text("baz".into()),
            Event::End { name: "three".into(), depth: 2 },
            Event::End { name: "one".into(), depth: 1 }, Event::EndDocument,
        ] { assert_eq!(reader.next_event().unwrap(), expected); }

        // Full XmlTest.doVerifyRead on the same original doVerifyWrite bytes.
        // Android-only conversions use the real shared Android/Core codecs;
        // host runs every portable assertion without a substitute codec.
        #[cfg(target_os="android")]
        let mut reader = Reader::new_art(output.as_slice()).unwrap();
        #[cfg(not(target_os="android"))]
        let mut reader = Reader::new(output.as_slice()).unwrap();
        let parser = reader.parser();
        assert_eq!((parser.get_event_type(), parser.get_depth()), (START_DOCUMENT, 0));
        for (token, name, depth) in [(START_TAG, Some("one"), 1), (START_TAG, Some("two"), 2)] {
            assert_eq!(parser.next().unwrap(), token);
            assert_eq!(parser.get_event_type(), token);
            assert_eq!(parser.get_name().as_deref().map(|value| String::from_utf16(value).unwrap()).as_deref(), name);
            assert_eq!(parser.get_depth(), depth);
        }
        assert_eq!(parser.get_attribute_count(), 14);
        let index = |name: &str| parser.get_attribute_index(None, Some(&name.encode_utf16().collect::<Vec<_>>())).unwrap();
        assert_eq!(parser.get_attribute_bytes_hex(index("bytesHex")).unwrap().unwrap().to_vec().unwrap(), bytes);
        assert!(parser.get_attribute_bytes_hex(index("bytesHexEmpty")).unwrap().unwrap().to_vec().unwrap().is_empty());
        assert_eq!(parser.get_attribute_int(index("int")).unwrap(), 43);
        assert_eq!(parser.get_attribute_int_hex(index("intHex")).unwrap(), 44);
        assert_eq!(parser.get_attribute_long(index("long")).unwrap(), 45);
        assert_eq!(parser.get_attribute_long_hex(index("longHex")).unwrap(), 46);
        assert!(parser.get_attribute_boolean(index("boolean")).unwrap());
        assert_eq!(parser.get_attribute_int(index("stringNumber")).unwrap(), 49);
        #[cfg(target_os="android")]
        {
            assert_eq!(parser.get_attribute_bytes_base64(index("bytesBase64")).unwrap().unwrap().to_vec().unwrap(), bytes);
            assert!(parser.get_attribute_bytes_base64(index("bytesBase64Empty")).unwrap().unwrap().to_vec().unwrap().is_empty());
            assert_eq!(parser.get_attribute_float(index("float")).unwrap(), 47.0);
            assert_eq!(parser.get_attribute_double(index("double")).unwrap(), 48.0);
            for (name, expected) in [("string", string), ("stringEmpty", ""),
                ("bytesHex", "000102030403020100"), ("bytesBase64", "AAECAwQDAgEA"),
                ("int", "43"), ("intHex", "2c"), ("long", "45"), ("longHex", "2e"),
                ("boolean", "true"), ("stringNumber", "49")] {
                assert_eq!(String::from_utf16(&parser.get_attribute_value(index(name)).unwrap().unwrap()).unwrap(), expected);
            }
        }
        for (token, name, depth, text) in [
            (END_TAG, Some("two"), 2, None), (START_TAG, Some("three"), 2, None),
            (TEXT, None, 2, Some("foo")), (START_TAG, Some("four"), 3, None),
            (END_TAG, Some("four"), 3, None), (TEXT, None, 2, Some("barbaz")),
            (END_TAG, Some("three"), 2, None), (END_TAG, Some("one"), 1, None),
            (END_DOCUMENT, None, 0, None),
        ] {
            assert_eq!(parser.next().unwrap(), token);
            assert_eq!(parser.get_event_type(), token);
            assert_eq!(parser.get_name().as_deref().map(|value| String::from_utf16(value).unwrap()).as_deref(), name);
            assert_eq!(parser.get_depth(), depth);
            if let Some(text) = text { assert_eq!(String::from_utf16(&parser.get_text().unwrap()).unwrap().trim(), text); }
            if name == Some("four") && token == START_TAG { assert_eq!(parser.get_attribute_count(), 0); }
        }
    }

    #[test]
    fn reads_typed_attributes_and_interned_names() {
        let mut input = MAGIC.to_vec();
        input.push(TYPE_NULL | START_DOCUMENT);
        input.push(TYPE_STRING_INTERNED | START_TAG);
        write_new_interned(&mut input, "packages");
        input.push(TYPE_STRING | ATTRIBUTE);
        write_new_interned(&mut input, "name");
        write_utf(&mut input, b"example");
        input.push(TYPE_INT | ATTRIBUTE);
        write_new_interned(&mut input, "flags");
        input.extend_from_slice(&(-7_i32).to_be_bytes());
        input.push(TYPE_BYTES_HEX | ATTRIBUTE);
        write_new_interned(&mut input, "key");
        input.extend_from_slice(&3_u16.to_be_bytes());
        input.extend_from_slice(&[0xde, 0xad, 0xbe]);
        input.push(TYPE_STRING_INTERNED | END_TAG);
        input.extend_from_slice(&0_u16.to_be_bytes());
        input.push(TYPE_NULL | END_DOCUMENT);

        let mut reader = Reader::new(input.as_slice()).unwrap();
        let Event::Start(root) = reader.next_event().unwrap() else {
            panic!("missing root");
        };
        assert_eq!(root.name, "packages");
        assert_eq!(root.string("name").as_deref(), Some("example"));
        assert_eq!(root.i32("flags"), Some(-7));
        assert_eq!(root.bytes_hex("key"), Some(vec![0xde, 0xad, 0xbe]));
        assert_eq!(
            reader.next_event().unwrap(),
            Event::End {
                name: "packages".to_owned(),
                depth: 1
            }
        );
        assert_eq!(reader.next_event().unwrap(), Event::EndDocument);
    }

    #[test]
    fn decodes_modified_utf8_nul_and_surrogate_pair() {
        assert_eq!(decode_modified_utf16(&[0xc0, 0x80]).unwrap(), vec![0]);
        assert_eq!(
            decode_modified_utf16(&[0xed, 0xa0, 0xbd, 0xed, 0xb8, 0x80]).unwrap(),
            vec![0xd83d, 0xde00]
        );
    }

    #[test]
    fn retains_original_nullable_reference_and_unchecked_structure() {
        // The existing three malformed-stream vectors now exercise the source
        // parser instead of the retired strict Frame decoder's added rules.
        let mut input = MAGIC.to_vec();
        input.push(TYPE_STRING_INTERNED | START_TAG);
        input.extend_from_slice(&0_u16.to_be_bytes());
        input.push(TYPE_NULL | END_DOCUMENT);
        let mut reader = Reader::new(input.as_slice()).unwrap();
        assert_eq!(reader.parser().next_token().unwrap(), START_TAG);
        assert!(reader.parser().get_name().is_none());

        let mut mismatched = MAGIC.to_vec();
        mismatched.push(TYPE_STRING_INTERNED | START_TAG);
        write_new_interned(&mut mismatched, "sessions");
        mismatched.push(TYPE_STRING_INTERNED | END_TAG);
        write_new_interned(&mut mismatched, "packages");
        let mut reader = Reader::new(mismatched.as_slice()).unwrap();
        assert!(matches!(reader.next_event().unwrap(), Event::Start(_)));
        assert_eq!(reader.next_event().unwrap(), Event::End { name: "packages".into(), depth: 1 });

        let mut truncated = MAGIC.to_vec();
        truncated.push(TYPE_STRING_INTERNED | START_TAG);
        write_new_interned(&mut truncated, "sessions");
        let mut reader = Reader::new(truncated.as_slice()).unwrap();
        // The post-START_TAG peek is outside nextToken's EOF catch.
        assert!(is_decode_eof(&reader.parser().next_token().unwrap_err()));
        assert_eq!(reader.parser().get_event_type(), START_DOCUMENT);
        assert_eq!(reader.parser().get_depth(), 0);
    }
}

/// Original ArtBinaryXmlPullParser's complete unconfigured owner, not a
/// SettingsProvider cursor projection; its sole override selects this codec.
#[cfg(target_os = "android")]
pub type ArtBinaryXmlPullParser<R> = crate::native_binary_xml::BinaryXmlPullParser<R, crate::native_art_fast_data::ArtUtf8>;
/// Original ArtBinaryXmlSerializer's complete unconfigured owner.
#[cfg(target_os = "android")]
pub type ArtBinaryXmlSerializer<W> = crate::native_binary_xml::BinaryXmlSerializer<W, crate::native_art_fast_data::ArtUtf8>;
/// The fixed protected obtainFastDataInput override, folded into the true owner.
#[cfg(target_os = "android")]
pub fn new_art_pull_parser<R: crate::native_fast_data::Input>() -> ArtBinaryXmlPullParser<R> { crate::native_binary_xml::BinaryXmlPullParser::with_codec(crate::native_art_fast_data::ArtUtf8) }
/// The fixed protected obtainFastDataOutput override, folded into the true owner.
#[cfg(target_os = "android")]
pub fn new_art_serializer<W: crate::native_fast_data::Output>() -> ArtBinaryXmlSerializer<W> { crate::native_binary_xml::BinaryXmlSerializer::with_codec(crate::native_art_fast_data::ArtUtf8) }
