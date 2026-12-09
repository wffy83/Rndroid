// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/net/Uri.java
// Copyright (C) 2007 The Android Open Source Project

//! Uri.fromFile and StringUri component queries required by built-in condition providers.
//! Additional building and unrelated query surfaces remain unmigrated.

#[cfg(not(native_framework_libcore))]
extern crate self as native_uri;
#[cfg(not(native_framework_libcore))]
extern crate native_log_output;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod codec;
mod hierarchical;
mod matcher;
mod sdk;
mod original_constants;
pub use hierarchical::{Uri, UriBuilder};
pub use matcher::UriMatcher;
pub use sdk::{parcelable_reference, retain_parcelable, retain_reference, sdk_reference};

/// Original Uri.decode for platform consumers retaining exact String code units.
/// Percent bytes use the same UriCodec/ICU replacement path as this owner's Uri accessors.
pub fn decode_utf16(value: &[u16]) -> Result<Vec<u16>, String> { codec::decode(value) }

/// The encoded spelling of Uri.fromParts's original OpaqueUri. The platform Intent value
/// carries URI spelling rather than an independently parcelled Uri object; parts are escaped
/// by the same Uri.encode owner, not concatenated as raw decoded input.
pub fn from_parts(scheme: &str, scheme_specific_part: &str, fragment: Option<&str>) -> String {
    let mut result = String::from(scheme);
    result.push(':');
    result.push_str(&crate::native_uri_encode::encode(scheme_specific_part, false));
    if let Some(fragment) = fragment {
        result.push('#');
        result.push_str(&crate::native_uri_encode::encode(fragment, false));
    }
    result
}

use binder::binder_impl::BorrowedParcel;
use binder::{ExceptionCode, Status};
use native_binder_death::proxy::{read_int, read_string8_utf16, write_int,
    write_string8_utf16};

/// Uri.parse retains the supplied encoded string verbatim; it does not validate, normalize
/// escapes, parse components or turn an empty URI into null.
#[derive(Clone, Debug)]
pub struct StringUri(std::sync::Arc<[u16]>, Option<std::sync::Arc<hierarchical::UriState>>);
impl Drop for StringUri {
    fn drop(&mut self) {
        // An outward same-String projection retires its original Uri owner;
        // the inward implementation's field is None, so no owner cycle exists.
        drop(self.1.take());
    }
}
impl PartialEq for StringUri {
    fn eq(&self, other: &Self) -> bool { self.0 == other.0 }
}
impl Eq for StringUri {}

impl StringUri {
    /// Original `StringUri.writeToParcel`: type 1 followed by Parcel.writeString8 of the
    /// unmodified UTF-16 spelling. The shared Parcel bridge owns Android's modified UTF-8.
    pub fn write_to_parcel(&self, out: &mut BorrowedParcel<'_>) -> binder::Result<()> {
        write_int(out, 1)?;
        write_string8_utf16(out, Some(self.as_utf16()))
    }

