// Copyright (C) 2022 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! All declared members of com.android.modules.utils.BinaryXmlPullParser.
//! UTF, buffering and intern references remain in the original FastData owner.
//! Android-only getters call the original shared Core and Framework utilities;
//! host event tests do not substitute a second Base64 or floating-point codec.

#[cfg(native_framework_libcore)]
use crate::native_character_client;
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(native_framework_libcore)]
use crate::{native_fast_data, native_android_util_base64};

use crate::native_binary_xml::{encoding, namespace, wire::*};
use crate::native_byte_array_storage::ByteArray;
use crate::native_fast_data::{FastDataInput, ModifiedUtf8, SharedString, UtfCodec, DEFAULT_BUFFER_SIZE};
use std::{io::{self}, sync::Arc};

/// Original parser throw-site facts. UTF-16 messages are never normalized.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParserFailure {
    /// Explicit IOException in consumeToken or the magic check.
    Io(Vec<u16>),
    /// XmlPullParserException(String), with no cause.
    XmlPullParser(Vec<u16>),
    /// Integer.parseInt used by resolveEntity, outside a conversion catch.
    NumberFormat(Vec<u16>),
    /// IllegalArgumentException from the original inlined hex helpers.
    IllegalArgument(Vec<u16>),
    /// Dereference of unset input/attributes/text or null holder.
    NullPointer,
    /// Attribute backing array or text holder access, including inactive slots.
    ArrayBounds {
        /// Original backing-array length.
        length: usize,
        /// Original signed index.
        index: i32,
    },
    /// Original allocation failure; never caught by catch(Exception).
    OutOfMemory,
}
impl std::fmt::Display for ParserFailure {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(text) | Self::XmlPullParser(text) | Self::NumberFormat(text) | Self::IllegalArgument(text) =>
                out.write_str(&String::from_utf16_lossy(text)),
            Self::ArrayBounds { length, index } => write!(out, "length={length}; index={index}"),
            _ => Ok(()),
        }
    }
}
impl std::error::Error for ParserFailure {}
fn error(failure: ParserFailure) -> io::Error { io::Error::new(io::ErrorKind::Other, failure) }
/// Reads the actual parser-producing branch, independently of I/O error kinds.
pub fn parser_failure(error: &io::Error) -> Option<&ParserFailure> {
    error.get_ref().and_then(|source| source.downcast_ref())
}
fn pull(message: impl AsRef<str>) -> io::Error {
    error(ParserFailure::XmlPullParser(message.as_ref().encode_utf16().collect()))
}
fn unexpected(message: String) -> io::Error { error(ParserFailure::Io(message.encode_utf16().collect())) }
/// Positive original EOFException membership, including a stream-produced EOF.
/// ErrorKind and diagnostic strings never grant that catch membership.
pub fn is_parser_eof(error: &io::Error) -> bool {
    if matches!(crate::native_fast_data::failure(error), Some(crate::native_fast_data::Failure::Eof)) { return true; }
    #[cfg(target_os="android")]
    {
        if let Some(original) = error.get_ref().and_then(|source|
            source.downcast_ref::<native_handler_runtime::CallbackFailure>()) {
            return native_throwable_sdk::has_catch_membership(original, native_throwable_sdk::CatchMembership::EndOfFile);
        }
        if let Some((_, Some(readout))) = native_core_oj::native_file_input_stream::read_failure(error) {
            if let Some(root) = unsafe { readout.root() } {
                return unsafe { root.description.as_ref() }.and_then(|description| description.catch_membership())
                    == Some(native_throwable_sdk::CatchMembership::EndOfFile);
            }
        }
    }
    false
}

