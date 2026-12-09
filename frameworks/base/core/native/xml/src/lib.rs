// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/util/Xml.java
// Copyright (C) 2007 The Android Open Source Project

//! android.util.Xml factories and their actual file consumers. Android text XML
//! uses the original CoreLibart KXmlParser; ABX remains in its original owner.
//! Explicit-stream SAX uses the original shared CoreLibart Expat owner; its
//! URL-only dependencies remain explicitly pending in that original owner.

#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_core_libart::native_errno_exception_message;
#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_decimal_parse;
#[cfg(native_framework_libcore)]
use crate::native_floating_decimal as native_float_client;

#[cfg(native_framework_libcore)]
use crate::native_character_client;
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(native_framework_libcore)]
use crate::android_binary_xml;

#[cfg(not(native_framework_libcore))]
extern crate self as native_xml;
#[cfg(not(native_framework_libcore))]
extern crate android_binary_xml;
#[cfg(not(native_framework_libcore))]
extern crate native_android_util_base64;
#[cfg(not(native_framework_libcore))]
extern crate native_fast_xml_serializer;
#[cfg(not(native_framework_libcore))]
extern crate native_hex_dump;
#[cfg(not(native_framework_libcore))]
extern crate native_xml_utils_value;

#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
use crate::android_binary_xml::{AttributeValue, Event as BinaryEvent, Reader as BinaryReader};
/// The same original stream accepted by resolve_pull_parser; no descriptor or cursor copy.
#[cfg(target_os = "android")]
use native_core_oj::native_file_input_stream as file_stream;
#[cfg(not(target_os = "android"))]
use native_file_input_stream_client as file_stream;
pub use file_stream::FileInputStream;
use native_float_client::NumberFormat;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[cfg(not(target_os = "android"))]
use std::collections::VecDeque;
use std::ffi::c_void;
#[cfg(not(target_os = "android"))]
use std::ffi::{c_char, c_int, CStr};
use std::fs::File;
use std::io::{self, Read};
use std::os::unix::fs::FileExt;
mod file_input;
pub use file_input::FileInput;
/// Original serializer selection and necessary no-namespace element/text surface.
pub mod serializer;
/// AttributeSet contract and the complete live XmlPullAttributes delegate.
#[cfg(target_os = "android")]
pub mod xml_pull_attributes;
/// Pure Java forwarding wrappers fold into the same Native owner/borrow.
#[cfg(target_os = "android")]
pub mod xml_pull_parser_wrapper;
#[cfg(target_os = "android")]
pub mod xml_serializer_wrapper;
#[cfg(target_os = "android")]
pub use xml_pull_attributes::{as_attribute_set, AsAttributeSet, XmlPullAttributes, PullParser};
/// Native C SDK value loans for the original Xml binary APIs.
#[cfg(target_os = "android")]
pub mod binary_sdk_abi;
/// Shared Framework binary XML API producer; APPs do not embed its codecs.
#[cfg(target_os = "android")]
pub mod binary_sdk_owner;
#[cfg(not(target_os = "android"))]
mod kxml_input;
#[cfg(not(target_os = "android"))]
mod kxml_values;

/// Original Xml.newSerializer: the fixed platform KXml owner, shared once in
/// core-libart rather than a serializer engine embedded in Framework or APPs.
#[cfg(target_os = "android")]
pub fn new_serializer(
) -> Result<native_core_libart::native_kxml::KXmlSerializer, native_handler_runtime::CallbackFailure>
{
    serializer::initialize();
    native_core_libart::native_kxml::KXmlSerializer::new()
}

// Xml.newBinaryPullParser instantiates ArtBinaryXmlPullParser. Standard
// modules-utils readers retain their separate three-byte codec entry point.
fn binary_reader<R: crate::android_binary_xml::Input>(input: R) -> io::Result<BinaryReader<R>> {
    #[cfg(target_os = "android")]
    {
        BinaryReader::new_art(input)
    }
    #[cfg(not(target_os = "android"))]
    {
        BinaryReader::new(input)
    }
}

fn is_binary_magic(bytes: &[u8]) -> io::Result<bool> {
    Ok(crate::android_binary_xml::protocol_magic()?.with_bytes(|magic| bytes == magic))
}

/// One typed attribute in parser order, with its namespace retained.
pub struct Attribute {
    /// Local name.
    pub name: String,
    /// Namespace URI, absent for unqualified or ABX attributes.
    pub namespace: Option<String>,
    /// Value decoded by the original format-specific reader.
    pub value: AttributeValue,
    /// Present only for an ABX value; preserves BinaryXml's Invalid conversion type number.
    pub binary_type: Option<u8>,
}

/// Start tag needed by the current system XML consumers.
pub struct Element {
    /// Local tag name.
    pub name: String,
    /// One-based depth.
    pub depth: usize,
    /// Attributes in original order, not a map keyed only by local name.
    pub attributes: Vec<Attribute>,
}

/// XmlPullParserException boundary of TypedXmlPullParser.getAttributeDouble(null, name).
#[derive(Debug)]
pub enum DoubleAttributeError {
    /// getAttributeIndexOrThrow did not find the name.
    Missing(String),
    /// A non-double, non-string ABX type cannot be converted.
    InvalidConversion(String),
    /// Text or ABX string failed the original Double.parseDouble grammar.
    InvalidAttribute {
        /// The XML attribute name whose typed conversion failed.
        name: String,
        /// The shared Java-number parsing failure.
        cause: NumberFormat,
    },
}

/// Failure of the non-default TypedXmlPullParser.getAttributeInt overload. XmlUtils converts
/// this parser failure to ProtocolException; callers must not substitute an integer default.
#[derive(Debug)]
pub enum IntAttributeError {
    /// getAttributeIndexOrThrow did not find the requested name.
    Missing(String),
    /// A present typed attribute cannot be converted to an integer.
    InvalidConversion(String),
    /// A string attribute exists but its integer text is malformed.
    InvalidAttribute(String),
    /// A TypedElement implementation has no strict integer producer.
    Unsupported,
}
impl std::fmt::Display for IntAttributeError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing(name) => write!(out, "Missing attribute {name}"),
            Self::InvalidConversion(kind) => write!(out, "Invalid conversion from {kind}"),
            Self::InvalidAttribute(name) => write!(out, "Invalid attribute {name}"),
            Self::Unsupported => write!(out, "TypedXmlPullParser.getAttributeInt is unavailable"),
        }
    }
}
impl std::error::Error for IntAttributeError {}
impl std::fmt::Display for DoubleAttributeError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing(name) => write!(out, "Missing attribute {name}"),
            Self::InvalidConversion(kind) => write!(out, "Invalid conversion from {kind}"),
            Self::InvalidAttribute { name, cause } => write!(
                out,
                "Invalid attribute {name}: java.lang.NumberFormatException: {cause}"
            ),
        }
    }
}
impl std::error::Error for DoubleAttributeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::InvalidAttribute { cause, .. } => Some(cause),
            _ => None,
        }
    }
}

/// Parses one original TypedXml attribute value without normalizing ABX to text first.
pub fn double_value(name: &str, value: &AttributeValue) -> Result<f64, DoubleAttributeError> {
    match value {
        AttributeValue::Double(value) => Ok(*value),
        AttributeValue::String(text) => native_float_client::parse_double(text).map_err(|cause| {
            DoubleAttributeError::InvalidAttribute {
                name: name.to_owned(),
                cause,
            }
        }),
        AttributeValue::Utf16(text) => {
            let text = String::from_utf16(text).map_err(|_| {
                DoubleAttributeError::InvalidConversion("malformed UTF-16".to_owned())
            })?;
            native_float_client::parse_double(&text).map_err(|cause| {
                DoubleAttributeError::InvalidAttribute {
                    name: name.to_owned(),
                    cause,
                }
            })
        }
        other => Err(DoubleAttributeError::InvalidConversion(format!(
            "{other:?}"
        ))),
    }
}

/// Strict double conversion for an already-borrowed UTF-16 attribute. This keeps callers of
/// the narrow XML C ABI on the same Java-number parser without exposing ABX's private carrier.
pub fn double_utf16(name: &str, units: &[u16]) -> Result<f64, DoubleAttributeError> {
    let text = String::from_utf16(units)
        .map_err(|_| DoubleAttributeError::InvalidConversion("malformed UTF-16".to_owned()))?;
    native_float_client::parse_double(&text).map_err(|cause| {
        DoubleAttributeError::InvalidAttribute {
            name: name.to_owned(),
            cause,
        }
    })
}

