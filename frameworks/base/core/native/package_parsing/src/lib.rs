// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Shared API-34 `android.content.pm.parsing` APK-lite owner.

#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_package_parsing;

#[cfg(native_framework_libcore)]
use crate::native_build_version;
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
#[cfg(all(target_os = "android", not(native_framework_libcore)))]
use native_framework::native_build_version;

use apkverify::{SignatureScheme, VerifiedSignatures};
use native_framework_resources::{
    ApkAssetsXml, ApkAssetsXmlOpenError, CompiledXmlAttribute, CompiledXmlEventKind,
};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{c_char, CString};
use std::fmt;
use std::io::{Read, Seek};
use std::os::fd::AsRawFd;
use std::path::Path;

pub use apkverify::SignatureScheme as ApkSignatureScheme;

pub const PARSE_COLLECT_CERTIFICATES: u32 = 1 << 5;
pub const PARSE_IGNORE_OVERLAY_REQUIRED_SYSTEM_PROPERTY: u32 = 1 << 7;
pub const PARSE_APK_IN_APEX: u32 = 1 << 9;

pub const INSTALL_FAILED_OLDER_SDK: i32 = -12;
pub const INSTALL_PARSE_FAILED_NOT_APK: i32 = -100;
pub const INSTALL_PARSE_FAILED_BAD_MANIFEST: i32 = -101;
pub const INSTALL_PARSE_FAILED_UNEXPECTED_EXCEPTION: i32 = -102;
pub const INSTALL_PARSE_FAILED_NO_CERTIFICATES: i32 = -103;
pub const INSTALL_PARSE_FAILED_INCONSISTENT_CERTIFICATES: i32 = -104;
pub const INSTALL_PARSE_FAILED_BAD_PACKAGE_NAME: i32 = -106;
pub const INSTALL_PARSE_FAILED_MANIFEST_MALFORMED: i32 = -108;
pub const INSTALL_PARSE_FAILED_SKIPPED: i32 = -125;

const ANDROID_NS: &str = "http://schemas.android.com/apk/res/android";
const BIND_DEVICE_ADMIN: &str = "android.permission.BIND_DEVICE_ADMIN";
const DEVICE_ADMIN_META_DATA: &str = "android.app.device_admin";
const CUR_DEVELOPMENT: i32 = 10_000;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ParseError {
    pub code: i32,
    pub message: String,
}

impl ParseError {
    fn new(code: i32, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl fmt::Display for ParseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "APK parse {}: {}", self.code, self.message)
    }
}

impl std::error::Error for ParseError {}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CurrentSigner {
    pub certificate_chain_der: Vec<Box<[u8]>>,
    pub public_key_der: Box<[u8]>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PastSigningCertificate {
    pub certificate_der: Box<[u8]>,
    pub capabilities: u32,
}

/// API-34 `SigningDetails.SignatureSchemeVersion` value.
///
/// Java's `@IntDef` remains an `int` at runtime, and `PackageSignatures.readXml()` retains the
/// persisted value without validating it. This transparent value therefore preserves every raw
/// PackageSetting value while still naming the five API-34 constants. In particular, V4 is a
/// representable installed-package fact without claiming that this crate's APK verifier performed
/// V4 verification.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct SignatureSchemeVersion(i32);

impl SignatureSchemeVersion {
    pub const UNKNOWN: Self = Self(0);
    pub const JAR: Self = Self(1);
    pub const SIGNING_BLOCK_V2: Self = Self(2);
    pub const SIGNING_BLOCK_V3: Self = Self(3);
    pub const SIGNING_BLOCK_V4: Self = Self(4);

    /// Preserves one raw API-34 `@SignatureSchemeVersion int`, including a persisted unknown
    /// value accepted by `SigningDetails.Builder`.
    pub const fn from_raw(value: i32) -> Self {
        Self(value)
    }

