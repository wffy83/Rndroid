// Copyright (C) 2022 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Complete original modules-utils BinaryXmlSerializer and BinaryXmlPullParser.
//! The original FastData owner buffers/encodes the same stream. No XML well-
//! formedness checks are added: AOSP accepts detached attributes, mismatched
//! end tags and documents without startDocument. No Drop performs stream I/O.

#[cfg(not(native_framework_libcore))]
extern crate self as native_binary_xml;
#[cfg(all(target_os = "android", not(native_framework_libcore)))]
use native_framework::native_byte_array_storage;
#[cfg(all(not(target_os = "android"), not(native_framework_libcore)))]
extern crate native_byte_array_storage;
#[cfg(all(target_os = "android", not(native_framework_libcore)))]
extern crate native_android_util_base64;
#[cfg(not(native_framework_libcore))]
extern crate native_fast_data;

use crate::native_fast_data::{FastDataOutput, ModifiedUtf8, SharedString, UtfCodec, DEFAULT_BUFFER_SIZE};
use std::{io::{self}, sync::Arc};

/// Constants belong to BinaryXmlSerializer in modules-utils, including those
/// imported by its paired parser. The low nibble is the XmlPull event number.
pub mod wire {
    /// Original version-zero protocol header.
    pub const PROTOCOL_MAGIC_VERSION_0: [u8; 4] = *b"ABX\0";
    /// XmlPullParser token numbers on the original ABX wire.
    pub const START_DOCUMENT: u8 = 0;
    /// End document event.
    pub const END_DOCUMENT: u8 = 1;
    /// Start tag event.
    pub const START_TAG: u8 = 2;
    /// End tag event.
    pub const END_TAG: u8 = 3;
    /// Text event.
    pub const TEXT: u8 = 4;
    /// CDATA event.
    pub const CDSECT: u8 = 5;
    /// Entity reference event.
    pub const ENTITY_REF: u8 = 6;
    /// Ignorable whitespace event.
    pub const IGNORABLE_WHITESPACE: u8 = 7;
    /// Processing instruction event.
    pub const PROCESSING_INSTRUCTION: u8 = 8;
    /// Comment event.
    pub const COMMENT: u8 = 9;
    /// Document declaration event.
    pub const DOCDECL: u8 = 10;
    /// BinaryXmlSerializer's private attribute token.
    pub const ATTRIBUTE: u8 = 15;
    /// Null payload.
    pub const TYPE_NULL: u8 = 1 << 4;
    /// String payload.
    pub const TYPE_STRING: u8 = 2 << 4;
    /// Interned string payload.
    pub const TYPE_STRING_INTERNED: u8 = 3 << 4;
    /// Hexadecimal byte array presentation.
    pub const TYPE_BYTES_HEX: u8 = 4 << 4;
    /// Base64 byte array presentation.
    pub const TYPE_BYTES_BASE64: u8 = 5 << 4;
    /// Integer payload.
    pub const TYPE_INT: u8 = 6 << 4;
    /// Hexadecimal integer presentation.
    pub const TYPE_INT_HEX: u8 = 7 << 4;
    /// Long payload.
    pub const TYPE_LONG: u8 = 8 << 4;
    /// Hexadecimal long presentation.
    pub const TYPE_LONG_HEX: u8 = 9 << 4;
    /// Float payload.
    pub const TYPE_FLOAT: u8 = 10 << 4;
    /// Double payload.
    pub const TYPE_DOUBLE: u8 = 11 << 4;
    /// Boolean true, with no payload.
    pub const TYPE_BOOLEAN_TRUE: u8 = 12 << 4;
    /// Boolean false, with no payload.
    pub const TYPE_BOOLEAN_FALSE: u8 = 13 << 4;
}
use wire::*;
/// Same original public final byte[]; callers retain/mutate this one allocation.
pub fn protocol_magic() -> io::Result<crate::native_fast_data::ByteArray> {
    // Original static byte[] constant, shared across serializer instances.
    static MAGIC: std::sync::OnceLock<crate::native_fast_data::ByteArray> = std::sync::OnceLock::new();
    if let Some(value) = MAGIC.get() { return Ok(value.clone()); }
    let value = crate::native_fast_data::ByteArray::from_vec(PROTOCOL_MAGIC_VERSION_0.to_vec())
        .map_err(|_| error(Failure::OutOfMemory))?;
    let _ = MAGIC.set(value);
    Ok(MAGIC.get().expect("protocol constant initialized").clone())
}