impl Element {
    /// Original String attribute units, without replacing isolated surrogates. This uses the
    /// same reverse-name lookup as string(); owners select UTF-16 input on the file reader.
    pub fn utf16(&self, name: &str) -> Option<Vec<u16>> {
        self.attributes
            .iter()
            .rev()
            .find(|attribute| attribute.name == name)
            .and_then(|attribute| attribute.value.as_utf16())
    }

    /// KXml.getAttributeValue(null, name) searches backwards and accepts any namespace.
    pub fn string(&self, name: &str) -> Option<String> {
        self.attributes
            .iter()
            .rev()
            .find(|attribute| attribute.name == name)
            .and_then(|attribute| attribute.value.as_string())
    }

    /// TypedXmlPullParser.getAttributeIndex(null, name) searches forwards, unlike string().
    /// Malformed/missing values use the caller's default, as the typed default overload does.
    pub fn boolean(&self, name: &str, default: bool) -> bool {
        self.attributes
            .iter()
            .find(|attribute| attribute.name == name)
            .and_then(|attribute| attribute.value.as_bool())
            .unwrap_or(default)
    }

    /// Pure file-element integer default conversion; no Resource owner operation can fail here.
    pub fn integer(&self, name: &str, default: i32) -> i32 {
        self.attributes
            .iter()
            .find(|a| a.name == name)
            .and_then(|a| a.value.as_i32())
            .unwrap_or(default)
    }

    /// Original default getAttributeFloat: missing, invalid conversion or
    /// numeric parser exceptions return the supplied default. In particular an
    /// ABX DOUBLE is not widened/narrowed into the distinct FLOAT attribute type.
    pub fn float(&self, name: &str, default: f32) -> f32 {
        self.optional_float(name).unwrap_or(default)
    }

    /// The same typed conversion, preserving the distinction between
    /// a successfully parsed NaN and a missing or malformed attribute.
    pub fn optional_float(&self, name: &str) -> Option<f32> {
        self.attributes
            .iter()
            .find(|attribute| attribute.name == name)
            .and_then(|attribute| match &attribute.value {
                AttributeValue::Float(value) => Some(*value),
                AttributeValue::String(value) => native_float_client::parse(value).ok(),
                AttributeValue::Utf16(value) => String::from_utf16(value)
                    .ok()
                    .and_then(|value| native_float_client::parse(&value).ok()),
                _ => None,
            })
    }

    /// Pure file-element optional boolean conversion, with malformed input represented as absent.
    pub fn optional_boolean(&self, name: &str) -> Option<bool> {
        self.attributes
            .iter()
            .find(|a| a.name == name)
            .and_then(|a| a.value.as_bool())
    }

    /// Pure file-element strict integer operation, retaining its original conversion failure.
    pub fn strict_integer(&self, name: &str) -> Result<i32, IntAttributeError> {
        let attribute = self
            .attributes
            .iter()
            .find(|a| a.name == name)
            .ok_or_else(|| IntAttributeError::Missing(name.to_owned()))?;
        attribute
            .value
            .as_i32()
            .ok_or_else(|| match &attribute.value {
                AttributeValue::String(_) | AttributeValue::Utf16(_) => {
                    IntAttributeError::InvalidAttribute(name.to_owned())
                }
                other => IntAttributeError::InvalidConversion(format!("{other:?}")),
            })
    }

    /// Original non-default typed integer getter. XmlUtils/BinaryXml catch the numeric
    /// exception only to compose a new XmlPullParserException(String), without a cause.
    pub fn strict_integer_exception(&self, name: &str) -> io::Result<i32> {
        let attribute = self
            .attributes
            .iter()
            .find(|attribute| attribute.name == name)
            .ok_or_else(|| xml_parser_exception(&format!("Missing attribute {name}")))?;
        if let Some(value) = attribute.value.as_i32() {
            return Ok(value);
        }
        match &attribute.value {
            AttributeValue::String(_) | AttributeValue::Utf16(_) => {
                // Use the same forward-selected attribute, never the reverse String getter.
                let units = attribute.value.as_utf16().expect("same String attribute");
                let mut message: Vec<u16> = format!(
                    "Invalid attribute {name}: java.lang.NumberFormatException: For input string: \"")
                    .to_utf16_vec();
                message.extend_from_slice(&units);
                message.push(u16::from(b'"'));
                Err(produced_utf16(FileException::XmlPullParser, message))
            }
            _ => Err(xml_parser_exception(&format!(
                "Invalid conversion from {}",
                attribute
                    .binary_type
                    .expect("non-String typed value comes from ABX")
            ))),
        }
    }

    /// Original getAttributeIntHex(null, name), not decimal conversion of a
    /// String attribute. INT and INT_HEX carry the same signed 32-bit value.
    pub fn strict_integer_hex_exception(&self, name: &str) -> io::Result<i32> {
        let attribute = self
            .attributes
            .iter()
            .find(|attribute| attribute.name == name)
            .ok_or_else(|| xml_parser_exception(&format!("Missing attribute {name}")))?;
        match &attribute.value {
            AttributeValue::Int(value) => Ok(*value),
            AttributeValue::String(_) | AttributeValue::Utf16(_) => {
                let units = attribute.value.as_utf16().expect("same String attribute");
                if let Some(value) = native_decimal_parse::i32_radix_from_utf16(&units, 16) {
                    return Ok(value);
                }
                // ForcedTypedXml/BinaryXml catch NumberFormatException and
                // construct XmlPullParserException(String), WITHOUT a cause.
                let mut message: Vec<u16> = format!(
                    "Invalid attribute {name}: java.lang.NumberFormatException: For input string: \"")
                    .to_utf16_vec();
                message.extend_from_slice(&units);
                message.extend("\" under radix 16".encode_utf16());
                Err(produced_utf16(FileException::XmlPullParser, message))
            }
            _ => Err(xml_parser_exception(&format!(
                "Invalid conversion from {}",
                attribute
                    .binary_type
                    .expect("non-String typed value comes from ABX")
            ))),
        }
    }

    /// Original default hex overload catches the parser's conversion exception.
    /// This pure attribute operation has no foreign failure that could be lost.
    pub fn integer_hex(&self, name: &str, default: i32) -> i32 {
        self.strict_integer_hex_exception(name).unwrap_or(default)
    }

    /// Original non-default TypedXmlPullParser.getAttributeLong. BinaryXml accepts
    /// only LONG/LONG_HEX or String, unlike the generic value helper's integer widening.
    pub fn strict_long_exception(&self, name: &str) -> io::Result<i64> {
        let attribute = self
            .attributes
            .iter()
            .find(|attribute| attribute.name == name)
            .ok_or_else(|| xml_parser_exception(&format!("Missing attribute {name}")))?;
        match &attribute.value {
            AttributeValue::Long(value) => Ok(*value),
            AttributeValue::String(_) | AttributeValue::Utf16(_) => {
                if let Some(value) = attribute.value.as_i64() {
                    return Ok(value);
                }
                let units = attribute.value.as_utf16().expect("same String attribute");
                let mut message: Vec<u16> = format!(
                    "Invalid attribute {name}: java.lang.NumberFormatException: For input string: \"")
                    .to_utf16_vec();
                message.extend_from_slice(&units);
                message.push(u16::from(b'"'));
                Err(produced_utf16(FileException::XmlPullParser, message))
            }
            _ => Err(xml_parser_exception(&format!(
                "Invalid conversion from {}",
                attribute
                    .binary_type
                    .expect("non-String typed value comes from ABX")
            ))),
        }
    }

    /// Original non-default TypedXmlPullParser.getAttributeBoolean. Missing or invalid
    /// strings throw the parser exception; no caller default or Boolean.parseBoolean is used.
    pub fn strict_boolean_exception(&self, name: &str) -> io::Result<bool> {
        let attribute = self
            .attributes
            .iter()
            .find(|attribute| attribute.name == name)
            .ok_or_else(|| xml_parser_exception(&format!("Missing attribute {name}")))?;
        match &attribute.value {
            AttributeValue::Boolean(value) => Ok(*value),
            AttributeValue::String(_) | AttributeValue::Utf16(_) => {
                let units = attribute.value.as_utf16().expect("same String attribute");
                // String.equalsIgnoreCase uses Character's simple Unicode case operation.
                // Preserve UTF-16 and reuse CoreOj/ICU, including e.g. long-s in "false".
                let equals = |ascii: &str| {
                    units.len() == ascii.len()
                        && units.iter().zip(ascii.bytes()).all(|(left, right)| {
                            *left == u16::from(right)
                                || native_character_client::upper_char(*left)
                                    == native_character_client::upper_char(u16::from(right))
                        })
                };
                if equals("true") {
                    return Ok(true);
                }
                if equals("false") {
                    return Ok(false);
                }
                let mut message: Vec<u16> = format!("Invalid attribute {name}: ").to_utf16_vec();
                message.extend_from_slice(&units);
                Err(produced_utf16(FileException::XmlPullParser, message))
            }
            _ => Err(xml_parser_exception(&format!(
                "Invalid conversion from {}",
                attribute
                    .binary_type
                    .expect("non-String typed value comes from ABX")
            ))),
        }
    }