fn units(value: &str) -> SharedString { Arc::new(value.encode_utf16().collect()) }
fn copy(value: &[u16]) -> io::Result<Vec<u16>> {
    let mut output = Vec::new();
    output.try_reserve_exact(value.len()).map_err(|_| error(ParserFailure::OutOfMemory))?;
    output.extend_from_slice(value);
    Ok(output)
}
fn append(output: &mut Vec<u16>, value: &[u16]) -> io::Result<()> {
    output.try_reserve(value.len()).map_err(|_| error(ParserFailure::OutOfMemory))?;
    output.extend_from_slice(value);
    Ok(())
}
#[cfg(not(target_os="android"))]
fn number_message(value: Option<&[u16]>, radix: i32) -> Vec<u16> {
    let Some(value) = value else { return "s == null".encode_utf16().collect(); };
    let mut message: Vec<_> = "For input string: \"".encode_utf16().collect();
    message.extend_from_slice(value);
    message.push(b'"' as u16);
    if radix != 10 { message.extend(format!(" under radix {radix}").encode_utf16()); }
    message
}
/// Exception.toString at setInput/isEmptyElementTag's IOException catch. A
/// stream policy/runtime/unknown failure never gains IOException membership.
fn io_description(source: &io::Error) -> io::Result<Option<Vec<u16>>> {
    use native_fast_data::Failure as F;
    let known = match native_fast_data::failure(source) {
        Some(F::Eof) => Some("java.io.EOFException".to_owned()),
        Some(F::UtfDataFormat(message)) => Some(format!("java.io.UTFDataFormatException: {message}")),
        _ => match parser_failure(source) {
            Some(ParserFailure::Io(message)) => {
                let mut text: Vec<_> = "java.io.IOException: ".encode_utf16().collect();
                append(&mut text, message)?;
                return Ok(Some(text));
            }
            _ => None,
        },
    };
    if let Some(known) = known { return Ok(Some(known.encode_utf16().collect())); }
    #[cfg(target_os="android")]
    if let Some(original) = source.get_ref().and_then(|source|
        source.downcast_ref::<native_handler_runtime::CallbackFailure>()) {
        if native_throwable_sdk::has_catch_membership(original, native_throwable_sdk::CatchMembership::IOException) {
            return native_throwable_sdk::callback_failure_to_string(original)
                .map(Some).map_err(|failure| io::Error::new(io::ErrorKind::Other, failure));
        }
    }
    #[cfg(target_os="android")]
    if let Some((is_io, readout)) = native_core_oj::native_file_input_stream::read_failure(source) {
        let declared_io = readout.and_then(|readout| unsafe { readout.root() })
            .and_then(|root| unsafe { root.description.as_ref() })
            .and_then(|description| description.catch_membership())
            .is_some_and(|membership| matches!(membership, native_throwable_sdk::CatchMembership::IOException
                | native_throwable_sdk::CatchMembership::EndOfFile));
        if is_io || declared_io {
            if let Some(readout) = readout {
                let formatted = unsafe { readout.format_to_string() };
                let text = formatted.text;
                let result = if !formatted.failure.payload.is_null() {
                    Err(io::Error::new(io::ErrorKind::Other,
                        native_throwable_sdk::callback_failure_from_print_completion(
                            native_system_output_abi::CallResult::Format(formatted.failure))))
                } else if formatted.code == native_system_output_abi::FormatCode::Complete {
                    let value = if text.length == 0 { &[][..] } else {
                        unsafe { std::slice::from_raw_parts(text.units, text.length) }
                    };
                    copy(value).map(Some)
                } else if formatted.code == native_system_output_abi::FormatCode::Allocation {
                    Err(error(ParserFailure::OutOfMemory))
                } else { return Ok(None); };
                if let Some(release) = text.release { unsafe { release(text.context) }; }
                return result;
            }
        }
    }
    Ok(None)
}
fn catch_io(source: io::Error) -> io::Error {
    match io_description(&source) {
        Ok(Some(message)) => error(ParserFailure::XmlPullParser(message)),
        Ok(None) => source,
        Err(format_failure) => format_failure,
    }
}

