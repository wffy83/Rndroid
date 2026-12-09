// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/net/Uri.java
// Copyright (C) 2007 The Android Open Source Project

//! Original Uri.Part/PathPart, HierarchicalUri and Builder. StringUri remains
//! its separate original class; a built URI is never replaced by Uri.parse.
#[cfg(native_framework_libcore)]
use crate::native_integer;
#[cfg(not(native_framework_libcore))]
use native_integer_client as native_integer;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{codec, StringUri};
use binder::{binder_impl::BorrowedParcel, ExceptionCode, Status};
use native_binder_death::proxy::{read_int, read_string8_utf16, write_int, write_string8_utf16};
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering};

#[derive(Clone, Debug)]
enum Part { Null, Empty, Encoded(Arc<[u16]>), Decoded(Arc<[u16]>) }
impl Part {
    fn encoded(value: Option<&[u16]>) -> Self {
        match value { None => Self::Null, Some([]) => Self::Empty,
            Some(value) => Self::Encoded(Arc::from(value)) }
    }
    fn decoded(value: Option<&[u16]>) -> Self {
        match value { None => Self::Null, Some([]) => Self::Empty,
            Some(value) => Self::Decoded(Arc::from(value)) }
    }
    fn is_empty(&self) -> bool { matches!(self, Self::Null | Self::Empty) }
    fn encoded_value(&self, path: bool) -> Option<Vec<u16>> {
        match self { Self::Null => None, Self::Empty => Some(Vec::new()),
            Self::Encoded(value) => Some(value.to_vec()),
            Self::Decoded(value) => Some(crate::native_uri_encode::encode_utf16(value, path)
                .to_utf16_vec()) }
    }
    fn decoded_value(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        match self { Self::Null => Ok(None), Self::Empty => Ok(Some(Vec::new())),
            Self::Decoded(value) => Ok(Some(value.to_vec())),
            Self::Encoded(value) => decode(value).map(Some) }
    }
    fn absolute(self) -> Self {
        match self {
            Self::Encoded(value) if value.first() != Some(&0x2f) => {
                let mut absolute = vec![0x2f]; absolute.extend_from_slice(&value);
                Self::Encoded(Arc::from(absolute))
            }
            Self::Decoded(value) if value.first() != Some(&0x2f) => {
                let mut absolute = vec![0x2f]; absolute.extend_from_slice(&value);
                Self::Decoded(Arc::from(absolute))
            }
            other => other,
        }
    }
}

#[derive(Clone, Debug)]
struct HierarchicalUri {
    scheme: Option<Arc<[u16]>>, authority: Part, path: Part, query: Part, fragment: Part,
}
impl HierarchicalUri {
    fn new(scheme: Option<Arc<[u16]>>, authority: Part, path: Part, query: Part,
        fragment: Part) -> Self {
        // Original generatePath has the nonempty scheme/authority test, in
        // addition to Builder.build's distinct non-null test below.
        let path = if scheme.as_ref().map_or(false, |value| !value.is_empty())
            || !authority.is_empty() { path.absolute() } else { path };
        Self { scheme, authority, path, query, fragment }
    }
    fn spelling(&self) -> Vec<u16> {
        let mut value = Vec::new();
        if let Some(scheme) = &self.scheme { value.extend_from_slice(scheme); value.push(0x3a); }
        if let Some(authority) = self.authority.encoded_value(false) {
            value.extend_from_slice(&[0x2f, 0x2f]); value.extend(authority);
        }
        if let Some(path) = self.path.encoded_value(true) { value.extend(path); }
        if !self.query.is_empty() {
            value.push(0x3f); value.extend(self.query.encoded_value(false).unwrap());
        }
        if !self.fragment.is_empty() {
            value.push(0x23); value.extend(self.fragment.encoded_value(false).unwrap());
        }
        value
    }
}
#[derive(Clone, Debug)]
enum Implementation { String(StringUri, StringKind), Hierarchical(HierarchicalUri) }

#[derive(Clone, Copy, Debug)]
enum StringKind { Parsed, Opaque }
#[derive(Debug)]
pub(super) struct UriState {
    implementation: Implementation,
    // Original AbstractHierarchicalUri volatile port: -2 is NOT_CALCULATED.
    // This lives in the same allocation as the original implementation, and
    // clones of the same Uri share it; no separate cache object/owner is created.
    port: AtomicI32,
}

