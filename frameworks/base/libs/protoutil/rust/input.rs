// Copyright (C) 2018 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! ProtoInputStream's consumed InputStream path, and the
//! mutating ProtoUtils.currentFieldToString projection. No service-local protobuf decoder.
//! A borrowed file stream retains its owner's open/close and first-I/O-error boundary.
#![allow(missing_docs)]
#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_file_input_stream as file_stream;
#[cfg(all(target_os = "android", not(native_framework_libcore)))]
use native_file_input_stream_client as file_stream;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use std::collections::TryReserveError;
use std::io::{self, Read};
const BUFFER_SIZE: usize = 8192;
const FRESH: u8 = 1;
const PACKED: u8 = 2;
extern "C" {
    fn native_string_decode_utf8(bytes: *const i8, length: i32, output: *mut u16) -> i32;
}

fn string_utf8(bytes: &[u8]) -> Result<String> {
    let mut units = Vec::new();
    units.try_reserve_exact(bytes.len())?;
    units.resize(bytes.len(), 0);
    let count = unsafe { native_string_decode_utf8(bytes.as_ptr().cast(), bytes.len() as i32,
        units.as_mut_ptr()) };
    if count < 0 || count as usize > units.len() { return Err(Error::Bounds); }
    units.truncate(count as usize);
    Ok(String::from_utf16_lossy(&units))
}

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    Parse(String),
    WireTypeMismatch(String),
    IllegalArgument(String),
    NegativeArraySize(i32),
    Bounds,
    Allocation(TryReserveError),
}
impl Error {
    pub fn is_wire_mismatch(&self) -> bool { matches!(self, Self::WireTypeMismatch(_)) }

    /// Projects this original producer's typed throw, never its Display text.
    /// Unknown Native bounds guards remain the same owned error. Stream failures
    /// transfer their existing Throwable rather than being re-created as I/O.
    #[cfg(target_os = "android")]
    pub fn into_callback_failure(self)
        -> std::result::Result<native_handler_runtime::CallbackFailure, Self> {
        use native_handler_runtime::CallbackFailure;
        use native_throwable_sdk as throwable;
        let original = match self {
            Self::Parse(message) => throwable::runtime_exception_declared_message(
                "android.util.proto.ProtoParseException", Some(&message.to_utf16_vec())),
            // WireTypeMismatchException extends ProtoParseException; both add only
            // super(msg). Keep its concrete declaration, not the Parse display text.
            Self::WireTypeMismatch(message) => throwable::runtime_exception_declared_message(
                "android.util.proto.WireTypeMismatchException", Some(&message.to_utf16_vec())),
            Self::IllegalArgument(message) => throwable::illegal_argument_message(
                Some(&message.to_utf16_vec())),
            Self::NegativeArraySize(length) => throwable::negative_array_size_message(
                Some(&length.to_string().to_utf16_vec())),
            Self::Allocation(_) => throwable::out_of_memory_failure(),
            Self::Bounds => return Err(self),
            Self::Io(error) => {
                if let Some(original) = error.get_ref()
                    .and_then(|source| source.downcast_ref::<CallbackFailure>()) {
                    return Ok(original.clone());
                }
                if !error.get_ref().map_or(false,
                    |source| source.is::<file_stream::Error>()) {
                    return Err(Self::Io(error));
                }
                let kind = error.kind();
                let source = error.into_inner().expect("same original stream error");
                let source = *source.downcast::<file_stream::Error>()
                    .expect("selected FileInputStream error");
                return source.into_uncaught()
                    .map(|original| unsafe { CallbackFailure::from_uncaught(original) })
                    .map_err(|source| Self::Io(io::Error::new(kind, source)));
            },
        };
        Ok(original)
    }
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "{e}"),
            Self::Parse(s) => write!(f, "android.util.proto.ProtoParseException: {s}"),
            Self::WireTypeMismatch(s) => write!(f, "android.util.proto.WireTypeMismatchException: {s}"),
            Self::IllegalArgument(s) => write!(f, "java.lang.IllegalArgumentException: {s}"),
            Self::NegativeArraySize(n) => write!(f, "java.lang.NegativeArraySizeException: {n}"),
            Self::Bounds => f.write_str("java.lang.ArrayIndexOutOfBoundsException"),
            Self::Allocation(e) => write!(f, "allocation failed: {e}"),
        }
    }
}
impl std::error::Error for Error {}
impl From<TryReserveError> for Error {
    fn from(e: TryReserveError) -> Self { Self::Allocation(e) }
}
type Result<T> = std::result::Result<T, Error>;