/// Attribute's original scalar fields are retained across reset. Failed reads
/// can therefore leave the same partially populated active slot as AOSP.
/// name/value_string / member / interned or decoded UTF-16 alias / reset,
/// replacement of that field, replacement setInput, or parser end.
/// value_bytes / member / same byte-array getter alias / reset, replacement
/// setInput, or last external alias end; reset does not invalidate a caller.
#[derive(Default)]
pub struct Attribute {
    /// Original nullable name, including an uninitialized intern table slot.
    pub name: Option<SharedString>,
    /// Wire type; reset intentionally leaves it unchanged.
    pub ty: u8,
    /// Original nullable String field.
    pub value_string: Option<SharedString>,
    /// Actual decoded byte[] alias, shared by both byte getters.
    pub value_bytes: Option<ByteArray>,
    /// Original int field.
    pub value_int: i32,
    /// Original long field.
    pub value_long: i64,
    /// Original float field.
    pub value_float: f32,
    /// Original double field.
    pub value_double: f64,
}
impl Attribute {
    fn reset(&mut self) { self.name = None; self.value_string = None; self.value_bytes = None; }
    fn invalid_conversion(&self) -> io::Error { pull(format!("Invalid conversion from {}", self.ty)) }
    fn invalid_attribute(&self, exception: &[u16]) -> io::Result<io::Error> {
        let mut message: Vec<_> = "Invalid attribute ".encode_utf16().collect();
        append(&mut message, self.name.as_deref().map(Vec::as_slice).unwrap_or(&[110,117,108,108]))?;
        append(&mut message, &[58,32])?;
        append(&mut message, exception)?;
        Ok(error(ParserFailure::XmlPullParser(message)))
    }
    #[cfg(not(target_os="android"))]
    fn invalid_number(&self, message: &[u16]) -> io::Result<io::Error> {
        let mut text: Vec<_> = "java.lang.NumberFormatException: ".encode_utf16().collect();
        append(&mut text, message)?;
        self.invalid_attribute(&text)
    }
    /// Original getValueInt / getValueIntHex; only the string branch uses radix.
    pub fn get_value_int(&self, radix: i32) -> io::Result<i32> {
        match self.ty {
            TYPE_INT | TYPE_INT_HEX => Ok(self.value_int),
            TYPE_STRING | TYPE_STRING_INTERNED => {
                let value = self.value_string.as_deref().map(Vec::as_slice);
                #[cfg(target_os="android")]
                { self.catch_conversion(native_core_oj::native_integer_sdk_owner::parse_int_radix(value, radix)) }
                #[cfg(not(target_os="android"))]
                { value.and_then(|value| native_decimal_parse::i32_radix_from_utf16(value, radix))
                    .ok_or_else(|| self.invalid_number(&number_message(value, radix))
                        .unwrap_or_else(|failure| failure)) }
            }
            _ => Err(self.invalid_conversion()),
        }
    }
    /// Original Long.parseLong and its exact shared UTF-16 failure message.
    pub fn get_value_long(&self, radix: i32) -> io::Result<i64> {
        match self.ty {
            TYPE_LONG | TYPE_LONG_HEX => Ok(self.value_long),
            TYPE_STRING | TYPE_STRING_INTERNED => {
                #[cfg(target_os="android")]
                { self.catch_conversion(native_core_oj::native_long_sdk_owner::parse_long_radix(
                    self.value_string.as_deref().map(Vec::as_slice), radix)) }
                #[cfg(not(target_os="android"))]
                { native_long_client::parse_radix(self.value_string.as_deref().map(Vec::as_slice), radix)
                    .map_err(|failure| match failure {
                        native_long_client::ParseLongError::NumberFormat(message) =>
                            self.invalid_number(&message).unwrap_or_else(|failure| failure),
                        native_long_client::ParseLongError::Allocation => error(ParserFailure::OutOfMemory),
                    }) }
            }
            _ => Err(self.invalid_conversion()),
        }
    }
    /// Original boolean conversion, including nullable-string false comparisons.
    pub fn get_value_boolean(&self) -> io::Result<bool> {
        match self.ty {
            TYPE_BOOLEAN_TRUE => Ok(true), TYPE_BOOLEAN_FALSE => Ok(false),
            TYPE_STRING | TYPE_STRING_INTERNED => {
                let value = self.value_string.as_deref().map(Vec::as_slice);
                if eq_ignore_case(value, "true") { return Ok(true); }
                if eq_ignore_case(value, "false") { return Ok(false); }
                Err(self.invalid_attribute(value.unwrap_or(&[110,117,108,108]))?)
            }
            _ => Err(self.invalid_conversion()),
        }
    }
    /// Original hex-string branch catches Exception, not allocation Error.
    pub fn get_value_bytes_hex(&self) -> io::Result<Option<ByteArray>> {
        match self.ty {
            TYPE_NULL => Ok(None),
            TYPE_BYTES_HEX | TYPE_BYTES_BASE64 => Ok(self.value_bytes.clone()),
            TYPE_STRING | TYPE_STRING_INTERNED => {
                match hex_string_to_bytes(self.value_string.as_deref().map(Vec::as_slice)) {
                    Ok(value) => ByteArray::from_vec(value).map(Some).map_err(|_| error(ParserFailure::OutOfMemory)),
                    Err(failure) if !matches!(parser_failure(&failure), Some(ParserFailure::OutOfMemory)) =>
                        Err(self.invalid_attribute(&failure_to_string(&failure))?),
                    Err(failure) => Err(failure),
                }
            }
            _ => Err(self.invalid_conversion()),
        }
    }
    #[cfg(target_os="android")]
    fn catch_conversion<T>(&self, result: Result<T, native_handler_runtime::CallbackFailure>) -> io::Result<T> {
        result.map_err(|failure| {
            if native_throwable_sdk::is_exception(&failure) {
                match native_throwable_sdk::callback_failure_to_string(&failure) {
                    Ok(message) => self.invalid_attribute(&message).unwrap_or_else(|failure| failure),
                    Err(failure) => io::Error::new(io::ErrorKind::Other, failure),
                }
            } else { io::Error::new(io::ErrorKind::Other, failure) }
        })
    }
    /// Original Android Base64.NO_WRAP conversion; the engine stays in its
    /// Framework Base64 owner, and never gets copied into modules-utils.
    #[cfg(target_os="android")]
    pub fn get_value_bytes_base64(&self) -> io::Result<Option<ByteArray>> {
        match self.ty {
            TYPE_NULL => Ok(None),
            TYPE_BYTES_HEX | TYPE_BYTES_BASE64 => Ok(self.value_bytes.clone()),
            TYPE_STRING | TYPE_STRING_INTERNED => {
                let bytes = self.catch_conversion(native_android_util_base64::decode_utf16(
                    self.value_string.as_deref().map(Vec::as_slice), native_android_util_base64::NO_WRAP))?;
                Ok(Some(bytes.storage().clone()))
            }
            _ => Err(self.invalid_conversion()),
        }
    }
    /// Original Float.parseFloat, preserving its shared Core exception.
    #[cfg(target_os="android")]
    pub fn get_value_float(&self) -> io::Result<f32> {
        match self.ty {
            TYPE_FLOAT => Ok(self.value_float),
            TYPE_STRING | TYPE_STRING_INTERNED => self.catch_conversion(
                native_core_oj::native_float_parse_sdk_owner::parse_float(self.value_string.as_deref().map(Vec::as_slice))),
            _ => Err(self.invalid_conversion()),
        }
    }
    /// Original Double.parseDouble, preserving its shared Core exception.
    #[cfg(target_os="android")]
    pub fn get_value_double(&self) -> io::Result<f64> {
        match self.ty {
            TYPE_DOUBLE => Ok(self.value_double),
            TYPE_STRING | TYPE_STRING_INTERNED => self.catch_conversion(
                native_core_oj::native_float_parse_sdk_owner::parse_double(self.value_string.as_deref().map(Vec::as_slice))),
            _ => Err(self.invalid_conversion()),
        }
    }
    /// Original getValueString; no scalar-UTF-8 narrowing, host codec substitute,
    /// cached presentation, or widening of numeric types is introduced.
    #[cfg(target_os="android")]
    pub fn get_value_string(&self) -> io::Result<Option<SharedString>> {
        let text = match self.ty {
            TYPE_NULL => return Ok(None),
            TYPE_STRING | TYPE_STRING_INTERNED => return Ok(self.value_string.clone()),
            TYPE_BYTES_HEX => {
                let value = self.value_bytes.as_ref().ok_or_else(|| error(ParserFailure::NullPointer))?;
                value.with_bytes(|bytes| bytes_to_hex_string(Some(bytes)))?
            },
            TYPE_BYTES_BASE64 => {
                let value = self.value_bytes.as_ref().ok_or_else(|| error(ParserFailure::NullPointer))?;
                let bytes = native_android_util_base64::ByteArray::from_storage(value.clone());
                return native_android_util_base64::encode_to_string(Some(&bytes), native_android_util_base64::NO_WRAP)
                    .map(Some).map_err(|failure| io::Error::new(io::ErrorKind::Other, failure));
            }
            TYPE_INT => native_core_oj::native_integer_sdk_owner::decimal_string(self.value_int)
                .map_err(|failure| io::Error::new(io::ErrorKind::Other, failure))?,
            TYPE_LONG => native_core_oj::native_long_sdk_owner::decimal_string(self.value_long)
                .map_err(|failure| io::Error::new(io::ErrorKind::Other, failure))?,
            TYPE_INT_HEX => signed_hex(self.value_int as i64).encode_utf16().collect(),
            TYPE_LONG_HEX => signed_hex(self.value_long).encode_utf16().collect(),
            TYPE_FLOAT => native_core_oj::native_floating_decimal::float_to_string(self.value_float.to_bits()).encode_utf16().collect(),
            TYPE_DOUBLE => native_core_oj::native_floating_decimal::double_to_string(self.value_double.to_bits()).encode_utf16().collect(),
            TYPE_BOOLEAN_TRUE => "true".encode_utf16().collect(),
            TYPE_BOOLEAN_FALSE => "false".encode_utf16().collect(),
            _ => return Ok(None),
        };
        Ok(Some(Arc::new(text)))
    }
}
#[cfg(target_os="android")]
fn signed_hex(value: i64) -> String {
    if value < 0 { format!("-{:x}", value.unsigned_abs()) } else { format!("{value:x}") }
}
fn eq_ignore_case(value: Option<&[u16]>, expected: &str) -> bool {
    value.is_some_and(|value| value.len() == expected.len() && value.iter().zip(expected.bytes())
        .all(|(&unit, expected)| native_character_client::lower_char(native_character_client::upper(unit as i32) as u16) == expected as u16))
}