    /// Pure file-element strict double operation, retaining the shared numeric parsing failure.
    pub fn double(&self, name: &str) -> Result<f64, DoubleAttributeError> {
        let value = self
            .attributes
            .iter()
            .find(|a| a.name == name)
            .ok_or_else(|| DoubleAttributeError::Missing(name.to_owned()))?;
        double_value(name, &value.value)
    }
}

/// Structural pull events; comments/declarations do not become owner commands.
pub enum Event<E = Element> {
    /// Start tag.
    Start(E),
    /// End tag at its original one-based depth.
    End {
        /// Local tag name.
        name: String,
        /// One-based depth before closing the tag.
        depth: usize,
    },
    /// Character data. Consumers which do not use text may ignore it.
    Text(String),
    /// End of document.
    EndDocument,
}

#[cfg(target_os = "android")]
type FileBinaryInput = android_binary_xml::CoreInput;
#[cfg(not(target_os = "android"))]
type FileBinaryInput = Box<dyn Read>;
fn file_binary_reader(input: &dyn FileInput) -> io::Result<BinaryReader<FileBinaryInput>> {
    #[cfg(target_os = "android")]
    {
        // FileInput is sealed to the actual FIS owners, whose descriptor IO has
        // no caller-managed mapping or borrowed-array access requirement.
        binary_reader(unsafe { android_binary_xml::CoreInput::new(input.core_input()) })
    }
    #[cfg(not(target_os = "android"))]
    { binary_reader(input.shared() as Box<dyn Read>) }
}
enum Format {
    Binary(BinaryReader<Box<dyn Read>>),
    FileBinary(BinaryReader<FileBinaryInput>),
    Text(TextReader),
    // Same parser instances, selected by the actual resolvePullParser API. The older
    // persistence callers' simplified constructors remain unchanged in this batch.
    ResolvedBinary(BinaryReader<FileBinaryInput>),
    ResolvedText(TextReader),
}

/// One owned file parser. No background I/O or additional runtime instance is created.
///
/// Holding table: Format's parser / member / the same input, cursor and attribute
/// state / this reader's final release. Owned inputs retire with their parser;
/// shared input handles retain their original caller's explicit close obligation.
/// XmlUtils' former ForcedTypedXmlPullParser/XmlPullParserWrapper forwards are
/// direct calls on this owner and PullReader, without another wrapper allocation.
/// Nullable wrapper construction is checked by xml_pull_parser_wrapper; a Rust
/// parser/borrow is already non-null and keeps the same delegate and failures.
pub struct ResolvedReader(Format);

/// Shared pull boundary for file XML and Resources' existing XmlBlock cursor.
/// Attribute conversion remains format-specific, rather than flattening compiled values.
pub trait PullReader {
    /// Start-tag attributes belonging to this input format.
    type Element: TypedElement;
    /// Advances this same cursor; no second parser or input copy is constructed.
    fn next_event(&mut self) -> io::Result<Event<Self::Element>>;
}

/// TypedXml attribute operations needed by policy consumers. String access can fail independently
/// of numeric default getters; implementations retain their original namespace lookup rules.
pub trait TypedElement {
    /// Local element name.
    fn name(&self) -> &str;
    /// Nullable string units, preserving a format's string-access failure.
    fn read_utf16(&self, name: &str) -> io::Result<Option<Vec<u16>>>;
    /// Typed integer default overload: only the original caught Exception uses the default.
    /// Error or unavailable Native boundaries retain their owned source in the error carrier.
    fn integer(&self, name: &str, default: i32) -> io::Result<i32>;
    /// Non-default getAttributeInt(null, name), including missing/malformed failure. The
    /// default is explicitly unsupported so other element producers cannot silently return a
    /// value when they have not implemented this original parser contract.
    fn strict_integer(&self, _: &str) -> io::Result<i32> {
        Err(io::Error::new(
            io::ErrorKind::Other,
            IntAttributeError::Unsupported,
        ))
    }
    /// Strict getAttributeDouble(null, name), including missing and malformed exceptions.
    fn double(&self, name: &str) -> io::Result<f64>;
    /// Original unsafeBoolean's caught Exception is absent; Error or unknown failures escape.
    fn optional_boolean(&self, name: &str) -> io::Result<Option<bool>>;
    /// Typed boolean default overload.
    fn boolean(&self, name: &str, default: bool) -> io::Result<bool> {
        self.optional_boolean(name)
            .map(|value| value.unwrap_or(default))
    }
}

impl TypedElement for Element {
    fn name(&self) -> &str {
        &self.name
    }
    fn read_utf16(&self, name: &str) -> io::Result<Option<Vec<u16>>> {
        Ok(self.utf16(name))
    }
    fn integer(&self, name: &str, default: i32) -> io::Result<i32> {
        Ok(Element::integer(self, name, default))
    }
    fn strict_integer(&self, name: &str) -> io::Result<i32> {
        Element::strict_integer(self, name)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }
    fn double(&self, name: &str) -> io::Result<f64> {
        Element::double(self, name)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }
    fn optional_boolean(&self, name: &str) -> io::Result<Option<bool>> {
        Ok(Element::optional_boolean(self, name))
    }
}

impl PullReader for ResolvedReader {
    type Element = Element;
    fn next_event(&mut self) -> io::Result<Event> {
        ResolvedReader::next_event(self)
    }
}

impl ResolvedReader {
    /// Xml.newPullParser().setInput(stream, null): the original KXml BOM/declaration
    /// detection and InputStreamReader, without resolvePullParser's pread/ABX/wrapping.
    /// The caller keeps the same stream's close/try-with-resources obligation.
    pub fn from_xml_stream(input: &impl FileInput) -> io::Result<Self> {
        serializer::initialize();
        #[cfg(target_os = "android")]
        {
            return Ok(Self(Format::ResolvedText(TextReader::from_original(
                input.xml_input(),
                None,
            )?)));
        }
        #[cfg(not(target_os = "android"))]
        {
            let stream = kxml_input::Input::new(input.shared()).map_err(|error| {
                if matches!(file_exception(&error), Some(FileException::Io))
                    || error
                        .get_ref()
                        .and_then(|source| {
                            source.downcast_ref::<file_stream::Error>()
                        })
                        .map_or(
                            false,
                            file_stream::Error::is_runtime_exception,
                        )
                {
                    capture_text_exception(io::Error::new(
                        io::ErrorKind::Other,
                        TextInputError(error),
                    ))
                } else {
                    error
                }
            })?;
            let mut reader = TextReader::from_stream_mode(Box::new(stream), true)?;
            reader.state.values = Some(kxml_values::Values::default());
            Ok(Self(Format::ResolvedText(reader)))
        }
    }
    /// Xml.newPullParser().setInput(stream, "UTF-8"), without ABX sniffing or reopening the
    /// caller's FileInputStream. The owned reader preserves its original I/O/policy failures.
    pub fn from_utf8_stream(stream: Box<dyn Read>) -> io::Result<Self> {
        serializer::initialize();
        Ok(Self(Format::Text(TextReader::from_kxml_stream(stream)?)))
    }
    /// Actual Xml.newPullParser.setInput(stream,"UTF-8") on the same typed
    /// FileInputStream, retaining its read/available/error and caller close duties.
    pub fn from_utf8_input(input:&impl FileInput)->io::Result<Self>{
        #[cfg(target_os="android")]
        { Ok(Self(Format::ResolvedText(TextReader::from_original(input.xml_input(),Some(&"UTF-8".encode_utf16().collect::<Vec<_>>()))?))) }
        #[cfg(not(target_os="android"))]
        { Self::from_utf8_stream(input.shared()) }
    }
    /// Keeps ABX attribute String units for owners with UTF-16 text fields. Text XML still
    /// uses its same parser path; this does not create another parser or policy authority.
    pub fn with_utf16_attributes(self) -> Self {
        Self(match self.0 {
            Format::Binary(reader) => Format::Binary(reader.with_utf16_attributes()),
            Format::FileBinary(reader) => Format::FileBinary(reader.with_utf16_attributes()),
            Format::ResolvedBinary(reader) => {
                Format::ResolvedBinary(reader.with_utf16_attributes())
            }
            text => text,
        })
    }