/// Same original immutable Uri allocation. Its implementation kind is retained
/// across local Framework/APP capabilities and the original Parcel boundary.
#[derive(Clone, Debug)]
pub struct Uri(Arc<UriState>);
impl Uri {
    /// Same StringUri value/identity retained by a reached original field. The
    /// inward implementation has no owner backedge; this outward projection
    /// retains the original UriState, including its one port cache. No reparse.
    pub fn string_reference(&self) -> Option<StringUri> {
        match &self.0.implementation {
            Implementation::String(value, _) => Some(StringUri(value.0.clone(), Some(self.0.clone()))),
            Implementation::Hierarchical(_) => None,
        }
    }
    fn new(implementation: Implementation) -> Self {
        Self(Arc::new(UriState { implementation, port: AtomicI32::new(-2) }))
    }
    /// Original Uri.parse's non-null StringUri, with lossless Java String units.
    pub fn parse(value: &[u16]) -> Self {
        Self::new(Implementation::String(StringUri::parse_utf16(value.to_vec()), StringKind::Parsed))
    }
    /// Original toString spelling, including HierarchicalUri's empty component rules.
    pub fn spelling(&self) -> Vec<u16> {
        match &self.0.implementation { Implementation::String(value, _) => value.as_utf16().to_vec(),
            Implementation::Hierarchical(value) => value.spelling() }
    }
    /// Original Uri subclass type used by writeToParcel.
    pub fn parcel_kind(&self) -> i32 {
        match &self.0.implementation {
            Implementation::String(_, StringKind::Parsed) => 1,
            Implementation::String(_, StringKind::Opaque) => 2,
            Implementation::Hierarchical(_) => 3,
        }
    }
    /// Original subclass getScheme, without decoding or rebuilding the URI.
    pub fn scheme(&self) -> Option<&[u16]> {
        match &self.0.implementation {
            Implementation::String(value, _) => value.scheme(),
            Implementation::Hierarchical(value) => value.scheme.as_deref(),
        }
    }

    /// Original Uri.toSafeString on this same subclass. This owner keeps the
    /// encoded/decoded Part distinctions; the APP does not rebuild or parse a Uri.
    pub fn to_safe_string(&self) -> Result<Vec<u16>, CallbackFailure> {
        let scheme = self.scheme();
        // Original obtains the decoded SSP before it tests the nullable scheme.
        let ssp = match &self.0.implementation {
            Implementation::String(value, _) => value.scheme_specific_part().map_err(native_failure)?,
            Implementation::Hierarchical(value) => {
                let mut encoded = Vec::new();
                if let Some(authority) = value.authority.encoded_value(false) {
                    encoded.extend_from_slice(&[0x2f, 0x2f]); encoded.extend(authority);
                }
                if let Some(path) = value.path.encoded_value(true) { encoded.extend(path); }
                if !value.query.is_empty() {
                    encoded.push(0x3f); encoded.extend(value.query.encoded_value(false).unwrap());
                }
                decode(&encoded)?
            },
        };
        let mut result = Vec::new();
        let Some(scheme) = scheme else { return Ok(result); };
        result.extend_from_slice(scheme); result.push(0x3a);
        if ["tel", "sip", "sms", "smsto", "mailto", "nfc"].into_iter()
            .any(|name| scheme.len() == name.len() && scheme.iter().copied()
                .zip(name.bytes().map(u16::from)).all(|(left, right)| {
                    let upper = crate::native_character_client::upper_char(left);
                    let other = crate::native_character_client::upper_char(right);
                    left == right || upper == other || crate::native_character_client::lower_char(upper)
                        == crate::native_character_client::lower_char(other)
                })) {
            result.extend(ssp.into_iter().map(|unit| if matches!(unit, 0x2d | 0x40 | 0x2e) { unit } else { 0x78 }));
            return Ok(result);
        }
        let encoded_authority = self.encoded_authority();
        // Original AbstractHierarchicalUri.parseHost strips the last userinfo and
        // only an ASCII-digit suffix's colon. Decode AFTER those encoded splits.
        let host = encoded_authority.as_ref().map(|authority| {
            let start = authority.iter().rposition(|unit| *unit == 0x40).map_or(0, |index| index + 1);
            decode(&authority[start..port_separator(authority).unwrap_or(authority.len())])
        }).transpose()?;
        let cached = self.0.port.load(Ordering::SeqCst);
        let port = if cached != -2 { cached } else {
        let calculated = if let Some((authority, separator)) = encoded_authority.as_ref()
            .and_then(|authority| port_separator(authority).map(|separator| (authority, separator))) {
            let port = decode(&authority[separator + 1..])?;
            match native_integer::parse_int(Some(&port)) {
                Ok(port) => port,
                Err(failure) => {
                    let readout = native_throwable_sdk::borrowed_readout(&failure)
                        .ok_or_else(|| native_failure("Uri port NumberFormatException readout unavailable".to_owned()))?;
                    unsafe { crate::native_log_output::write_exception_utf16(0, 5,
                        &"Uri".to_utf16_vec(),
                        &"Error parsing port string.".to_utf16_vec(), readout) }
                        .map_err(crate::native_log_output::LogPrintFailure::into_callback_failure)?;
                    -1
                },
            }
        } else { -1 };
        // Original volatile assignment occurs only after parsePort/Log.w returns.
        // A logging failure above leaves -2, so a later call evaluates it again.
        // No lock is added: concurrent cold callers may compute as in the AOSP.
        self.0.port.store(calculated, Ordering::SeqCst);
        calculated
        };
        let path = match &self.0.implementation {
            Implementation::String(_, StringKind::Opaque) => None,
            Implementation::String(value, _) => value.encoded_path().map(decode).transpose()?,
            Implementation::Hierarchical(value) => value.path.decoded_value()?,
        };
        let authority = self.authority()?;
        if authority.is_some() { result.extend_from_slice(&[0x2f, 0x2f]); }
        if let Some(host) = host { result.extend(host); }
        if port != -1 { result.push(0x3a); result.extend(port.to_string().encode_utf16()); }
        if authority.is_some() || path.is_some() { result.extend("/...".encode_utf16()); }
        Ok(result)
    }
    /// Original type tag followed by writeString8(toString), not a component DTO.
    pub fn write_to_parcel(&self, output: &mut BorrowedParcel<'_>) -> binder::Result<()> {
        write_int(output, self.parcel_kind())?;
        write_string8_utf16(output, Some(&self.spelling()))
    }
    /// Original CREATOR uses the URI subclass tag and its String8 spelling.
    pub fn read_from_parcel(input: &BorrowedParcel<'_>) -> binder::Result<Option<Self>> {
        let kind = read_int(input);
        if kind == 0 { return Ok(None); }
        let raw = read_string8_utf16(input).ok_or_else(||
            Status::new_exception_str(ExceptionCode::NULL_POINTER, Some("uriString")))?;
        Self::from_parcel_spelling(kind, raw).map(Some)
    }

