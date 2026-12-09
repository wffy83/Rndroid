// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Application.java
// Copyright (C) 2006 The Android Open Source Project

//! Borrowed decoding of ActivityThread's existing Application-creation facts V5.
//!
//! This is the existing image request's value representation, not an Application owner,
//! component factory, manifest lookup or additional protocol. Package-specific constructor
//! selection remains in each APP. Paths retain their original Unix bytes, unlike strings.

const MAX_PAYLOAD_SIZE: usize = 1024 * 1024;

/// Malformed existing Application-facts representation, not an Android exception class.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FactsError(&'static str);

impl std::fmt::Display for FactsError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str(self.0)
    }
}
impl std::error::Error for FactsError {}

/// The original Package/Storage-provided data paths embedded in Application facts.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ApplicationDataPaths<'a> {
    /// Package owning these directories.
    pub package_name: &'a str,
    /// Full Android UID supplied for these paths.
    pub uid: u32,
    /// Android user supplied for these paths.
    pub user_id: u32,
    /// Original package generation, without re-querying PackageManager.
    pub package_generation: u64,
    /// Nullable selected data directory as Unix bytes.
    pub data_dir: Option<&'a [u8]>,
    /// Nullable credential-protected directory as Unix bytes.
    pub credential_protected_data_dir: Option<&'a [u8]>,
    /// Nullable device-protected directory as Unix bytes.
    pub device_protected_data_dir: Option<&'a [u8]>,
    /// Original ApplicationInfo default-storage choice.
    pub default_to_device_protected_storage: bool,
}

/// Entire validated V5 payload; borrowed fields cannot outlive the image request.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApplicationFacts<'a> {
    /// Original process name selected by ActivityThread.
    pub process_name: &'a str,
    /// Original manifest package name.
    pub package_name: &'a str,
    /// Full Android UID of this process.
    pub uid: u32,
    /// Android user of this process.
    pub user_id: u32,
    /// Original signed target SDK version.
    pub target_sdk_version: i32,
    /// ApplicationInfo system-app flag.
    pub is_system_app: bool,
    /// ApplicationInfo debuggable flag.
    pub is_debuggable: bool,
    /// Original persistent process flag.
    pub persistent: bool,
    /// Original isolated-process flag.
    pub isolated: bool,
    /// Original SDK-sandbox flag.
    pub sdk_sandbox: bool,
    /// Original restricted-backup-mode flag.
    pub restricted_backup_mode: bool,
    /// Original ordered compatibility change IDs, with their signed bit patterns intact.
    pub disabled_compat_changes: Vec<i64>,
    /// Embedded original storage facts, not paths inferred by this client.
    pub data_paths: ApplicationDataPaths<'a>,
    /// Actual selected Application class, independent of the empty outer request class.
    pub application_class_name: &'a str,
    /// Nullable selected AppComponentFactory, preserving null versus empty.
    pub app_component_factory: Option<&'a str>,
}

impl<'a> ApplicationFacts<'a> {
    /// Decodes and validates all fields of the existing V5 representation before exposing any
    /// component-selection facts. This performs no package-specific policy checks or lookups.
    pub fn decode(payload: &'a [u8]) -> Result<Self, FactsError> {
        if payload.len() > MAX_PAYLOAD_SIZE {
            return Err(FactsError("Native Application facts exceed 1 MiB"));
        }
        let mut input = Decoder { bytes: payload, offset: 0 };
        if input.u32()? != 5 {
            return Err(FactsError("Native Application facts have an incompatible schema"));
        }
        let process_name = input.string()?;
        let package_name = input.string()?;
        let uid = input.u32()?;
        let user_id = input.u32()?;
        let target_sdk_version = i32::from_le_bytes(input.take(4)?.try_into().unwrap());
        let is_system_app = input.bool()?;
        let is_debuggable = input.bool()?;
        let persistent = input.bool()?;
        let isolated = input.bool()?;
        let sdk_sandbox = input.bool()?;
        let restricted_backup_mode = input.bool()?;
        let count = input.length()?;
        let compat_bytes = input.take(count.checked_mul(8)
            .ok_or(FactsError("Native Application compatibility count overflows"))?)?;
        // Validate the complete byte range before allocating; a forged count cannot cause
        // allocation outside the existing bounded request.
        let disabled_compat_changes = compat_bytes.chunks_exact(8)
            .map(|bytes| i64::from_le_bytes(bytes.try_into().unwrap())).collect();
        let data_paths = ApplicationDataPaths {
            package_name: input.string()?,
            uid: input.u32()?,
            user_id: input.u32()?,
            package_generation: u64::from_le_bytes(input.take(8)?.try_into().unwrap()),
            data_dir: input.optional_bytes()?,
            credential_protected_data_dir: input.optional_bytes()?,
            device_protected_data_dir: input.optional_bytes()?,
            default_to_device_protected_storage: input.bool()?,
        };
        let application_class_name = input.string()?;
        let app_component_factory = if input.bool()? { Some(input.string()?) } else { None };
        if input.offset != payload.len() {
            return Err(FactsError("Native Application facts have trailing bytes"));
        }
        Ok(Self {
            process_name, package_name, uid, user_id, target_sdk_version, is_system_app,
            is_debuggable, persistent, isolated, sdk_sandbox, restricted_backup_mode,
            disabled_compat_changes, data_paths, application_class_name, app_component_factory,
        })
    }
}

struct Decoder<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> Decoder<'a> {
    fn take(&mut self, size: usize) -> Result<&'a [u8], FactsError> {
        let end = self.offset.checked_add(size)
            .ok_or(FactsError("Native Application facts offset overflows"))?;
        let value = self.bytes.get(self.offset..end)
            .ok_or(FactsError("Native Application facts are truncated"))?;
        self.offset = end;
        Ok(value)
    }

    fn u32(&mut self) -> Result<u32, FactsError> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }

    fn length(&mut self) -> Result<usize, FactsError> {
        usize::try_from(self.u32()?)
            .map_err(|_| FactsError("Native Application facts length overflows"))
    }

    fn bool(&mut self) -> Result<bool, FactsError> {
        match self.take(1)?[0] {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(FactsError("Native Application facts contain an invalid boolean")),
        }
    }

    fn bytes(&mut self) -> Result<&'a [u8], FactsError> {
        let length = self.length()?;
        self.take(length)
    }

    fn string(&mut self) -> Result<&'a str, FactsError> {
        let bytes = self.bytes()?;
        if bytes.contains(&0) {
            return Err(FactsError("Native Application facts string contains NUL"));
        }
        std::str::from_utf8(bytes)
            .map_err(|_| FactsError("Native Application facts string is not UTF-8"))
    }

    fn optional_bytes(&mut self) -> Result<Option<&'a [u8]>, FactsError> {
        if self.bool()? { Ok(Some(self.bytes()?)) } else { Ok(None) }
    }
}
