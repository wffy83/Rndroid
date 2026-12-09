// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original com.android.net.module.util.NetUtils operations, shared across value owners.
use std::fmt;

/// Original NetUtils RuntimeException, distinct from IpPrefix's IllegalArgumentException.
#[derive(Debug)]
pub struct InvalidPrefixLength {
    address_length: usize,
    prefix_length: i32,
}
impl fmt::Display for InvalidPrefixLength {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "IP address with {} bytes has invalid prefix length {}",
            self.address_length, self.prefix_length
        )
    }
}
impl std::error::Error for InvalidPrefixLength {}

/// Mutates the same byte array; invalid prefixes fail before modifying any byte.
pub fn mask_raw_address(array: &mut [u8], prefix_length: i32) -> Result<(), InvalidPrefixLength> {
    let length = i32::try_from(array.len()).expect("Android byte array length exceeds signed int");
    if prefix_length < 0 || prefix_length > length.wrapping_mul(8) {
        return Err(InvalidPrefixLength { address_length: array.len(), prefix_length });
    }
    let byte_index = (prefix_length / 8) as usize;
    let mask = (0xffi32 << (8 - prefix_length % 8)) as u8;
    if let Some((head, tail)) = array.get_mut(byte_index..).and_then(<[u8]>::split_first_mut) {
        *head &= mask;
        tail.fill(0);
    }
    Ok(())
}