    pub(crate) fn from_parcel_spelling(kind: i32, raw: Vec<u16>) -> binder::Result<Self> {
        let string = StringUri::parse_utf16(raw);
        match kind {
            1 => Ok(Self::new(Implementation::String(string, StringKind::Parsed))),
            2 => Ok(Self::new(Implementation::String(string, StringKind::Opaque))),
            3 => Ok(Self::new(Implementation::Hierarchical(HierarchicalUri::new(
                string.scheme().map(Arc::from), Part::encoded(string.encoded_authority()),
                Part::encoded(string.encoded_path()), Part::encoded(string.encoded_query()),
                Part::encoded(fragment(string.as_utf16())))))),
            _ => Err(Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT,
                Some(&format!("Unknown URI type: {kind}")))),
        }
    }
    /// Decoded authority from the same original subclass.
    pub fn authority(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        match &self.0.implementation {
            Implementation::String(_, StringKind::Opaque) => Ok(None),
            Implementation::String(value, _) => value.authority().map_err(native_failure),
            Implementation::Hierarchical(value) => value.authority.decoded_value(),
        }
    }
    /// Original encoded authority, before any percent decoding or user-info split.
    pub fn encoded_authority(&self) -> Option<Vec<u16>> {
        match &self.0.implementation {
            Implementation::String(_, StringKind::Opaque) => None,
            Implementation::String(value, _) => value.encoded_authority().map(<[u16]>::to_vec),
            Implementation::Hierarchical(value) => value.authority.encoded_value(false),
        }
    }
    /// Original getUserInfo: split encoded authority at its last '@', then decode.
    pub fn user_info(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        self.encoded_authority().and_then(|authority|
            authority.iter().rposition(|unit| *unit == 64).map(|end| authority[..end].to_vec()))
            .map(|value| decode(&value)).transpose()
    }
    /// Original PathPart split-before-decode, retaining empty-segment filtering.
    pub fn path_segments(&self) -> Result<Vec<Vec<u16>>, CallbackFailure> {
        let path = self.encoded_path();
        path.unwrap_or_default().split(|unit| *unit == 0x2f)
            .filter(|part| !part.is_empty()).map(decode).collect()
    }
    /// Same original last segment, or null for an empty path.
    pub fn last_path_segment(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        Ok(self.path_segments()?.pop())
    }
    /// Original getQueryParameterNames: opaque check, nullable encoded query,
    /// percent-decoded unique names in first-occurrence order. The returned
    /// finite read-only collection exposes no mutable Set or new URI state.
    pub fn query_parameter_names(&self) -> Result<Vec<Vec<u16>>, CallbackFailure> {
        if self.is_opaque() {
            return Err(native_throwable_sdk::unsupported_operation_message(Some(&
                "This isn't a hierarchical URI.".to_utf16_vec())));
        }
        let query = match &self.0.implementation {
            Implementation::String(value, _) => value.encoded_query().map(<[u16]>::to_vec),
            Implementation::Hierarchical(value) => value.query.encoded_value(false),
        };
        let Some(query) = query else { return Ok(Vec::new()); };
        let mut names = Vec::new();
        let mut start = 0;
        loop {
            let end = query[start..].iter().position(|unit| *unit == 0x26)
                .map_or(query.len(), |index| start + index);
            let separator = query[start..end].iter().position(|unit| *unit == 0x3d)
                .map_or(end, |index| start + index);
            let name = decode(&query[start..separator])?;
            if !names.contains(&name) { names.push(name); }
            // Original do/while examines an empty query once, but does not
            // insert an additional empty name for a trailing '&'. '+' stays '+'.
            start = end + 1;
            if start >= query.len() { break; }
        }
        Ok(names)
    }
    /// Original hierarchy check precedes nullable-key check, then encoded query search.
    pub fn query_parameter(&self, key: Option<&[u16]>) -> Result<Option<Vec<u16>>, CallbackFailure> {
        if self.is_opaque() {
            return Err(native_throwable_sdk::unsupported_operation_message(Some(&
                "This isn't a hierarchical URI.".to_utf16_vec())));
        }
        let key = key.ok_or_else(|| native_throwable_sdk::null_pointer_message(Some(&[0x6b, 0x65, 0x79])))?;
        let query = match &self.0.implementation {
            Implementation::String(value, _) => value.encoded_query().map(<[u16]>::to_vec),
            Implementation::Hierarchical(value) => value.query.encoded_value(false),
        };
        let Some(query) = query else { return Ok(None); };
        let encoded: Vec<u16> = crate::native_uri_encode::encode_utf16(key, false).to_utf16_vec();
        for entry in query.split(|unit| *unit == 0x26) {
            let split = entry.iter().position(|unit| *unit == 0x3d).unwrap_or(entry.len());
            if entry[..split] == encoded {
                return if split == entry.len() { Ok(Some(Vec::new())) }
                    else { codec::decode_with_plus(&entry[split + 1..], true).map(Some).map_err(native_failure) };
            }
        }
        Ok(None)
    }
    /// Original base.buildUpon().appendEncodedPath(pathSegment).build().
    pub fn with_appended_path(&self, path: Option<&[u16]>) -> Self {
        let mut builder = self.build_upon(); builder.append_encoded_path(path); builder.build()
    }
    /// ContentProvider's original buildUpon().authority(value).build(). The
    /// result is the original HierarchicalUri, retaining all other parts.
    pub fn with_authority(&self, authority: Option<&[u16]>) -> Self {
        let mut builder = self.build_upon(); builder.authority(authority); builder.build()
    }
    /// Original buildUpon().encodedAuthority(value).build(), without recoding parts.
    pub fn with_encoded_authority(&self, authority: Option<&[u16]>) -> Self {
        let mut builder = self.build_upon();
        builder.authority = Some(Part::encoded(authority));
        builder.build()
    }
    /// Original subclass getEncodedPath; opaque StringUri returns null.
    pub fn encoded_path(&self) -> Option<Vec<u16>> {
        match &self.0.implementation {
            Implementation::String(_, StringKind::Opaque) => None,
            Implementation::String(value, _) => value.encoded_path().map(<[u16]>::to_vec),
            Implementation::Hierarchical(value) => value.path.encoded_value(true),
        }
    }

    fn is_opaque(&self) -> bool {
        match &self.0.implementation {
            Implementation::String(value, kind) => matches!(kind, StringKind::Opaque) || !value.is_hierarchical(),
            Implementation::Hierarchical(_) => false,
        }
    }
    /// ContentProvider.validateIncomingUri's original encodedPath setter.
    /// Encoded spelling is adopted without decoding or recoding percent bytes.
    pub fn with_encoded_path(&self, path: Option<&[u16]>) -> Self {
        let mut builder = self.build_upon(); builder.path = Some(Part::encoded(path)); builder.build()
    }
    fn build_upon(&self) -> UriBuilder {
        match &self.0.implementation {
            Implementation::Hierarchical(value) => UriBuilder {
                scheme: value.scheme.clone(), authority: Some(value.authority.clone()),
                path: Some(value.path.clone()), query: Some(value.query.clone()),
                fragment: Some(value.fragment.clone()),
            },
            Implementation::String(value, _) => UriBuilder {
                scheme: value.scheme().map(Arc::from),
                authority: value.is_hierarchical().then(|| Part::encoded(value.encoded_authority())),
                path: value.is_hierarchical().then(|| Part::encoded(value.encoded_path())),
                query: value.is_hierarchical().then(|| Part::encoded(value.encoded_query())),
                fragment: Some(Part::encoded(fragment(value.as_utf16()))),
            },
        }
    }
}
fn fragment(value: &[u16]) -> Option<&[u16]> {
    value.iter().position(|unit| *unit == 0x23).map(|position| &value[position + 1..])
}
fn port_separator(authority: &[u16]) -> Option<usize> {
    for (index, unit) in authority.iter().copied().enumerate().rev() {
        if unit == 0x3a { return Some(index); }
        if !(0x30..=0x39).contains(&unit) { return None; }
    }
    None
}
fn native_failure(message: String) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message))
}
fn decode(value: &[u16]) -> Result<Vec<u16>, CallbackFailure> { codec::decode(value).map_err(native_failure) }