/// input / member / original FastDataInput and same stream or external borrow /
/// replacement setInput or parser end; no virtual close is invoked. An owned
/// Native stream retires deterministically at that boundary; an external borrow
/// remains the caller's stream. EOF/END_DOCUMENT do not detach either form.
/// codec / member / original obtainFastDataInput override selection / parser end.
/// current_name/current_text / member / decoded UTF-16 aliases / original token
/// assignments, setInput or parser end. Failed reads retain preceding assignments.
/// attributes / member / original reusable attribute slots and byte/string aliases /
/// reset of active references, setInput or parser end. No parser monitor or execution thread is added.
pub struct BinaryXmlPullParser<R, C = ModifiedUtf8> {
    input: Option<FastDataInput<R, C>>,
    codec: C,
    current_token: u8,
    current_depth: i32,
    current_name: Option<SharedString>,
    current_text: Option<SharedString>,
    attribute_count: usize,
    attributes: Option<Vec<Attribute>>,
}
impl<R: native_fast_data::Input> Default for BinaryXmlPullParser<R> { fn default() -> Self { Self::new() } }
impl<R: native_fast_data::Input> BinaryXmlPullParser<R> {
    /// Original implicit constructor before setInput.
    pub fn new() -> Self { Self::with_codec(ModifiedUtf8) }
}
macro_rules! attribute_getter {
    ($name:ident, $ret:ty, $body:ident $(, $arg:expr)?) => {
        /// Original indexed getter, checking backing array bounds, not active count.
        pub fn $name(&self, index: i32) -> io::Result<$ret> { self.attribute(index)?.$body($($arg)?) }
    };
}
impl<R: native_fast_data::Input, C: UtfCodec + Clone> BinaryXmlPullParser<R, C> {
    /// Original protected obtainFastDataInput selection, without a subclass DSO.
    pub fn with_codec(codec: C) -> Self {
        Self { input: None, codec, current_token: START_DOCUMENT, current_depth: 0,
            current_name: None, current_text: None, attribute_count: 0, attributes: None }
    }
    fn input(&mut self) -> io::Result<&mut FastDataInput<R,C>> {
        self.input.as_mut().ok_or_else(|| error(ParserFailure::NullPointer))
    }
    /// Encoding check precedes release. Replacement resets state before magic
    /// and eager optional START_DOCUMENT; failure retains that partial state.
    pub fn set_input(&mut self, input: Option<R>, requested_encoding: Option<&[u16]>) -> io::Result<()> {
        encoding(requested_encoding)?;
        if let Some(previous) = &mut self.input { previous.release(); }
        self.input = None;
        let input = input.ok_or_else(|| error(ParserFailure::NullPointer))?;
        self.input = Some(FastDataInput::with_codec(input, DEFAULT_BUFFER_SIZE, self.codec.clone())?);
        self.current_token = START_DOCUMENT;
        self.current_depth = 0;
        self.current_name = None;
        self.current_text = None;
        self.attribute_count = 0;
        let mut attributes = Vec::new();
        attributes.try_reserve_exact(8).map_err(|_| error(ParserFailure::OutOfMemory))?;
        attributes.resize_with(8, Attribute::default);
        self.attributes = Some(attributes);
        (|| {
            let magic = ByteArray::new(4).map_err(|_| error(ParserFailure::OutOfMemory))?;
            self.input()?.read_fully(&magic)?;
            if !magic.content_equals(&super::protocol_magic()?) {
                let message = String::from_utf16(&magic.with_bytes(|bytes| bytes_to_hex_string(Some(bytes)))?).expect("hex ASCII");
                return Err(unexpected(format!("Unexpected magic {message}")));
            }
            if self.peek_next_external_token()? == START_DOCUMENT { self.consume_token()?; }
            Ok(())
        })().map_err(catch_io)
    }
    /// Reader input is always unsupported, before inspecting the reader.
    pub fn set_input_reader<T>(&mut self, _reader: Option<T>) -> io::Result<()> { Err(super::error(super::Failure::Unsupported)) }
    fn peek_next_token(&mut self) -> io::Result<u8> { self.input()?.peek_byte().map(|event| event as u8 & 15) }
    fn peek_next_external_token(&mut self) -> io::Result<u8> {
        loop { let token = self.peek_next_token()?;
            if token == ATTRIBUTE { self.consume_token()?; } else { return Ok(token); }
        }
    }
    fn obtain_attribute(&mut self) -> io::Result<usize> {
        let attributes = self.attributes.as_mut().ok_or_else(|| error(ParserFailure::NullPointer))?;
        if self.attribute_count == attributes.len() {
            let after = attributes.len() + (attributes.len() >> 1);
            attributes.try_reserve_exact(after - attributes.len()).map_err(|_| error(ParserFailure::OutOfMemory))?;
            attributes.resize_with(after, Attribute::default);
        }
        let index = self.attribute_count;
        self.attribute_count += 1;
        Ok(index)
    }
    fn reset_attributes(&mut self) {
        if let Some(attributes) = &mut self.attributes {
            for attribute in &mut attributes[..self.attribute_count] { attribute.reset(); }
        }
        self.attribute_count = 0;
    }
    fn consume_token(&mut self) -> io::Result<()> {
        let event = self.input()?.read_byte()? as u8;
        let token = event & 15;
        let ty = event & 240;
        match token {
            ATTRIBUTE => {
                let index = self.obtain_attribute()?;
                let Self { input, attributes, .. } = self;
                let input = input.as_mut().expect("consume token input");
                let attribute = &mut attributes.as_mut().expect("obtain attribute array")[index];
                attribute.name = input.read_interned_utf()?;
                attribute.ty = ty;
                match ty {
                    TYPE_NULL | TYPE_BOOLEAN_TRUE | TYPE_BOOLEAN_FALSE => {},
                    TYPE_STRING => attribute.value_string = Some(input.read_utf()?),
                    TYPE_STRING_INTERNED => attribute.value_string = input.read_interned_utf()?,
                    TYPE_BYTES_HEX | TYPE_BYTES_BASE64 => {
                        let length = input.read_unsigned_short()? as usize;
                        let bytes = ByteArray::new(length as i32).map_err(|_| error(ParserFailure::OutOfMemory))?;
                        input.read_fully(&bytes)?;
                        attribute.value_bytes = Some(bytes);
                    }
                    TYPE_INT | TYPE_INT_HEX => attribute.value_int = input.read_int()?,
                    TYPE_LONG | TYPE_LONG_HEX => attribute.value_long = input.read_long()?,
                    TYPE_FLOAT => attribute.value_float = input.read_float()?,
                    TYPE_DOUBLE => attribute.value_double = input.read_double()?,
                    _ => return Err(unexpected(format!("Unexpected data type {ty}"))),
                }
            }
            START_DOCUMENT | END_DOCUMENT => {
                self.current_name = None; self.current_text = None;
                if self.attribute_count > 0 { self.reset_attributes(); }
            }
            START_TAG | END_TAG => {
                self.current_name = self.input()?.read_interned_utf()?;
                self.current_text = None;
                if self.attribute_count > 0 { self.reset_attributes(); }
            }
            TEXT | CDSECT | PROCESSING_INSTRUCTION | COMMENT | DOCDECL | IGNORABLE_WHITESPACE => {
                self.current_name = None;
                self.current_text = Some(self.input()?.read_utf()?);
                if self.attribute_count > 0 { self.reset_attributes(); }
            }
            ENTITY_REF => {
                self.current_name = Some(self.input()?.read_utf()?);
                self.current_text = Some(resolve_entity(self.current_name.as_deref().map(Vec::as_slice))?);
                if self.attribute_count > 0 { self.reset_attributes(); }
            }
            _ => return Err(unexpected(format!("Unknown token {token} with type {ty}"))),
        }
        Ok(())
    }
    /// Original nextToken. The post-START_TAG attribute peek is deliberately
    /// outside EOFException's catch, and current_token commits only after it.
    pub fn next_token(&mut self) -> io::Result<u8> {
        if self.current_token == END_TAG { self.current_depth = self.current_depth.wrapping_sub(1); }
        let token = match (|| { let token = self.peek_next_external_token()?; self.consume_token()?; Ok(token) })() {
            Err(failure) if is_parser_eof(&failure) => END_DOCUMENT,
            result => result?,
        };
        if token == START_TAG {
            self.peek_next_external_token()?;
            self.current_depth = self.current_depth.wrapping_add(1);
        }
        self.current_token = token;
        Ok(token)
    }
    /// Original next: only TEXT starts concatenation; CDATA/entity/whitespace
    /// by themselves are skipped. Adjacent comments/PI are consumed quietly.
    pub fn next(&mut self) -> io::Result<u8> {
        loop {
            match self.next_token()? {
                token @ (START_TAG | END_TAG | END_DOCUMENT) => return Ok(token),
                TEXT => {
                    self.consume_additional_text()?;
                    if self.current_text.as_ref().is_some_and(|text| !text.is_empty()) { return Ok(TEXT); }
                }
                _ => {},
            }
        }
    }
    fn consume_additional_text(&mut self) -> io::Result<()> {
        let mut combined = self.current_text.clone();
        loop {
            match self.peek_next_external_token()? {
                COMMENT | PROCESSING_INSTRUCTION => self.consume_token()?,
                TEXT | CDSECT | ENTITY_REF => {
                    self.consume_token()?;
                    let mut value = copy(combined.as_deref().map(Vec::as_slice).unwrap_or(&[110,117,108,108]))?;
                    append(&mut value, self.current_text.as_deref().map(Vec::as_slice).unwrap_or(&[110,117,108,108]))?;
                    combined = Some(Arc::new(value));
                }
                _ => {
                    self.current_token = TEXT; self.current_name = None; self.current_text = combined;
                    return Ok(());
                }
            }
        }
    }
    /// Original require compares both name values, including null; namespace
    /// validation occurs before the token/name check.
    pub fn require(&self, ty: i32, ns: Option<&[u16]>, name: Option<&[u16]>) -> io::Result<()> {
        namespace(ns)?;
        if self.current_token as i32 != ty || self.current_name.as_deref().map(Vec::as_slice) != name {
            return Err(pull(self.get_position_description()));
        }
        Ok(())
    }
    /// Original START_TAG → next → optional text → next → END_TAG sequence.
    pub fn next_text(&mut self) -> io::Result<Option<SharedString>> {
        if self.current_token != START_TAG { return Err(pull(self.get_position_description())); }
        match self.next()? {
            TEXT => { let result = self.current_text.clone();
                if self.next()? != END_TAG { return Err(pull(self.get_position_description())); }
                Ok(result) }
            END_TAG => Ok(Some(units(""))),
            _ => Err(pull(self.get_position_description())),
        }
    }
    /// Original nextTag skips one whitespace TEXT result before requiring a tag.
    pub fn next_tag(&mut self) -> io::Result<u8> {
        let mut token = self.next()?;
        if token == TEXT && self.is_whitespace()? { token = self.next()?; }
        if token != START_TAG && token != END_TAG { return Err(pull(self.get_position_description())); }
        Ok(token)
    }
    /// First matching attribute; detached internal attributes remain observable.
    pub fn get_attribute_index(&self, ns: Option<&[u16]>, name: Option<&[u16]>) -> io::Result<i32> {
        namespace(ns)?;
        for (index, attribute) in self.active_attributes().iter().enumerate() {
            if attribute.name.as_deref().map(Vec::as_slice) == name { return Ok(index as i32); }
        }
        Ok(-1)
    }
    /// Active slots in original order, including duplicate/null names.
    pub fn active_attributes(&self) -> &[Attribute] {
        self.attributes.as_ref().map_or(&[], |attributes| &attributes[..self.attribute_count])
    }
    fn attribute(&self, index: i32) -> io::Result<&Attribute> {
        let attributes = self.attributes.as_ref().ok_or_else(|| error(ParserFailure::NullPointer))?;
        attributes.get(index as usize).ok_or_else(|| error(ParserFailure::ArrayBounds { length: attributes.len(), index }))
    }
    /// Original indexed name getter, also accepting inactive backing slots.
    pub fn get_attribute_name(&self, index: i32) -> io::Result<Option<SharedString>> { Ok(self.attribute(index)?.name.clone()) }
    attribute_getter!(get_attribute_bytes_hex, Option<ByteArray>, get_value_bytes_hex);
    attribute_getter!(get_attribute_int, i32, get_value_int, 10);
    attribute_getter!(get_attribute_int_hex, i32, get_value_int, 16);
    attribute_getter!(get_attribute_long, i64, get_value_long, 10);
    attribute_getter!(get_attribute_long_hex, i64, get_value_long, 16);
    attribute_getter!(get_attribute_boolean, bool, get_value_boolean);
    #[cfg(target_os="android")]
    attribute_getter!(get_attribute_bytes_base64, Option<ByteArray>, get_value_bytes_base64);
    #[cfg(target_os="android")]
    attribute_getter!(get_attribute_float, f32, get_value_float);
    #[cfg(target_os="android")]
    attribute_getter!(get_attribute_double, f64, get_value_double);
    #[cfg(target_os="android")]
    attribute_getter!(get_attribute_value, Option<SharedString>, get_value_string);
    /// Original nullable namespace/name overload.
    #[cfg(target_os="android")]
    pub fn get_attribute_value_by_name(&self, ns: Option<&[u16]>, name: Option<&[u16]>) -> io::Result<Option<SharedString>> {
        let index = self.get_attribute_index(ns, name)?;
        if index == -1 { Ok(None) } else { self.get_attribute_value(index) }
    }
    /// Same nullable current text alias; callers may retain it past nextToken.
    pub fn get_text(&self) -> Option<SharedString> { self.current_text.clone() }
    /// toCharArray allocation precedes holder[0] and holder[1] writes.
    pub fn get_text_characters(&self, holder: Option<&mut [i32]>) -> io::Result<Vec<u16>> {
        let text = self.current_text.as_ref().ok_or_else(|| error(ParserFailure::NullPointer))?;
        let chars = copy(text)?;
        let holder = holder.ok_or_else(|| error(ParserFailure::NullPointer))?;
        let length = holder.len();
        *holder.get_mut(0).ok_or_else(|| error(ParserFailure::ArrayBounds { length, index: 0 }))? = 0;
        *holder.get_mut(1).ok_or_else(|| error(ParserFailure::ArrayBounds { length, index: 1 }))? = chars.len() as i32;
        Ok(chars)
    }
    /// Fixed UTF-8 encoding, before or after setInput.
    pub fn get_input_encoding(&self) -> &'static str { "UTF-8" }
    /// Signed depth, including AOSP's unchecked negative-depth arithmetic.
    pub fn get_depth(&self) -> i32 { self.current_depth }
    /// Original diagnostic uses only current token and depth.
    pub fn get_position_description(&self) -> String { format!("Token {} at depth {}", self.current_token, self.current_depth) }
    /// Binary XML has no source lines.
    pub fn get_line_number(&self) -> i32 { -1 }
    /// Binary XML has no source columns.
    pub fn get_column_number(&self) -> i32 { -1 }
    /// TextUtils.isGraphic's exact Character category test over code points.
    pub fn is_whitespace(&self) -> io::Result<bool> {
        match self.current_token {
            IGNORABLE_WHITESPACE => Ok(true),
            TEXT | CDSECT => {
                let text = self.current_text.as_ref().ok_or_else(|| error(ParserFailure::NullPointer))?;
                for code_point in char::decode_utf16(text.iter().copied()) {
                    let cp = match code_point { Ok(cp) => cp as i32, Err(unit) => i32::from(unit.unpaired_surrogate()) };
                    if !matches!(native_character_client::get_type(cp), 0 | 12..=16 | 19) { return Ok(false); }
                }
                Ok(true)
            }
            _ => Err(pull(format!("Not applicable for token {}", self.current_token))),
        }
    }
    /// Empty namespace only for tag tokens, null for every other token.
    pub fn get_namespace(&self) -> Option<&'static [u16]> {
        if self.current_token == START_TAG || self.current_token == END_TAG { Some(&[]) } else { None }
    }
    /// Original nullable name alias, including entity-reference names.
    pub fn get_name(&self) -> Option<SharedString> { self.current_name.clone() }
    /// Prefixes are unsupported and always absent.
    pub fn get_prefix(&self) -> Option<&'static [u16]> { None }
    /// This original peek may consume internal attributes. Only IOException is
    /// wrapped in XmlPullParserException; current token remains unchanged.
    pub fn is_empty_element_tag(&mut self) -> io::Result<bool> {
        if self.current_token != START_TAG { return Err(pull("Not at START_TAG")); }
        self.peek_next_external_token().map(|token| token == END_TAG).map_err(catch_io)
    }
    /// Actual active pool count, independent of current token.
    pub fn get_attribute_count(&self) -> i32 { self.attribute_count as i32 }
    /// This constant getter does not inspect the index.
    pub fn get_attribute_namespace(&self, _index: i32) -> &'static [u16] { &[] }
    /// This constant getter does not inspect the index.
    pub fn get_attribute_prefix(&self, _index: i32) -> Option<&'static [u16]> { None }
    /// This constant getter does not inspect the index.
    pub fn get_attribute_type(&self, _index: i32) -> &'static str { "CDATA" }
    /// This constant getter does not inspect the index.
    pub fn is_attribute_default(&self, _index: i32) -> bool { false }
    /// No implicit EOF/end state exists outside this original token.
    pub fn get_event_type(&self) -> u8 { self.current_token }
    /// Namespace stacks are unsupported.
    pub fn get_namespace_count(&self, _depth: i32) -> i32 { 0 }
    /// Namespace prefix lookup is unsupported.
    pub fn get_namespace_prefix(&self, _position: i32) -> io::Result<Option<SharedString>> { Err(super::error(super::Failure::Unsupported)) }
    /// Namespace URI lookup is unsupported.
    pub fn get_namespace_uri(&self, _position: i32) -> io::Result<Option<SharedString>> { Err(super::error(super::Failure::Unsupported)) }
    /// Namespace-by-prefix lookup is unsupported.
    pub fn get_namespace_for_prefix(&self, _prefix: Option<&[u16]>) -> io::Result<Option<SharedString>> { Err(super::error(super::Failure::Unsupported)) }
    /// Custom entity declarations are unsupported.
    pub fn define_entity_replacement_text(&mut self, _name: Option<&[u16]>, _text: Option<&[u16]>) -> io::Result<()> { Err(super::error(super::Failure::Unsupported)) }
    /// All feature setters are unsupported.
    pub fn set_feature(&mut self, _name: Option<&[u16]>, _value: bool) -> io::Result<()> { Err(super::error(super::Failure::Unsupported)) }
    /// All feature getters are unsupported.
    pub fn get_feature(&self, _name: Option<&[u16]>) -> io::Result<bool> { Err(super::error(super::Failure::Unsupported)) }
    /// All property setters are unsupported.
    pub fn set_property<T>(&mut self, _name: Option<&[u16]>, _value: T) -> io::Result<()> { Err(super::error(super::Failure::Unsupported)) }
    /// All property getters are unsupported.
    pub fn get_property(&self, _name: Option<&[u16]>) -> io::Result<()> { Err(super::error(super::Failure::Unsupported)) }
}

