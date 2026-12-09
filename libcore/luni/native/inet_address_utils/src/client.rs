// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original numeric-only libcore address parse; no alternative Rust IP parser.
/// Numeric InetAddress byte and scope projection returned by the shared libcore native owner.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NumericAddress {
    bytes: [u8; 16],
    length: i32,
    scope_id: i32,
}
impl NumericAddress {
    /// Original InetAddress.getAddress contents, after IPv4-mapped normalization.
    pub fn address(&self) -> &[u8] {
        &self.bytes[..self.length as usize]
    }
    /// Numeric IPv6 scope retained by Android's Inet6AddressHolder; zero is not set.
    pub fn scope_id(&self) -> i32 {
        self.scope_id
    }
}
extern "C" {
    fn native_inet_address_parse_numeric(
        input: *const u16,
        length: usize,
        output: *mut NumericAddress,
    ) -> bool;
}

/// InetAddressUtils.parseNumericAddressNoThrow for a non-null Java String.
/// Invalid numeric input yields null; optional IPv6 brackets are NOT stripped here.
pub fn parse_numeric_address_no_throw(input: &[u16]) -> Option<NumericAddress> {
    let mut address = NumericAddress {
        bytes: [0; 16],
        length: 0,
        scope_id: 0,
    };
    unsafe { native_inet_address_parse_numeric(input.as_ptr(), input.len(), &mut address) }
        .then_some(address)
}
