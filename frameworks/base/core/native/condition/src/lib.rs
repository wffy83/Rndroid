// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/service/notification/Condition.java
// Copyright (c) 2014, The Android Open Source Project

//! android.service.notification.Condition values shared by provider and Zen configuration.
#![allow(missing_docs)]
use crate::native_uri::StringUri;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Condition {
    id: StringUri,
    summary: Vec<u16>,
    line1: Option<Vec<u16>>,
    line2: Option<Vec<u16>>,
    icon: i32,
    state: i32,
    flags: i32,
}

fn trimmed(mut value: Vec<u16>) -> Vec<u16> { value.truncate(1000); value }

fn string_hash(value: &[u16]) -> i32 {
    value.iter().fold(0_i32, |hash, unit|
        hash.wrapping_mul(31).wrapping_add(i32::from(*unit)))
}

fn optional_string_hash(value: Option<&[u16]>) -> i32 { value.map_or(0, string_hash) }

impl Condition {
    /// Original `Condition.toString()` without replacing non-scalar Java String units.
    pub fn java_to_string_utf16(&self) -> Vec<u16> {
        fn append(out: &mut Vec<u16>, text: &str) { out.extend(text.encode_utf16()); }
        fn append_nullable(out: &mut Vec<u16>, text: Option<&[u16]>) {
            if let Some(text) = text { out.extend_from_slice(text); }
            else { append(out, "null"); }
        }
        let state = match self.state {
            0 => "STATE_FALSE", 1 => "STATE_TRUE", 2 => "STATE_UNKNOWN", 3 => "STATE_ERROR",
            _ => unreachable!("Condition constructor validates state"),
        };
        let mut out = Vec::new();
        append(&mut out, "Condition[state=");
        append(&mut out, state);
        append(&mut out, ",id=");
        out.extend_from_slice(self.id.as_utf16());
        append(&mut out, ",summary=");
        out.extend_from_slice(&self.summary);
        append(&mut out, ",line1=");
        append_nullable(&mut out, self.line1.as_deref());
        append(&mut out, ",line2=");
        append_nullable(&mut out, self.line2.as_deref());
        append(&mut out, ",icon=");
        append(&mut out, &self.icon.to_string());
        append(&mut out, ",flags=");
        append(&mut out, &self.flags.to_string());
        append(&mut out, "]");
        out
    }
    // Original fields are final: callers can inspect the value, not bypass construction by
    // changing state, URI or text after validation/truncation.
    pub fn id(&self) -> &StringUri { &self.id }
    pub fn summary(&self) -> &[u16] { &self.summary }
    pub fn line1(&self) -> Option<&[u16]> { self.line1.as_deref() }
    pub fn line2(&self) -> Option<&[u16]> { self.line2.as_deref() }
    pub fn icon(&self) -> i32 { self.icon }
    pub fn state(&self) -> i32 { self.state }
    pub fn flags(&self) -> i32 { self.flags }

    /// Java `Condition.hashCode`: `Objects.hash(id, summary, line1, line2, icon, state,
    /// flags)`. The Uri term is its original encoded `toString()` hash, including non-scalar
    /// UTF-16 units; null lines contribute zero while an empty line also hashes to zero.
    pub fn java_hash_code(&self) -> i32 {
        [string_hash(self.id.as_utf16()), string_hash(&self.summary),
            optional_string_hash(self.line1.as_deref()),
            optional_string_hash(self.line2.as_deref()), self.icon, self.state, self.flags]
            .into_iter().fold(1_i32, |hash, term|
                hash.wrapping_mul(31).wrapping_add(term))
    }

    /// Validation precedes all truncation, including optional line strings. Null line1/line2
    /// remain distinct from empty; neither flags nor icon is restricted by the constructor.
    pub fn new(id: Option<StringUri>, summary: Option<Vec<u16>>, line1: Option<Vec<u16>>,
        line2: Option<Vec<u16>>, icon: i32, state: i32, flags: i32) -> Result<Self, String> {
        let id = id.ok_or_else(|| "id is required".to_owned())?;
        let summary = summary.ok_or_else(|| "summary is required".to_owned())?;
        if !(0..=3).contains(&state) { return Err(format!("state is invalid: {state}")); }
        let id = if id.as_utf16().len() > 1000 {
            StringUri::parse_utf16(id.as_utf16()[..1000].to_vec())
        } else { id };
        Ok(Self { id, summary: trimmed(summary), line1: line1.map(trimmed),
            line2: line2.map(trimmed), icon, state, flags })
    }

    /// Checks the original decoded authority, without replacing it with a textual URI prefix.
    pub fn is_valid_id(id: Option<&StringUri>, package: &[u16]) -> Result<bool, String> {
        let Some(id) = id else { return Ok(false); };
        let scheme = [0x63, 0x6f, 0x6e, 0x64, 0x69, 0x74, 0x69, 0x6f, 0x6e];
        if id.scheme() != Some(scheme.as_slice()) { return Ok(false); }
        Ok(id.authority()?.as_deref() == Some(package))
    }
}
