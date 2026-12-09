// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/Build.java
// Copyright (C) 2007 The Android Open Source Project

//! Nested android.os.Build.VERSION: one source-ordered shared Framework snapshot.
#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_decimal_parse;

use native_handler_runtime::CallbackFailure;
use crate::native_system_properties_values_owner::SystemProperties as Properties;
use native_utf16::EncodeUtf16;
use once_cell::sync::OnceCell;
use std::sync::{Arc, Mutex};
#[path = "version_codes.rs"]
/// Original Android Build version_codes value or operation.
pub mod version_codes;
/// Mutable fixed-array alias; ACTIVE_CODENAMES aliases ALL_CODENAMES on development builds.
pub type StringArray = Arc<Mutex<Box<[Vec<u16>]>>>;
/// Holding table: every text field / immutable UTF-16 member / original property field /
/// process snapshot end. known_codenames / member / original ArraySet with mutable contents /
/// last external Arc. all_codenames and active_codenames / member array references / original
/// alias on non-REL builds / last external array holder; no second frozen projection exists.
/// incremental / member / original immutable UTF-16 property value / process snapshot end.
/// release / member / original immutable UTF-16 property value / process snapshot end.
/// release_or_codename / member / original immutable UTF-16 property value / process snapshot end.
/// release_or_preview_display / member / original immutable UTF-16 property value / process snapshot end.
/// base_os / member / original immutable UTF-16 property value / process snapshot end.
/// security_patch / member / original immutable UTF-16 property value / process snapshot end.
/// sdk / member / original immutable UTF-16 property value / process snapshot end.
/// preview_sdk_fingerprint / member / original immutable UTF-16 property value / process snapshot end.
/// codename / member / original immutable UTF-16 property value / process snapshot end.
/// known_codenames / member and independent Arc loans / original mutable ArraySet / last set holder end.
/// _all_codenames / member reference and independent Arc loans / original mutable fixed array / last array holder end.
/// active_codenames / member reference and independent Arc loans / original mutable fixed array / last array holder end.
pub struct Snapshot {
    /// Original Android Build incremental value or operation.
    pub incremental: Vec<u16>,
    /// Original Android Build release value or operation.
    pub release: Vec<u16>,
    /// Original Android Build release_or_codename value or operation.
    pub release_or_codename: Vec<u16>,
    /// Original Android Build release_or_preview_display value or operation.
    pub release_or_preview_display: Vec<u16>,
    /// Original Android Build base_os value or operation.
    pub base_os: Vec<u16>,
    /// Original Android Build security_patch value or operation.
    pub security_patch: Vec<u16>,
    /// Original Android Build media_performance_class value or operation.
    pub media_performance_class: i32,
    /// Original Android Build sdk value or operation.
    pub sdk: Vec<u16>,
    /// Original Android Build sdk_int value or operation.
    pub sdk_int: i32,
    /// Original Android Build device_initial_sdk_int value or operation.
    pub device_initial_sdk_int: i32,
    /// Original Android Build preview_sdk_int value or operation.
    pub preview_sdk_int: i32,
    /// Original Android Build preview_sdk_fingerprint value or operation.
    pub preview_sdk_fingerprint: Vec<u16>,
    /// Original Android Build codename value or operation.
    pub codename: Vec<u16>,
    /// Original Android Build known_codenames value or operation.
    pub known_codenames: Arc<crate::native_array_set::ArraySet<Vec<u16>>>,
    _all_codenames: StringArray,
    /// Original Android Build active_codenames value or operation.
    pub active_codenames: StringArray,
    /// Original Android Build resources_sdk_int value or operation.
    pub resources_sdk_int: i32,
    /// Original Android Build min_supported_target_sdk_int value or operation.
    pub min_supported_target_sdk_int: i32,
}
static FIELDS: OnceCell<Snapshot> = OnceCell::new();
fn get(name: &str, fallback: &str) -> Result<Vec<u16>, CallbackFailure> {
    Properties::get_with_default(Some(&name.to_utf16_vec()), Some(&fallback.to_utf16_vec()))
}
fn string(name: &str) -> Result<Vec<u16>, CallbackFailure> {
    get(name, "unknown")
}
fn integer(name: &str) -> Result<i32, CallbackFailure> {
    Properties::get_int(Some(&name.to_utf16_vec()), 0)
}
fn list(name: &str) -> Result<Vec<Vec<u16>>, CallbackFailure> {
    let value = get(name, "")?;
    if value.is_empty() {
        return Ok(Vec::new());
    }
    let mut parts: Vec<Vec<u16>> = value.split(|v| *v == 44).map(<[u16]>::to_vec).collect();
    while parts.last().is_some_and(Vec::is_empty) {
        parts.pop();
    }
    Ok(parts)
}
fn hash(value: &Vec<u16>) -> Result<i32, CallbackFailure> {
    Ok(value
        .iter()
        .fold(0i32, |h, v| h.wrapping_mul(31).wrapping_add(i32::from(*v))))
}
fn equals(value: &Vec<u16>, other: Option<&Vec<u16>>) -> Result<bool, CallbackFailure> {
    Ok(Some(value) == other)
}
/// Complete first-success publication. Properties and errors stay with their original owner;
/// no failure cache, native libbase shadow parser, ClassLoader or VM initialization wrapper.
pub fn fields() -> Result<&'static Snapshot, CallbackFailure> {
    // The original first INCREMENTAL/getString call captures the outer Build fields
    // (including dynamic RADIO) before VERSION. This is a direct owner call, not
    // a VM initializer/reflective protocol or another cache. Build never calls VERSION
    // during its own snapshot construction, so the dependency remains acyclic.
    super::fields()?;
    FIELDS.get_or_try_init(|| {
        let incremental = string("ro.build.version.incremental")?;
        let release = string("ro.build.version.release")?;
        let release_or_codename = string("ro.build.version.release_or_codename")?;
        let release_or_preview_display = string("ro.build.version.release_or_preview_display")?;
        let base_os = get("ro.build.version.base_os", "")?;
        let security_patch = get("ro.build.version.security_patch", "")?;
        // Generated DeviceProperties.tryParseInteger is Java decimal-only (unlike getInt).
        let media_performance_class =
            native_decimal_parse::i32_from_utf16(&get("ro.odm.build.media_performance_class", "")?)
                .unwrap_or(0);
        let sdk = string("ro.build.version.sdk")?;
        let sdk_int = integer("ro.build.version.sdk")?;
        let device_initial_sdk_int = integer("ro.product.first_api_level")?;
        let preview_sdk_int = integer("ro.build.version.preview_sdk")?;
        let preview_sdk_fingerprint = get("ro.build.version.preview_sdk_fingerprint", "REL")?;
        let codename = string("ro.build.version.codename")?;
        let known_codenames = Arc::new(crate::native_array_set::ArraySet::new(hash, equals));
        for name in list("ro.build.version.known_codenames")? {
            known_codenames.add(Some(Arc::new(name)))?;
        }
        let all = list("ro.build.version.all_codenames")?;
        let first = all
            .first()
            .ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds(0))?;
        let release_build = first.iter().copied().eq("REL".encode_utf16());
        let count = if release_build { 0 } else { all.len() };
        let all_codenames = Arc::new(Mutex::new(all.into_boxed_slice()));
        let active_codenames = if release_build {
            Arc::new(Mutex::new(Vec::new().into_boxed_slice()))
        } else {
            all_codenames.clone()
        };
        let resources_sdk_int = sdk_int.wrapping_add(count as i32);
        let min_supported_target_sdk_int = integer("ro.build.version.min_supported_target_sdk")?;
        Ok(Snapshot {
            incremental,
            release,
            release_or_codename,
            release_or_preview_display,
            base_os,
            security_patch,
            media_performance_class,
            sdk,
            sdk_int,
            device_initial_sdk_int,
            preview_sdk_int,
            preview_sdk_fingerprint,
            codename,
            known_codenames,
            _all_codenames: all_codenames,
            active_codenames,
            resources_sdk_int,
            min_supported_target_sdk_int,
        })
    })
}
/// Original implicit public VERSION constructor; no instance fields/resources.
pub struct Version(());
impl Version {
    /// Original Android Build new value or operation.
    pub fn new() -> Result<Self, CallbackFailure> {
        fields()?;
        Ok(Self(()))
    }
}
/// Original Android Build sdk_int value or operation.
pub fn sdk_int() -> Result<i32, CallbackFailure> {
    Ok(fields()?.sdk_int)
}
/// Original Android Build resources_sdk_int value or operation.
pub fn resources_sdk_int() -> Result<i32, CallbackFailure> {
    Ok(fields()?.resources_sdk_int)
}
/// Original Android Build device_initial_sdk_int value or operation.
pub fn device_initial_sdk_int() -> Result<i32, CallbackFailure> {
    Ok(fields()?.device_initial_sdk_int)
}
/// Original Android Build codename value or operation.
pub fn codename() -> Result<&'static [u16], CallbackFailure> {
    Ok(&fields()?.codename)
}