/// The original InputStream operations used by ProtoInputStream's bounded buffer. `skip`
/// belongs to the concrete stream owner (FileInputStream uses seek, with pipe fallback).
pub trait StreamSource: Read {
    fn skip(&mut self, count: i64) -> io::Result<i64>;
}

enum Source<'a> {
    Bytes { bytes: &'a [u8], offset: usize },
    Stream(&'a mut dyn StreamSource),
}

pub struct Input<'a> {
    source: Source<'a>,
    buffer: Vec<u8>,
    offset: i32,
    discarded: i32,
    end: i32,
    field: i32,
    wire: i32,
    state: u8,
    packed_end: i32,
    tokens: Vec<u64>,
    depth: i32,
}
impl<'a> Input<'a> {
    pub fn from_stream_bytes(source: &'a [u8]) -> Result<Self> {
        let mut buffer = Vec::new();
        buffer.try_reserve_exact(BUFFER_SIZE)?;
        buffer.resize(BUFFER_SIZE, 0);
        Ok(Self { source: Source::Bytes { bytes: source, offset: 0 }, buffer,
            offset: 0, discarded: 0,
            end: 0, field: 0, wire: 0, state: 0, packed_end: 0, tokens: Vec::new(), depth: -1 })
    }
    /// Original `ProtoInputStream(InputStream)` path. The owner keeps the stream open until
    /// parsing returns, so earlier completed nested objects are visible before a later read
    /// fails and the first I/O error reaches that owner's catch boundary unchanged.
    pub fn from_stream(stream: &'a mut dyn StreamSource) -> Result<Self> {
        let mut input = Self::from_stream_bytes(&[])?;
        input.source = Source::Stream(stream);
        Ok(input)
    }
    pub fn offset(&self) -> i32 { self.offset.wrapping_add(self.discarded) }
    pub fn field_number(&self) -> i32 { self.field }
    pub fn wire_type(&self) -> i32 { if self.state & PACKED != 0 { 2 } else { self.wire } }

