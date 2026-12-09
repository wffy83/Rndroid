// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! UriCodec.decode with the caller's convertPlus, UTF_8, throwOnFailure=false. Percent flow is
//! original android.net.UriCodec; character conversion remains in Android's existing ICU.

use std::ffi::{c_char, c_void};

extern "C" {
    fn ucnv_open_android(name: *const c_char, error: *mut i32) -> *mut c_void;
    fn ucnv_close_android(converter: *mut c_void);
    fn ucnv_getNextUChar_android(converter: *mut c_void, source: *mut *const c_char,
        limit: *const c_char, error: *mut i32) -> i32;
}

struct Decoder(*mut c_void);
impl Drop for Decoder {
    fn drop(&mut self) {
        // SAFETY: exclusively owned converter created by ucnv_open; it never escapes this call.
        unsafe { ucnv_close_android(self.0) };
    }
}

impl Decoder {
    fn new() -> Result<Self, String> {
        let mut error = 0;
        // ICU UTF-8 has subChar1=0 and default ToU SUBSTITUTE emits U+FFFD. UTF-8 has no
        // unassigned mappings, so this is the same malformed=REPLACE/unmappable=REPORT input
        // behavior as CharsetDecoderICU in UriCodec, without a second decoder implementation.
        let converter = unsafe { ucnv_open_android(b"UTF-8\0".as_ptr().cast(), &mut error) };
        if converter.is_null() { return Err(format!("ICU UTF-8 converter unavailable: {error}")); }
        let decoder = Self(converter);
        if error > 0 { return Err(format!("ICU UTF-8 converter failed: {error}")); }
        Ok(decoder)
    }

    fn flush(&mut self, bytes: &mut Vec<u8>, output: &mut Vec<u16>) -> Result<(), String> {
        let mut source = bytes.as_ptr().cast::<c_char>();
        // SAFETY: limit is one past this live immutable byte buffer, including when empty.
        let limit = unsafe { source.add(bytes.len()) };
        while source < limit {
            let mut error = 0;
            // getNextUChar consumes one complete scalar or original ICU error replacement;
            // it implies flush=true, including truncated final UTF-8 sequences.
            let value = unsafe { ucnv_getNextUChar_android(self.0, &mut source, limit, &mut error) };
            if error > 0 { return Err(format!("ICU UTF-8 decode failed: {error}")); }
            if (0..=0xffff).contains(&value) { output.push(value as u16); }
            else if (0x10000..=0x10ffff).contains(&value) {
                let value = value as u32 - 0x10000;
                output.push(0xd800 | (value >> 10) as u16);
                output.push(0xdc00 | (value & 0x3ff) as u16);
            } else { return Err("ICU returned an invalid Unicode value".to_owned()); }
        }
        bytes.clear();
        Ok(())
    }
}

fn hex(unit: u16) -> Option<u8> {
    match unit {
        0x30..=0x39 => Some((unit - 0x30) as u8),
        0x41..=0x46 => Some((unit - 0x41 + 10) as u8),
        0x61..=0x66 => Some((unit - 0x61 + 10) as u8),
        _ => None,
    }
}

pub(super) fn decode(input: &[u16]) -> Result<Vec<u16>, String> {
    decode_with_plus(input, false)
}

pub(super) fn decode_with_plus(input: &[u16], convert_plus: bool) -> Result<Vec<u16>, String> {
    let mut decoder = Decoder::new()?;
    let mut output = Vec::with_capacity(input.len());
    let mut bytes = Vec::with_capacity(input.len());
    let mut index = 0;
    while index < input.len() {
        let unit = input[index];
        index += 1;
        if unit != u16::from(b'%') {
            decoder.flush(&mut bytes, &mut output)?;
            // '+' becomes space only for query parameter values, not Uri.decode/path/authority.
            output.push(if convert_plus && unit == 0x2b { 0x20 } else { unit });
            continue;
        }
        let mut value = 0_u8;
        for _ in 0..2 {
            let Some(unit) = input.get(index) else {
                decoder.flush(&mut bytes, &mut output)?;
                output.push(0xfffd);
                return Ok(output);
            };
            index += 1;
            let Some(digit) = hex(*unit) else {
                decoder.flush(&mut bytes, &mut output)?;
                output.push(0xfffd);
                // Original break leaves the accumulated byte to be appended below, even
                // when the first digit was invalid. It does not skip two following chars.
                break;
            };
            value = value * 16 + digit;
        }
        bytes.push(value);
    }
    decoder.flush(&mut bytes, &mut output)?;
    Ok(output)
}