    /// Uses pread at offset zero for FileInputStream's magic check, without moving its cursor.
    pub fn from_file(file: File) -> io::Result<Self> {
        serializer::initialize();
        let mut magic = [0; 4];
        file.read_at(&mut magic, 0)?;
        Ok(Self(if is_binary_magic(&magic)? {
            Format::Binary(binary_reader(Box::new(file) as Box<dyn Read>)?)
        } else {
            Format::Text(TextReader::new(file)?)
        }))
    }

    /// Xml.resolvePullParser(FileInputStream): sniff with Os.pread on the original shared
    /// descriptor, then let the parser consume that same stream. No reopen, copied fd, seek,
    /// read-ahead buffer, or skipped BlockGuard callback substitutes for the file branch.
    pub fn from_input_stream(input: impl FileInput) -> io::Result<Self> {
        let descriptor = input.descriptor();
        Self::resolve_stream(descriptor, Box::new(input))
    }

    /// Retains the same stream while leaving close/try-with-resources to its caller.
    pub fn from_borrowed_input_stream(input: &impl FileInput) -> io::Result<Self> {
        Self::resolve_stream(input.descriptor(), input.shared())
    }

    /// Original Xml.resolvePullParser on this same FileInputStream, including setInput's
    /// parser-exception-to-IOException catch. Close remains the caller's obligation.
    pub fn resolve_pull_parser(input: &impl FileInput) -> io::Result<Self> {
        serializer::initialize();
        let magic = sniff_descriptor(input.descriptor())?;
        if is_binary_magic(&magic)? {
            match file_binary_reader(input).map_err(capture_binary_exception) {
                Ok(reader) => Ok(Self(Format::ResolvedBinary(reader))),
                Err(error) if file_exception(&error) == Some(FileException::XmlPullParser) => {
                    Err(resolve_set_input_failure(error))
                }
                Err(error) => Err(error),
            }
        } else {
            match {
                #[cfg(target_os = "android")]
                {
                    TextReader::from_fast_original(
                        input.xml_input(),
                        Some(&"UTF-8".encode_utf16().collect::<Vec<_>>()),
                    )
                }
                #[cfg(not(target_os = "android"))]
                {
                    TextReader::from_kxml_stream(input.shared())
                }
            } {
                Ok(reader) => {
                    #[cfg(not(target_os = "android"))]
                    let mut reader = reader;
                    #[cfg(not(target_os = "android"))]
                    {
                        reader.state.values = Some(kxml_values::Values::default());
                    }
                    Ok(Self(Format::ResolvedText(reader)))
                }
                Err(error)
                    if file_exception(&error) == Some(FileException::XmlPullParser)
                        || is_text_parse_error(&error) =>
                {
                    let parser = capture_text_exception(error);
                    Err(resolve_set_input_failure(parser))
                }
                Err(error) => Err(error),
            }
        }
    }

    fn resolve_stream(descriptor: *const c_void, input: Box<dyn FileInput>) -> io::Result<Self> {
        serializer::initialize();
        let magic = read_magic(descriptor)
            .map_err(|error| io::Error::new(io::ErrorKind::Other, SniffFailure(error)))?;
        Ok(Self(if is_binary_magic(&magic)? {
            Format::FileBinary(file_binary_reader(input.as_ref())?)
        } else {
            #[cfg(target_os = "android")]
            let text = TextReader::from_fast_original(
                input.xml_input(),
                Some(&"UTF-8".encode_utf16().collect::<Vec<_>>()),
            )?;
            #[cfg(not(target_os = "android"))]
            let text = TextReader::from_stream(input)?;
            Format::Text(text)
        }))
    }

    /// Pulls one event. Valid events preceding a malformed suffix are returned before its error.
    pub fn next_event(&mut self) -> io::Result<Event> {
        match &mut self.0 {
            Format::Text(reader) => reader.next_event(),
            Format::ResolvedText(reader) => reader.next_event().map_err(capture_text_exception),
            Format::Binary(reader) => binary_event(reader, false),
            Format::FileBinary(reader) => binary_event(reader, false),
            Format::ResolvedBinary(reader) => binary_event(reader, true),
        }
    }
}
fn binary_event<R: android_binary_xml::Input>(reader: &mut BinaryReader<R>, resolved: bool) -> io::Result<Event> {
    Ok(match reader.next_event().map_err(|error| if resolved { capture_binary_exception(error) } else { error })? {
        BinaryEvent::Start(element) => Event::Start(Element {
            name: element.name, depth: element.depth,
            attributes: element.attributes.into_iter().map(|(name, value)| Attribute {
                binary_type: element.attribute_types.get(&name).copied(), name, namespace: None, value,
            }).collect(),
        }),
        BinaryEvent::End { name, depth } => Event::End { name, depth },
        BinaryEvent::Text(text) => Event::Text(text),
        BinaryEvent::EndDocument => Event::EndDocument,
    })

}

fn read_magic(descriptor: *const c_void) -> Result<[u8; 4], native_block_guard_os_abi::Error> {
    let mut magic = [0; 4];
    #[cfg(native_framework_libcore)]
    {
        // The sealed FileInput caller keeps the original Core descriptor live.
        unsafe { crate::native_core_oj::native_core_libart::native_block_guard_os::pread_buffer(descriptor, &mut magic, 0) }?;
    }
    #[cfg(not(native_framework_libcore))]
    {
        let mut count = 0;
        let error = unsafe { native_block_guard_os_abi::native_block_guard_os_pread(
            descriptor, magic.as_mut_ptr(), magic.len(), 0, &mut count) };
        if error.kind != 0 {
            return Err(error);
        }
    }
    Ok(magic)
}

fn sniff_descriptor(descriptor: *const c_void) -> io::Result<[u8; 4]> {
    read_magic(descriptor).map_err(sniff_failure)
}
fn sniff_failure(outcome: native_block_guard_os_abi::Error) -> io::Error {
    // Only Os's ErrnoException is wrapped; policy/null/other failures keep
    // their original producer and never gain IOException membership.
    if outcome.kind == 1 {
        let original = native_errno_exception_message::ErrnoException::new("pread", outcome.errno);
        produced(
            FileException::Io,
            original.message(),
            Some(original.retained_cause()),
        )
    } else if outcome.kind == 2 {
        produced_class(
            FileException::Io,
            "java.io.InterruptedIOException",
            "pread interrupted".to_owned(),
            None,
        )
    } else {
        io::Error::new(io::ErrorKind::Other, SniffFailure(outcome))
    }
}

/// Exact checked exception declared by this file-parser producer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FileException {
    /// Original IOException from the stream or binary parser's checked I/O producer.
    Io,
    /// Original XmlPullParserException from this parser's positive throw site.
    XmlPullParser,
}

/// Original XmlPullParserException(String), for platform callers' explicit throw sites.
pub fn xml_parser_exception(message: &str) -> io::Error {
    produced(FileException::XmlPullParser, message.to_owned(), None)
}

struct ProducedException {
    kind: FileException,
    message: String,
    root: *mut c_void,
    diagnostic: Option<String>,
}
// The root's original caused-Throwable owner provides atomic lifetime and readout operations.
unsafe impl Send for ProducedException {}
unsafe impl Sync for ProducedException {}
impl Drop for ProducedException {
    fn drop(&mut self) {
        unsafe { native_throwable_print_abi::caused::native_throwable_caused_release(self.root) };
    }
}
impl std::fmt::Debug for ProducedException {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.message.fmt(out)
    }
}
impl std::fmt::Display for ProducedException {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str(self.diagnostic.as_deref().unwrap_or(&self.message))
    }
}
impl std::error::Error for ProducedException {}