/// Original five named entities and decimal char cast. Numeric entities use
/// Integer.parseInt (not Unicode scalar parsing or hexadecimal XML syntax).
pub fn resolve_entity(entity: Option<&[u16]>) -> io::Result<SharedString> {
    let entity = entity.ok_or_else(|| error(ParserFailure::NullPointer))?;
    for (name, replacement) in [("lt", "<"), ("gt", ">"), ("amp", "&"), ("apos", "'"), ("quot", "\"")] {
        if entity.iter().copied().eq(name.encode_utf16()) { return Ok(units(replacement)); }
    }
    if entity.len() > 1 && entity[0] == b'#' as u16 {
        #[cfg(target_os="android")]
        let value = native_core_oj::native_integer_sdk_owner::parse_int(Some(&entity[1..]))
            .map_err(|failure| io::Error::new(io::ErrorKind::Other, failure))?;
        #[cfg(not(target_os="android"))]
        let value = native_decimal_parse::i32_from_utf16(&entity[1..])
            .ok_or_else(|| error(ParserFailure::NumberFormat(number_message(Some(&entity[1..]), 10))))?;
        return Ok(Arc::new(vec![value as u16]));
    }
    let mut message: Vec<_> = "Unknown entity ".encode_utf16().collect();
    append(&mut message, entity)?;
    Err(error(ParserFailure::XmlPullParser(message)))
}
/// Original lowercase hex formatter, preserving its null-array failure.
pub fn bytes_to_hex_string(value: Option<&[u8]>) -> io::Result<Vec<u16>> {
    let value = value.ok_or_else(|| error(ParserFailure::NullPointer))?;
    let mut output = Vec::new();
    output.try_reserve_exact(value.len() * 2).map_err(|_| error(ParserFailure::OutOfMemory))?;
    for byte in value {
        output.push(b"0123456789abcdef"[(byte >> 4) as usize] as u16);
        output.push(b"0123456789abcdef"[(byte & 15) as usize] as u16);
    }
    Ok(output)
}
fn to_byte(value: u16) -> io::Result<u8> {
    match value {
        48..=57 => Ok((value - 48) as u8),
        65..=70 => Ok((value - 65 + 10) as u8),
        97..=102 => Ok((value - 97 + 10) as u8),
        _ => {
            let mut message: Vec<_> = "Invalid hex char '".encode_utf16().collect();
            message.extend([value, 39]);
            Err(error(ParserFailure::IllegalArgument(message)))
        }
    }
}
/// Original even-length validation and UTF-16 char-by-char hex conversion.
pub fn hex_string_to_bytes(value: Option<&[u16]>) -> io::Result<Vec<u8>> {
    let value = value.ok_or_else(|| error(ParserFailure::NullPointer))?;
    if value.len() % 2 != 0 {
        return Err(error(ParserFailure::IllegalArgument(format!("Invalid hex length {}", value.len()).encode_utf16().collect())));
    }
    let mut output = Vec::new();
    output.try_reserve_exact(value.len() / 2).map_err(|_| error(ParserFailure::OutOfMemory))?;
    for pair in value.chunks_exact(2) { output.push((to_byte(pair[0])? << 4) | to_byte(pair[1])?); }
    Ok(output)
}
fn failure_to_string(failure: &io::Error) -> Vec<u16> {
    if let Some(ParserFailure::IllegalArgument(message)) = parser_failure(failure) {
        let mut text: Vec<_> = "java.lang.IllegalArgumentException: ".encode_utf16().collect();
        text.extend_from_slice(message);
        return text;
    }
    "java.lang.NullPointerException".encode_utf16().collect()
}
