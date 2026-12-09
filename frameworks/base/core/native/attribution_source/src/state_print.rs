// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/AttributionSource.java
// Copyright (C) 2021 The Android Open Source Project

//! Original AttributionSource virtual hash/toString, distinct from State identity.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_attribution_source_state::StateObject;

/// Original final AttributionSource.hashCode, not this State's identity hash.
fn attribution_hash_code(source: &StateObject) -> Result<i32, PrintError> {
    let token = match &source.token {
        None => 0,
        Some(token) => { check_token(token)?;
            native_binder_death::object_identity_hash_code(token) },
    };
    let permissions = source.renounced_permissions.as_ref().map_or(0, |permissions|
        permissions.iter().fold(1i32, |hash, value|
            hash.wrapping_mul(31).wrapping_add(string_hash(value.as_deref()))));
    let next = source.next.first().map(|next| attribution_hash_code(next))
        .transpose()?.unwrap_or(0);
    Ok([source.uid, string_hash(source.package_name.as_deref()),
        string_hash(source.attribution_tag.as_deref()), token, permissions, next]
        .into_iter().fold(1i32, |hash, value| hash.wrapping_mul(31).wrapping_add(value)))
}
/// Original AttributionSource.toString at its actual diagnostic call point.
/// Class names below are the concrete original final class and generated State
/// whose no-override declaration is known here, never a descriptor-derived guess.
pub fn attribution_to_string_utf16(source: &StateObject) -> Result<Vec<u16>, PrintError> {
    let debug = crate::native_build_time_owner::is_debuggable().map_err(PrintError::Build)?;
    if !debug {
        return Ok(format!("android.content.AttributionSource@{:x}",
            attribution_hash_code(source)? as u32).to_utf16_vec());
    }
    let mut text: Vec<u16> = format!("AttributionSource {{ uid = {}, packageName = {}, attributionTag = {}, token = ",
        source.uid, source.package_name.as_deref().unwrap_or("null"),
        source.attribution_tag.as_deref().unwrap_or("null")).to_utf16_vec();
    match &source.token {
        None => text.extend("null".encode_utf16()),
        Some(token) => {
            if let Some(proxy) = native_binder_death::binder_proxy_object_to_string_utf16(token) {
                text.extend(proxy);
            } else {
                check_token(token)?;
                // This owner created the original plain new Binder(DESCRIPTOR).
                text.extend(unsafe { native_binder_death::plain_binder_object_to_string_utf16(token) });
            }
        }
    }
    text.extend(", next = ".encode_utf16());
    if let Some(next) = source.next.first() {
        text.extend(format!("android.content.AttributionSourceState@{:x}",
            next.identity_hash_code() as u32).encode_utf16());
    } else { text.extend("null".encode_utf16()); }
    text.extend(" }".encode_utf16());
    Ok(text)
}
fn string_hash(value: Option<&str>) -> i32 {
    value.map_or(0, |value| value.encode_utf16().fold(0i32, |hash, unit|
        hash.wrapping_mul(31).wrapping_add(i32::from(unit))))
}
fn check_token(token: &binder::SpIBinder) -> Result<(), PrintError> {
    if token.is_remote() || super::is_original_default_token(token) { Ok(()) }
    else { Err(PrintError::UnpairedToken) }
}
/// Original diagnostic dependency failure, not a fabricated Android catch category.
#[derive(Debug)]
pub enum PrintError {
    /// Same original Build initialization failure, retaining its canonical payload.
    Build(native_handler_runtime::CallbackFailure),
    /// An unissued local token subclass has no original virtual print/hash projection.
    UnpairedToken,
}
impl std::fmt::Display for PrintError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Build(original) => std::fmt::Display::fmt(original, output),
            Self::UnpairedToken => output.write_str("original local token Object print/hash producer is not paired"),
        }
    }
}
impl std::error::Error for PrintError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self { Self::Build(original) => Some(original), Self::UnpairedToken => None }
    }
}
