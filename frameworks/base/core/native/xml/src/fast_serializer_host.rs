// Copyright (C) 2006 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! FastXmlSerializer's original UTF-8 OutputStream element/attribute path. Charset conversion
//! remains in the shared CharsetEncoder/ICU owner. No service-specific XML encoder.
#![allow(missing_docs)]
// Android consumes the canonical CoreOj class, not a second Framework static
// encoder owner. The pre-existing standalone host serializer keeps its host rlib.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[cfg(target_os = "android")]
use native_core_oj::native_charset_encoder;
use crate::native_charset_encoder::Encoder;
use std::io::{self, Write};

const CAPACITY: usize = 32 * 1024;
const SPACES: &str = "                                                              ";

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    Allocation(std::collections::TryReserveError),
    Charset(crate::native_charset_encoder::Error),
    Coding { kind: i32, detail: i32 },
    NullAttribute,
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => e.fmt(f), Self::Allocation(e) => e.fmt(f),
            Self::Charset(error) => error.fmt(f),
            Self::Coding { kind, detail } => write!(f, "CharsetEncoder result {kind}, detail {detail}"),
            Self::NullAttribute => f.write_str("NullPointerException: null String in escapeAndAppendString"),
        }
    }
}
impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self { Self::Io(e) => Some(e), Self::Allocation(e) => Some(e), Self::Charset(e) => Some(e), _ => None }
    }
}
impl From<io::Error> for Error { fn from(e: io::Error) -> Self { Self::Io(e) } }
impl From<std::collections::TryReserveError> for Error {
    fn from(e: std::collections::TryReserveError) -> Self { Self::Allocation(e) }
}
type Result<T> = std::result::Result<T, Error>;