fn produced(
    kind: FileException,
    message: String,
    cause: Option<native_throwable_print_abi::Cause>,
) -> io::Error {
    let class = match kind {
        FileException::Io => "java.io.IOException",
        FileException::XmlPullParser => "org.xmlpull.v1.XmlPullParserException",
    };
    produced_class(kind, class, message, cause)
}
fn produced_class(
    kind: FileException,
    class: &'static str,
    message: String,
    cause: Option<native_throwable_print_abi::Cause>,
) -> io::Error {
    use native_throwable_print_abi::{caused, BorrowedException, Cause};
    use native_throwable_text_abi::{CatchMembership, Description};
    extern "C" {
        fn native_stack_trace_capture() -> *mut c_void;
    }
    let description = match kind {
        FileException::Io => Description::utf8(class, Some(&message))
            .with_catch_membership(CatchMembership::IOException),
        FileException::XmlPullParser => Description::utf8(class, Some(&message))
            .with_catch_membership(CatchMembership::XmlPullParser),
    };
    let cause = cause.unwrap_or(Cause {
        context: std::ptr::null_mut(),
        release: None,
        describe: None,
        print_stack: None,
        readout: BorrowedException::UNAVAILABLE,
    });
    let root = unsafe {
        caused::native_throwable_caused_create(description, native_stack_trace_capture(), cause)
    };
    assert!(!root.is_null(), "file parser Throwable allocation");
    io::Error::new(
        io::ErrorKind::Other,
        ProducedException {
            kind,
            message,
            root,
            diagnostic: None,
        },
    )
}

fn produced_utf16(kind: FileException, message: Vec<u16>) -> io::Error {
    produced_utf16_with_cause(kind, message, None)
}
fn produced_utf16_with_cause(
    kind: FileException,
    message: Vec<u16>,
    cause: Option<native_throwable_print_abi::Cause>,
) -> io::Error {
    use native_throwable_print_abi::{caused, BorrowedException, Cause};
    use native_throwable_text_abi::{CatchMembership, Description};
    extern "C" {
        fn native_stack_trace_capture() -> *mut c_void;
    }
    let description = match kind {
        FileException::Io => Description::utf16("java.io.IOException", Some(&message))
            .with_catch_membership(CatchMembership::IOException),
        FileException::XmlPullParser => {
            Description::utf16("org.xmlpull.v1.XmlPullParserException", Some(&message))
                .with_catch_membership(CatchMembership::XmlPullParser)
        }
    };
    let cause = cause.unwrap_or(Cause {
        context: std::ptr::null_mut(),
        release: None,
        describe: None,
        print_stack: None,
        readout: BorrowedException::UNAVAILABLE,
    });
    let root = unsafe {
        caused::native_throwable_caused_create(description, native_stack_trace_capture(), cause)
    };
    assert!(!root.is_null(), "file parser Throwable allocation");
    // Display is only the Native diagnostic. The actual Throwable retains all UTF-16 units.
    io::Error::new(
        io::ErrorKind::Other,
        ProducedException {
            kind,
            message: String::from_utf16_lossy(&message),
            root,
            diagnostic: None,
        },
    )
}

/// Borrows the primary original Throwable under this owning error. A TextInputError's
/// retained cause is not promoted to be its primary exception.
pub fn exception_readout(
    error: &io::Error,
) -> Option<native_throwable_print_abi::BorrowedException> {
    use native_throwable_print_abi::{caused, BorrowedException, LocalExceptionReadout};
    let source = error.get_ref()?;
    #[cfg(target_os = "android")]
    if let Some(original) = source.downcast_ref::<native_handler_runtime::CallbackFailure>() {
        return native_throwable_sdk::borrowed_readout(original);
    }
    if let Some(error) = source.downcast_ref::<ProducedException>() {
        return Some(BorrowedException {
            context: error.root,
            operations: LocalExceptionReadout { print_no_args: None,
                describe: None,
                print_stack: Some(caused::native_throwable_caused_print),
                leaf_view: None,
                root_view: Some(caused::native_throwable_caused_root_view),
                get_cause: Some(caused::native_throwable_caused_get_cause),
                unknown_host: false,
                dead_system: false,
                runtime_exception: false,
                java_error: false,
                thread_death: false,
            },
        });
    }
    if let Some(error) = source.downcast_ref::<SniffFailure>() {
        if error.0.kind == 5 {
            return Some(unsafe {
                error
                    .0
                    .policy
                    .readout
                    .cast::<BorrowedException>()
                    .as_ref()
                    .copied()
                    .unwrap_or(BorrowedException::UNAVAILABLE)
            });
        }
        return None;
    }
    source
        .downcast_ref::<file_stream::Error>()
        .and_then(file_stream::Error::exception_readout)
}

