// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/net/Uri.java
// Copyright (C) 2007 The Android Open Source Project

//! Uri.encode's scalar-string calls with allow=null or allow="/", used by current consumers.

#[cfg(not(native_framework_libcore))]
extern crate self as native_uri_encode;

/// Original UTF-8 percent encoding for the two current allow sets. This is not form encoding:
/// spaces become %20, plus is escaped, and the original punctuation/uppercase hex is retained.
pub fn encode(value: &str, allow_slash: bool) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut output = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"_-!.~'()*".contains(&byte)
            || (allow_slash && byte == b'/') {
            output.push(char::from(byte));
        } else {
            output.push('%');
            output.push(char::from(HEX[usize::from(byte >> 4)]));
            output.push(char::from(HEX[usize::from(byte & 15)]));
        }
    }
    output
}

/// Original Uri.encode over UTF-16, retaining Java UTF-8's malformed-input replacement.
/// An isolated surrogate becomes the charset's one '?' byte before percent encoding, not
/// the three-byte Unicode replacement character. Valid pairs keep their four UTF-8 bytes.
pub fn encode_utf16(value: &[u16], allow_slash: bool) -> String {
    let text: String = char::decode_utf16(value.iter().copied())
        .map(|unit| unit.unwrap_or('?')).collect();
    encode(&text, allow_slash)
}