/// This owner's original throwing branches; stream/FastData errors are retained.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// UnsupportedOperationException, without a message.
    Unsupported,
    /// IllegalArgumentException for a nonempty namespace.
    IllegalNamespace,
    /// Dereference of an unset output, null text/array, or unset tag array.
    NullPointer,
    /// ArrayIndexOutOfBoundsException at the original tag-array access.
    ArrayBounds {
        /// Original tag-array length.
        length: usize,
        /// Signed index after the original counter arithmetic.
        index: i32,
    },
    /// StringIndexOutOfBoundsException from new String(char[], start, length).
    StringBounds {
        /// Original character-array length.
        length: usize,
        /// Requested signed region start.
        start: i32,
        /// Requested signed character count.
        count: i32,
    },
    /// Allocation failure at this owner.
    OutOfMemory,
}
impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::IllegalNamespace => f.write_str("Namespaces are not supported"),
            Self::ArrayBounds { length, index } => write!(f, "length={length}; index={index}"),
            Self::StringBounds { length, start, count } => write!(f, "length={length}; regionStart={start}; regionLength={count}"),
            _ => Ok(()),
        }
    }
}
impl std::error::Error for Failure {}
fn error(failure: Failure) -> io::Error { io::Error::new(io::ErrorKind::Other, failure) }
/// Reads only this owner's producing branch, without inferring from messages.
pub fn failure(error: &io::Error) -> Option<&Failure> {
    error.get_ref().and_then(|source| source.downcast_ref())
}
fn encoding(encoding: Option<&[u16]>) -> io::Result<()> {
    if encoding.is_some_and(|value| value.len() != 5 || !value.iter().zip(b"UTF-8")
        .all(|(&a, &b)| a == b as u16 || a == b.to_ascii_lowercase() as u16)) {
        return Err(error(Failure::Unsupported));
    }
    Ok(())
}
fn namespace(namespace: Option<&[u16]>) -> io::Result<()> {
    if namespace.is_some_and(|namespace| !namespace.is_empty()) {
        return Err(error(Failure::IllegalNamespace));
    }
    Ok(())
}
fn shared(value: Option<&[u16]>) -> io::Result<Option<SharedString>> {
    value.map(|value| {
        let mut copy = Vec::new();
        copy.try_reserve_exact(value.len()).map_err(|_| error(Failure::OutOfMemory))?;
        copy.extend_from_slice(value);
        Ok(Arc::new(copy))
    }).transpose()
}