/// Classifies only the actual producing branch, not a transport kind or class-name string.
pub fn file_exception(error: &io::Error) -> Option<FileException> {
    #[cfg(target_os = "android")]
    if let Some(original) = error
        .get_ref()
        .and_then(|source| source.downcast_ref::<native_handler_runtime::CallbackFailure>())
    {
        if native_throwable_sdk::has_catch_membership(
            original,
            native_throwable_sdk::CatchMembership::XmlPullParser,
        ) {
            return Some(FileException::XmlPullParser);
        }
    }

    if let Some(error) = error
        .get_ref()
        .and_then(|source| source.downcast_ref::<ProducedException>())
    {
        return Some(error.kind);
    }
    if stream_io_exception(error) {
        return Some(FileException::Io);
    }
    android_binary_xml::decode_exception(error).map(|kind| match kind {
        android_binary_xml::DecodeException::Io => FileException::Io,
        android_binary_xml::DecodeException::XmlPullParser => FileException::XmlPullParser,
    })
}
fn stream_io_exception(error: &io::Error) -> bool {
    #[cfg(target_os = "android")]
    if let Some(original) = error
        .get_ref()
        .and_then(|source| source.downcast_ref::<native_handler_runtime::CallbackFailure>())
    {
        return native_throwable_sdk::has_catch_membership(
            original,
            native_throwable_sdk::CatchMembership::IOException,
        );
    }
    error
        .get_ref()
        .and_then(|source| source.downcast_ref::<file_stream::Error>())
        .map_or(false, file_stream::Error::is_io)
}
// API: M:org.xmlpull.v1.XmlPullParser#nextToken()
unsafe extern "C" fn release_io_cause(source: *mut c_void) {
    drop(Box::from_raw(source.cast::<io::Error>()));
}
fn retained_io_cause(error: io::Error) -> native_throwable_print_abi::Cause {
    let readout = exception_readout(&error)
        .unwrap_or(native_throwable_print_abi::BorrowedException::UNAVAILABLE);
    native_throwable_print_abi::Cause {
        context: Box::into_raw(Box::new(error)).cast(),
        release: Some(release_io_cause),
        describe: None,
        print_stack: None,
        readout,
    }
}
/// Transfers this parser/stream producer's original owned Throwable to a caller's
/// throw or cause boundary, without choosing XmlPullParser/IOException catch policy.
/// Reuses nextToken's existing error release; opaque Native errors remain unchanged.
pub fn into_uncaught(error: io::Error) -> Result<native_thread_abi::UncaughtFailure, io::Error> {
    let Some(readout) = exception_readout(&error) else {
        return Err(error);
    };
    Ok(native_thread_abi::UncaughtFailure {
        error: native_thread_abi::Failure {
            payload: Box::into_raw(Box::new(error)).cast(),
            destroy: Some(release_io_cause),
            describe: None,
        },
        thread_death: readout.operations.thread_death,
        print_stack: None,
        readout,
    })
}
#[cfg(not(target_os = "android"))]
fn capture_text_exception(error: io::Error) -> io::Error {
    if let Some(input) = error
        .get_ref()
        .and_then(|source| source.downcast_ref::<TextInputError>())
    {
        let message = format!("Invalid stream or encoding: {}", input.0);
        let source = error.into_inner().expect("original KXml setInput failure");
        let input = *source
            .downcast::<TextInputError>()
            .expect("same KXml cause allocation");
        return produced(
            FileException::XmlPullParser,
            message,
            Some(retained_io_cause(input.0)),
        );
    }
    if let Some(parse) = error
        .get_ref()
        .and_then(|source| source.downcast_ref::<TextParseError>())
    {
        if parse.code != 1 {
            return produced(FileException::XmlPullParser, parse.message.clone(), None);
        }
    }
    error
}
#[cfg(target_os = "android")]
fn capture_text_exception(error: io::Error) -> io::Error {
    error
}
fn capture_binary_exception(error: io::Error) -> io::Error {
    if let Some(failure) = android_binary_xml::parser_failure(&error) {
        use android_binary_xml::ParserFailure as F;
        match failure {
            F::Io(message) => {
                return produced(FileException::Io, String::from_utf16_lossy(message), None)
            }
            F::XmlPullParser(message) => {
                return produced_utf16(FileException::XmlPullParser, message.clone())
            }
            _ => {}
        }
        #[cfg(target_os = "android")]
        {
            use native_throwable_sdk as t;
            let original = match failure {
                F::NumberFormat(message) => t::number_format_message(Some(message)),
                F::IllegalArgument(message) => t::illegal_argument_message(Some(message)),
                F::NullPointer => t::null_pointer_failure(),
                F::ArrayBounds { .. } => {
                    t::array_index_out_of_bounds_message(Some(&error.to_string().to_utf16_vec()))
                }
                F::OutOfMemory => t::out_of_memory_failure(),
                F::Io(_) | F::XmlPullParser(_) => unreachable!(),
            };
            return io::Error::new(io::ErrorKind::Other, original);
        }
    }
    #[cfg(target_os = "android")]
    if let Some(failure) = android_binary_xml::serializer_failure(&error) {
        use android_binary_xml::SerializerFailure as F;
        use native_throwable_sdk as t;
        let original = match failure {
            F::Unsupported => t::unsupported_operation_message(None),
            F::IllegalNamespace => {
                t::illegal_argument_message(Some(&error.to_string().to_utf16_vec()))
            }
            F::NullPointer => t::null_pointer_failure(),
            F::ArrayBounds { .. } => {
                t::array_index_out_of_bounds_message(Some(&error.to_string().to_utf16_vec()))
            }
            F::StringBounds { .. } => {
                t::string_index_out_of_bounds_message(Some(&error.to_string().to_utf16_vec()))
            }
            F::OutOfMemory => t::out_of_memory_failure(),
        };
        return io::Error::new(io::ErrorKind::Other, original);
    }
    #[cfg(target_os = "android")]
    if let Some(failure) = android_binary_xml::fast_data_failure(&error) {
        use android_binary_xml::FastDataFailure as F;
        use native_throwable_sdk as t;
        let original = match failure {
            F::Eof => t::eof_failure(),
            F::UtfDataFormat(message) => t::utf_data_format_message(Some(&message.to_utf16_vec())),
            F::OutOfMemory => t::out_of_memory_failure(),
            F::Bounds => t::array_index_out_of_bounds_message(None),
            F::NullPointer => t::null_pointer_failure(),
            F::IllegalArgument => t::illegal_argument_message(None),
            F::IllegalState(message) => t::illegal_state_message(Some(&message.to_utf16_vec())),
            F::Unsupported => t::unsupported_operation_message(None),
            F::EncodedStringTooLong(_) => t::io_message(Some(&error.to_string().to_utf16_vec())),
        };
        return io::Error::new(io::ErrorKind::Other, original);
    }
    #[cfg(not(target_os = "android"))]
    if let Some(android_binary_xml::FastDataFailure::UtfDataFormat(message)) =
        android_binary_xml::fast_data_failure(&error)
    {
        return produced_class(
            FileException::Io,
            "java.io.UTFDataFormatException",
            message.clone(),
            None,
        );
    }

    if matches!(
        android_binary_xml::fast_data_failure(&error),
        Some(android_binary_xml::FastDataFailure::Eof)
    ) {
        use native_throwable_print_abi::{caused, BorrowedException, Cause};
        use native_throwable_text_abi::{CatchMembership, Description};
        extern "C" {
            fn native_stack_trace_capture() -> *mut c_void;
        }
        let root = unsafe {
            caused::native_throwable_caused_create(
                Description::utf8("java.io.EOFException", None)
                    .with_catch_membership(CatchMembership::EndOfFile),
                native_stack_trace_capture(),
                Cause {
                    context: std::ptr::null_mut(),
                    release: None,
                    describe: None,
                    print_stack: None,
                    readout: BorrowedException::UNAVAILABLE,
                },
            )
        };
        assert!(!root.is_null(), "EOFException allocation");
        return io::Error::new(
            io::ErrorKind::Other,
            ProducedException {
                kind: FileException::Io,
                message: String::new(),
                root,
                diagnostic: None,
            },
        );
    }
    match android_binary_xml::decode_exception(&error) {
        Some(android_binary_xml::DecodeException::Io) => {
            produced(FileException::Io, error.to_string(), None)
        }
        Some(android_binary_xml::DecodeException::XmlPullParser) => {
            produced(FileException::XmlPullParser, error.to_string(), None)
        }
        None => error,
    }
}
// AssertionError(Object)'s String.valueOf(Throwable) is evaluated at the catch
// site. Unlike a concatenation helper, this also preserves a null toString.
/// Formats the original parser Throwable at its catch site, including a null result.
#[cfg(target_os = "android")]
pub fn error_to_string(
    cause: &native_handler_runtime::CallbackFailure,
) -> std::result::Result<Option<Vec<u16>>, native_handler_runtime::CallbackFailure> {
    use native_throwable_sdk as throwable;
    use native_throwable_print_abi::{CallResult, FormatCode};
    let readout = throwable::borrowed_readout(cause).ok_or_else(|| cause.clone())?;
    let formatted = unsafe { readout.format_to_string() };
    let text = formatted.text;
    let result = if !formatted.failure.payload.is_null() {
        Err(throwable::callback_failure_from_print_completion(
            CallResult::Format(formatted.failure),
        ))
    } else if formatted.code == FormatCode::Complete {
        if text.units.is_null() {
            Ok(None)
        } else {
            let mut copy = Vec::new();
            match copy.try_reserve_exact(text.length) {
                Ok(()) => {
                    if text.length != 0 {
                        copy.extend_from_slice(unsafe {
                            std::slice::from_raw_parts(text.units, text.length)
                        });
                    }
                    Ok(Some(copy))
                }
                Err(_) => Err(throwable::out_of_memory_failure()),
            }
        }
    } else if formatted.code == FormatCode::Allocation {
        Err(throwable::out_of_memory_failure())
    } else {
        Err(cause.clone())
    };
    if let Some(release) = text.release {
        unsafe {
            release(text.context);
        }
    }
    result
}

fn resolve_set_input_failure(parser: io::Error) -> io::Error {
    // IOException(Throwable) evaluates the actual cause's toString before
    // constructing the wrapper. Its UTF-16 String and original readout both
    // survive; formatter failures propagate instead of being reclassified.
    #[cfg(target_os = "android")]
    {
        let original = match into_uncaught(parser) {
            Ok(original) => unsafe {
                native_handler_runtime::CallbackFailure::from_uncaught(original)
            },
            Err(unpaired) => return unpaired,
        };
        let message = match error_to_string(&original) {
            Ok(message) => message,
            Err(failure) => return io::Error::new(io::ErrorKind::Other, failure),
        };
        let Some(cause) = native_throwable_sdk::retained_cause(&original) else { return io::Error::new(io::ErrorKind::Other, original); };
        io::Error::new(io::ErrorKind::Other, native_throwable_sdk::io_message_cause(message.as_deref(), cause))
    }
    #[cfg(not(target_os = "android"))]
    {
        // The portable host has only this owner's concrete parser constructor,
        // whose inherited Throwable.toString uses the shared Core formatter.
        // No replacement host codec, virtual handler runtime, or class guess.
        let Some(original) = parser
            .get_ref()
            .and_then(|source| source.downcast_ref::<ProducedException>())
        else {
            return parser;
        };
        let root = unsafe {
            native_throwable_print_abi::caused::native_throwable_caused_root_view(original.root)
        };
        let Some(description) = (unsafe { root.description.as_ref() }) else {
            return parser;
        };
        let text = description.text();
        if text.code != 0 {
            let allocation = text.code == 2;
            unsafe { native_throwable_text_abi::native_throwable_text_release(text) };
            return if allocation {
                io::Error::new(io::ErrorKind::Other, TextParserAllocationError)
            } else {
                parser
            };
        }
        let mut message = Vec::new();
        let result = message.try_reserve_exact(text.length);
        if result.is_ok() && text.length != 0 {
            message
                .extend_from_slice(unsafe { std::slice::from_raw_parts(text.units, text.length) });
        }
        unsafe { native_throwable_text_abi::native_throwable_text_release(text) };
        if result.is_err() {
            return io::Error::new(io::ErrorKind::Other, TextParserAllocationError);
        }
        produced_utf16_with_cause(FileException::Io, message, Some(retained_io_cause(parser)))
    }
}

