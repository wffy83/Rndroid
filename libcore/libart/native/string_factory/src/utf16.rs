// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! UTF-8 to the existing owned UTF-16 SDK representation. This is the same
//! standard-library conversion formerly instantiated in each consumer, with
//! the same scalar handling, embedded NULs and allocation behavior. It owns no
//! Android String state and introduces no shared cache or dynamic APP ABI.

use std::borrow::Cow;

/// Widens an ASCII literal at compile time, without adding a terminator.
pub const fn ascii_utf16<const N: usize>(text: &[u8; N]) -> [u16; N] {
    let mut buffer = [0; N];
    let mut index = 0;
    while index < N {
        assert!(text[index] <= 0x7f);
        buffer[index] = text[index] as u16;
        index += 1;
    }
    buffer
}

/// Encodes with the caller's short-lived buffer when the complete text fits.
pub fn encode_utf16_in<'a>(text: &str, buffer: &'a mut [u16]) -> Cow<'a, [u16]> {
    let mut units = text.encode_utf16();
    for (index, slot) in buffer.iter_mut().enumerate() {
        match units.next() {
            Some(unit) => *slot = unit,
            None => return Cow::Borrowed(&buffer[..index]),
        }
    }
    match units.next() {
        None => Cow::Borrowed(buffer),
        Some(first_extra) => {
            let mut owned = Vec::with_capacity(text.len());
            owned.extend_from_slice(buffer);
            owned.push(first_extra);
            owned.extend(units);
            Cow::Owned(owned)
        }
    }
}

/// Non-generic conversion; String and borrowed str receivers use ordinary
/// deref coercion rather than generating another iterator/Vec implementation.
pub trait EncodeUtf16 {
    /// Return independently owned UTF-16 units using the original std conversion.
    fn to_utf16_vec(&self) -> Vec<u16>;
}

impl EncodeUtf16 for str {
    #[inline(never)]
    fn to_utf16_vec(&self) -> Vec<u16> {
        self.encode_utf16().collect()
    }
}