/// out / member / same FastDataOutput and original stream or caller's borrow /
/// successful endDocument, replacement setOutput, or owner end; never close.
/// tag_names / member / original tag array, retaining popped String values /
/// overwritten slot, successful setOutput, or owner end.
/// codec / member / original obtainFastDataOutput override selection / owner end.
/// No locks, threads, process state, Binder identity or authority are introduced.
pub struct BinaryXmlSerializer<W, C = ModifiedUtf8> {
    out: Option<FastDataOutput<W, C>>,
    tag_count: i32,
    tag_names: Option<Vec<Option<SharedString>>>,
    codec: C,
}
impl<W: crate::native_fast_data::Output> Default for BinaryXmlSerializer<W> {
    fn default() -> Self { Self::new() }
}
impl<W: crate::native_fast_data::Output> BinaryXmlSerializer<W> {
    /// Original default constructor, before setOutput.
    pub fn new() -> Self { Self::with_codec(ModifiedUtf8) }
}
macro_rules! scalar_attribute {
    ($name:ident, $ty:ty, $token:expr, $write:ident) => {
        /// Original typed attribute; token and interned name precede its value.
        pub fn $name(&mut self, ns: Option<&[u16]>, name: Option<&[u16]>, value: $ty) -> io::Result<()> {
            self.attribute_name(ns, name, $token)?;
            self.output()?.$write(value)
        }
    };
}
macro_rules! text_token {
    ($name:ident, $token:expr) => {
        /// Original text-bearing event, with TYPE_NULL for a null String.
        pub fn $name(&mut self, value: Option<&[u16]>) -> io::Result<()> {
            self.write_token($token, value)
        }
    };
}
impl<W: crate::native_fast_data::Output, C: UtfCodec + Clone> BinaryXmlSerializer<W, C> {
    /// Native form of the original protected obtainFastDataOutput override.
    pub fn with_codec(codec: C) -> Self {
        Self { out: None, tag_count: 0, tag_names: None, codec }
    }
    fn output(&mut self) -> io::Result<&mut FastDataOutput<W, C>> {
        self.out.as_mut().ok_or_else(|| error(Failure::NullPointer))
    }
    /// Original setOutput: check encoding, bind, write magic, then reset tags.
    /// Replacing an unfinished stream neither flushes nor closes its old output.
    pub fn set_output(&mut self, output: W, requested_encoding: Option<&[u16]>) -> io::Result<()> {
        self.set_output_nullable(Some(output), requested_encoding)
    }
    /// Original nullable setOutput. FastData allocates its buffer before null
    /// failure, leaving the previous output intact if construction fails.
    pub fn set_output_nullable(&mut self, output: Option<W>, requested_encoding: Option<&[u16]>) -> io::Result<()> {
        encoding(requested_encoding)?;
        self.out = Some(FastDataOutput::with_optional_codec(output, DEFAULT_BUFFER_SIZE, self.codec.clone())?);
        self.output()?.write(&protocol_magic()?)?;
        self.tag_count = 0;
        let mut tags = Vec::new();
        tags.try_reserve_exact(8).map_err(|_| error(Failure::OutOfMemory))?;
        tags.resize_with(8, || None);
        self.tag_names = Some(tags);
        Ok(())
    }
    /// Writer output is unsupported, before inspecting the supplied character sink.
    pub fn set_output_writer(&mut self, _writer: Option<&mut dyn std::fmt::Write>) -> io::Result<()> {
        Err(error(Failure::Unsupported))
    }
    /// No-op when unset or after endDocument; otherwise FastDataOutput.flush.
    pub fn flush(&mut self) -> io::Result<()> {
        match self.out.as_mut() { Some(out) => out.flush(), None => Ok(()) }
    }
    /// Original encoding/standalone checks, followed by its single event byte.
    pub fn start_document(&mut self, requested_encoding: Option<&[u16]>, standalone: Option<bool>) -> io::Result<()> {
        encoding(requested_encoding)?;
        if standalone == Some(false) { return Err(error(Failure::Unsupported)); }
        self.output()?.write_byte((START_DOCUMENT | TYPE_NULL) as i32)
    }
    /// END_DOCUMENT, flush, release, clear mOut, in that order. Returns the same
    /// detached output to the Native caller; errors retain the active output.
    pub fn end_document(&mut self) -> io::Result<Option<W>> {
        self.output()?.write_byte((END_DOCUMENT | TYPE_NULL) as i32)?;
        self.flush()?;
        let output = self.output()?.release()?;
        self.out = None;
        Ok(output)
    }
    /// Original counter, including AOSP's unchecked decrement on endTag.
    pub fn get_depth(&self) -> i32 { self.tag_count }
    /// XmlPullParser.NO_NAMESPACE is the empty string.
    pub fn get_namespace(&self) -> &'static [u16] { &[] }
    /// Name at mTagCount - 1, with the original null/array-index failure.
    pub fn get_name(&self) -> io::Result<Option<&[u16]>> {
        let names = self.tag_names.as_ref().ok_or_else(|| error(Failure::NullPointer))?;
        let index = self.tag_count.wrapping_sub(1);
        let name = names.get(index as usize).ok_or_else(|| error(Failure::ArrayBounds { length: names.len(), index }))?;
        Ok(name.as_ref().map(|name| name.as_slice()))
    }
    /// Store name and increment depth before writing the event and interned UTF.
    pub fn start_tag(&mut self, ns: Option<&[u16]>, name: Option<&[u16]>) -> io::Result<()> {
        namespace(ns)?;
        let names = self.tag_names.as_mut().ok_or_else(|| error(Failure::NullPointer))?;
        if self.tag_count as usize == names.len() {
            let next = names.len() + (names.len() >> 1);
            names.try_reserve_exact(next - names.len()).map_err(|_| error(Failure::OutOfMemory))?;
            names.resize_with(next, || None);
        }
        let index = self.tag_count;
        self.tag_count = self.tag_count.wrapping_add(1);
        let array_length = names.len();
        let slot = names.get_mut(index as usize).ok_or_else(|| error(Failure::ArrayBounds { length: array_length, index }))?;
        *slot = shared(name)?;
        self.output()?.write_byte((START_TAG | TYPE_STRING_INTERNED) as i32)?;
        self.output()?.write_interned_utf(name)
    }
    /// Original decrement precedes I/O; AOSP does not match or validate names.
    pub fn end_tag(&mut self, ns: Option<&[u16]>, name: Option<&[u16]>) -> io::Result<()> {
        namespace(ns)?;
        self.tag_count = self.tag_count.wrapping_sub(1);
        self.output()?.write_byte((END_TAG | TYPE_STRING_INTERNED) as i32)?;
        self.output()?.write_interned_utf(name)
    }
    fn attribute_name(&mut self, ns: Option<&[u16]>, name: Option<&[u16]>, ty: u8) -> io::Result<()> {
        namespace(ns)?;
        self.output()?.write_byte((ATTRIBUTE | ty) as i32)?;
        self.output()?.write_interned_utf(name)
    }
    /// Original ordinary String attribute; null fails after token/name output.
    pub fn attribute(&mut self, ns: Option<&[u16]>, name: Option<&[u16]>, value: Option<&[u16]>) -> io::Result<()> {
        self.attribute_name(ns, name, TYPE_STRING)?;
        self.output()?.write_utf(value)
    }
    /// Original interned String attribute, sharing the same stream's name table.
    pub fn attribute_interned(&mut self, ns: Option<&[u16]>, name: Option<&[u16]>, value: Option<&[u16]>) -> io::Result<()> {
        self.attribute_name(ns, name, TYPE_STRING_INTERNED)?;
        self.output()?.write_interned_utf(value)
    }
    /// Native persistence round-trip of an existing TYPE_NULL attribute.
    pub fn attribute_null(&mut self, ns: Option<&[u16]>, name: Option<&[u16]>) -> io::Result<()> {
        self.attribute_name(ns, name, TYPE_NULL)
    }
    fn attribute_bytes(&mut self, ns: Option<&[u16]>, name: Option<&[u16]>, value: Option<&crate::native_fast_data::ByteArray>, ty: u8) -> io::Result<()> {
        self.attribute_name(ns, name, ty)?;
        let value = value.ok_or_else(|| error(Failure::NullPointer))?;
        // AOSP writeShort truncates length; it still writes the entire array.
        self.output()?.write_short(value.len())?;
        self.output()?.write(value)
    }
    /// Original byte array tagged for hexadecimal presentation.
    pub fn attribute_bytes_hex(&mut self, ns: Option<&[u16]>, name: Option<&[u16]>, value: Option<&crate::native_fast_data::ByteArray>) -> io::Result<()> {
        self.attribute_bytes(ns, name, value, TYPE_BYTES_HEX)
    }
    /// Original byte array tagged for base64 presentation.
    pub fn attribute_bytes_base64(&mut self, ns: Option<&[u16]>, name: Option<&[u16]>, value: Option<&crate::native_fast_data::ByteArray>) -> io::Result<()> {
        self.attribute_bytes(ns, name, value, TYPE_BYTES_BASE64)
    }
    scalar_attribute!(attribute_int, i32, TYPE_INT, write_int);
    scalar_attribute!(attribute_int_hex, i32, TYPE_INT_HEX, write_int);
    scalar_attribute!(attribute_long, i64, TYPE_LONG, write_long);
    scalar_attribute!(attribute_long_hex, i64, TYPE_LONG_HEX, write_long);
    scalar_attribute!(attribute_float, f32, TYPE_FLOAT, write_float);
    scalar_attribute!(attribute_double, f64, TYPE_DOUBLE, write_double);
    /// Original boolean attribute carries its value in the token only.
    pub fn attribute_boolean(&mut self, ns: Option<&[u16]>, name: Option<&[u16]>, value: bool) -> io::Result<()> {
        self.attribute_name(ns, name, if value { TYPE_BOOLEAN_TRUE } else { TYPE_BOOLEAN_FALSE })
    }
    fn write_token(&mut self, token: u8, text: Option<&[u16]>) -> io::Result<()> {
        self.output()?.write_byte((token | if text.is_some() { TYPE_STRING } else { TYPE_NULL }) as i32)?;
        if text.is_some() { self.output()?.write_utf(text)?; }
        Ok(())
    }
    text_token!(text, TEXT);
    text_token!(cdsect, CDSECT);
    text_token!(entity_ref, ENTITY_REF);
    text_token!(processing_instruction, PROCESSING_INSTRUCTION);
    text_token!(comment, COMMENT);
    text_token!(docdecl, DOCDECL);
    text_token!(ignorable_whitespace, IGNORABLE_WHITESPACE);
    /// Original char[] range constructor runs before writeToken touches mOut.
    pub fn text_chars(&mut self, value: Option<&[u16]>, start: i32, length: i32) -> io::Result<()> {
        let value = value.ok_or_else(|| error(Failure::NullPointer))?;
        if start < 0 || length < 0 || start as usize > value.len() || length as usize > value.len() - start as usize {
            return Err(error(Failure::StringBounds { length: value.len(), start, count: length }));
        }
        self.write_token(TEXT, Some(&value[start as usize..start as usize + length as usize]))
    }
    /// Only indent-output is quietly accepted; its value has no effect.
    pub fn set_feature(&mut self, name: Option<&[u16]>, _state: bool) -> io::Result<()> {
        if name.is_some_and(|name| name.iter().copied().eq("http://xmlpull.org/v1/doc/features.html#indent-output".encode_utf16())) { Ok(()) }
        else { Err(error(Failure::Unsupported)) }
    }
    /// All feature reads are unsupported.
    pub fn get_feature(&self, _name: Option<&[u16]>) -> io::Result<bool> { Err(error(Failure::Unsupported)) }
    /// Properties are unsupported; no Java Object representation is needed.
    pub fn set_property<T>(&mut self, _name: Option<&[u16]>, _value: T) -> io::Result<()> { Err(error(Failure::Unsupported)) }
    /// All property reads are unsupported.
    pub fn get_property(&self, _name: Option<&[u16]>) -> io::Result<()> { Err(error(Failure::Unsupported)) }
    /// All prefix writes are unsupported.
    pub fn set_prefix(&mut self, _prefix: Option<&[u16]>, _namespace: Option<&[u16]>) -> io::Result<()> { Err(error(Failure::Unsupported)) }
    /// All prefix reads are unsupported.
    pub fn get_prefix(&self, _namespace: Option<&[u16]>, _generate: bool) -> io::Result<Option<&[u16]>> { Err(error(Failure::Unsupported)) }
}

/// Complete original BinaryXmlPullParser owner.
pub mod parser;
pub use parser::{BinaryXmlPullParser, ParserFailure, parser_failure};