/// The resolvePullParser sniff's original IOException/InterruptedIOException category.
/// A policy failure remains distinct and retains the producing owner's payload until Drop.
pub fn is_sniff_io_error(error: &io::Error) -> Option<bool> {
    error
        .get_ref()
        .and_then(|e| e.downcast_ref::<SniffFailure>())
        .map(|e| matches!(e.0.kind, 1 | 2))
}
/// Whether `Xml.resolvePullParser`'s `Os.pread` failed with the original
/// `NullPointerException`, which some file readers catch alongside I/O/parser failures.
/// A different runtime policy exception must not be swallowed by that catch.
pub fn is_sniff_null_pointer_exception(error: &io::Error) -> bool {
    error
        .get_ref()
        .and_then(|e| e.downcast_ref::<SniffFailure>())
        .map_or(false, |e| e.0.kind == 4)
}
/// Original unchecked category retained through resolvePullParser's pread, without consuming
/// the policy payload. Other I/O wrappers must be classified by their own file producer.
pub fn is_sniff_runtime_exception(error: &io::Error) -> Option<bool> {
    error
        .get_ref()
        .and_then(|e| e.downcast_ref::<SniffFailure>())
        .map(|e| match e.0.kind {
            4 => true, // NullPointerException.
            5 => e.0.policy.runtime_exception == 1,
            _ => false,
        })
}
struct SniffFailure(native_block_guard_os_abi::Error);
// The paired BlockGuard failure ABI transfers an owned, cross-thread-safe payload.
unsafe impl Send for SniffFailure {}
unsafe impl Sync for SniffFailure {}
impl Drop for SniffFailure {
    fn drop(&mut self) {
        if !self.0.policy.payload.is_null() {
            if let Some(destroy) = self.0.policy.destroy {
                unsafe { destroy(self.0.policy.payload) };
            }
        }
    }
}
impl std::fmt::Debug for SniffFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, f)
    }
}
impl std::fmt::Display for SniffFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.0.kind == 1 {
            return f.write_str(&native_errno_exception_message::message(
                "pread",
                self.0.errno,
            ));
        }
        if self.0.kind == 2 {
            return f.write_str("pread interrupted");
        }
        if self.0.kind == 5 {
            unsafe extern "C" fn text(context: *mut c_void, bytes: *const u8, length: usize) {
                if length != 0 {
                    (*context.cast::<Vec<u8>>())
                        .extend_from_slice(std::slice::from_raw_parts(bytes, length));
                }
            }
            let mut bytes = Vec::<u8>::new();
            if let Some(describe) = self.0.policy.describe {
                unsafe {
                    describe(
                        self.0.policy.payload.cast_const(),
                        (&mut bytes as *mut Vec<u8>).cast(),
                        text,
                    );
                }
            }
            return f.write_str(&String::from_utf8_lossy(&bytes));
        }
        write!(f, "Os.pread failure {}", self.0.kind)
    }
}
impl std::error::Error for SniffFailure {}

#[cfg(not(target_os = "android"))]
mod host_text;
#[cfg(not(target_os = "android"))]
pub use host_text::{is_text_parse_error, TextParseError};
#[cfg(not(target_os = "android"))]
use host_text::{TextInputError, TextParserAllocationError, TextReader};
#[cfg(target_os = "android")]
mod text_android;
#[cfg(target_os = "android")]
use text_android::TextReader;
/// Matches only the actual KXml parser throw producer; input errors keep their own membership.
#[cfg(target_os = "android")]
pub fn is_text_parse_error(error: &io::Error) -> bool {
    file_exception(error) == Some(FileException::XmlPullParser)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[allow(unused_imports)]
    use native_utf16::EncodeUtf16 as _;
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn file_input(bytes: &[u8]) -> ResolvedReader {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "native-xml-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let mut file = std::fs::OpenOptions::new()
            .create_new(true)
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        file.write_all(bytes).unwrap();
        drop(file);
        let stream = file_stream::FileInputStream::open(
            &path.to_str().unwrap().to_utf16_vec(),
        )
        .unwrap();
        // Same existing AOSP vectors now traverse shared FileInputStream/Os.pread and still
        // see the first byte at offset zero. The scoped descriptor closes on every exit.
        std::fs::remove_file(&path).unwrap();
        ResolvedReader::from_input_stream(file_stream::ScopedInput(stream))
            .unwrap()
    }

    #[test]
    fn aosp_dtd_file_input_and_valid_prefix() {
        // libcore/xml/PullParserDtdTest: testInternalEntities, testUsingExternalEntities,
        // testExternalDtdAndMissingEntity. External resources must not be resolved.
        for (xml, expected) in [
            ("<!DOCTYPE foo [<!ENTITY a 'android'>]><foo>&a;</foo>", "android"),
            ("<!DOCTYPE foo [<!ENTITY a SYSTEM 'http://localhost:1/no-such-file.xml'>]><foo>&a;</foo>", ""),
            ("<!DOCTYPE foo SYSTEM 'http://127.0.0.1:1/no-such-file.dtd'><foo>&a;</foo>", ""),
        ] {
            let mut reader = file_input(xml.as_bytes());
            let mut text = String::new();
            loop {
                match PullReader::next_event(&mut reader).unwrap() {
                    Event::Text(value) => text.push_str(&value),
                    Event::EndDocument => break,
                    _ => {},
                }
            }
            assert_eq!(text, expected);
        }
        // Same suite's testAttributeDefaultValues.
        let mut reader = file_input(
            b"<!DOCTYPE foo [<!ATTLIST bar baz (a|b|c) 'c'>]><foo><bar/><bar baz='a'/></foo>",
        );
        let mut attributes = Vec::new();
        loop {
            match reader.next_event().unwrap() {
                Event::Start(element) if element.name == "bar" => {
                    assert_eq!(
                        element.read_utf16("baz").unwrap(),
                        element.string("baz").map(|s| s.to_utf16_vec())
                    );
                    attributes.push(element.string("baz"));
                }
                Event::EndDocument => break,
                _ => {}
            }
        }
        assert_eq!(attributes, [Some("c".to_owned()), Some("a".to_owned())]);

        let mut reader = file_input(b"<exceptions><exception package='kept'/><");
        let mut prefix_seen = false;
        loop {
            match reader.next_event() {
                Ok(Event::Start(element)) if element.name == "exception" => {
                    prefix_seen = element.string("package").as_deref() == Some("kept");
                }
                Err(_) => break,
                Ok(Event::EndDocument) => panic!("malformed suffix was accepted"),
                _ => {}
            }
        }
        assert!(prefix_seen);
        // KXmlParser.peekType's EOF contract, used by newPullParser/setInput callers. An
        // empty input and complete tokens with open tags end normally; an incomplete token
        // still errors after its valid prefix. The existing resolve/ABX checks remain above.
        for xml in ["", "<!-- empty -->", "<foo>", "<foo><bar/>"] {
            let mut reader = ResolvedReader::from_utf8_stream(Box::new(io::Cursor::new(
                xml.as_bytes().to_vec(),
            )))
            .unwrap();
            while !matches!(reader.next_event().unwrap(), Event::EndDocument) {}
        }
        let mut reader =
            ResolvedReader::from_utf8_stream(Box::new(io::Cursor::new(b"<foo><".to_vec())))
                .unwrap();
        assert!(matches!(reader.next_event().unwrap(), Event::Start(_)));
        let error = match reader.next_event() {
            Err(error) => error,
            Ok(_) => panic!("KXml incomplete token was accepted"),
        };
        assert!(is_text_parse_error(&error));
        assert_eq!(
            error
                .get_ref()
                .unwrap()
                .downcast_ref::<TextParseError>()
                .unwrap()
                .code(),
            5
        );
        let mut writer = crate::android_binary_xml::Writer::new(Vec::new()).unwrap();
        writer.start_document().unwrap();
        writer.start_tag("exceptions").unwrap();
        writer.end_tag("exceptions").unwrap();
        writer.end_document().unwrap();
        let mut reader = file_input(&writer.into_inner().unwrap());
        assert!(
            matches!(reader.next_event().unwrap(), Event::Start(element) if element.name == "exceptions")
        );
        assert!(matches!(
            reader.next_event().unwrap(),
            Event::End { depth: 1, .. }
        ));
        assert!(matches!(reader.next_event().unwrap(), Event::EndDocument));
    }
}

/// Original Xml.newPullParser: KXml with DOCDECL and namespace processing enabled.
#[cfg(target_os = "android")]
pub fn new_pull_parser(
) -> Result<PullParser<native_core_libart::native_kxml::KXmlParser>, native_handler_runtime::CallbackFailure> {
    serializer::initialize();
    let parser = native_core_libart::native_kxml::KXmlParser::new()?;
    parser.set_feature(
        Some(
            &native_core_libart::native_kxml::parser::PROCESS_DOCDECL
                .encode_utf16()
                .collect::<Vec<_>>(),
        ),
        true,
    )?;
    parser.set_feature(
        Some(
            &native_core_libart::native_kxml::parser::PROCESS_NAMESPACES
                .encode_utf16()
                .collect::<Vec<_>>(),
        ),
        true,
    )?;
    Ok(PullParser(parser))
}
/// XmlUtils.makeTyped keeps this same KXml and its original Framework typed
/// conversion/error behavior, without a second parser or a forwarding allocation.
#[cfg(target_os = "android")]
pub fn new_fast_pull_parser()->Result<TypedKXmlParser,native_handler_runtime::CallbackFailure>{Ok(TypedKXmlParser(new_pull_parser()?.0))}
#[cfg(target_os="android")]
mod typed_kxml;
#[cfg(target_os="android")]
pub use typed_kxml::TypedKXmlParser;

