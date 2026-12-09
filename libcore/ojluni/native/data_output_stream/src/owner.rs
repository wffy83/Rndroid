/*
 * Copyright (C) 2026 The Android Open Source Project
 * Copyright (c) 1994, 2004, Oracle and/or its affiliates. All rights reserved.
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
//! java.io.DataOutputStream owner for primitive writes, writeUTF and flush.
//! The original OutputStream failure is retained by the synchronous caller callback.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;

/// Original DataOutputStream counter and scratch array.
pub struct Output {
    written: i32,
    bytearr: Option<Vec<u8>>,
}
/// Failure from the destination callback or the original DataOutputStream.
pub enum WriteFailure {
    /// The caller retained its underlying stream failure.
    Stream,
    /// The modified UTF-8 payload exceeded the length prefix's range.
    Utf(String),
    /// Allocation of the reusable UTF encoding buffer failed.
    Allocation,
}
impl WriteFailure {
    /// Creates the original owner exception and its existing persistence error code.
    pub fn into_owner_failure(self) -> Option<(u32, CallbackFailure)> {
        Some(match self {
            Self::Stream => return None,
            Self::Utf(message) => {
                let units: Vec<u16> = message.to_utf16_vec();
                (9, native_throwable_sdk::utf_data_format_message(Some(&units)))
            }
            Self::Allocation => (6, native_throwable_sdk::out_of_memory_failure()),
        })
    }
}

impl Default for Output {
    fn default() -> Self {
        Self { written: 0, bytearr: None }
    }
}

impl Output {
    fn inc_count(&mut self, count: i32) {
        let next = self.written.wrapping_add(count);
        self.written = if next < 0 { i32::MAX } else { next };
    }
    /// Writes one byte through the destination's scalar write.
    pub fn write_byte(&mut self, value: u8, write: impl FnOnce(u8) -> bool) -> Result<(), WriteFailure> {
        if !write(value) {
            return Err(WriteFailure::Stream);
        }
        self.inc_count(1);
        Ok(())
    }
    /// Writes a big-endian integer through four scalar writes.
    pub fn write_int(&mut self, value: i32, mut write: impl FnMut(u8) -> bool) -> Result<(), WriteFailure> {
        // DataOutputStream.writeInt calls the underlying OutputStream.write(int) four
        // times; a later exception leaves the earlier byte prefix physically written.
        for byte in value.to_be_bytes() {
            if !write(byte) {
                return Err(WriteFailure::Stream);
            }
        }
        self.inc_count(4);
        Ok(())
    }
    /// Writes a big-endian long in one bulk write.
    pub fn write_long(&mut self, value: i64, write: impl FnOnce(&[u8]) -> bool) -> Result<(), WriteFailure> {
        let bytes = value.to_be_bytes();
        if !write(&bytes) {
            return Err(WriteFailure::Stream);
        }
        self.inc_count(8);
        Ok(())
    }
    /// Writes the modified UTF-8 length prefix and payload in one bulk write.
    pub fn write_utf(&mut self, units: &[u16], write: impl FnOnce(&[u8]) -> bool)
        -> Result<(), WriteFailure>
    {
        let length = crate::native_modified_utf8::count_bytes(units);
        if length > 65535 {
            return Err(WriteFailure::Utf(format!(
                "encoded string too long: {length} bytes"
            )));
        }
        let required = length + 2;
        if self
            .bytearr
            .as_ref()
            .map_or(true, |array| array.len() < required)
        {
            // For a DataOutputStream receiver, the original reusable array is sized to
            // (utflen * 2) + 2 and allocated before writing even the length prefix.
            let capacity = length * 2 + 2;
            let mut array = Vec::new();
            array
                .try_reserve_exact(capacity)
                .map_err(|_| WriteFailure::Allocation)?;
            array.resize(capacity, 0);
            self.bytearr = Some(array);
        }
        let array = self.bytearr.as_mut().expect("writeUTF array allocated");
        array[0] = (length >> 8) as u8;
        array[1] = length as u8;
        crate::native_modified_utf8::encode_into(units, &mut array[2..required]);
        if !write(&array[..required]) {
            return Err(WriteFailure::Stream);
        }
        self.inc_count(required as i32);
        Ok(())
    }
}
