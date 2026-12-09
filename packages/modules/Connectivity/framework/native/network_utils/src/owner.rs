// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! android.net.NetworkUtils.legacyParseIpAndMask, using libcore's numeric-only InetAddress.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_inet_address_utils_client::parse_numeric_address_no_throw;
use std::ffi::c_void;

/// One Java Pair<InetAddress,Integer> value; the original numeric address scope survives parse.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ParsedAddress {
    /// Original InetAddress.getAddress bytes; only `length` bytes are initialized.
    pub bytes: [u8; 16],
    /// Four or sixteen bytes after IPv4-mapped address normalization.
    pub length: i32,
    /// Numeric IPv6 scope retained by libcore's Inet6AddressHolder.
    pub scope_id: i32,
    /// Signed Java Integer.parseInt prefix before value-constructor validation.
    pub prefix_length: i32,
}

impl ParsedAddress {
    pub(crate) fn bytes(&self) -> &[u8] {
        &self.bytes[..self.length as usize]
    }
}

#[derive(Debug)]
pub(crate) struct InvalidAddress<'a>(&'a str);

impl std::fmt::Display for InvalidAddress<'_> {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(output, "Invalid IP address and mask {}", self.0)
    }
}

pub(crate) fn legacy_parse_ip_and_mask(input: &str) -> Result<ParsedAddress, InvalidAddress<'_>> {
    parse(input).ok_or(InvalidAddress(input))
}

fn java_decimal_int(value: &str) -> Option<i32> {
    let mut characters = value.chars();
    let first = characters.next()?;
    let (negative, first_digit) = match first {
        '-' => (true, None),
        '+' => (false, None),
        other => (false, Some(other)),
    };
    let mut number = 0i32;
    let mut saw_digit = false;
    for character in first_digit.into_iter().chain(characters) {
        let digit = i32::try_from(character.to_digit(10)?).ok()?;
        number = if negative {
            number.checked_mul(10)?.checked_sub(digit)?
        } else {
            number.checked_mul(10)?.checked_add(digit)?
        };
        saw_digit = true;
    }
    saw_digit.then_some(number)
}

fn parse(value: &str) -> Option<ParsedAddress> {
    // String.split("/", 2) retains a trailing empty component; parseInt rejects it.
    let (address_text, prefix_text) = value.split_once('/')?;
    let prefix_length = java_decimal_int(prefix_text)?;
    if prefix_length == -1 {
        // The old helper treats -1 as its missing-mask sentinel even though parseInt succeeds.
        return None;
    }
    if address_text.is_empty() {
        let mut bytes = [0u8; 16];
        bytes[15] = 1;
        return Some(ParsedAddress {
            bytes,
            length: 16,
            scope_id: 0,
            prefix_length,
        });
    }
    let address_text = if address_text.starts_with('[')
        && address_text.ends_with(']')
        && address_text.contains(':')
    {
        &address_text[1..address_text.len() - 1]
    } else {
        address_text
    };
    let units = address_text.to_utf16_vec();
    let address = parse_numeric_address_no_throw(&units)?;
    let mut bytes = [0u8; 16];
    bytes[..address.address().len()].copy_from_slice(address.address());
    Some(ParsedAddress {
        bytes,
        length: i32::try_from(address.address().len()).ok()?,
        scope_id: address.scope_id(),
        prefix_length,
    })
}

/// # Safety
/// `input` is a live UTF-8 byte array of `length` bytes; `output` accepts one complete result.
#[no_mangle]
pub unsafe extern "C" fn native_connectivity_legacy_parse_ip_and_mask(
    input: *const u8,
    length: usize,
    output: *mut c_void,
) -> bool {
    let Some(input) = (!input.is_null()).then(|| std::slice::from_raw_parts(input, length)) else {
        return false;
    };
    let Ok(input) = std::str::from_utf8(input) else { return false; };
    let Some(value) = parse(input) else { return false; };
    output.cast::<ParsedAddress>().write(value);
    true
}
