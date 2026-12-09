// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SBN's original Java String length, substring, hashCode and Integer.toHexString rules.

pub(crate) fn java_string_hash(units: &[u16]) -> i32 {
    units.iter().fold(0i32, |hash, unit| hash.wrapping_mul(31).wrapping_add(i32::from(*unit)))
}

pub(crate) fn shorten_tag(tag: Option<Vec<u16>>) -> Option<Vec<u16>> {
    let mut tag = tag?;
    if tag.len() <= 36 { return Some(tag); }
    // Java Integer.toHexString uses unsigned two's-complement hex without leading zeroes.
    let hash = format!("{:x}", java_string_hash(&tag) as u32);
    tag.truncate(36 - hash.len() - 1);
    tag.push(u16::from(b'-'));
    tag.extend(hash.encode_utf16());
    Some(tag)
}