    fn source_read(&mut self, start: usize, count: usize) -> Result<usize> {
        let (source, buffer) = (&mut self.source, &mut self.buffer);
        match source {
            Source::Bytes { bytes, offset } => {
                let read = count.min(bytes.len() - *offset);
                buffer[start..start + read].copy_from_slice(&bytes[*offset..*offset + read]);
                *offset += read;
                Ok(read)
            }
            Source::Stream(stream) => loop {
                match stream.read(&mut buffer[start..start + count]) {
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    result => return result.map_err(Error::Io),
                }
            },
        }
    }
    fn fill_buffer(&mut self) -> Result<()> {
        if self.offset >= self.end {
            self.offset = self.offset.wrapping_sub(self.end);
            self.discarded = self.discarded.wrapping_add(self.end);
            if self.offset >= BUFFER_SIZE as i32 {
                let requested = (self.offset / BUFFER_SIZE as i32) * BUFFER_SIZE as i32;
                let skipped = match &mut self.source {
                    Source::Bytes { bytes, offset } => {
                        let skipped = (requested as usize).min(bytes.len() - *offset);
                        *offset += skipped;
                        skipped as i32
                    }
                    Source::Stream(stream) => stream.skip(i64::from(requested))
                        .map_err(Error::Io)? as i32,
                };
                self.discarded = self.discarded.wrapping_add(skipped);
                self.offset = self.offset.wrapping_sub(skipped);
            }
            let count = self.source_read(0, BUFFER_SIZE)?;
            if count == 0 { self.end = -1; } else {
                self.end = count as i32;
            }
        }
        Ok(())
    }
    fn inc_offset(&mut self, n: i32) -> Result<()> {
        self.offset = self.offset.wrapping_add(n);
        if self.depth >= 0 && self.offset() > self.tokens[self.depth as usize] as i32 {
            return Err(self.parse(format!("Unexpectedly reached end of embedded object.  {}",
                token_string(self.tokens[self.depth as usize]))));
        }
        Ok(())
    }
    pub fn next_field(&mut self) -> Result<i32> {
        if self.state & FRESH != 0 { self.skip()?; self.state &= !FRESH; }
        if self.state & PACKED != 0 {
            if self.offset() < self.packed_end { self.state |= FRESH; return Ok(self.field); }
            if self.offset() == self.packed_end { self.state &= !PACKED; } else {
                return Err(self.parse(format!("Unexpectedly reached end of packed field at offset 0x{:x}", self.packed_end)));
            }
        }
        if self.depth >= 0 && self.offset() == self.tokens[self.depth as usize] as i32 {
            self.field = -1;
        } else {
            self.fill_buffer()?;
            if self.offset >= self.end { self.field = -1; } else {
                let tag = self.varint()? as u32;
                self.field = (tag >> 3) as i32;
                self.wire = (tag & 7) as i32;
                self.state |= FRESH;
            }
        }
        Ok(self.field)
    }
    fn fresh(&self, field: i32) -> Result<()> {
        if self.state & FRESH == 0 {
            return Err(self.parse(format!("Attempting to read already read field at offset 0x{:x}", self.offset())));
        }
        if field != self.field {
            return Err(Error::IllegalArgument(format!("Requested field {field} does not match current field {}{}", self.field, self.debug_data())));
        }
        Ok(())
    }
    fn assert_wire(&self, wire: i32) -> Result<()> {
        if self.wire != wire {
            return Err(Error::WireTypeMismatch(format!("Current wire type {} does not match expected wire type {} at offset 0x{:x}{}",
                wire_name(self.wire), wire_name(wire), self.offset(), self.debug_data())));
        }
        Ok(())
    }
    fn packed(&mut self, wire: i32) -> Result<()> {
        if self.wire == 2 {
            let length = self.varint()? as i32;
            self.packed_end = self.offset().wrapping_add(length);
            self.state |= PACKED;
            let alignment = match wire { 1 => 8, 5 => 4, _ => 1 };
            if length % alignment != 0 {
                return Err(Error::IllegalArgument(format!("Packed length {length} is not aligned for fixed{}{}", alignment * 8, self.debug_data())));
            }
            self.wire = wire;
        }
        Ok(())
    }
    pub fn read_int(&mut self, field: i32) -> Result<i32> { Ok(self.read_long(field)? as i32) }
    /// ProtoInputStream.readFloat consumes the original fixed32 wire value, including
    /// signed zero and NaN payloads rather than converting it through a decimal value.
    pub fn read_float(&mut self, field: i32) -> Result<f32> {
        Ok(f32::from_bits(self.read_fixed(field, 4)? as u32))
    }
    /// ProtoInputStream.readBoolean: a bool is true for any nonzero varint, including packed
    /// input; field/wire/fresh-state checks are the same as the original varint read path.
    pub fn read_boolean(&mut self, field: i32) -> Result<bool> {
        self.fresh(field)?; self.packed(0)?; self.assert_wire(0)?;
        let value = self.varint()? != 0;
        self.state &= !FRESH;
        Ok(value)
    }
    pub fn read_long(&mut self, field: i32) -> Result<i64> {
        self.fresh(field)?; self.packed(0)?; self.assert_wire(0)?;
        let value = self.varint()? as i64;
        self.state &= !FRESH;
        Ok(value)
    }
    /// ProtoInputStream.readString/readRawString, using the original shared String UTF-8
    /// replacement decoder. Preserve its buffer-compaction and short-read offset behavior.
    pub fn read_string(&mut self, field: i32) -> Result<String> {
        self.fresh(field)?;
        self.assert_wire(2)?;
        let n = self.varint()? as i32;
        self.fill_buffer()?;
        let value = if self.offset.wrapping_add(n) <= self.end {
            if n < 0 || self.offset < 0 { return Err(Error::Bounds); }
            let bytes = self.buffer.get(self.offset as usize..self.offset as usize + n as usize)
                .ok_or(Error::Bounds)?;
            let value = string_utf8(bytes)?;
            self.inc_offset(n)?;
            value
        } else if n <= BUFFER_SIZE as i32 {
            let head = self.end - self.offset;
            if head < 0 || self.offset < 0 || n < head { return Err(Error::Bounds); }
            self.buffer.copy_within(self.offset as usize..self.end as usize, 0);
            let count = self.source_read(head as usize, (n - head) as usize)?;
            self.end = head + if count == 0 && n > head { -1 } else { count as i32 };
            self.discarded = self.discarded.wrapping_add(self.offset);
            self.offset = 0;
            let value = string_utf8(&self.buffer[..n as usize])?;
            self.inc_offset(n)?;
            value
        } else {
            let mut bytes = Vec::new();
            bytes.try_reserve_exact(n as usize)?;
            bytes.resize(n as usize, 0);
            let mut pos = 0_i32;
            while self.offset.wrapping_add(n).wrapping_sub(pos) > self.end {
                let fragment = self.end - self.offset;
                if fragment > 0 {
                    bytes[pos as usize..(pos + fragment) as usize]
                        .copy_from_slice(&self.buffer[self.offset as usize..self.end as usize]);
                    self.inc_offset(fragment)?;
                    pos += fragment;
                }
                self.fill_buffer()?;
                if self.offset >= self.end {
                    return Err(self.parse(format!("Unexpectedly reached end of the InputStream at offset 0x{:x}", self.end)));
                }
            }
            let count = n - pos;
            if self.offset < 0 || count < 0 { return Err(Error::Bounds); }
            let tail = self.buffer.get(self.offset as usize..(self.offset + count) as usize)
                .ok_or(Error::Bounds)?;
            bytes[pos as usize..].copy_from_slice(tail);
            self.inc_offset(count)?;
            string_utf8(&bytes)?
        };
        self.state &= !FRESH;
        Ok(value)
    }
    fn read_fixed(&mut self, field: i32, width: i32) -> Result<u64> {
        self.fresh(field)?;
        let wire = if width == 4 { 5 } else { 1 };
        self.packed(wire)?; self.assert_wire(wire)?;
        let mut value = 0u64;
        let mut shift = 0;
        let mut left = width;
        while left > 0 {
            self.fill_buffer()?;
            let fragment = (self.end - self.offset).min(left);
            if fragment < 0 {
                return Err(self.parse(format!("Incomplete fixed{} at offset 0x{:x}", width * 8, self.offset())));
            }
            self.inc_offset(fragment)?;
            left -= fragment;
            for i in 0..fragment {
                let byte = *self.buffer.get((self.offset - fragment + i) as usize).ok_or(Error::Bounds)?;
                value |= (byte as u64) << shift;
                shift += 8;
            }
        }
        self.state &= !FRESH;
        Ok(value)
    }
    fn varint(&mut self) -> Result<u64> {
        let mut value = 0u64;
        let mut shift = 0;
        loop {
            self.fill_buffer()?;
            let fragment = self.end - self.offset;
            if fragment < 0 {
                return Err(self.parse(format!("Incomplete varint at offset 0x{:x}", self.offset())));
            }
            for i in 0..fragment {
                let b = *self.buffer.get((self.offset + i) as usize).ok_or(Error::Bounds)?;
                value |= ((b & 127) as u64) << shift;
                if b & 128 == 0 { self.inc_offset(i + 1)?; return Ok(value); }
                shift += 7;
                if shift > 63 {
                    return Err(self.parse(format!("Varint is too large at offset 0x{:x}", self.offset().wrapping_add(i))));
                }
            }
            self.inc_offset(fragment)?;
        }
    }
    pub fn start(&mut self, field: i32) -> Result<u64> {
        self.fresh(field)?; self.assert_wire(2)?;
        let size = self.varint()? as i32;
        self.depth += 1;
        // Single and repeated embedded messages use the same input token layout.
        let token = (1u64 << 60) | ((self.depth as u64 & 511) << 51)
            | ((field as u64 & 0x7ffff) << 32) | self.offset().wrapping_add(size) as u32 as u64;
        if self.depth as usize == self.tokens.len() {
            self.tokens.try_reserve(1)?; self.tokens.push(token);
        } else { self.tokens[self.depth as usize] = token; }
        if self.depth > 0 && token as i32 > self.tokens[self.depth as usize - 1] as i32 {
            return Err(self.parse(format!("Embedded Object ({}) ends after of parent Objects's ({}) end",
                token_string(token), token_string(self.tokens[self.depth as usize - 1]))));
        }
        self.state &= !FRESH;
        Ok(token)
    }
    pub fn end(&mut self, token: u64) -> Result<()> {
        let current = *self.tokens.get(self.depth as usize).ok_or(Error::Bounds)?;
        if current != token {
            return Err(self.parse(format!("end token {} does not match current message token {}", token as i64, current as i64)));
        }
        if current as i32 > self.offset() { self.inc_offset((current as i32).wrapping_sub(self.offset()))?; }
        self.depth -= 1;
        self.state &= !FRESH;
        Ok(())
    }
    pub fn skip(&mut self) -> Result<()> {
        if self.state & PACKED != 0 { self.inc_offset(self.packed_end.wrapping_sub(self.offset()))?; }
        else {
            match self.wire {
                0 => loop {
                    self.fill_buffer()?;
                    let b = *self.buffer.get(self.offset as usize).ok_or(Error::Bounds)?;
                    self.inc_offset(1)?;
                    if b & 128 == 0 { break; }
                },
                1 => self.inc_offset(8)?,
                2 => { self.fill_buffer()?; let length = self.varint()? as i32; self.inc_offset(length)?; },
                5 => self.inc_offset(4)?,
                _ => return Err(self.parse(format!("Unexpected wire type: {} at offset 0x{:x}", self.wire, self.offset))),
            }
        }
        self.state &= !FRESH;
        Ok(())
    }
    pub fn read_bytes(&mut self, field: i32) -> Result<Vec<u8>> {
        self.fresh(field)?; self.assert_wire(2)?;
        let length = self.varint()? as i32;
        if length < 0 { return Err(Error::NegativeArraySize(length)); }
        let mut result = Vec::new();
        result.try_reserve_exact(length as usize)?;
        result.resize(length as usize, 0);
        let mut pos = 0;
        while self.offset.wrapping_add(length).wrapping_sub(pos) > self.end {
            let fragment = self.end - self.offset;
            if fragment > 0 {
                result[pos as usize..(pos + fragment) as usize].copy_from_slice(
                    self.buffer.get(self.offset as usize..(self.offset + fragment) as usize).ok_or(Error::Bounds)?);
                self.inc_offset(fragment)?; pos += fragment;
            }
            self.fill_buffer()?;
            if self.offset >= self.end {
                return Err(self.parse(format!("Unexpectedly reached end of the InputStream at offset 0x{:x}", self.end)));
            }
        }
        let count = length - pos;
        result[pos as usize..].copy_from_slice(self.buffer.get(self.offset as usize..self.offset.wrapping_add(count) as usize).ok_or(Error::Bounds)?);
        self.inc_offset(count)?;
        self.state &= !FRESH;
        Ok(result)
    }
    /// This diagnostic CONSUMES values, just like ProtoUtils.currentFieldToString.
    pub fn current_field_to_string(&mut self) -> Result<String> {
        let mut text = format!("Offset : 0x{:x}\nField Number : 0x{:x}\nWire Type : ", self.offset(), self.field);
        use std::fmt::Write;
        match self.wire_type() {
            0 => { write!(text, "varint\nField Value : 0x{:x}", self.read_long(self.field)?).unwrap(); },
            1 => { write!(text, "fixed64\nField Value : 0x{:x}", self.read_fixed(self.field, 8)?).unwrap(); },
            2 => { let bytes = self.read_bytes(self.field)?;
                write!(text, "length delimited\nField Bytes : {:?}", bytes.iter().map(|b| *b as i8).collect::<Vec<_>>()).unwrap(); },
            3 => text.push_str("start group"),
            4 => text.push_str("end group"),
            5 => { write!(text, "fixed32\nField Value : 0x{:x}", self.read_fixed(self.field, 4)? as u32).unwrap(); },
            wire => { write!(text, "unknown({wire})").unwrap(); },
        }
        Ok(text)
    }
    fn parse(&self, text: String) -> Error { Error::Parse(text + &self.debug_data()) }
    fn debug_data(&self) -> String {
        // Java object identity for LongArray is a VM artifact; retain its actual token values.
        format!("\nmFieldNumber : 0x{:x}\nmWireType : 0x{:x}\nmState : 0x{:x}\nmDiscardedBytes : 0x{:x}\nmOffset : 0x{:x}\nmExpectedObjectTokenStack : {:?}\nmDepth : 0x{:x}\nmBuffer : {:?}\nmBufferSize : 0x{:x}\nmEnd : 0x{:x}",
            self.field, self.wire, self.state, self.discarded, self.offset, self.tokens,
            self.depth, self.buffer.iter().map(|b| *b as i8).collect::<Vec<_>>(), BUFFER_SIZE, self.end)
    }
}
fn token_string(token: u64) -> String {
    if token == 0 { return "Token(0)".to_owned(); }
    format!("Token(val=0x{:x} depth={} object={} tagSize={} offset={})", token,
        (token >> 51) & 511, 0x7ffff - ((token >> 32) & 0x7ffff), (token >> 61) & 7, token as i32)
}
fn wire_name(wire: i32) -> &'static str {
    match wire {
        0 => "Varint", 1 => "Fixed64", 2 => "Length Delimited", 3 => "Start Group",
        4 => "End Group", 5 => "Fixed32", _ => "null",
    }
}