    /// Returns the exact Java `int` representation.
    pub const fn as_raw(self) -> i32 {
        self.0
    }
}

impl From<SignatureScheme> for SignatureSchemeVersion {
    fn from(value: SignatureScheme) -> Self {
        match value {
            SignatureScheme::V1 => Self::JAR,
            SignatureScheme::V2 => Self::SIGNING_BLOCK_V2,
            SignatureScheme::V3 => Self::SIGNING_BLOCK_V3,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SigningDetails {
    pub scheme: SignatureSchemeVersion,
    pub current_signers: Vec<CurrentSigner>,
    pub past_signing_certificates: Vec<PastSigningCertificate>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApkLite {
    pub source_name: String,
    pub package_name: String,
    pub split_name: Option<String>,
    pub uses_split_name: Option<String>,
    pub config_for_split: Option<String>,
    pub required_split_types: BTreeSet<String>,
    pub split_types: BTreeSet<String>,
    pub version_code_major: i32,
    pub version_code: i32,
    pub revision_code: i32,
    pub install_location: i32,
    pub min_sdk_version: i32,
    pub target_sdk_version: i32,
    pub signing_details: Option<SigningDetails>,
    pub is_feature_split: bool,
    pub isolated_splits: bool,
    pub split_required: bool,
    pub core_app: bool,
    pub debuggable: bool,
    pub profileable_by_shell: bool,
    pub multi_arch: bool,
    pub use_32bit_abi: bool,
    pub extract_native_libs: bool,
    pub use_embedded_dex: bool,
    pub target_package_name: Option<String>,
    pub overlay_is_static: bool,
    pub overlay_priority: i32,
    pub required_system_property_name: Option<String>,
    pub required_system_property_value: Option<String>,
    pub rollback_data_policy: i32,
    pub has_device_admin_receiver: bool,
    pub is_sdk_library: bool,
    pub is_static_shared_library: bool,
}

impl ApkLite {
    pub fn long_version_code(&self) -> i64 {
        ((self.version_code_major as i64) << 32) | i64::from(self.version_code as u32)
    }

    pub fn canonical_file_name(&self) -> String {
        match &self.split_name {
            None => "base.apk".to_owned(),
            Some(split) => format!("split_{split}.apk"),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageLiteSplit {
    pub source_name: String,
    pub split_name: String,
    pub uses_split_name: Option<String>,
    pub config_for_split: Option<String>,
    pub required_split_types: BTreeSet<String>,
    pub split_types: BTreeSet<String>,
    pub revision_code: i32,
    pub is_feature_split: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageLite {
    pub source_name: String,
    pub base_source_name: String,
    pub package_name: String,
    pub version_code_major: i32,
    pub version_code: i32,
    pub target_sdk_version: i32,
    pub base_revision_code: i32,
    pub install_location: i32,
    pub base_required_split_types: BTreeSet<String>,
    pub splits: Vec<PackageLiteSplit>,
    pub isolated_splits: bool,
    pub split_required: bool,
    pub core_app: bool,
    pub debuggable: bool,
    pub profileable_by_shell: bool,
    pub multi_arch: bool,
    pub use_32bit_abi: bool,
    pub extract_native_libs: bool,
    pub use_embedded_dex: bool,
    pub is_sdk_library: bool,
    pub is_static_shared_library: bool,
}

impl PackageLite {
    pub fn long_version_code(&self) -> i64 {
        ((self.version_code_major as i64) << 32) | i64::from(self.version_code as u32)
    }
}

pub fn parse_apk_lite<R: Read + Seek + AsRawFd>(
    apk: &mut R,
    source_name: &str,
    flags: u32,
) -> Result<ApkLite, ParseError> {
    if source_name.is_empty() || source_name.as_bytes().contains(&0) {
        return Err(ParseError::new(
            INSTALL_PARSE_FAILED_NOT_APK,
            "APK source name is invalid",
        ));
    }
    let mut xml = open_manifest(apk.as_raw_fd(), source_name)?;
    let mut lite = LiteBuilder::new(source_name).build(&mut xml, flags)?;
    if flags & PARSE_COLLECT_CERTIFICATES != 0 {
        let verified =
            apkverify::verify_signatures_from_reader(apk, platform_version()?.sdk_int as u32)
                .map_err(|error| {
                    ParseError::new(
                        INSTALL_PARSE_FAILED_NO_CERTIFICATES,
                        format!("Failed to collect certificates from {source_name}: {error:#}"),
                    )
                })?;
        lite.signing_details = Some(signing_details(verified));
    }
    finish_lite(lite, source_name, flags)
}

/// Original file-path ApkLite entry for callers that do not collect signing certificates.
/// Keeps ApkAssets.loadFromPath rather than opening and duplicating an extra descriptor.
pub fn parse_apk_lite_path_without_certificates(
    path: &Path,
    flags: u32,
) -> Result<ApkLite, ParseError> {
    if flags & PARSE_COLLECT_CERTIFICATES != 0 {
        return Err(ParseError::new(
            INSTALL_PARSE_FAILED_NO_CERTIFICATES,
            "certificate collection is outside this no-certificates entry",
        ));
    }
    let path = if path.is_absolute() {
        path.to_owned()
    } else {
        std::env::current_dir()
            .map_err(|error| ParseError::new(INSTALL_PARSE_FAILED_NOT_APK, error.to_string()))?
            .join(path)
    };
    let source_name = path
        .to_str()
        .ok_or_else(|| ParseError::new(INSTALL_PARSE_FAILED_NOT_APK, "APK path is not UTF-8"))?;
    let mut xml = ApkAssetsXml::open(&path, "AndroidManifest.xml").map_err(apk_xml_open_error)?;
    let lite = LiteBuilder::new(source_name).build(&mut xml, flags)?;
    finish_lite(lite, source_name, flags)
}

fn finish_lite(lite: ApkLite, source_name: &str, flags: u32) -> Result<ApkLite, ParseError> {
    if flags & PARSE_IGNORE_OVERLAY_REQUIRED_SYSTEM_PROPERTY == 0
        && !matches_required_system_properties(
            lite.required_system_property_name.as_deref(),
            lite.required_system_property_value.as_deref(),
        )?
    {
        return Err(ParseError::new(
            INSTALL_PARSE_FAILED_SKIPPED,
            format!(
                "Skipping target and overlay pair {} and {source_name}: overlay ignored due to required system property: {} with value: {}",
                lite.target_package_name.as_deref().unwrap_or("null"),
                lite.required_system_property_name.as_deref().unwrap_or("null"),
                lite.required_system_property_value.as_deref().unwrap_or("null"),
            ),
        ));
    }
    Ok(lite)
}

pub fn compose_package_lite(
    source_name: impl Into<String>,
    base: ApkLite,
    splits: impl IntoIterator<Item = ApkLite>,
) -> Result<PackageLite, ParseError> {
    if base.split_name.is_some() {
        return Err(ParseError::new(
            INSTALL_PARSE_FAILED_BAD_MANIFEST,
            "Missing base APK",
        ));
    }
    let mut ordered = BTreeMap::new();
    for split in splits {
        let name = split.split_name.clone().ok_or_else(|| {
            ParseError::new(
                INSTALL_PARSE_FAILED_BAD_MANIFEST,
                "PackageLite contains a second base APK",
            )
        })?;
        if split.package_name != base.package_name || split.version_code != base.version_code {
            return Err(ParseError::new(
                INSTALL_PARSE_FAILED_BAD_MANIFEST,
                format!("split {name} is inconsistent with base APK"),
            ));
        }
        if ordered.insert(name.clone(), split).is_some() {
            return Err(ParseError::new(
                INSTALL_PARSE_FAILED_BAD_MANIFEST,
                format!("split {name} was defined multiple times"),
            ));
        }
    }
    let split_required = base.split_required
        || ordered
            .values()
            .any(|split| !split.required_split_types.is_empty());
    let splits = ordered
        .into_iter()
        .map(|(split_name, split)| PackageLiteSplit {
            source_name: split.source_name,
            split_name,
            uses_split_name: split.uses_split_name,
            config_for_split: split.config_for_split,
            required_split_types: split.required_split_types,
            split_types: split.split_types,
            revision_code: split.revision_code,
            is_feature_split: split.is_feature_split,
        })
        .collect();
    Ok(PackageLite {
        source_name: source_name.into(),
        base_source_name: base.source_name,
        package_name: base.package_name,
        version_code_major: base.version_code_major,
        version_code: base.version_code,
        target_sdk_version: base.target_sdk_version,
        base_revision_code: base.revision_code,
        install_location: base.install_location,
        base_required_split_types: base.required_split_types,
        splits,
        isolated_splits: base.isolated_splits,
        split_required,
        core_app: base.core_app,
        debuggable: base.debuggable,
        profileable_by_shell: base.profileable_by_shell,
        multi_arch: base.multi_arch,
        use_32bit_abi: base.use_32bit_abi,
        extract_native_libs: base.extract_native_libs,
        use_embedded_dex: base.use_embedded_dex,
        is_sdk_library: base.is_sdk_library,
        is_static_shared_library: base.is_static_shared_library,
    })
}

fn signing_details(verified: VerifiedSignatures) -> SigningDetails {
    let past_signing_certificates = verified
        .signers()
        .first()
        .and_then(|signer| signer.proof_of_rotation())
        .unwrap_or_default()
        .iter()
        .map(|past| PastSigningCertificate {
            certificate_der: past.certificate_der().to_vec().into_boxed_slice(),
            capabilities: past.flags(),
        })
        .collect();
    let current_signers = verified
        .signers()
        .iter()
        .map(|signer| CurrentSigner {
            certificate_chain_der: signer.certificate_chain_der().to_vec(),
            public_key_der: signer.public_key_der().to_vec().into_boxed_slice(),
        })
        .collect();
    SigningDetails {
        scheme: verified.scheme().into(),
        current_signers,
        past_signing_certificates,
    }
}

struct LiteBuilder {
    source_name: String,
    stack: Vec<String>,
    apk: Option<ApkLite>,
    receiver_depth: Option<usize>,
    receiver_is_admin: bool,
    application_admin_permission: bool,
}

impl LiteBuilder {
    fn new(source_name: &str) -> Self {
        Self {
            source_name: source_name.to_owned(),
            stack: Vec::new(),
            apk: None,
            receiver_depth: None,
            receiver_is_admin: false,
            application_admin_permission: false,
        }
    }

    fn build(mut self, xml: &mut ApkAssetsXml, flags: u32) -> Result<ApkLite, ParseError> {
        while let Some(event) = next_manifest_event(xml)? {
            match event {
                Event::Start(element) => self.start(element, flags)?,
                Event::End(name) => self.end(&name)?,
            }
            // ApkLite stops when the manifest root closes; it does not parse a following tree.
            if self.stack.is_empty() && self.apk.is_some() {
                break;
            }
        }
        if !self.stack.is_empty() {
            return Err(malformed("manifest ended with unclosed elements"));
        }
        self.apk.ok_or_else(|| malformed("No <manifest> tag"))
    }

    fn start(&mut self, element: Element, flags: u32) -> Result<(), ParseError> {
        let depth = self.stack.len() + 1;
        if depth == 1 {
            if element.name != "manifest" {
                return Err(malformed("No <manifest> tag"));
            }
            let package_name = element
                .attributes
                .string("", "package")?
                .ok_or_else(|| bad_package("manifest package is missing"))?;
            if package_name != "android" {
                validate_name(&package_name, true, true).map_err(|message| {
                    bad_package(format!("Invalid manifest package: {message}"))
                })?;
            }
            let split_name = element
                .attributes
                .string("", "split")?
                .filter(|name| !name.is_empty());
            if let Some(split) = &split_name {
                validate_name(split, false, false)
                    .map_err(|message| bad_package(format!("Invalid manifest split: {message}")))?;
            }
            let required_split_types = split_types(
                element
                    .attributes
                    .string(ANDROID_NS, "requiredSplitTypes")?
                    .as_deref(),
            )?;
            let declared_split_required =
                element
                    .attributes
                    .boolean(ANDROID_NS, "isSplitRequired", false);
            self.apk = Some(ApkLite {
                source_name: self.source_name.clone(),
                package_name,
                split_name,
                uses_split_name: None,
                config_for_split: element.attributes.string("", "configForSplit")?,
                required_split_types,
                split_types: split_types(
                    element
                        .attributes
                        .string(ANDROID_NS, "splitTypes")?
                        .as_deref(),
                )?,
                version_code_major: element
                    .attributes
                    .integer(ANDROID_NS, "versionCodeMajor", 0),
                version_code: element.attributes.integer(ANDROID_NS, "versionCode", 0),
                revision_code: element.attributes.integer(ANDROID_NS, "revisionCode", 0),
                install_location: element
                    .attributes
                    .integer(ANDROID_NS, "installLocation", -1),
                min_sdk_version: 1,
                target_sdk_version: 0,
                signing_details: None,
                is_feature_split: element
                    .attributes
                    .boolean(ANDROID_NS, "isFeatureSplit", false),
                isolated_splits: element
                    .attributes
                    .boolean(ANDROID_NS, "isolatedSplits", false),
                split_required: declared_split_required,
                core_app: element.attributes.boolean("", "coreApp", false),
                debuggable: false,
                profileable_by_shell: false,
                multi_arch: false,
                use_32bit_abi: false,
                extract_native_libs: true,
                use_embedded_dex: false,
                target_package_name: None,
                overlay_is_static: false,
                overlay_priority: 0,
                required_system_property_name: None,
                required_system_property_value: None,
                rollback_data_policy: 0,
                has_device_admin_receiver: false,
                is_sdk_library: false,
                is_static_shared_library: false,
            });
            if !self.apk.as_ref().unwrap().required_split_types.is_empty() {
                self.apk.as_mut().unwrap().split_required = true;
            }
        } else if depth == 2 {
            self.root_child(&element, flags)?;
        } else if self.stack.get(1).map(String::as_str) == Some("application") {
            self.application_descendant(&element, depth)?;
        }
        self.stack.push(element.name);
        Ok(())
    }

    fn root_child(&mut self, element: &Element, flags: u32) -> Result<(), ParseError> {
        let apk = self
            .apk
            .as_mut()
            .ok_or_else(|| malformed("manifest root is missing"))?;
        match element.name.as_str() {
            "application" => {
                apk.debuggable = element.attributes.boolean(ANDROID_NS, "debuggable", false);
                apk.multi_arch = element.attributes.boolean(ANDROID_NS, "multiArch", false);
                apk.use_32bit_abi = element.attributes.boolean(ANDROID_NS, "use32bitAbi", false);
                apk.extract_native_libs =
                    element
                        .attributes
                        .boolean(ANDROID_NS, "extractNativeLibs", true);
                apk.use_embedded_dex =
                    element
                        .attributes
                        .boolean(ANDROID_NS, "useEmbeddedDex", false);
                apk.rollback_data_policy =
                    element
                        .attributes
                        .integer(ANDROID_NS, "rollbackDataPolicy", 0);
                self.application_admin_permission = element
                    .attributes
                    .string(ANDROID_NS, "permission")?
                    .as_deref()
                    == Some(BIND_DEVICE_ADMIN);
            }
            "overlay" => {
                apk.required_system_property_name = element
                    .attributes
                    .string(ANDROID_NS, "requiredSystemPropertyName")?;
                apk.required_system_property_value = element
                    .attributes
                    .string(ANDROID_NS, "requiredSystemPropertyValue")?;
                apk.target_package_name = element.attributes.string(ANDROID_NS, "targetPackage")?;
                apk.overlay_is_static = element.attributes.boolean(ANDROID_NS, "isStatic", false);
                apk.overlay_priority = element.attributes.integer(ANDROID_NS, "priority", 0);
            }
            "uses-split" if apk.uses_split_name.is_none() => {
                apk.uses_split_name = Some(
                    element
                        .attributes
                        .string(ANDROID_NS, "name")?
                        .ok_or_else(|| malformed("<uses-split> requires android:name"))?,
                );
            }
            "uses-sdk" => {
                let min = element.attributes.string(ANDROID_NS, "minSdkVersion")?;
                let target = element.attributes.string(ANDROID_NS, "targetSdkVersion")?;
                let (min_sdk, target_sdk) = sdk_versions(min.as_deref(), target.as_deref(), flags)?;
                apk.min_sdk_version = min_sdk;
                apk.target_sdk_version = target_sdk;
            }
            _ => {}
        }
        Ok(())
    }

    fn application_descendant(
        &mut self,
        element: &Element,
        depth: usize,
    ) -> Result<(), ParseError> {
        let Some(apk) = self.apk.as_mut() else { return Ok(()) };
        if depth == 3 {
            match element.name.as_str() {
                "profileable" => {
                    apk.profileable_by_shell =
                        element
                            .attributes
                            .boolean(ANDROID_NS, "shell", apk.profileable_by_shell);
                }
                "receiver" => {
                    self.receiver_depth = Some(depth);
                    self.receiver_is_admin = self.application_admin_permission
                        || element
                            .attributes
                            .string(ANDROID_NS, "permission")?
                            .as_deref()
                            == Some(BIND_DEVICE_ADMIN);
                }
                "sdk-library" => apk.is_sdk_library = true,
                "static-library" => apk.is_static_shared_library = true,
                _ => {}
            }
        } else if element.name == "meta-data"
            && self.receiver_is_admin
            && self
                .receiver_depth
                .map(|receiver| depth == receiver + 1)
                .unwrap_or(false)
            && element.attributes.string(ANDROID_NS, "name")?.as_deref()
                == Some(DEVICE_ADMIN_META_DATA)
        {
            apk.has_device_admin_receiver = true;
        }
        Ok(())
    }

    fn end(&mut self, name: &str) -> Result<(), ParseError> {
        let expected = self
            .stack
            .pop()
            .ok_or_else(|| malformed("unexpected end element"))?;
        if expected != name {
            return Err(malformed(format!("end element {name} closed {expected}")));
        }
        if self.receiver_depth == Some(self.stack.len() + 1) {
            self.receiver_depth = None;
            self.receiver_is_admin = false;
        }
        Ok(())
    }
}

fn sdk_versions(
    min_value: Option<&str>,
    target_value: Option<&str>,
    flags: u32,
) -> Result<(i32, i32), ParseError> {
    let platform = platform_version()?;
    let platform = &platform;
    let mut min = sdk_value(min_value, 1);
    let target = match target_value.filter(|value| !value.is_empty()) {
        Some(value) => {
            let target = sdk_value(Some(value), 0);
            if min_value.filter(|value| !value.is_empty()).is_none()
                && matches!(target, SdkValue::Codename(_))
            {
                min = target.clone();
            }
            target
        }
        None => min.clone(),
    };
    let target_sdk = match target {
        SdkValue::Number(value) => value,
        SdkValue::Codename(_) if flags & PARSE_APK_IN_APEX != 0 => {
            // OverlayScanner does not set this flag, including for APEX overlays. Do not
            // pretend every codename passes the separate UnboundedSdkLevel authority.
            return Err(ParseError::new(
                INSTALL_FAILED_OLDER_SDK,
                "APEX codename parsing requires the UnboundedSdkLevel owner",
            ));
        }
        SdkValue::Codename(value) if matches_active_codename(platform, &value) => CUR_DEVELOPMENT,
        SdkValue::Codename(value) => {
            return Err(ParseError::new(
                INSTALL_FAILED_OLDER_SDK,
                incompatible_codename(platform, &value),
            ));
        }
    };
    let min_sdk = match min {
        SdkValue::Number(value) if value <= platform.sdk_int => value,
        SdkValue::Number(value) => {
            return Err(ParseError::new(
                INSTALL_FAILED_OLDER_SDK,
                format!(
                    "Requires newer sdk version #{value} (current version is #{})",
                    platform.sdk_int
                ),
            ));
        }
        SdkValue::Codename(value) if matches_active_codename(platform, &value) => CUR_DEVELOPMENT,
        SdkValue::Codename(value) => {
            return Err(ParseError::new(
                INSTALL_FAILED_OLDER_SDK,
                incompatible_codename(platform, &value),
            ));
        }
    };
    Ok((min_sdk, target_sdk))
}

fn platform_version() -> Result<native_build_version::Version, ParseError> {
    native_build_version::version()
        .map_err(|error| ParseError::new(INSTALL_PARSE_FAILED_UNEXPECTED_EXCEPTION, error))
}

fn matches_active_codename(platform: &native_build_version::Version, value: &str) -> bool {
    let name = value.split_once('.').map_or(value, |(name, _)| name);
    platform
        .active_codenames
        .iter()
        .any(|candidate| candidate == name)
}

fn incompatible_codename(platform: &native_build_version::Version, value: &str) -> String {
    if platform.active_codenames.is_empty() {
        format!("Requires development platform {value} but this is a release platform.")
    } else {
        format!(
            "Requires development platform {value} (current platform is any of [{}])",
            platform.active_codenames.join(", ")
        )
    }
}

#[derive(Clone)]
enum SdkValue {
    Number(i32),
    Codename(String),
}

fn sdk_value(value: Option<&str>, default: i32) -> SdkValue {
    match value.filter(|value| !value.is_empty()) {
        None => SdkValue::Number(default),
        Some(value) => parse_sdk_integer(value)
            .map(SdkValue::Number)
            .unwrap_or_else(|| SdkValue::Codename(value.to_owned())),
    }
}

// Integer.parseInt consumes UTF-16 Character.digit values and accumulates negatively to
// admit MIN_VALUE while rejecting overflow, whitespace and an empty sign-only value.
fn parse_sdk_integer(value: &str) -> Option<i32> {
    let mut units = value.encode_utf16().peekable();
    let negative = match units.peek().copied()? {
        0x2d => {
            units.next();
            true
        }
        0x2b => {
            units.next();
            false
        }
        _ => false,
    };
    units.peek()?;
    let limit = if negative { i32::MIN } else { -i32::MAX };
    let mut result = 0i32;
    for unit in units {
        // SAFETY: ICU accepts every UTF-16 code unit and returns -1 for a non-digit.
        let digit = unsafe { native_package_parsing_decimal_digit(unit) };
        if digit < 0 || result < limit / 10 {
            return None;
        }
        result *= 10;
        if result < limit + digit {
            return None;
        }
        result -= digit;
    }
    Some(if negative { result } else { -result })
}

fn split_types(value: Option<&str>) -> Result<BTreeSet<String>, ParseError> {
    let mut result = BTreeSet::new();
    let Some(value) = value.filter(|value| !value.is_empty()) else { return Ok(result) };
    // String.trim() removes code units <= U+0020, not Unicode whitespace.
    let value = value.trim_matches(|character: char| character <= '\u{20}');
    let mut values: Vec<_> = value.split(',').collect();
    if !value.is_empty() {
        while values.last() == Some(&"") {
            values.pop();
        }
    }
    for value in values {
        let value = value.trim_matches(|character: char| character <= '\u{20}');
        validate_name(value, false, true)
            .map_err(|message| malformed(format!("Invalid manifest split types: {message}")))?;
        result.insert(value.to_owned());
    }
    Ok(result)
}

fn validate_name(
    name: &str,
    require_separator: bool,
    require_filename: bool,
) -> Result<(), String> {
    let mut has_separator = false;
    let mut front = true;
    for character in name.encode_utf16() {
        if (u16::from(b'a')..=u16::from(b'z')).contains(&character)
            || (u16::from(b'A')..=u16::from(b'Z')).contains(&character)
        {
            front = false;
            continue;
        }
        if !front
            && ((u16::from(b'0')..=u16::from(b'9')).contains(&character)
                || character == u16::from(b'_'))
        {
            continue;
        }
        if character == u16::from(b'.') {
            has_separator = true;
            front = true;
            continue;
        }
        return Err(format!(
            "bad character '{}'",
            String::from_utf16_lossy(&[character])
        ));
    }
    if require_filename {
        if name.is_empty() || name == "." || name == ".." {
            return Err("Invalid filename".to_owned());
        }
        if name.encode_utf16().count() > 223 {
            return Err("the length of the name is greater than 223".to_owned());
        }
    }
    if require_separator && !has_separator {
        return Err("must have at least one '.' separator".to_owned());
    }
    Ok(())
}

fn bad_package(message: impl Into<String>) -> ParseError {
    ParseError::new(INSTALL_PARSE_FAILED_BAD_PACKAGE_NAME, message)
}

fn malformed(message: impl Into<String>) -> ParseError {
    ParseError::new(INSTALL_PARSE_FAILED_MANIFEST_MALFORMED, message)
}

type Attribute = CompiledXmlAttribute;

struct Attributes(Vec<Attribute>);

impl Attributes {
    fn get(&self, namespace: &str, name: &str) -> Option<&Attribute> {
        self.0.iter().find(|attribute| {
            attribute.namespace_uri.as_deref().unwrap_or("") == namespace && attribute.name == name
        })
    }

    fn string(&self, namespace: &str, name: &str) -> Result<Option<String>, ParseError> {
        match self.get(namespace, name) {
            None => Ok(None),
            Some(attribute) => attribute.xml_value().map_err(|error| {
                ParseError::new(INSTALL_PARSE_FAILED_UNEXPECTED_EXCEPTION, error.to_string())
            }),
        }
    }

    fn integer(&self, namespace: &str, name: &str, default: i32) -> i32 {
        self.get(namespace, name)
            .map(|attribute| attribute.int_value(default))
            .unwrap_or(default)
    }

    fn boolean(&self, namespace: &str, name: &str, default: bool) -> bool {
        self.get(namespace, name)
            .map(|attribute| attribute.boolean_value(default))
            .unwrap_or(default)
    }
}

struct Element {
    name: String,
    attributes: Attributes,
}

enum Event {
    Start(Element),
    End(String),
}

extern "C" {
    fn native_package_parsing_decimal_digit(character: u16) -> i32;
    fn native_package_parsing_matches_required_system_properties(
        raw_names: *const c_char,
        raw_values: *const c_char,
    ) -> bool;

}

/// FrameworkParsingPackageUtils property predicate shared with OverlayScanner.
pub fn matches_required_system_properties(
    raw_names: Option<&str>,
    raw_values: Option<&str>,
) -> Result<bool, ParseError> {
    let names = raw_names
        .map(CString::new)
        .transpose()
        .map_err(|_| malformed("required system property name contains NUL"))?;
    let values = raw_values
        .map(CString::new)
        .transpose()
        .map_err(|_| malformed("required system property value contains NUL"))?;
    Ok(unsafe {
        native_package_parsing_matches_required_system_properties(
            names
                .as_ref()
                .map_or(std::ptr::null(), |value| value.as_ptr()),
            values
                .as_ref()
                .map_or(std::ptr::null(), |value| value.as_ptr()),
        )
    })
}

fn open_manifest(fd: i32, source_name: &str) -> Result<ApkAssetsXml, ParseError> {
    ApkAssetsXml::open_fd(fd, source_name, "AndroidManifest.xml").map_err(apk_xml_open_error)
}

fn apk_xml_open_error(error: ApkAssetsXmlOpenError) -> ParseError {
    let (code, error) = match error {
        ApkAssetsXmlOpenError::Load(error) => (INSTALL_PARSE_FAILED_NOT_APK, error),
        ApkAssetsXmlOpenError::Xml(error) => (INSTALL_PARSE_FAILED_UNEXPECTED_EXCEPTION, error),
    };
    ParseError::new(code, error.to_string())
}

fn next_manifest_event(xml: &mut ApkAssetsXml) -> Result<Option<Event>, ParseError> {
    loop {
        let event = xml.next_event().map_err(|error| {
            ParseError::new(INSTALL_PARSE_FAILED_UNEXPECTED_EXCEPTION, error.to_string())
        })?;
        match event.kind {
            CompiledXmlEventKind::EndDocument => return Ok(None),
            CompiledXmlEventKind::StartTag => {
                let attributes = xml.attributes().map_err(|error| {
                    ParseError::new(INSTALL_PARSE_FAILED_UNEXPECTED_EXCEPTION, error.to_string())
                })?;
                return Ok(Some(Event::Start(Element {
                    name: event
                        .name
                        .ok_or_else(|| malformed("manifest element has no name"))?,
                    attributes: Attributes(attributes),
                })));
            }
            CompiledXmlEventKind::EndTag => {
                return Ok(Some(Event::End(
                    event
                        .name
                        .ok_or_else(|| malformed("manifest end element has no name"))?,
                )))
            }
            _ => {}
        }
    }
}