/// Original mutable Builder fields. APP setters invoke this Framework instance;
/// its object and eventual HierarchicalUri do not reside in the APP.
#[derive(Default)]
pub struct UriBuilder {
    scheme: Option<Arc<[u16]>>, authority: Option<Part>, path: Option<Part>,
    query: Option<Part>, fragment: Option<Part>,
}
impl UriBuilder {
    /// Original empty Builder constructor.
    pub fn new() -> Self { Self::default() }
    /// Original nullable scheme assignment, without syntax validation.
    pub fn scheme(&mut self, value: Option<&[u16]>) { self.scheme = value.map(Arc::from); }
    /// Original decoded authority assignment.
    pub fn authority(&mut self, value: Option<&[u16]>) { self.authority = Some(Part::decoded(value)); }
    /// Original Builder.path replaces the whole decoded path, preserving null versus empty.
    pub fn path(&mut self, value: Option<&[u16]>) { self.path = Some(Part::decoded(value)); }
    /// Original decoded path segment; null follows String concatenation's "null".
    pub fn append_path(&mut self, value: Option<&[u16]>) {
        let value = value.map(|value| crate::native_uri_encode::encode_utf16(value, false)
            .to_utf16_vec());
        self.append_encoded_path(value.as_deref());
    }
    fn append_encoded_path(&mut self, value: Option<&[u16]>) {
        let mut path = self.path.as_ref().and_then(|part| part.encoded_value(true)).unwrap_or_default();
        if path.last() != Some(&0x2f) { path.push(0x2f); }
        path.extend_from_slice(value.unwrap_or(&[0x6e, 0x75, 0x6c, 0x6c]));
        self.path = Some(Part::encoded(Some(&path)));
    }
    /// Original nullable key/value encoding and insertion order, no form encoding.
    pub fn append_query_parameter(&mut self, key: Option<&[u16]>, value: Option<&[u16]>) {
        let encode = |value: Option<&[u16]>| value.map_or_else(|| "null".to_owned(),
            |value| crate::native_uri_encode::encode_utf16(value, false));
        let pair: Vec<u16> = format!("{}={}", encode(key), encode(value)).to_utf16_vec();
        let mut query = self.query.as_ref().and_then(|part| part.encoded_value(false)).unwrap_or_default();
        if !query.is_empty() { query.push(0x26); } query.extend(pair);
        self.query = Some(Part::encoded(Some(&query)));
    }
    /// Original build's path normalization and HierarchicalUri constructor.
    pub fn build(&self) -> Uri {
        let mut path = self.path.clone().unwrap_or(Part::Empty);
        if matches!(path, Part::Null) { path = Part::Empty; }
        else if self.scheme.is_some() || self.authority.as_ref().map_or(false,
            |part| !matches!(part, Part::Null)) { path = path.absolute(); }
        Uri::new(Implementation::Hierarchical(HierarchicalUri::new(self.scheme.clone(),
            self.authority.clone().unwrap_or(Part::Null), path,
            self.query.clone().unwrap_or(Part::Null), self.fragment.clone().unwrap_or(Part::Null))))
    }
}
