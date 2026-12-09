/*
 * Copyright (C) 2026 The Android Open Source Project
 * Copyright (c) 1994, 2016, Oracle and/or its affiliates. All rights reserved.
 * DO NOT ALTER OR REMOVE COPYRIGHT NOTICES OR THIS FILE HEADER.
 *
 * This code is free software; you can redistribute it and/or modify it
 * under the terms of the GNU General Public License version 2 only, as
 * published by the Free Software Foundation. Oracle designates this
 * particular file as subject to the "Classpath" exception as provided
 * by Oracle in the LICENSE file that accompanied this code.
 *
 * This code is distributed in the hope that it will be useful, but WITHOUT
 * ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or
 * FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
 * version 2 for more details.
 */
//! java.io.DataInputStream owner for readFully, scalar reads and readUTF.
//! Each wrapper owns its reusable arrays, borrowing the original stream during reads.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use crate::native_modified_utf8 as modified_utf8;

/// Original DataInputStream instance and its reusable readUTF arrays.
pub struct Input {
    bytearr: Vec<u8>,
    chararr: Vec<u16>,
}
/// Failure from the source callback or the original DataInputStream.
pub enum ReadFailure {
    /// The caller retained its underlying stream failure.
    Stream,
    /// The stream ended before the current value was complete.
    Eof,
    /// The complete modified UTF-8 payload was malformed.
    Utf(String),
    /// Allocation of the scratch buffers or UTF-16 result failed.
    Allocation,
}
impl ReadFailure {
    /// Creates the original owner exception and its existing persistence error code.
    pub fn into_owner_failure(self) -> Option<(u32, CallbackFailure)> {
        Some(match self {
            Self::Stream => return None,
            Self::Eof => (1, native_throwable_sdk::eof_failure()),
            Self::Utf(message) => {
                let units: Vec<u16> = message.to_utf16_vec();
                (9, native_throwable_sdk::utf_data_format_message(Some(&units)))
            }
            Self::Allocation => (6, native_throwable_sdk::out_of_memory_failure()),
        })
    }
}

impl Input {
    /// Creates the original pair of reusable readUTF scratch arrays.
    pub fn new() -> Result<Self, ReadFailure> {
        let mut bytearr = Vec::new();
        bytearr
            .try_reserve_exact(80)
            .map_err(|_| ReadFailure::Allocation)?;
        bytearr.resize(80, 0);
        let mut chararr = Vec::new();
        chararr
            .try_reserve_exact(80)
            .map_err(|_| ReadFailure::Allocation)?;
        chararr.resize(80, 0);
        Ok(Self {
            bytearr,
            chararr,
        })
    }
    fn read_fully(target: &mut [u8], read_stream: &mut impl FnMut(&mut [u8]) -> i32)
        -> Result<(), ReadFailure>
    {
        let mut read = 0;
        while read < target.len() {
            let count = read_stream(&mut target[read..]);
            if count == -1 {
                return Err(ReadFailure::Eof);
            }
            if count < -1 || count as usize > target.len() - read {
                return Err(ReadFailure::Stream);
            }
            // DataInputStream.readFully advances by zero and retries. A zero read on a
            // nonempty buffer violates the underlying InputStream contract, but is not EOF.
            read += count as usize;
        }
        Ok(())
    }
    /// Reads one unsigned byte through the source's scalar read.
    pub fn read_byte(&mut self, read: impl FnOnce() -> i32) -> Result<u8, ReadFailure> {
        // readUnsignedByte calls InputStream.read() directly.
        match read() {
            -1 => Err(ReadFailure::Eof),
            value @ 0..=255 => Ok(value as u8),
            _ => Err(ReadFailure::Stream),
        }
    }

    /// Reads a big-endian signed integer using the source's bulk read.
    pub fn read_int(&mut self, mut read_stream: impl FnMut(&mut [u8]) -> i32) -> Result<i32, ReadFailure> {
        let mut bytes = [0u8; 4];
        Self::read_fully(&mut bytes, &mut read_stream)?;
        Ok(i32::from_be_bytes(bytes))
    }
    /// Reads a big-endian signed long using the source's bulk read.
    pub fn read_long(&mut self, mut read_stream: impl FnMut(&mut [u8]) -> i32) -> Result<i64, ReadFailure> {
        let mut bytes = [0u8; 8];
        Self::read_fully(&mut bytes, &mut read_stream)?;
        Ok(i64::from_be_bytes(bytes))
    }
    /// Consumes a length-prefixed modified UTF-8 value and returns its UTF-16 units.
    pub fn read_utf(&mut self, mut read_stream: impl FnMut(&mut [u8]) -> i32)
        -> Result<Vec<u16>, ReadFailure>
    {
        let mut length_bytes = [0u8; 2];
        Self::read_fully(&mut length_bytes, &mut read_stream)?;
        let length = u16::from_be_bytes(length_bytes) as usize;
        if length > self.bytearr.len() {
            let capacity = length * 2;
            let mut bytes = Vec::new();
            bytes
                .try_reserve_exact(capacity)
                .map_err(|_| ReadFailure::Allocation)?;
            bytes.resize(capacity, 0);
            self.bytearr = bytes;
            let mut chars = Vec::new();
            chars
                .try_reserve_exact(capacity)
                .map_err(|_| ReadFailure::Allocation)?;
            chars.resize(capacity, 0);
            self.chararr = chars;
        }
        // The entire UTF payload is consumed before malformed-byte validation.
        Self::read_fully(&mut self.bytearr[..length], &mut read_stream)?;
        let chars = modified_utf8::decode_into(&self.bytearr[..length], &mut self.chararr)
            .map_err(|error| ReadFailure::Utf(error.data_input_message()))?;
        let mut result = Vec::new();
        result
            .try_reserve_exact(chars)
            .map_err(|_| ReadFailure::Allocation)?;
        result.extend_from_slice(&self.chararr[..chars]);
        Ok(result)
    }
}
