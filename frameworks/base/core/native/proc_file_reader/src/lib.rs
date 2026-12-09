// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/util/ProcFileReader.java
//   Copyright (C) 2011 The Android Open Source Project

//! frameworks/base/core/java/com/android/internal/util/ProcFileReader.java.
use std::io::{self, Read};

/// Original failure categories; the I/O source retains any Core policy failure payload.
#[derive(Debug)]
pub enum Error {
    /// Original input/fill/rewind/close I/O failure, retaining its owned source.
    Io(io::Error),
    /// Original ProtocolException for a missing delimiter or required token.
    Protocol(&'static str),
    /// Original NumberFormatException, including the original message.
    NumberFormat(String),
}
impl std::fmt::Display for Error {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => error.fmt(out),
            Self::Protocol(message) => out.write_str(message),
            Self::NumberFormat(message) => out.write_str(message),
        }
    }
}
impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self { Self::Io(error) => Some(error), _ => None }
    }
}
impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self { Self::Io(error) }
}

/// - stream / member / original input, cursor and close duty / explicit close or last owner drop.
/// - buffer / member / fixed-capacity token window / reader drop.
/// - rewind_input, close_input / member / operations of this same owned input / reader drop.
///
/// InputStream's VM class/mark dispatch is replaced by the source's existing Rust operations:
/// a resettable source supplies its saved mark, a file supplies seek-to-zero, and None preserves
/// the original unmarkable-input failure. No stream class hierarchy or parser-specific I/O owner.
/// Locally, final Rust ownership releases the input synchronously, including constructor failure;
/// Java waited for stream finalization. Explicit close still forwards errors and keeps buffered
/// bytes, and a closed source remains owned until reader drop. The callback operations cannot
/// retain this reader or outlive it. The mutable reader is confined to the caller's original thread.
pub struct ProcFileReader<R: Read> {
    stream: R,
    buffer: Box<[u8]>,
    tail: usize,
    line_finished: bool,
    rewind_input: Option<fn(&mut R) -> io::Result<()>>,
    close_input: fn(&mut R) -> io::Result<()>,
}
impl<R: Read> ProcFileReader<R> {
    /// Constructs with the original 4096-byte window and reads the first window.
    pub fn new(stream: R, rewind: Option<fn(&mut R) -> io::Result<()>>,
        close: fn(&mut R) -> io::Result<()>) -> Result<Self, Error> {
        Self::with_buffer_size(stream, 4096, rewind, close)
    }
    /// Constructs with a fixed window. The input owner supplies close and its reset
    /// operation (already marked at this construction position), or file seek-to-zero.
    pub fn with_buffer_size(stream: R, buffer_size: usize,
        rewind: Option<fn(&mut R) -> io::Result<()>>,
        close: fn(&mut R) -> io::Result<()>) -> Result<Self, Error> {
        let mut reader = Self { stream, buffer: vec![0; buffer_size].into_boxed_slice(),
            tail: 0, line_finished: false, rewind_input: rewind, close_input: close };
        reader.fill_buf()?;
        Ok(reader)
    }
    fn fill_buf(&mut self) -> Result<usize, Error> {
        if self.tail == self.buffer.len() {
            return Err(io::Error::new(io::ErrorKind::Other,
                "attempting to fill already-full buffer").into());
        }
        let read = self.stream.read(&mut self.buffer[self.tail..])?;
        self.tail += read;
        Ok(read)
    }
    fn consume_buf(&mut self, mut count: usize) -> Result<(), Error> {
        // Delimiters are skipped only in the existing window, as in the original.
        while count < self.tail && self.buffer[count] == b' ' { count += 1; }
        self.buffer.copy_within(count..self.tail, 0);
        self.tail -= count;
        if self.tail == 0 { self.fill_buf()?; }
        Ok(())
    }
    fn next_token_index(&mut self) -> Result<Option<usize>, Error> {
        if self.line_finished { return Ok(None); }
        let mut index = 0;
        loop {
            while index < self.tail {
                match self.buffer[index] {
                    b'\n' => { self.line_finished = true; return Ok(Some(index)); },
                    b' ' => return Ok(Some(index)),
                    _ => index += 1,
                }
            }
            if self.fill_buf()? == 0 { break; }
        }
        Err(Error::Protocol("End of stream while looking for token boundary"))
    }
    /// Whether buffered bytes remain; does not perform another read.
    pub fn has_more_data(&self) -> bool { self.tail > 0 }
    /// Acknowledges an already consumed newline or skips to and consumes the next one.
    pub fn finish_line(&mut self) -> Result<(), Error> {
        if self.line_finished { self.line_finished = false; return Ok(()); }
        let mut index = 0;
        loop {
            while index < self.tail {
                if self.buffer[index] == b'\n' { return self.consume_buf(index + 1); }
                index += 1;
            }
            if self.fill_buf()? == 0 { break; }
        }
        Err(Error::Protocol("End of stream while looking for line boundary"))
    }
    /// Consumes the next required token with US-ASCII replacement decoding.
    pub fn next_string(&mut self) -> Result<String, Error> {
        let index = self.next_token_index()?.ok_or(Error::Protocol("Missing required string"))?;
        self.parse_and_consume_string(index)
    }
    /// Consumes the next required base-ten long.
    pub fn next_long(&mut self) -> Result<i64, Error> { self.next_long_stopping_at_invalid(false) }
    /// Optionally stops numeric conversion at the first non-digit, still consuming the token.
    pub fn next_long_stopping_at_invalid(&mut self, stop_at_invalid: bool) -> Result<i64, Error> {
        let index = self.next_token_index()?.ok_or(Error::Protocol("Missing required long"))?;
        self.parse_and_consume_long(index, stop_at_invalid)
    }
    /// Returns default only after the current line was already finished by a token.
    pub fn next_optional_long(&mut self, default: i64) -> Result<i64, Error> {
        match self.next_token_index()? {
            Some(index) => self.parse_and_consume_long(index, false),
            None => Ok(default),
        }
    }
    fn ascii(&self, length: usize) -> String {
        self.buffer[..length].iter().map(|&byte| if byte < 128 {
            char::from(byte) } else { '\u{fffd}' }).collect()
    }
    fn parse_and_consume_string(&mut self, index: usize) -> Result<String, Error> {
        let value = self.ascii(index);
        self.consume_buf(index + 1)?;
        Ok(value)
    }
    fn parse_and_consume_long(&mut self, index: usize, stop_at_invalid: bool) -> Result<i64, Error> {
        let negative = self.buffer[0] == b'-';
        let mut result = 0_i64;
        for offset in usize::from(negative)..index {
            let digit = i32::from(self.buffer[offset]) - i32::from(b'0');
            if !(0..=9).contains(&digit) {
                if stop_at_invalid { break; }
                return Err(self.invalid_long(index));
            }
            // Preserve Java's precise wrapping arithmetic and its next > result check,
            // including the original acceptance of a lone minus/empty token as zero.
            let next = result.wrapping_mul(10).wrapping_sub(i64::from(digit));
            if next > result { return Err(self.invalid_long(index)); }
            result = next;
        }
        self.consume_buf(index + 1)?;
        Ok(if negative { result } else { result.wrapping_neg() })
    }
    fn invalid_long(&self, index: usize) -> Error {
        Error::NumberFormat(format!("invalid long: {}", self.ascii(index)))
    }
    /// Consumes a long, then checks its signed 32-bit range.
    pub fn next_int(&mut self) -> Result<i32, Error> {
        let value = self.next_long()?;
        i32::try_from(value).map_err(|_| Error::NumberFormat(
            "parsed value larger than integer".into()))
    }
    /// Consumes one required token without decoding it.
    pub fn next_ignored(&mut self) -> Result<(), Error> {
        let index = self.next_token_index()?.ok_or(Error::Protocol("Missing required token"))?;
        self.consume_buf(index + 1)
    }
    /// Resets the source first, then discards parse state and reads a fresh window.
    pub fn rewind(&mut self) -> Result<(), Error> {
        match self.rewind_input {
            Some(rewind) => rewind(&mut self.stream)?,
            None => return Err(io::Error::new(io::ErrorKind::Other,
                "The InputStream is NOT markable").into()),
        }
        self.tail = 0;
        self.line_finished = false;
        self.fill_buf()?;
        Ok(())
    }
    /// Forwards explicit close, retaining the input and any buffered parse state.
    pub fn close(&mut self) -> Result<(), Error> { (self.close_input)(&mut self.stream).map_err(Error::Io) }
}