pub struct FastXmlSerializer<'a> {
    text: Vec<u16>, pos: usize,
    bytes: Vec<u8>, byte_pos: usize,
    encoder: Encoder,
    output: &'a mut dyn Write,
    indent: bool, in_tag: bool, nesting: i32, line_start: bool,
}
impl<'a> FastXmlSerializer<'a> {
    /// Default constructor followed by setOutput(stream, StandardCharsets.UTF_8.name()).
    pub fn utf8(output: &'a mut dyn Write) -> Result<Self> {
        let mut text = Vec::new(); text.try_reserve_exact(CAPACITY)?; text.resize(CAPACITY, 0);
        let mut bytes = Vec::new(); bytes.try_reserve_exact(CAPACITY)?; bytes.resize(CAPACITY, 0);
        let encoder = Encoder::new(c"UTF-8").map_err(Error::Charset)?;
        Ok(Self { text, pos: 0, bytes, byte_pos: 0, encoder, output, indent: false,
            in_tag: false, nesting: 0, line_start: true })
    }
    // The char and String overloads have different original buffer-full boundaries.
    fn character(&mut self, value: u16) -> Result<()> {
        if self.pos >= CAPACITY - 1 { self.flush()?; }
        self.text[self.pos] = value; self.pos += 1; Ok(())
    }
    fn units(&mut self, value: &[u16]) -> Result<()> {
        for part in value.chunks(CAPACITY) {
            if self.pos + part.len() > CAPACITY { self.flush()?; }
            self.text[self.pos..self.pos + part.len()].copy_from_slice(part);
            self.pos += part.len();
        }
        Ok(())
    }
    fn string(&mut self, value: &str) -> Result<()> { self.units(&value.to_utf16_vec()) }
    fn indent(&mut self) -> Result<()> {
        let count = self.nesting.wrapping_mul(4).min(SPACES.len() as i32);
        if count < 0 { return Err(Error::Coding { kind: 5, detail: count }); }
        self.string(&SPACES[..count as usize])
    }
    fn escaped(&mut self, value: &[u16]) -> Result<()> {
        let mut last = 0;
        for (index, &unit) in value.iter().enumerate() {
            let escape = match unit {
                0..=31 => Some(format!("&#{unit};")),
                34 => Some("&quot;".to_owned()), 38 => Some("&amp;".to_owned()),
                60 => Some("&lt;".to_owned()), 62 => Some("&gt;".to_owned()), _ => None,
            };
            if let Some(escape) = escape {
                if last < index { self.units(&value[last..index])?; }
                last = index + 1; self.string(&escape)?;
            }
        }
        if last < value.len() { self.units(&value[last..])?; }
        Ok(())
    }
    /// Original recognized setFeature ignores the supplied state and enables indentation.
    pub fn set_indent_output(&mut self, _state: bool) { self.indent = true; }
    pub fn start_document(&mut self, standalone: Option<bool>) -> Result<()> {
        self.string("<?xml version='1.0' encoding='utf-8'")?;
        if let Some(standalone) = standalone {
            self.string(if standalone { " standalone='yes'" } else { " standalone='no'" })?;
        }
        self.string(" ?>\n")?; self.line_start = true; Ok(())
    }
    pub fn start_tag(&mut self, namespace: Option<&str>, name: &str) -> Result<()> {
        if self.in_tag { self.string(">\n")?; }
        if self.indent { self.indent()?; }
        self.nesting = self.nesting.wrapping_add(1);
        self.character(b'<' as u16)?;
        if let Some(namespace) = namespace { self.string(namespace)?; self.character(b':' as u16)?; }
        self.string(name)?; self.in_tag = true; self.line_start = false; Ok(())
    }
    pub fn attribute(&mut self, namespace: Option<&str>, name: &str, value: &[u16]) -> Result<()> {
        self.attribute_optional(namespace, name, Some(value))
    }
    /// Null is rejected only after the attribute prefix was appended, as in the original
    /// escapeAndAppendString(String). Earlier buffer flush failures take precedence.
    pub fn attribute_optional(&mut self, namespace: Option<&str>, name: &str,
        value: Option<&[u16]>) -> Result<()> {
        self.character(b' ' as u16)?;
        if let Some(namespace) = namespace { self.string(namespace)?; self.character(b':' as u16)?; }
        self.string(name)?; self.string("=\"")?;
        self.escaped(value.ok_or(Error::NullAttribute)?)?;
        self.character(b'"' as u16)?; self.line_start = false; Ok(())
    }
    pub fn end_tag(&mut self, namespace: Option<&str>, name: &str) -> Result<()> {
        self.nesting = self.nesting.wrapping_sub(1);
        if self.in_tag { self.string(" />\n")?; }
        else {
            if self.indent && self.line_start { self.indent()?; }
            self.string("</")?;
            if let Some(namespace) = namespace { self.string(namespace)?; self.character(b':' as u16)?; }
            self.string(name)?; self.string(">\n")?;
        }
        self.line_start = true; self.in_tag = false; Ok(())
    }
    pub fn text(&mut self, text: &[u16]) -> Result<()> {
        if self.in_tag { self.character(b'>' as u16)?; self.in_tag = false; }
        self.escaped(text)?;
        if self.indent { self.line_start = text.last() == Some(&(b'\n' as u16)); }
        Ok(())
    }
    fn flush_bytes(&mut self) -> Result<()> {
        let count = self.byte_pos;
        if count > 0 {
            self.byte_pos = 0; // ByteBuffer.flip precedes the potentially throwing write.
            self.output.write_all(&self.bytes[..count])?;
        }
        Ok(())
    }
    pub fn flush(&mut self) -> Result<()> {
        if self.pos == 0 { return Ok(()); }
        let mut input = 0;
        loop {
            let result = match unsafe { self.encoder.encode(self.text.as_ptr(), self.pos as i32, input,
                self.bytes.as_mut_ptr(), CAPACITY as i32, self.byte_pos as i32, true) } {
                Ok(result) => result,
                Err(error) => {
                    self.byte_pos = error.result.output as usize;
                    return Err(Error::Charset(error.error));
                },
            };
            input = result.input; self.byte_pos = result.output as usize;
            match result.kind {
                0 => break,
                1 => self.flush_bytes()?,
                kind => return Err(Error::Coding { kind, detail: result.detail }),
            }
        }
        self.flush_bytes()?; self.output.flush()?; self.pos = 0; Ok(())
    }
    pub fn end_document(&mut self) -> Result<()> { self.flush() }
}