/// Original Xml.copy and its actual full parser/serializer delegates.
#[cfg(target_os = "android")]
pub mod copy;
#[cfg(target_os = "android")]
pub use copy::copy;
/// Original public mutable FEATURE_RELAXED String value, in the same Frame owner.
#[cfg(target_os = "android")]
static FEATURE_RELAXED: std::sync::OnceLock<std::sync::Mutex<Option<std::sync::Arc<[u16]>>>> = std::sync::OnceLock::new();
#[cfg(target_os = "android")]
fn relaxed_field() -> &'static std::sync::Mutex<Option<std::sync::Arc<[u16]>>> {
    FEATURE_RELAXED.get_or_init(|| std::sync::Mutex::new(Some(std::sync::Arc::from("http://xmlpull.org/v1/doc/features.html#relaxed".encode_utf16().collect::<Vec<_>>()))))
}
/// Reads Xml.FEATURE_RELAXED, including a caller's nullable replacement.
#[cfg(target_os = "android")]
pub fn feature_relaxed() -> Option<std::sync::Arc<[u16]>> {
    serializer::initialize(); relaxed_field().lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
}
/// Writes the original shared nullable String field; it is not a parser setting.
#[cfg(target_os = "android")]
pub fn set_feature_relaxed(value: Option<std::sync::Arc<[u16]>>) {
    serializer::initialize(); let old = std::mem::replace(&mut *relaxed_field().lock().unwrap_or_else(std::sync::PoisonError::into_inner), value); drop(old);
}
/// The same original ENABLE_BINARY_DEFAULT initialization snapshot used by all
/// Xml static entry points and both resolve factories.
pub fn enable_binary_default() -> bool { serializer::initialize() }
/// Xml.newBinaryPullParser before setInput, exposing every original owner method.
#[cfg(target_os = "android")]
pub fn new_binary_pull_parser() -> PullParser<crate::android_binary_xml::ArtBinaryXmlPullParser<crate::android_binary_xml::CoreInput>> { serializer::initialize(); PullParser(crate::android_binary_xml::new_art_pull_parser()) }
/// Xml.newBinarySerializer before setOutput, exposing every original owner method.
#[cfg(target_os = "android")]
pub fn new_binary_serializer() -> crate::android_binary_xml::ArtBinaryXmlSerializer<crate::android_binary_xml::CoreOutput> { serializer::initialize(); crate::android_binary_xml::new_art_serializer() }
/// Complete typed specialization over the actual FastXmlSerializer owner.
#[cfg(target_os = "android")]
pub mod typed_serializer;
#[cfg(target_os = "android")]
pub use typed_serializer::TypedFastSerializer;
/// Xml.newFastSerializer, before setOutput. Every raw serializer member remains
/// available on the same delegate through the typed specialization's Deref.
#[cfg(target_os = "android")]
pub fn new_fast_serializer() -> Result<TypedFastSerializer<'static>, crate::native_fast_xml_serializer::Error> {
    serializer::initialize(); Ok(typed_serializer::TypedSerializer(crate::native_fast_xml_serializer::FastXmlSerializer::new()?))
}

/// Original resolvePullParser result: the selected complete owner retains the
/// same stream. Matching the enum gives every typed/raw operation of that owner.
/// No independent stream, cursor, codec, buffer or manager is introduced here.
#[cfg(target_os = "android")]
pub enum ResolvedPullParser {
    /// Same complete ArtBinaryXmlPullParser created by newBinaryPullParser.
    Binary(PullParser<crate::android_binary_xml::ArtBinaryXmlPullParser<crate::android_binary_xml::CoreInput>>),
    /// Same forced-typed KXml created by newFastPullParser.
    Text(TypedKXmlParser),
}
/// Original selected complete serializer; each variant owns its own original
/// output association and failure/flush/release behavior.
#[cfg(target_os = "android")]
pub enum ResolvedSerializer {
    /// Same original binary owner, with canonical FastData array IO.
    Binary(crate::android_binary_xml::ArtBinaryXmlSerializer<crate::android_binary_xml::CoreOutput>),
    /// Same original FastXmlSerializer, with its original Core output.
    Text(TypedFastSerializer<'static>),
}
/// Xml.resolvePullParser on the actual original InputStream. The FileInputStream
/// facet is only used for pread; all later reads dispatch on the same receiver.
/// # Safety
/// Preserve the actual stream's Native access/mapping/alias conditions for the
/// entire usable lifetime of the returned parser, including later reads and the
/// actual stream owner's close operation; those conditions outlive this call.
#[cfg(target_os = "android")]
pub unsafe fn resolve_pull_parser(
    input: Option<std::sync::Arc<dyn native_core_oj::native_buffered_input_stream::InputStream>>,
) -> io::Result<ResolvedPullParser> {
    use native_core_oj::native_buffered_input_stream::{BufferedInputStream, ByteArray};
    let failure = |e| io::Error::new(io::ErrorKind::Other, e);
    serializer::initialize();
    let magic =
        ByteArray::new(4).map_err(|_| failure(native_throwable_sdk::out_of_memory_failure()))?;
    let mut input = input.ok_or_else(|| failure(native_throwable_sdk::null_pointer_failure()))?;
    if let Some(file) = input.file_input_stream() {
        if let Err(result) = native_core_libart::native_block_guard_os::pread_array(
            file.borrowed_descriptor(),
            &magic,
            0,
            magic.len(),
            0,
        ) {
            return Err(sniff_failure(result));
        }
    } else {
        if !input.mark_supported() {
            input = std::sync::Arc::new(BufferedInputStream::new(input).map_err(failure)?);
        }
        input.mark(8).map_err(failure)?;
        input.read_all(Some(&magic)).map_err(failure)?;
        input.reset().map_err(failure)?;
    }
    let encoding = [85, 84, 70, 45, 56];
    let binary = magic.content_equals(&crate::android_binary_xml::protocol_magic()?);
    if binary {
        let mut parser = new_binary_pull_parser();
        parser
            .set_input(Some(crate::android_binary_xml::CoreInput::new(input)), Some(&encoding))
            .map_err(capture_binary_exception)
            .map_err(resolve_parser_failure)?;
        Ok(ResolvedPullParser::Binary(parser))
    } else {
        let parser = new_fast_pull_parser().map_err(failure)?;
        let input = native_core_oj::native_input_stream_reader::XmlByteInput(input);
        parser
            .set_input_stream(Some(&input), Some(&encoding))
            .map_err(failure)
            .map_err(resolve_parser_failure)?;
        Ok(ResolvedPullParser::Text(parser))
    }
}
#[cfg(target_os = "android")]
fn resolve_parser_failure(error: io::Error) -> io::Error {
    if file_exception(&error) == Some(FileException::XmlPullParser) {
        resolve_set_input_failure(error)
    } else {
        error
    }
}
/// Xml.resolveSerializer initializes the original static selection, creates the
/// same complete owner, then binds the actual output with explicit UTF-8.
/// # Safety
/// Preserve the actual output's Native access/mapping/alias conditions for the
/// entire usable lifetime of the returned serializer, including later writes,
/// flushes and the actual output owner's close; they outlive this call.
#[cfg(target_os = "android")]
pub unsafe fn resolve_serializer(
    output: Option<std::sync::Arc<dyn native_core_oj::native_buffered_output_stream::OutputStream>>,
) -> io::Result<ResolvedSerializer> {
    let encoding = [85, 84, 70, 45, 56];
    if serializer::initialize() {
        let mut serializer = new_binary_serializer();
        serializer
            .set_output_nullable(output.map(|output| crate::android_binary_xml::CoreOutput::new(output)), Some(&encoding))?;
        Ok(ResolvedSerializer::Binary(serializer))
    } else {
        let serializer =
            new_fast_serializer().map_err(|e| io::Error::new(io::ErrorKind::Other, e))?;
        serializer
            .set_output_stream(output, Some(&encoding))
            .map_err(|e| io::Error::new(io::ErrorKind::Other, e))?;
        Ok(ResolvedSerializer::Text(serializer))
    }
}