    /// `Uri.CREATOR.createFromParcel` on the reached StringUri/null branch. Other original
    /// Uri implementations are not misread as a StringUri; their owners remain to be ported.
    pub fn read_from_parcel(input: &BorrowedParcel<'_>) -> binder::Result<Option<Self>> {
        let kind = read_int(input);
        match kind {
            0 => Ok(None),
            1 => read_string8_utf16(input).map(Self::parse_utf16).map(Some).ok_or_else(|| {
                Status::new_exception_str(ExceptionCode::NULL_POINTER, Some("uriString"))
            }),
            2 | 3 => Err(Status::new_exception_str(ExceptionCode::UNSUPPORTED_OPERATION,
                Some("OpaqueUri/HierarchicalUri Parcel owner is not available"))),
            _ => Err(Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT,
                Some(&format!("Unknown URI type: {kind}")))),
        }
    }
    /// StringUri.parseSsp: exact encoded spelling between the scheme colon and fragment.
    pub fn encoded_scheme_specific_part(&self) -> &[u16] {
        let start = self.0.iter().position(|unit| *unit == 0x3a).map_or(0, |i| i + 1);
        let part = &self.0[start..];
        &part[..part.iter().position(|unit| *unit == 0x23).unwrap_or(part.len())]
    }
    /// Original StringUri.getSchemeSpecificPart/Part.getDecoded: decode percent bytes with
    /// UTF-8 replacement, without converting '+'. The supplied UTF-16 units stay lossless.
    pub fn scheme_specific_part(&self) -> Result<Vec<u16>, String> {
        codec::decode(self.encoded_scheme_specific_part())
    }

    /// StringUri's original hierarchical test: all relative URIs, or slash after first colon.
    pub fn is_hierarchical(&self) -> bool {
        self.0.iter().position(|u| *u == 0x3a)
            .map_or(true, |i| self.0.get(i + 1) == Some(&0x2f))
    }

    /// Original encoded path, including the authority's backslash delimiter and opaque null.
    pub fn encoded_path(&self) -> Option<&[u16]> {
        if !self.is_hierarchical() { return None; }
        let mut start = self.0.iter().position(|u| *u == 0x3a).map_or(0, |i| i + 1);
        if self.0.get(start..start + 2) == Some(&[0x2f, 0x2f]) {
            start += 2;
            while let Some(unit) = self.0.get(start) {
                match unit {
                    0x3f | 0x23 => return Some(&self.0[start..start]),
                    0x2f | 0x5c => break,
                    _ => start += 1,
                }
            }
        }
        let path = &self.0[start..];
        let end = path.iter().position(|u| matches!(u, 0x3f | 0x23)).unwrap_or(path.len());
        Some(&path[..end])
    }

    /// PathPart splits before decoding, drops empty slash-delimited segments, and keeps '+'.
    pub fn path_segments(&self) -> Result<Vec<Vec<u16>>, String> {
        self.encoded_path().unwrap_or_default().split(|u| *u == 0x2f)
            .filter(|s| !s.is_empty()).map(codec::decode).collect()
    }

    /// Query search begins at the first scheme colon, even in malformed relative-looking input.
    pub fn encoded_query(&self) -> Option<&[u16]> {
        let start = self.0.iter().position(|u| *u == 0x3a).unwrap_or(0);
        let part = &self.0[start..];
        let query = part.iter().position(|u| *u == 0x3f)?;
        let end = part.iter().position(|u| *u == 0x23).unwrap_or(part.len());
        if end < query { None } else { Some(&part[query + 1..end]) }
    }

    /// First exact encoded-key match, preserving duplicate ordering and empty values.
    /// The current Native key surface is a non-null scalar string; values retain UTF-16 units.
    pub fn query_parameter(&self, key: &str) -> Result<Option<Vec<u16>>, String> {
        if !self.is_hierarchical() { return Err("This isn't a hierarchical URI.".to_owned()); }
        let Some(query) = self.encoded_query() else { return Ok(None); };
        let encoded: Vec<u16> = crate::native_uri_encode::encode(key, false).to_utf16_vec();
        for entry in query.split(|u| *u == 0x26) {
            let separator = entry.iter().position(|u| *u == 0x3d).unwrap_or(entry.len());
            if entry[..separator] == encoded {
                return if separator == entry.len() { Ok(Some(Vec::new())) }
                    else { codec::decode_with_plus(&entry[separator + 1..], true).map(Some) };
            }
        }
        Ok(None)
    }

    /// Non-null input form of Uri.parse/StringUri's constructor.
    pub fn parse(value: &str) -> Self { Self::parse_utf16(value.to_utf16_vec()) }
    /// StringUri accepts arbitrary non-null String units without validation, even when they
    /// cannot be represented as scalar UTF-8 text.
    pub fn parse_utf16(value: Vec<u16>) -> Self { Self(std::sync::Arc::from(value), None) }
    /// Original StringUri.toString, without rebuilding or canonicalization.
    pub fn as_utf16(&self) -> &[u16] { &self.0 }

    /// StringUri.parseScheme uses the first colon without imposing a URI syntax validator.
    pub fn scheme(&self) -> Option<&[u16]> {
        self.0.iter().position(|unit| *unit == u16::from(b':')).map(|end| &self.0[..end])
    }

    /// Original parseAuthority, including relative //authority and backslash path termination.
    pub fn encoded_authority(&self) -> Option<&[u16]> {
        let start = self.0.iter().position(|unit| *unit == u16::from(b':'))
            .map_or(0, |index| index + 1);
        if self.0.get(start..start + 2) != Some(&[u16::from(b'/'), u16::from(b'/')]) {
            return None;
        }
        let authority = &self.0[start + 2..];
        let end = authority.iter().position(|unit| matches!(*unit, 0x2f | 0x5c | 0x3f | 0x23))
            .unwrap_or(authority.len());
        Some(&authority[..end])
    }

    /// Part.getDecoded -> Uri.decode: percent bytes are UTF-8, '+' is not converted to space.
    /// ICU setup/internal failures propagate; malformed input follows the original replacement
    /// path and does not turn an existing authority into null.
    pub fn authority(&self) -> Result<Option<Vec<u16>>, String> {
        self.encoded_authority().map(codec::decode).transpose()
    }
}

/// Original HierarchicalUri(file, empty authority, decoded absolute path, null query/fragment).
/// Uses libcore File semantics; does not require the file to exist or canonicalize dot segments.
pub fn from_file(path: &str) -> Result<String, String> {
    let path = crate::native_file_system_client::absolute_path(path)?;
    let mut uri = String::from("file://");
    // Uri.PathPart.getEncoded delegates to encode(path, "/"); UTF-8 bytes use uppercase hex.
    uri.push_str(&crate::native_uri_encode::encode(&path, true));
    Ok(uri)
}
