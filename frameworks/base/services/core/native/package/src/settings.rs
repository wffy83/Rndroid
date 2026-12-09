// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/pm/Settings.java
// Copyright (C) 2011 The Android Open Source Project

//! Package identity and signing facts persisted by AOSP `Settings` in `packages.xml`.
//!
//! Android 14 writes this file as Android Binary XML (ABX), while retaining text XML read
//! compatibility for upgrades. This module reads both forms and preserves the original Package
//! owner flags, shared-user names, and signing lineages used by `IPackageManagerNative`.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::abx::{AttributeValue, Element, Event, Writer};
use super::android_collections::insert_array_order;
use super::shared_libraries::LibraryKey;
use super::resilient::{ReadOutcome, ResilientFileSet, ResilientReadError, WriteOutcome};
#[cfg(target_os = "android")]
use native_framework::native_package_utils::sha256_digest_bytes as sha256;
#[cfg(not(target_os = "android"))]
use openssl::sha::sha256;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::io::{self, Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use xml::reader::{EventReader, XmlEvent};
#[cfg(target_os = "android")]
use native_framework::native_floating_decimal as native_float_client;
#[cfg(not(target_os = "android"))]
use native_float_sdk as native_float_client;

/// Immutable certificate encoding. Capability flags stay in their original owners;
/// SDK byte-array returns copy the bytes instead of exposing this shared backing.
pub type CertificateBytes = Arc<Vec<u8>>;

const ABX_MAGIC: &[u8; 4] = b"ABX\0";
const PACKAGE_SETTINGS_MODE: u32 = 0o660;
const MAX_PRESERVED_DEPTH: usize = 128;

const FLAG_SYSTEM: u32 = 1;
const FLAG_UPDATED_SYSTEM_APP: u32 = 1 << 7;
const PRIVATE_FLAG_OEM: u32 = 1 << 17;
const PRIVATE_FLAG_VENDOR: u32 = 1 << 18;
const PRIVATE_FLAG_PRODUCT: u32 = 1 << 19;
const PRIVATE_FLAG_SYSTEM_EXT: u32 = 1 << 21;
const PRIVATE_FLAG_ALLOW_AUDIO_PLAYBACK_CAPTURE: u32 = 1 << 27;
const PRIVATE_FLAG_ODM: u32 = 1 << 30;

const PRE_M_FLAG_HIDDEN: u32 = 1 << 27;
const PRE_M_FLAG_CANT_SAVE_STATE: u32 = 1 << 28;
const PRE_M_FLAG_PRIVILEGED: u32 = 1 << 30;
const PRIVATE_FLAG_HIDDEN: u32 = 1;
const PRIVATE_FLAG_CANT_SAVE_STATE: u32 = 1 << 1;
const PRIVATE_FLAG_PRIVILEGED: u32 = 1 << 3;
const FIRST_APPLICATION_UID: u32 = 10_000;
const LAST_APPLICATION_UID: u32 = 19_999;

/// `IPackageManagerNative` bit identifying a system package.
pub const LOCATION_SYSTEM: i32 = 0x1;
/// `IPackageManagerNative` bit identifying a vendor package.
pub const LOCATION_VENDOR: i32 = 0x2;
/// `IPackageManagerNative` bit identifying a product package.
pub const LOCATION_PRODUCT: i32 = 0x4;

/// Original ApplicationInfo.CATEGORY_UNDEFINED.
pub const CATEGORY_UNDEFINED: i32 = -1;

/// One package's owner-persisted identity, flags, and signing lineage.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageSettingRecord {
    name: String,
    code_path: String,
    // API-34 `PackageSetting.volumeUuid`. `None` is the exact
    // `StorageManager.UUID_PRIVATE_INTERNAL` representation; a present value is never
    // normalized from or to an empty string by Package.
    volume_uuid: Option<String>,
    app_id: u32,
    shared_user: bool,
    public_flags: u32,
    private_flags: u32,
    native_library_path: Option<String>,
    primary_cpu_abi: Option<String>,
    secondary_cpu_abi: Option<String>,
    cpu_abi_override: Option<String>,
    version_code: i64,
    modified_time_millis: i64,
    legacy_first_install_time_millis: i64,
    last_update_time_millis: i64,
    // PackageSetting's original float is stored as bits solely to keep this
    // native immutable record's structural Eq, including NaN and signed zero.
    loading_progress_bits: u32,
    loading_completed_time: i64,
    domain_set_id: Option<String>,
    installer_package: Option<String>,
    initiating_package: Option<String>,
    initiating_package_uninstalled: bool,
    update_owner_package: Option<String>,
    category_override: i32,
    force_queryable_override: bool,
    uses_sdk_libraries: Vec<VersionedLibrarySetting>,
    uses_static_libraries: Vec<VersionedLibrarySetting>,
    // PackageStateUnserialized.usesLibraryFiles: runtime state, never packages.xml content.
    uses_library_files: Vec<PathBuf>,
    uses_library_keys: Vec<LibraryKey>,
    signing_scheme_version: i32,
    // Immutable Signature contents survive Settings/Computer snapshots together. Replacing
    // a package adopts a new array; readers never mutate an already published certificate.
    current_signers: Arc<Vec<CertificateBytes>>,
    past_signers: Arc<Vec<CertificateBytes>>,
    past_signer_flags: Vec<u32>,
}

/// One exact SDK- or static-library dependency persisted below a Package setting.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VersionedLibrarySetting {
    name: String,
    version: i64,
}

/// Internal-volume schema/version facts persisted by Android 14 below `<version>`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageVersionInfo {
    /// Platform SDK that last completed PackageManager boot reconciliation.
    pub sdk_version: i32,
    /// Package settings schema version.
    pub database_version: i32,
    /// Full build fingerprint recorded at the last successful boot.
    pub build_fingerprint: Option<String>,
    /// Partition fingerprint used to detect an OTA.
    pub partition_fingerprint: Option<String>,
}

impl VersionedLibrarySetting {
    /// Scanned library name/version passed between Package's service and Settings modules.
    pub fn new(name: impl Into<String>, version: i64) -> Self {
        Self {
            name: name.into(),
            version,
        }
    }

    /// Shared-library name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// SDK major version or static-library version.
    pub fn version(&self) -> i64 {
        self.version
    }
}

/// AOSP `<shared-user>` identity and signing state.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SharedUserSettingRecord {
    name: String,
    app_id: u32,
    signing_scheme_version: i32,
    current_signers: Arc<Vec<CertificateBytes>>,
    past_signers: Arc<Vec<CertificateBytes>>,
    past_signer_flags: Vec<u32>,
}

impl SharedUserSettingRecord {
    /// Manifest shared-user name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Shared appId assigned to every member package.
    pub fn app_id(&self) -> u32 {
        self.app_id
    }

    /// Persisted signing scheme version.
    pub fn signing_scheme_version(&self) -> i32 {
        self.signing_scheme_version
    }

    /// Current shared-user signer set.
    pub fn current_signing_certificates(&self) -> &[CertificateBytes] {
        &self.current_signers
    }

    /// Oldest-to-current signing history, when certificate rotation is used.
    pub fn past_signing_certificates(&self) -> &[CertificateBytes] {
        &self.past_signers
    }

    /// Capability flags corresponding to the signing history.
    pub fn past_signing_certificate_flags(&self) -> &[u32] {
        &self.past_signer_flags
    }
}

impl PackageSettingRecord {
    pub(crate) fn boot_basis(
        name: impl Into<String>,
        code_path: impl Into<String>,
        app_id: u32,
    ) -> Self {
        Self {
            name: name.into(),
            code_path: code_path.into(),
            volume_uuid: None,
            app_id,
            shared_user: false,
            public_flags: 0,
            private_flags: 0,
            native_library_path: None,
            primary_cpu_abi: None,
            secondary_cpu_abi: None,
            cpu_abi_override: None,
            version_code: 0,
            modified_time_millis: 0,
            legacy_first_install_time_millis: 0,
            last_update_time_millis: 0,
            loading_progress_bits: 0.0_f32.to_bits(),
            loading_completed_time: 0,
            domain_set_id: None,
            installer_package: None,
            initiating_package: None,
            initiating_package_uninstalled: false,
            update_owner_package: None,
            category_override: CATEGORY_UNDEFINED,
            force_queryable_override: false,
            uses_sdk_libraries: Vec::new(),
            uses_static_libraries: Vec::new(),
            uses_library_files: Vec::new(),
            uses_library_keys: Vec::new(),
            signing_scheme_version: 0,
            current_signers: Arc::new(Vec::new()),
            past_signers: Arc::new(Vec::new()),
            past_signer_flags: Vec::new(),
        }
    }

    /// Manifest package name used as the settings key.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Active code path selected by PackageManager settings.
    pub fn code_path(&self) -> &str {
        &self.code_path
    }

    /// Ordered provider keys selected by SharedLibrariesImpl for this package.
    pub(crate) fn uses_library_keys(&self) -> &[LibraryKey] {
        &self.uses_library_keys
    }

    /// Ordered runtime library files set by SharedLibrariesImpl, not persisted declarations.
    pub fn uses_library_files(&self) -> &[PathBuf] {
        &self.uses_library_files
    }

    /// Exact nullable `PackageSetting.volumeUuid` from `packages.xml`.
    ///
    /// API-34 represents `StorageManager.UUID_PRIVATE_INTERNAL` as `null`, carried here as
    /// `None`. A present value, including a malformed empty value recovered from persistence,
    /// remains distinct so a downstream storage operation can reject it rather than selecting
    /// internal storage by inference.
    pub fn volume_uuid(&self) -> Option<&str> {
        self.volume_uuid.as_deref()
    }

    /// AppId shared across Android users.
    pub fn app_id(&self) -> u32 {
        self.app_id
    }

    /// Whether `app_id` refers to a named shared-user setting.
    pub fn has_shared_user(&self) -> bool {
        self.shared_user
    }

    /// Long version code persisted with the package setting.
    pub fn version_code(&self) -> i64 {
        self.version_code
    }

    /// Last modification timestamp persisted as `packages.xml` `ft`.
    pub fn modified_time_millis(&self) -> i64 {
        self.modified_time_millis
    }

    /// Pre-API-34 global first-install timestamp read from `packages.xml` `it`.
    ///
    /// Android 14 consumes this only while recovering existing per-user restriction records whose
    /// `first-install-time` is zero. New first-install timestamps belong exclusively to the
    /// per-user Package state.
    pub fn legacy_first_install_time_millis(&self) -> i64 {
        self.legacy_first_install_time_millis
    }

    /// Last package update timestamp persisted in Package settings.
    pub fn last_update_time_millis(&self) -> i64 {
        self.last_update_time_millis
    }

    /// Original PackageSetting.getLoadingProgress.
    pub fn loading_progress(&self) -> f32 { f32::from_bits(self.loading_progress_bits) }

    /// Original PackageSetting.getLoadingCompletedTime, not a new query timestamp.
    pub fn loading_completed_time(&self) -> i64 { self.loading_completed_time }

    /// Original PackageSetting.isLoading: same float subtraction, abs bits and
    /// epsilon comparison. In particular a NaN progress does not satisfy >=.
    pub fn is_loading(&self) -> bool {
        f32::from_bits((1.0_f32 - self.loading_progress()).to_bits() & 0x7fff_ffff)
            >= 0.00000001_f32
    }

    /// Domain-verification UUID associated with this package setting.
    pub fn domain_set_id(&self) -> Option<&str> {
        self.domain_set_id.as_deref()
    }

    /// Persisted `ApplicationInfo.flags` facts owned by Package settings.
    pub fn public_flags(&self) -> u32 {
        self.public_flags
    }

    /// Persisted `ApplicationInfo.privateFlags` facts owned by Package settings.
    pub fn private_flags(&self) -> u32 {
        self.private_flags
    }

    /// Root native-library path persisted for uninstall and per-user installd linking.
    pub fn native_library_path(&self) -> Option<&str> {
        self.native_library_path.as_deref()
    }

    /// Primary ABI selected by Package ABI reconciliation.
    pub fn primary_cpu_abi(&self) -> Option<&str> {
        self.primary_cpu_abi.as_deref()
    }

    /// Secondary ABI selected for a multi-architecture package.
    pub fn secondary_cpu_abi(&self) -> Option<&str> {
        self.secondary_cpu_abi.as_deref()
    }

    /// Persisted authorized install ABI override.
    pub fn cpu_abi_override(&self) -> Option<&str> {
        self.cpu_abi_override.as_deref()
    }

    /// Explicit installer package, before preload/sideload fallback semantics are applied.
    pub fn installer_package(&self) -> Option<&str> {
        self.installer_package.as_deref()
    }

    /// Package that initiated installation, when it is still installed.
    pub fn initiating_package(&self) -> Option<&str> {
        if self.initiating_package_uninstalled {
            None
        } else {
            self.initiating_package.as_deref()
        }
    }

    /// Package allowed to own updates for this package.
    pub fn update_owner_package(&self) -> Option<&str> {
        self.update_owner_package.as_deref()
    }

    /// ADB-installed override persisted by PackageManager settings.
    pub fn force_queryable_override(&self) -> bool {
        self.force_queryable_override
    }

    /// Installer category hint retained in the same PackageSetting across snapshots.
    pub fn category_override(&self) -> i32 {
        self.category_override
    }

    /// SDK-library dependencies persisted for boot reconstruction.
    pub fn uses_sdk_libraries(&self) -> &[VersionedLibrarySetting] {
        &self.uses_sdk_libraries
    }

    /// Static shared-library dependencies persisted for boot reconstruction.
    pub fn uses_static_libraries(&self) -> &[VersionedLibrarySetting] {
        &self.uses_static_libraries
    }

    /// Whether PackageManager persisted the package as a system image package.
    pub fn is_system(&self) -> bool {
        self.public_flags & FLAG_SYSTEM != 0
    }

    /// Whether this is the `/data/app` replacement of a disabled system-image package.
    pub fn is_updated_system_app(&self) -> bool {
        self.public_flags & FLAG_UPDATED_SYSTEM_APP != 0
    }

    /// Matches `PackageStateInternal.isPrivileged()` for AppOps restriction bypass policy.
    pub fn is_privileged(&self) -> bool {
        self.private_flags & PRIVATE_FLAG_PRIVILEGED != 0
    }

    /// Whether Package settings persisted this as an OEM partition package.
    pub fn is_oem(&self) -> bool {
        self.private_flags & PRIVATE_FLAG_OEM != 0
    }

    /// Whether Package settings persisted this as a vendor partition package.
    pub fn is_vendor(&self) -> bool {
        self.private_flags & PRIVATE_FLAG_VENDOR != 0
    }

    /// Whether Package settings persisted this as a product partition package.
    pub fn is_product(&self) -> bool {
        self.private_flags & PRIVATE_FLAG_PRODUCT != 0
    }

    /// Whether Package settings persisted this as a system-ext partition package.
    pub fn is_system_ext(&self) -> bool {
        self.private_flags & PRIVATE_FLAG_SYSTEM_EXT != 0
    }

    /// Whether Package settings persisted this as an ODM partition package.
    pub fn is_odm(&self) -> bool {
        self.private_flags & PRIVATE_FLAG_ODM != 0
    }

    /// Matches `SigningDetails.signaturesMatchExactly` for current signer sets.
    pub fn signatures_match_exactly(&self, other: &Self) -> bool {
        !self.current_signers.is_empty()
            && self.current_signers.len() == other.current_signers.len()
            && self
                .current_signers
                .iter()
                .all(|signer| other.current_signers.contains(signer))
            && other
                .current_signers
                .iter()
                .all(|signer| self.current_signers.contains(signer))
    }

    /// ComputerEngine.checkSignaturesInternal: current signer sets first, then the oldest
    /// certificate when either package has a rotation lineage. This legacy API comparison is
    /// distinct from permission-capability and scan-time platform-signature checks.
    pub fn signatures_match_for_legacy_api(&self, other: &Self) -> bool {
        if self.signatures_match_exactly(other) {
            return true;
        }
        if self.past_signers.is_empty() && other.past_signers.is_empty() {
            return false;
        }
        let own: &[CertificateBytes] = self.past_signers.first()
            .map_or(self.current_signers.as_slice(), std::slice::from_ref);
        let theirs: &[CertificateBytes] = other.past_signers.first()
            .map_or(other.current_signers.as_slice(), std::slice::from_ref);
        !own.is_empty() && own.len() == theirs.len()
            && own.iter().all(|signer| theirs.contains(signer))
            && theirs.iter().all(|signer| own.contains(signer))
    }

    /// PMS.isPlatformSigned: package.hasAncestorOrSelf(platform), or the platform grants
    /// this package's signer PERMISSION capability. This is not the scan-time exact match.
    pub fn is_platform_signed_by(&self, platform: &Self) -> bool {
        if self.current_signers.is_empty() || platform.current_signers.is_empty() {
            return false;
        }
        let descendant = if platform.current_signers.len() > 1 {
            self.signatures_match_exactly(platform)
        } else {
            self.has_signing_certificate(&platform.current_signers[0], 0)
        };
        descendant || if self.current_signers.len() > 1 {
            platform.signatures_match_exactly(self)
        } else {
            platform.has_signing_certificate(&self.current_signers[0], 4)
        }
    }

    // SigningDetails.hasCertificateInternal: exclude the current entry from the lineage
    // capability check; an equal current single signer always grants every capability.
    fn has_signing_certificate(&self, certificate: &[u8], flags: u32) -> bool {
        self.past_signers.iter().take(self.past_signers.len().saturating_sub(1))
            .enumerate().any(|(index, signer)| signer.as_slice() == certificate
                && (flags == 0 || self.past_signer_flags.get(index)
                    .map_or(false, |capabilities| capabilities & flags == flags)))
            || (self.current_signers.len() == 1 && self.current_signers[0].as_slice() == certificate)
    }

    /// Current signing certificate byte strings in AOSP `Signature` representation.
    pub fn current_signing_certificates(&self) -> &[CertificateBytes] {
        &self.current_signers
    }

    pub(crate) fn shared_current_signing_certificates(&self) -> Arc<Vec<CertificateBytes>> {
        Arc::clone(&self.current_signers)
    }

    pub(crate) fn shared_past_signing_certificates(&self) -> Arc<Vec<CertificateBytes>> {
        Arc::clone(&self.past_signers)
    }

    /// Persisted `SigningDetails.SignatureSchemeVersion` value.
    pub fn signing_scheme_version(&self) -> i32 {
        self.signing_scheme_version
    }

    /// Returns the SHA-256 digest for one current signer, when that index exists.
    pub fn current_signing_certificate_sha256(&self, index: usize) -> Option<[u8; 32]> {
        self.current_signers
            .get(index)
            .map(|certificate| sha256(certificate))
    }

    /// Past signing lineage, including the current signer as its final item when present.
    pub fn past_signing_certificates(&self) -> &[CertificateBytes] {
        &self.past_signers
    }

    /// Capability flags corresponding to `past_signing_certificates` by index.
    pub fn past_signing_certificate_flags(&self) -> &[u32] {
        &self.past_signer_flags
    }

    /// Computes exactly the three location bits returned by `PackageManagerNative`.
    pub fn location_flags(&self) -> i32 {
        let mut result = 0;
        if self.public_flags & FLAG_SYSTEM != 0 {
            result |= LOCATION_SYSTEM;
        }
        if self.private_flags & PRIVATE_FLAG_VENDOR != 0 {
            result |= LOCATION_VENDOR;
        }
        if self.private_flags & PRIVATE_FLAG_PRODUCT != 0 {
            result |= LOCATION_PRODUCT;
        }
        result
    }

    /// Matches `ApplicationInfo.isAudioPlaybackCaptureAllowed()`.
    pub fn is_audio_playback_capture_allowed(&self) -> bool {
        self.private_flags & PRIVATE_FLAG_ALLOW_AUDIO_PLAYBACK_CAPTURE != 0
    }

    /// Matches `SigningDetails.hasSha256Certificate` for current and past single-signer history.
    pub fn has_sha256_signing_certificate(&self, certificate: &[u8]) -> bool {
        if !self.past_signers.is_empty()
            && self.past_signers[..self.past_signers.len() - 1]
                .iter()
                .any(|signer| sha256(signer).as_slice() == certificate)
        {
            return true;
        }
        self.current_signers.len() == 1
            && sha256(&self.current_signers[0]).as_slice() == certificate
    }
}

// Settings snapshots retain the same immutable rows until the original owner
// writes that index/row. These helpers add no authority, monitor or callback.
type PackageSettingRows = Arc<BTreeMap<String, Arc<PackageSettingRecord>>>;

#[inline(never)]
fn mutable_package_setting<'a>(rows: &'a mut PackageSettingRows, name: &str)
    -> Option<&'a mut PackageSettingRecord> {
    if !rows.contains_key(name) { return None; }
    Arc::make_mut(rows).get_mut(name).map(Arc::make_mut)
}

#[inline(never)]
fn remove_package_setting(rows: &mut PackageSettingRows, name: &str)
    -> Option<PackageSettingRecord> {
    if !rows.contains_key(name) { return None; }
    Arc::make_mut(rows).remove(name).map(|record|
        Arc::try_unwrap(record).unwrap_or_else(|record| record.as_ref().clone()))
}

/// Immutable index reconstructed from the Package owner settings file.
#[derive(Clone, Debug, Default)]
pub struct PackageSettingsRegistry {
    // Each original index is shared by immutable Settings views. Its original
    // mutation sites explicitly detach; no lock, authority, or write is added.
    packages: PackageSettingRows,
    // Snapshot readers share the unchanged ArrayMap key order. Mutations keep
    // their original insertion/removal points and detach only when necessary.
    package_order: Arc<Vec<String>>,
    disabled_system_packages: PackageSettingRows,
    shared_users: Arc<HashMap<u32, String>>,
    shared_user_records: Arc<BTreeMap<String, Arc<SharedUserSettingRecord>>>,
    // Computer generations share the unchanged root document and certificate projection.
    // Settings writes detach the top-level list, then only the XML nodes they mutate.
    root_attributes: Arc<BTreeMap<String, AttributeValue>>,
    contents: Arc<Vec<PreservedContent>>,
    certificate_pool: Arc<Vec<Option<CertificateBytes>>>,
    // Settings' original transient LegacyPermissionState. Snapshot copies keep
    // the same immutable table until this owner actually writes/removes state;
    // unrelated overlay/user-state publications do not clone every grant.
    legacy_permission_states: Arc<BTreeMap<(PackageLegacyPermissionOwner, u32), PackageLegacyUidState>>,
    install_permissions_fixed: Arc<BTreeSet<String>>,
}

/// One original legacy grant read by Settings before Permission's startup handoff.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageLegacyPermissionGrant {
    /// Permission name from the preserved Package/runtime-permission file.
    pub name: Option<String>,
    /// Persisted grant bit, not a permission decision made by Package.
    pub granted: bool,
    /// Persisted permission flags.
    pub flags: u32,
}

/// The actual Settings object holding a transient LegacyPermissionState.
/// A package using a shared appId still has its own state, distinct from its SharedUserSetting.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum PackageLegacyPermissionOwner {
    /// The same PackageSetting selected from the Settings package map.
    Package(String),
    /// The same SharedUserSetting selected from the Settings shared-user map.
    SharedUser(String),
}

/// One PackageSetting/SharedUserSetting's per-user transient LegacyPermissionState.
#[derive(Clone, Debug, Default)]
pub struct PackageLegacyUidState {
    /// Original RuntimePermissionPersistence missing-entry marker.
    pub missing: bool,
    /// Legacy grants merged in file traversal order.
    pub permissions: Vec<PackageLegacyPermissionGrant>,
}

/// One Permission-owned LegacyPermission projection carried into Settings' outer write.
#[derive(Clone, Debug)]
pub struct PackageLegacyPermissionRecord {
    /// Original permission name.
    pub name: String,
    /// Owning package; absent names are omitted by LegacyPermission.write.
    pub package_name: Option<String>,
    /// Complete PermissionInfo protection bits.
    pub protection_level: u32,
    /// Whether this is TYPE_DYNAMIC.
    pub dynamic: bool,
    /// Dynamic permission resource icon.
    pub icon: u32,
    /// Dynamic permission non-localized label.
    pub label: Option<String>,
}

/// DomainVerification-owned top-level sections recovered from Package's one `packages.xml`.
///
/// Each present value is a self-contained ABX document rooted at the named section. Package owns
/// only extraction and replay into its outer transaction; it does not decode or retain Domain
/// state outside the preserved settings document.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PackageDomainVerificationSettingsFragments {
    /// Self-contained ABX/text fragment rooted at `<domain-verifications>`; `None` means the tag
    /// was absent from the recovered outer document.
    pub modern: Option<Vec<u8>>,
    /// Self-contained ABX/text fragment rooted at `<domain-verifications-legacy>`; `None` means
    /// the tag was absent from the recovered outer document.
    pub legacy: Option<Vec<u8>>,
}

/// DomainVerification's one authority for allocating a new `domainSetId`.
///
/// Package invokes this only while building an uncommitted next settings transaction for a
/// package whose persisted ID is absent or empty. The implementation must delegate to the one live
/// `DomainVerificationManagerInternal.generateNewId()` adapter; Package never synthesizes a
/// second UUID authority or caches a generated value outside that transaction.
pub trait PackageDomainSetIdSource: Send + Sync + 'static {
    /// Allocates one new DomainVerification domain-set ID.
    fn generate_new_id(&self) -> Result<String, String>;
}

/// One legacy `IntentFilterVerificationInfo` status found below an outer `<package>` setting.
///
/// The outer Package name, rather than the old nested tag's `packageName` attribute, is the
/// identity passed to DomainVerification just as API-34 `Settings.readPackageLPw` does. This is
/// a short-lived parser projection; the status itself remains DomainVerification-owned state.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageLegacyDomainVerificationStatus {
    package_name: String,
    status: i32,
}

impl PackageLegacyDomainVerificationStatus {
    /// Name of the enclosing Package setting.
    pub fn package_name(&self) -> &str {
        &self.package_name
    }

    /// Raw legacy verification status, including API-34's `-1` malformed/absent fallback.
    pub fn status(&self) -> i32 {
        self.status
    }
}

#[derive(Clone, Debug)]
pub(crate) struct PendingPackageSetting {
    pub(crate) name: String,
    pub(crate) code_path: String,
    /// Exact nullable volume selected by the same scan or install-session authority as
    /// `code_path`; `None` is AOSP's internal-private-volume value.
    pub(crate) volume_uuid: Option<String>,
    pub(crate) app_id: u32,
    pub(crate) shared_user_name: Option<String>,
    pub(crate) public_flags: u32,
    pub(crate) private_flags: u32,
    pub(crate) version_code: i64,
    pub(crate) installer_package: Option<String>,
    pub(crate) initiating_package: Option<String>,
    pub(crate) update_owner_package: Option<String>,
    pub(crate) force_queryable_override: bool,
    pub(crate) uses_sdk_libraries: Vec<VersionedLibrarySetting>,
    pub(crate) uses_static_libraries: Vec<VersionedLibrarySetting>,
    pub(crate) signing_scheme_version: i32,
    pub(crate) current_signers: Vec<CertificateBytes>,
    pub(crate) past_signers: Vec<CertificateBytes>,
    pub(crate) past_signer_flags: Vec<u32>,
    pub(crate) modified_time_millis: i64,
    pub(crate) legacy_first_install_time_millis: i64,
    pub(crate) update_time_millis: i64,
    pub(crate) domain_set_id: String,
}

#[derive(Clone, Debug)]
pub(crate) struct PendingSharedUserSetting {
    pub(crate) name: String,
    pub(crate) app_id: u32,
    pub(crate) signing_scheme_version: i32,
    pub(crate) current_signers: Vec<CertificateBytes>,
    pub(crate) past_signers: Vec<CertificateBytes>,
    pub(crate) past_signer_flags: Vec<u32>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct SettingsMutationError(String);

impl fmt::Display for SettingsMutationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "invalid package settings mutation: {}", self.0)
    }
}

impl std::error::Error for SettingsMutationError {}

#[derive(Clone, Debug, PartialEq)]
enum PreservedContent {
    // Immutable XML nodes are shared by Settings snapshots. A mutation detaches only
    // its path; neither a scan rollback nor an unrelated snapshot copies the whole tree.
    Element(Arc<PreservedElement>),
    Text(String),
}

impl PreservedContent {
    fn element(element: PreservedElement) -> Self { Self::Element(Arc::new(element)) }
}

// PMS's retained XML rows are usually sparse. A BTree leaf reserves eleven
// String/AttributeValue slots (632 bytes) even for one attribute. Keep only
// present rows, in the same String::Ord order, using ordinary Rust Vec storage.
// Snapshots/owners still control their own COW; this container holds no leases.
#[derive(Clone, Default, PartialEq)]
pub(super) struct PreservedAttributes(Vec<(String, AttributeValue)>);

type PreservedAttributeIter<'a> = std::iter::Map<
    std::slice::Iter<'a, (String, AttributeValue)>,
    fn(&'a (String, AttributeValue)) -> (&'a String, &'a AttributeValue)>;

fn attribute_pair(pair: &(String, AttributeValue)) -> (&String, &AttributeValue) {
    (&pair.0, &pair.1)
}

impl PreservedAttributes {
    fn position(&self, key: &str) -> Result<usize, usize> {
        self.0.binary_search_by(|(name, _)| name.as_str().cmp(key))
    }
    pub(super) fn get(&self, key: &str) -> Option<&AttributeValue> {
        self.position(key).ok().map(|index| &self.0[index].1)
    }
    pub(super) fn contains_key(&self, key: &str) -> bool { self.position(key).is_ok() }
    pub(super) fn insert(&mut self, key: String, value: AttributeValue) -> Option<AttributeValue> {
        match self.position(&key) {
            Ok(index) => Some(std::mem::replace(&mut self.0[index].1, value)),
            Err(index) => { self.0.insert(index, (key, value)); None }
        }
    }
    pub(super) fn remove(&mut self, key: &str) -> Option<AttributeValue> {
        self.position(key).ok().map(|index| self.0.remove(index).1)
    }
    pub(super) fn iter(&self) -> PreservedAttributeIter<'_> {
        self.0.iter().map(attribute_pair)
    }
}
impl From<BTreeMap<String, AttributeValue>> for PreservedAttributes {
    fn from(attributes: BTreeMap<String, AttributeValue>) -> Self {
        // Reserve the exact row count, avoiding Vec's four-row growth floor for
        // the common one-attribute node. BTreeMap yields the original key order.
        let mut rows = Vec::with_capacity(attributes.len());
        rows.extend(attributes);
        Self(rows)
    }
}
impl fmt::Debug for PreservedAttributes {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output.debug_map().entries(self.iter()).finish()
    }
}
impl<'a> IntoIterator for &'a PreservedAttributes {
    type Item = (&'a String, &'a AttributeValue);
    type IntoIter = PreservedAttributeIter<'a>;
    fn into_iter(self) -> Self::IntoIter { self.iter() }
}

#[derive(Clone, Debug, PartialEq)]
struct PreservedElement {
    name: String,
    attributes: PreservedAttributes,
    contents: Vec<PreservedContent>,
}

impl PackageSettingsRegistry {
    /// Reads LegacyPermissionSettings definitions from the winning preserved document.
    /// Built-in CONFIG/GID ownership stays with Permission's SystemConfig registry.
    pub fn legacy_permission_records(&self, trees: bool) -> Vec<PackageLegacyPermissionRecord> {
        let tag = if trees { "permission-trees" } else { "permissions" };
        self.contents.iter().filter_map(|content| {
            let PreservedContent::Element(section) = content else { return None; };
            (section.name == tag).then_some(section)
        }).flat_map(|section| &section.contents).filter_map(|content| {
            let PreservedContent::Element(item) = content else { return None; };
            if item.name != "item" { return None; }
            let name = item.attributes.get("name")?.as_string()?;
            let package_name = item.attributes.get("package")?.as_string()?;
            Some(PackageLegacyPermissionRecord {
                name, package_name: Some(package_name),
                protection_level: item.attributes.get("protection").and_then(AttributeValue::as_i64).unwrap_or(0) as u32,
                dynamic: item.attributes.get("type").and_then(AttributeValue::as_string).as_deref() == Some("dynamic"),
                icon: item.attributes.get("icon").and_then(AttributeValue::as_i64).unwrap_or(0) as u32,
                label: item.attributes.get("label").and_then(AttributeValue::as_string),
            })
        }).collect()
    }

    /// Reads a PackageSetting's install-fixed marker and its shared/nonshared legacy state.
    /// Absent runtime state retains the XML install permissions, as original Settings does.
    pub fn legacy_uid_permission_state(&self, name: &str, user_id: u32)
        -> Result<(bool, PackageLegacyUidState), String> {
        let setting = self.package(name).ok_or_else(|| format!("missing legacy Package setting {name:?}"))?;
        let (tag, key, owner_name) = if setting.has_shared_user() {
            ("shared-user", "name", self.shared_user_name(setting.app_id())
                .ok_or_else(|| format!("Missing shared user for package: {name}"))?)
        } else { ("package", "name", name) };
        let owner = self.top_level_element(tag, key, owner_name);
        let perms = owner.and_then(|owner| owner.contents.iter().find_map(|content| {
            let PreservedContent::Element(perms) = content else { return None; };
            (perms.name == "perms").then_some(perms)
        }));
        let fixed = self.install_permissions_fixed.contains(name)
            || (!setting.has_shared_user() && perms.is_some());
        let mut state = PackageLegacyUidState::default();
        if let Some(perms) = perms {
            for content in &perms.contents {
                let PreservedContent::Element(item) = content else { continue; };
                if item.name != "item" { continue; }
                let name = item.attributes.get("name").and_then(AttributeValue::as_string);
                let flags = item.attributes.get("flags").and_then(|value| match value {
                    AttributeValue::String(value) => u32::from_str_radix(value, 16).ok(),
                    value => value.as_i64().map(|value| value as u32),
                }).unwrap_or(0);
                state.permissions.push(PackageLegacyPermissionGrant { name, flags,
                    granted: item.attributes.get("granted").and_then(AttributeValue::as_bool).unwrap_or(true) });
            }
        }
        let runtime_owner = if setting.has_shared_user() {
            PackageLegacyPermissionOwner::SharedUser(owner_name.to_owned())
        } else {
            PackageLegacyPermissionOwner::Package(owner_name.to_owned())
        };
        if let Some(runtime) = self.legacy_permission_states.get(&(runtime_owner, user_id)) {
            state.missing = runtime.missing;
            for permission in &runtime.permissions {
                if let Some(existing) = state.permissions.iter_mut().find(|existing| existing.name == permission.name) {
                    *existing = permission.clone();
                } else { state.permissions.push(permission.clone()); }
            }
        }
        Ok((fixed, state))
    }

    /// Original present package entry sets installPermissionsFixed; shared entries do not.
    pub fn mark_legacy_install_permissions_fixed(&mut self, name: &str) {
        if !self.install_permissions_fixed.contains(name) {
            Arc::make_mut(&mut self.install_permissions_fixed).insert(name.to_owned());
        }
    }

    /// Writes only the original transient LegacyPermissionState during Settings file recovery.
    pub fn record_legacy_permission_state(&mut self, owner: PackageLegacyPermissionOwner, user_id: u32,
        permissions: Option<Vec<PackageLegacyPermissionGrant>>, missing: bool) {
        let state = Arc::make_mut(&mut self.legacy_permission_states).entry((owner, user_id)).or_default();
        state.missing |= missing;
        if let Some(permissions) = permissions {
            for permission in permissions {
                if let Some(existing) = state.permissions.iter_mut().find(|existing| existing.name == permission.name) {
                    *existing = permission;
                } else { state.permissions.push(permission); }
            }
        }
    }

    /// Permission has imported these boot recovery rows into its live UID state.
    #[cfg(target_os = "android")]
    pub fn finish_boot_permission_import(&mut self) {
        self.legacy_permission_states = Arc::default();
        self.install_permissions_fixed = Arc::default();
    }

    /// Replaces only LegacyPermissionSettings' two sections from the live Permission owner.
    /// Input order is the original Permission registry's ArrayMap order; no UID/GID is stored.
    pub fn replace_legacy_permissions(
        &mut self, permissions: &[PackageLegacyPermissionRecord],
        trees: &[PackageLegacyPermissionRecord],
    ) {
        let section = |name: &str, records: &[PackageLegacyPermissionRecord]| {
            let contents = records.iter().filter_map(|record| {
                let package_name = record.package_name.as_ref()?;
                let count = 2 + usize::from(record.protection_level != 0) + if record.dynamic {
                    1 + usize::from(record.icon != 0) + usize::from(record.label.is_some())
                } else { 0 };
                let mut attributes = Vec::with_capacity(count);
                // This is the same sorted attribute order as PreservedAttributes' map input.
                if record.dynamic {
                    if record.icon != 0 {
                        attributes.push(("icon".to_owned(), AttributeValue::Int(record.icon as i32)));
                    }
                    if let Some(label) = &record.label {
                        attributes.push(("label".to_owned(), AttributeValue::String(label.clone())));
                    }
                }
                attributes.push(("name".to_owned(), AttributeValue::String(record.name.clone())));
                attributes.push(("package".to_owned(), AttributeValue::String(package_name.clone())));
                if record.protection_level != 0 {
                    attributes.push(("protection".to_owned(), AttributeValue::Int(record.protection_level as i32)));
                }
                if record.dynamic {
                    attributes.push(("type".to_owned(), AttributeValue::String("dynamic".to_owned())));
                }
                Some(PreservedContent::element(PreservedElement {
                    name: "item".to_owned(), attributes: PreservedAttributes(attributes), contents: Vec::new(),
                }))
            }).collect();
            PreservedContent::element(PreservedElement {
                name: name.to_owned(), attributes: PreservedAttributes::default(), contents,
            })
        };
        let mut index = None;
        let mut contents = Vec::with_capacity(self.contents.len() + 2);
        for content in self.contents.iter() {
            if let PreservedContent::Element(element) = content {
                if matches!(element.name.as_str(), "permissions" | "permission-trees") {
                    index.get_or_insert(contents.len());
                    continue;
                }
                if matches!(element.name.as_str(), "package" | "updated-package" | "shared-user") {
                    index.get_or_insert(contents.len());
                }
            }
            contents.push(content.clone());
        }
        let index = index.unwrap_or(contents.len());
        contents.splice(index..index, [section("permission-trees", trees), section("permissions", permissions)]);
        self.contents = Arc::new(contents);
    }

    /// Loads Android 14 ABX or upgrade-compatible text XML package settings from disk.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, SettingsLoadError> {
        Self::parse(std::fs::File::open(path)?)
    }

    /// Loads `/data/system/packages.xml` with AOSP backup/main/reserve crash recovery.
    ///
    /// This may delete invalid Package-owned candidates, matching `ResilientAtomicFile`.
    pub fn load_resilient(
        system_dir: impl AsRef<Path>,
    ) -> Result<ReadOutcome<Self>, ResilientReadError> {
        ResilientFileSet::package_settings(system_dir).read_with(Self::parse)
    }

    /// Parses a complete package settings stream and validates security-relevant references.
    pub fn parse(mut reader: impl Read) -> Result<Self, SettingsLoadError> {
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes)?;
        if bytes.starts_with(ABX_MAGIC) {
            parse_abx(&bytes)
        } else {
            parse_text_xml(&bytes)
        }
    }

    /// `Settings.getRenamedPackageLPr`: the last complete top-level new/old pair wins.
    /// Read the same preserved settings authority, without a second mutable rename table.
    /// Missing attributes are ignored; empty names are not treated as missing attributes.
    pub fn renamed_package(&self, package_name: &str) -> Option<String> {
        self.contents.iter().rev().find_map(|content| {
            let PreservedContent::Element(element) = content else {
                return None;
            };
            if !element_matches(element, "renamed-package", "new", package_name) {
                return None;
            }
            element.attributes.get("old").and_then(AttributeValue::as_string)
        })
    }

    /// Serializes the complete preserved Package settings document as Android Binary XML.
    /// Semantic fields currently indexed by this owner and unrelated settings sections are both
    /// retained; this method never emits a reduced query-only `packages.xml`.
    pub fn write_abx(&self, output: impl Write) -> io::Result<()> {
        let mut contents = self.contents.as_ref().clone();
        // Both original writePackageLPr and writeDisabledSysPackageLPr emit these actual
        // PackageSetting fields, even when an older input omitted the default attributes.
        for content in &mut contents {
            let PreservedContent::Element(element) = content else { continue; };
            let record = element.attributes.get("name").and_then(AttributeValue::as_string)
                .and_then(|name| match element.name.as_str() {
                    "package" => self.packages.get(&name),
                    "updated-package" => self.disabled_system_packages.get(&name),
                    _ => None,
                });
            if let Some(record) = record {
                // The read snapshot commonly already has these exact typed values.
                // Keep its immutable element instead of cloning the entire attribute
                // map merely to replace two unchanged entries on every write.
                if matches!(element.attributes.get("loadingProgress"),
                    Some(AttributeValue::Float(value))
                        if value.to_bits() == record.loading_progress().to_bits())
                    && matches!(element.attributes.get("loadingCompletedTime"),
                        Some(AttributeValue::Long(value)) if *value == record.loading_completed_time)
                {
                    continue;
                }
                let element = Arc::make_mut(element);
                element.attributes.insert("loadingProgress".to_owned(),
                    AttributeValue::Float(record.loading_progress()));
                element.attributes.insert("loadingCompletedTime".to_owned(),
                    AttributeValue::Long(record.loading_completed_time));
            }
        }
        canonicalize_signature_indices(&mut contents, &self.certificate_pool)?;
        let mut writer = Writer::new(output)?;
        writer.start_document()?;
        writer.start_tag("packages")?;
        write_attributes(&mut writer, self.root_attributes.iter())?;
        for content in &contents {
            write_content(&mut writer, content)?;
        }
        writer.end_tag("packages")?;
        writer.end_document()?;
        let _output = writer.into_inner()?;
        Ok(())
    }

    /// Moves DomainVerification's two top-level settings sections out of the recovered outer
    /// Package document. Duplicate sections are rejected instead of ambiguously merging two
    /// authority timelines; successful extraction removes the preserved bytes so Package does
    /// not retain a second copy of Domain state.
    pub fn take_domain_verification_settings_fragments(
        &mut self,
    ) -> io::Result<PackageDomainVerificationSettingsFragments> {
        let mut fragments = PackageDomainVerificationSettingsFragments::default();
        for content in self.contents.iter() {
            let PreservedContent::Element(element) = content else {
                continue;
            };
            let slot = match element.name.as_str() {
                "domain-verifications" => &mut fragments.modern,
                "domain-verifications-legacy" => &mut fragments.legacy,
                _ => continue,
            };
            if slot.is_some() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("duplicate <{}> in packages.xml", element.name),
                ));
            }
            *slot = Some(encode_preserved_fragment(element)?);
        }
        Arc::make_mut(&mut self.contents).retain(|content| {
            !matches!(
                content,
                PreservedContent::Element(element)
                    if element.name == "domain-verifications"
                        || element.name == "domain-verifications-legacy"
            )
        });
        Ok(fragments)
    }

    /// Returns legacy per-package verification statuses in preserved XML traversal order.
    ///
    /// This mirrors the `TAG_DOMAIN_VERIFICATION` branch in API-34
    /// `Settings.readPackageLPw`: only direct `<domain-verification>` children of an outer
    /// `<package>` participate, the enclosing setting supplies the package name, and a missing
    /// or non-integer `status` is passed as `-1`. Package does not decode the nested domains or
    /// retain these values as DomainVerification state.
    pub fn legacy_domain_verification_statuses(
        &self,
    ) -> Vec<PackageLegacyDomainVerificationStatus> {
        let mut statuses = Vec::new();
        for content in self.contents.iter() {
            let PreservedContent::Element(package) = content else {
                continue;
            };
            if package.name != "package" {
                continue;
            }
            let Some(package_name) = package
                .attributes
                .get("name")
                .and_then(AttributeValue::as_string)
            else {
                continue;
            };
            for child in &package.contents {
                let PreservedContent::Element(domain_verification) = child else {
                    continue;
                };
                if domain_verification.name != "domain-verification" {
                    continue;
                }
                let status = domain_verification
                    .attributes
                    .get("status")
                    .and_then(AttributeValue::as_i32)
                    .unwrap_or(-1);
                statuses.push(PackageLegacyDomainVerificationStatus {
                    package_name: package_name.clone(),
                    status,
                });
            }
        }
        statuses
    }

    /// Removes the system-user default browser retained by the pre-per-user-settings schema.
    ///
    /// Android 14 still accepts the old top-level `<default-browser>` container while reading
    /// `packages.xml`: it calls `readDefaultAppsLPw()` and therefore considers only its direct
    /// nested `<default-browser>` children, with the last one winning.  The normal per-user
    /// `<default-apps>` record is applied afterwards and may supersede this value.  Package's
    /// Role migration consumes both sources under one snapshot mutation and uses this helper to
    /// erase the old source without retaining a second default-app map.
    ///
    /// The outer `Option` distinguishes no old-schema entry from an entry with no `packageName`,
    /// because the Java `ArrayMap` accepts the latter as a nullable value before removal.
    pub fn take_legacy_default_browser_package_name(&mut self) -> Option<Option<String>> {
        let mut saw_default_browser = false;
        let mut package_name = None;
        for content in Arc::make_mut(&mut self.contents) {
            let PreservedContent::Element(default_browser_container) = content else {
                continue;
            };
            if default_browser_container.name != "default-browser" {
                continue;
            }
            Arc::make_mut(default_browser_container).contents.retain(|content| {
                let PreservedContent::Element(default_browser) = content else {
                    return true;
                };
                if default_browser.name != "default-browser" {
                    return true;
                }
                saw_default_browser = true;
                package_name = default_browser
                    .attributes
                    .get("packageName")
                    .and_then(AttributeValue::as_string);
                false
            });
        }
        saw_default_browser.then_some(package_name)
    }

    /// Serializes Package settings while replacing only DomainVerification's two participant
    /// sections with the supplied immutable owner snapshot.
    pub fn write_abx_with_domain_verification(
        &self,
        output: impl Write,
        fragments: &PackageDomainVerificationSettingsFragments,
    ) -> io::Result<()> {
        let modern = fragments
            .modern
            .as_deref()
            .map(|bytes| decode_preserved_fragment(bytes, "domain-verifications"))
            .transpose()?;
        let legacy = fragments
            .legacy
            .as_deref()
            .map(|bytes| decode_preserved_fragment(bytes, "domain-verifications-legacy"))
            .transpose()?;
        let mut contents = replace_domain_verification_contents(&self.contents, modern, legacy);
        canonicalize_signature_indices(&mut contents, &self.certificate_pool)?;
        let mut writer = Writer::new(output)?;
        writer.start_document()?;
        writer.start_tag("packages")?;
        write_attributes(&mut writer, self.root_attributes.iter())?;
        for content in &contents {
            write_content(&mut writer, content)?;
        }
        writer.end_tag("packages")?;
        writer.end_document()?;
        let _output = writer.into_inner()?;
        Ok(())
    }

    /// Commits the complete global settings document with AOSP resilient-file ordering.
    pub fn write_resilient(&self, system_dir: impl AsRef<Path>) -> io::Result<WriteOutcome<()>> {
        ResilientFileSet::package_settings(system_dir)
            .write_with(PACKAGE_SETTINGS_MODE, |output| self.write_abx(output))
    }

    /// Commits Package and DomainVerification settings in the same resilient AtomicFile write.
    pub fn write_resilient_with_domain_verification(
        &self,
        system_dir: impl AsRef<Path>,
        fragments: &PackageDomainVerificationSettingsFragments,
    ) -> io::Result<WriteOutcome<()>> {
        ResilientFileSet::package_settings(system_dir).write_with(PACKAGE_SETTINGS_MODE, |output| {
            self.write_abx_with_domain_verification(output, fragments)
        })
    }

    /// Runs the original Settings error report before ResilientAtomicFile failure cleanup.
    pub fn write_reported_with_domain_verification(
        &self, system_dir: impl AsRef<Path>,
        fragments: &PackageDomainVerificationSettingsFragments,
        report: impl Fn(&io::Error),
    ) -> io::Result<WriteOutcome<()>> {
        ResilientFileSet::package_settings(system_dir).write_with_error_reporter(
            PACKAGE_SETTINGS_MODE,
            |output| self.write_abx_with_domain_verification(output, fragments), report,
        )
    }

    /// Settings' IOException report may itself throw; retain that completion before failWrite.
    pub fn write_fallibly_reported_with_domain_verification<E>(
        &self, system_dir: impl AsRef<Path>,
        fragments: Option<&PackageDomainVerificationSettingsFragments>,
        report: impl Fn(&io::Error) -> Result<(), E>,
    ) -> Result<WriteOutcome<()>, super::resilient::ReportedWriteError<E>> {
        ResilientFileSet::package_settings(system_dir).write_with_fallible_error_reporter(
            PACKAGE_SETTINGS_MODE,
            |output| match fragments {
                Some(fragments) => self.write_abx_with_domain_verification(output, fragments),
                None => self.write_abx(output),
            }, report,
        )
    }

    /// Number of active package settings.
    pub fn len(&self) -> usize {
        self.packages.len()
    }

    /// Returns whether the settings contain no active packages.
    pub fn is_empty(&self) -> bool {
        self.packages.is_empty()
    }

    /// Looks up an exact package setting.
    pub fn package(&self, name: &str) -> Option<&PackageSettingRecord> {
        self.packages.get(name).map(Arc::as_ref)
    }

    /// Original PackageSetting.setLoadingProgress on the same unpublished
    /// Settings working state. The enclosing PMS mutation publishes onChanged
    /// and serializes this same record; no side table or file write is added.
    pub fn set_package_loading_progress(&mut self, name: &str, progress: f32)
        -> Result<(), String> {
        let setting = mutable_package_setting(&mut self.packages, name)
            .ok_or_else(|| format!("unknown package setting {name:?}"))?;
        setting.loading_progress_bits = progress.to_bits();
        let mut element = self.top_level_element("package", "name", name).cloned()
            .ok_or_else(|| format!("package {name:?} has no persisted element"))?;
        element.attributes.insert("loadingProgress".to_owned(), AttributeValue::Float(progress));
        self.replace_or_append_top_level("package", "name", name, element);
        Ok(())
    }

    /// Original completion time, retained independently from progress and not
    /// reset when a non-Incremental scan marks a package fully loaded.
    pub fn set_package_loading_completed_time(&mut self, name: &str, completed_time: i64)
        -> Result<(), String> {
        let setting = mutable_package_setting(&mut self.packages, name)
            .ok_or_else(|| format!("unknown package setting {name:?}"))?;
        setting.loading_completed_time = completed_time;
        let mut element = self.top_level_element("package", "name", name).cloned()
            .ok_or_else(|| format!("package {name:?} has no persisted element"))?;
        element.attributes.insert("loadingCompletedTime".to_owned(), AttributeValue::Long(completed_time));
        self.replace_or_append_top_level("package", "name", name, element);
        Ok(())
    }

    /// Applies Package ABI fields to an unpublished Settings working copy.
    ///
    /// This method performs no persistence and must never be called on the live published
    /// registry. Package's install executor consumes the immutable projection after
    /// `upsert_package` on its cloned transaction, then publishes it only through the same outer
    /// durable commit as the package setting and code-path move.
    pub fn apply_package_abi_projection(
        &mut self,
        projection: &super::abi::PackageAbiSettingsProjection,
    ) -> Result<(), String> {
        let package_name = projection.package_name();
        if !self.packages.contains_key(package_name) {
            return Err(format!(
                "ABI projection references unknown package {package_name:?}"
            ));
        }
        let native_library_path = projection
            .native_library_path()
            .to_str()
            .ok_or_else(|| "ABI native-library path is not UTF-8".to_owned())?
            .to_owned();
        let mut element = self
            .top_level_element("package", "name", package_name)
            .cloned()
            .ok_or_else(|| format!("package {package_name:?} has no persisted element"))?;
        set_string_attribute(
            &mut element,
            "nativeLibraryPath",
            Some(&native_library_path),
        );
        set_string_attribute(&mut element, "primaryCpuAbi", projection.primary_cpu_abi());
        set_string_attribute(
            &mut element,
            "secondaryCpuAbi",
            projection.secondary_cpu_abi(),
        );
        set_string_attribute(
            &mut element,
            "cpuAbiOverride",
            projection.cpu_abi_override(),
        );
        element.attributes.remove("requiredCpuAbi");
        self.replace_or_append_top_level("package", "name", package_name, element);
        let record = mutable_package_setting(&mut self.packages, package_name)
            .expect("Package setting existence was checked above");
        record.native_library_path = Some(native_library_path);
        record.primary_cpu_abi = projection.primary_cpu_abi().map(str::to_owned);
        record.secondary_cpu_abi = projection.secondary_cpu_abi().map(str::to_owned);
        record.cpu_abi_override = projection.cpu_abi_override().map(str::to_owned);
        Ok(())
    }

    /// Updates PackageStateUnserialized's paired library providers and paths together.
    pub(crate) fn set_package_libraries(
        &mut self, package_name: &str, keys: Vec<LibraryKey>, files: Vec<PathBuf>,
    ) -> Result<(), String> {
        let setting = mutable_package_setting(&mut self.packages, package_name)
            .ok_or_else(|| format!("unknown package setting {package_name:?}"))?;
        setting.uses_library_files = files;
        setting.uses_library_keys = keys;
        Ok(())
    }

    /// Settings.updatePackageSetting's versioned-library fields, refreshed from the current
    /// scanned package. Updates the same record and outer serializer; no separate file write.
    pub fn update_package_library_dependencies(
        &mut self,
        package_name: &str,
        sdk: Vec<VersionedLibrarySetting>,
        static_libraries: Vec<VersionedLibrarySetting>,
    ) -> Result<(), String> {
        validate_versioned_library_settings(&sdk, "SDK").map_err(|error| error.to_string())?;
        validate_versioned_library_settings(&static_libraries, "static").map_err(|error| error.to_string())?;
        if !self.packages.contains_key(package_name) {
            return Err(format!("library update references unknown package {package_name:?}"));
        }
        let mut element = self.top_level_element("package", "name", package_name).cloned()
            .ok_or_else(|| format!("package {package_name:?} has no persisted element"))?;
        replace_versioned_library_settings(&mut element, &sdk, &static_libraries);
        self.replace_or_append_top_level("package", "name", package_name, element);
        let record = mutable_package_setting(&mut self.packages, package_name).expect("package checked above");
        record.uses_sdk_libraries = sdk;
        record.uses_static_libraries = static_libraries;
        Ok(())
    }

    /// Applies bundled/preloaded ABI fields to an unpublished disabled-system working copy.
    /// This is consumed by updated-system install/rollback reconciliation in the same outer
    /// Package transaction; it performs no independent persistence or live publication.
    pub fn apply_disabled_system_package_abi_projection(
        &mut self,
        projection: &super::abi::PackageAbiSettingsProjection,
    ) -> Result<(), String> {
        let package_name = projection.package_name();
        if !self.disabled_system_packages.contains_key(package_name) {
            return Err(format!(
                "disabled-system ABI projection references unknown package {package_name:?}"
            ));
        }
        let native_library_path = projection
            .native_library_path()
            .to_str()
            .ok_or_else(|| "disabled-system native-library path is not UTF-8".to_owned())?
            .to_owned();
        let mut element = self
            .top_level_element("updated-package", "name", package_name)
            .cloned()
            .ok_or_else(|| {
                format!("disabled-system package {package_name:?} has no persisted element")
            })?;
        set_string_attribute(
            &mut element,
            "nativeLibraryPath",
            Some(&native_library_path),
        );
        set_string_attribute(&mut element, "primaryCpuAbi", projection.primary_cpu_abi());
        set_string_attribute(
            &mut element,
            "secondaryCpuAbi",
            projection.secondary_cpu_abi(),
        );
        set_string_attribute(
            &mut element,
            "cpuAbiOverride",
            projection.cpu_abi_override(),
        );
        element.attributes.remove("requiredCpuAbi");
        self.replace_or_append_top_level("updated-package", "name", package_name, element);
        let record = mutable_package_setting(&mut self.disabled_system_packages, package_name)
            .expect("Disabled-system setting existence was checked above");
        record.native_library_path = Some(native_library_path);
        record.primary_cpu_abi = projection.primary_cpu_abi().map(str::to_owned);
        record.secondary_cpu_abi = projection.secondary_cpu_abi().map(str::to_owned);
        record.cpu_abi_override = projection.cpu_abi_override().map(str::to_owned);
        Ok(())
    }

    /// Iterates active package settings in stable package-name order.
    pub fn packages(&self) -> impl Iterator<Item = (&str, &PackageSettingRecord)> {
        self.packages
            .iter()
            .map(|(name, package)| (name.as_str(), package.as_ref()))
    }

    /// Iterates active settings in the exact order exposed by AOSP's
    /// `Computer.getPackageStates().valueAt()`. `ArrayMap` orders signed Java string hashes and
    /// retains insertion order within a hash collision chain.
    pub fn packages_in_array_map_order(
        &self,
    ) -> impl Iterator<Item = (&str, &PackageSettingRecord)> {
        self.package_order.iter().map(|name| {
            (
                name.as_str(),
                self.packages
                    .get(name)
                    .expect("Package ArrayMap order references an active setting").as_ref(),
            )
        })
    }

    /// Iterates active Package Settings members in retained document membership order.
    /// `getPackage(uid)` permits any shared-UID member; this does not claim to reproduce
    /// `WatchedArraySet`'s process-specific identity-hash order. Unlike the validating bulk
    /// projection, a caller can stop after its first matching member.
    pub fn active_package_names_for_app_id_in_membership_order(
        &self,
        app_id: u32,
    ) -> impl Iterator<Item = String> + '_ {
        self.contents.iter().filter_map(move |content| {
            let PreservedContent::Element(element) = content else { return None; };
            if element.name != "package" { return None; }
            let name = element.attributes.get("name")?.as_string()?;
            self.packages.get(&name).filter(|setting| setting.app_id() == app_id)
                .map(|_| name)
        })
    }

    /// Returns active package names in the persisted outer `<package>` traversal order.
    ///
    /// API-34 `Settings.readLPw` accumulates package settings in document order and adds those
    /// members to `SharedUserSetting.mPackages`. This retained order differs from the `ArrayMap`
    /// order used by `Computer.getPackageStates()`, but is not a promise of identical
    /// `WatchedArraySet.valueAt` order: that collection sorts by element hash, which defaults to
    /// object identity for PackageSetting. Callers whose API promises only an arbitrary shared
    /// member may select from this order; callers requiring exact array iteration must preserve
    /// the owner collection's hash ordering separately. Install mutations retain a replaced
    /// element's position and append a newly installed setting without a second cache.
    ///
    /// A parsed registry normally makes these checks tautological.  Keeping them here prevents a
    /// damaged or incompletely reconciled settings projection from silently changing a shared
    /// UID's package-result order.
    pub fn package_names_in_persisted_order(&self) -> Result<Vec<String>, String> {
        let mut names = Vec::with_capacity(self.packages.len());
        let mut seen = BTreeSet::new();
        for content in self.contents.iter() {
            let PreservedContent::Element(element) = content else {
                continue;
            };
            if element.name != "package" {
                continue;
            }
            let name = element
                .attributes
                .get("name")
                .and_then(AttributeValue::as_string)
                .filter(|name| !name.is_empty())
                .ok_or_else(|| {
                    "persisted active <package> has no nonempty name attribute".to_owned()
                })?;
            if !self.packages.contains_key(&name) {
                return Err(format!(
                    "persisted active package {name:?} has no indexed Package setting"
                ));
            }
            if !seen.insert(name.clone()) {
                return Err(format!(
                    "persisted active package {name:?} occurs more than once"
                ));
            }
            names.push(name);
        }
        if seen.len() != self.packages.len() {
            let missing = self
                .packages
                .keys()
                .filter(|name| !seen.contains(*name))
                .cloned()
                .collect::<Vec<_>>();
            return Err(format!(
                "indexed Package settings are absent from persisted traversal order: {missing:?}"
            ));
        }
        Ok(names)
    }

    /// Looks up the persisted system-image setting hidden by an updated system app.
    pub fn disabled_system_package(&self, name: &str) -> Option<&PackageSettingRecord> {
        self.disabled_system_packages.get(name).map(Arc::as_ref)
    }

    /// Iterates disabled system-image settings in stable package-name order.
    pub fn disabled_system_packages(&self) -> impl Iterator<Item = (&str, &PackageSettingRecord)> {
        self.disabled_system_packages
            .iter()
            .map(|(name, package)| (name.as_str(), package.as_ref()))
    }

    /// Number of system-image settings hidden by active `/data/app` updates.
    pub fn disabled_system_package_count(&self) -> usize {
        self.disabled_system_packages.len()
    }

    /// Reads the internal-volume `<version>` record. Android represents the internal volume by
    /// omitting `volumeUuid`; external-volume records are deliberately ignored here.
    pub fn internal_version(&self) -> Option<PackageVersionInfo> {
        self.volume_version(None)
    }

    fn volume_version(&self, volume: Option<&str>) -> Option<PackageVersionInfo> {
        self.contents.iter().find_map(|content| {
            let PreservedContent::Element(element) = content else {
                return None;
            };
            if element.name != "version" || element.attributes.get("volumeUuid")
                .and_then(AttributeValue::as_string).as_deref() != volume {
                return None;
            }
            Some(PackageVersionInfo {
                sdk_version: element
                    .attributes
                    .get("sdkVersion")
                    .and_then(AttributeValue::as_i32)
                    .unwrap_or(0),
                database_version: element
                    .attributes
                    .get("databaseVersion")
                    .and_then(AttributeValue::as_i32)
                    .unwrap_or(0),
                build_fingerprint: element
                    .attributes
                    .get("buildFingerprint")
                    .and_then(AttributeValue::as_string),
                partition_fingerprint: element
                    .attributes
                    .get("fingerprint")
                    .and_then(AttributeValue::as_string),
            })
        })
    }

    /// Derives API-34 runtime-permission upgrade handling from the persisted internal-volume
    /// Package version that preceded the current boot transaction.
    ///
    /// Android's RuntimePermissionPersistence compares the retained SDK to R (API 30).
    /// readLPw's finally supplies a missing record; a present zero is still its original value.
    pub fn permission_upgrade_from_pre_r(&self) -> Result<bool, String> {
        let version = self.internal_version().ok_or_else(|| {
            "Package settings have no internal-volume version for Permission boot".to_owned()
        })?;
        Ok(version.sdk_version < 30)
    }

    pub(crate) fn set_internal_version(&mut self, version: &PackageVersionInfo) {
        self.set_volume_version(None, version);
    }

    fn set_volume_version(&mut self, volume: Option<&str>, version: &PackageVersionInfo) {
        let contents = Arc::make_mut(&mut self.contents);
        let existing = contents.iter_mut().find_map(|content| {
            let PreservedContent::Element(element) = content else {
                return None;
            };
            (element.name == "version" && element.attributes.get("volumeUuid")
                .and_then(AttributeValue::as_string).as_deref() == volume)
                .then_some(element)
        });
        let element = if let Some(element) = existing {
            element
        } else {
            contents.push(PreservedContent::element(PreservedElement {
                name: "version".to_owned(),
                attributes: (BTreeMap::new()).into(),
                contents: Vec::new(),
            }));
            let Some(PreservedContent::Element(element)) = contents.last_mut() else {
                unreachable!("new Package version record is not an element")
            };
            element
        };
        let element = Arc::make_mut(element);
        set_string_attribute(element, "volumeUuid", volume);
        element.attributes.insert(
            "sdkVersion".to_owned(),
            AttributeValue::Int(version.sdk_version),
        );
        element.attributes.insert(
            "databaseVersion".to_owned(),
            AttributeValue::Int(version.database_version),
        );
        set_string_attribute(
            element,
            "buildFingerprint",
            version.build_fingerprint.as_deref(),
        );
        set_string_attribute(
            element,
            "fingerprint",
            version.partition_fingerprint.as_deref(),
        );
    }

    /// Looks up the authoritative shared-user name for an appId.
    pub fn shared_user_name(&self, app_id: u32) -> Option<&str> {
        self.shared_users.get(&app_id).map(String::as_str)
    }

    /// Looks up complete shared-user identity and signing state by manifest name.
    pub fn shared_user(&self, name: &str) -> Option<&SharedUserSettingRecord> {
        self.shared_user_records.get(name).map(Arc::as_ref)
    }

    /// Iterates authoritative appId-to-shared-user-name mappings.
    pub fn shared_users(&self) -> impl Iterator<Item = (u32, &str)> {
        self.shared_users
            .iter()
            .map(|(app_id, name)| (*app_id, name.as_str()))
    }

    pub(crate) fn first_available_app_id(&self, start: u32) -> Option<u32> {
        let used = self
            .packages
            .values()
            .map(|package| package.app_id())
            .chain(
                self.disabled_system_packages
                    .values()
                    .map(|package| package.app_id()),
            )
            .chain(self.shared_users.keys().copied())
            .collect::<BTreeSet<_>>();
        (start.max(FIRST_APPLICATION_UID)..=LAST_APPLICATION_UID)
            .find(|app_id| !used.contains(app_id))
    }

    // Reuse only immutable encoding already held by this original Settings pool.
    // Byte equality never authorizes a signer or merges per-Signature capability flags.
    #[inline(never)]
    fn reuse_known_certificate_bytes(&self, current: &mut [CertificateBytes], past: &mut [CertificateBytes]) {
        for certificate in current.iter_mut().chain(past) {
            if let Some(known) = self.certificate_pool.iter().flatten()
                .find(|known| known.as_slice() == certificate.as_slice()) {
                *certificate = known.clone();
            }
        }
    }

    pub(crate) fn upsert_shared_user(
        &mut self,
        mut pending: PendingSharedUserSetting,
    ) -> Result<(), SettingsMutationError> {
        validate_signing_state(
            &pending.current_signers,
            &pending.past_signers,
            &pending.past_signer_flags,
        )?;
        if pending.name.is_empty() {
            return Err(mutation_error("shared-user name is empty"));
        }
        if !self.shared_user_records.contains_key(&pending.name)
            && !(FIRST_APPLICATION_UID..=LAST_APPLICATION_UID).contains(&pending.app_id)
            && platform_shared_user_app_id(&pending.name) != Some(pending.app_id)
        {
            return Err(mutation_error(format!(
                "shared-user appId {} is outside the application range",
                pending.app_id
            )));
        }
        if let Some(existing) = self.shared_user_records.get(&pending.name) {
            if existing.app_id != pending.app_id {
                return Err(mutation_error(format!(
                    "shared-user {:?} changed appId from {} to {}",
                    pending.name, existing.app_id, pending.app_id
                )));
            }
        }
        if let Some(existing_name) = self.shared_users.get(&pending.app_id) {
            if existing_name != &pending.name {
                return Err(mutation_error(format!(
                    "appId {} is already assigned to shared-user {:?}",
                    pending.app_id, existing_name
                )));
            }
        }
        if self
            .packages
            .values()
            .any(|package| package.app_id == pending.app_id && !package.shared_user)
            || self
                .disabled_system_packages
                .values()
                .any(|package| package.app_id == pending.app_id && !package.shared_user)
        {
            return Err(mutation_error(format!(
                "shared-user appId {} collides with a non-shared package",
                pending.app_id
            )));
        }

        self.reuse_known_certificate_bytes(&mut pending.current_signers, &mut pending.past_signers);
        let mut next_certificate_index = next_certificate_index(&self.contents)?;
        let mut element = self
            .top_level_element("shared-user", "name", &pending.name)
            .cloned()
            .unwrap_or_else(|| PreservedElement {
                name: "shared-user".to_owned(),
                attributes: (BTreeMap::new()).into(),
                contents: Vec::new(),
            });
        element.attributes.insert(
            "name".to_owned(),
            AttributeValue::String(pending.name.clone()),
        );
        element.attributes.insert(
            "userId".to_owned(),
            AttributeValue::Int(pending.app_id as i32),
        );
        replace_signatures(
            &mut element,
            pending.signing_scheme_version,
            &pending.current_signers,
            &pending.past_signers,
            &pending.past_signer_flags,
            &mut next_certificate_index,
        )?;
        self.replace_or_append_top_level("shared-user", "name", &pending.name, element);
        Arc::make_mut(&mut self.shared_users).insert(pending.app_id, pending.name.clone());
        Arc::make_mut(&mut self.shared_user_records).insert(
            pending.name.clone(),
            Arc::new(SharedUserSettingRecord {
                name: pending.name,
                app_id: pending.app_id,
                signing_scheme_version: pending.signing_scheme_version,
                current_signers: Arc::new(pending.current_signers),
                past_signers: Arc::new(pending.past_signers),
                past_signer_flags: pending.past_signer_flags,
            }),
        );
        Ok(())
    }

    pub(crate) fn upsert_package(
        &mut self,
        mut pending: PendingPackageSetting,
    ) -> Result<(), SettingsMutationError> {
        validate_signing_state(
            &pending.current_signers,
            &pending.past_signers,
            &pending.past_signer_flags,
        )?;
        validate_versioned_library_settings(&pending.uses_sdk_libraries, "SDK")?;
        validate_versioned_library_settings(&pending.uses_static_libraries, "static")?;
        if pending.name.is_empty() || pending.code_path.is_empty() {
            return Err(mutation_error(
                "package name and code path must be non-empty",
            ));
        }
        let is_new_package = !self.packages.contains_key(&pending.name);
        if is_new_package
            && pending.shared_user_name.is_none()
            && !(FIRST_APPLICATION_UID..=LAST_APPLICATION_UID).contains(&pending.app_id)
        {
            return Err(mutation_error(format!(
                "new package appId {} is outside the application range",
                pending.app_id
            )));
        }
        if let Some(existing) = self.packages.get(&pending.name) {
            if existing.app_id != pending.app_id
                || existing.shared_user != pending.shared_user_name.is_some()
            {
                return Err(mutation_error(format!(
                    "package {:?} attempted to change appId/shared-user ownership",
                    pending.name
                )));
            }
        }
        let legacy_first_install_time_millis = if pending.legacy_first_install_time_millis != 0 {
            pending.legacy_first_install_time_millis
        } else {
            self.packages
                .get(&pending.name)
                .map(|package| package.legacy_first_install_time_millis())
                .unwrap_or(0)
        };
        let existing_abi = self.packages.get(&pending.name).map(|existing| {
            (
                existing.native_library_path.clone(),
                existing.primary_cpu_abi.clone(),
                existing.secondary_cpu_abi.clone(),
                existing.cpu_abi_override.clone(),
            )
        });

        if let Some(shared_user_name) = pending.shared_user_name.as_deref() {
            let shared_user = self.shared_user(shared_user_name).ok_or_else(|| {
                mutation_error(format!("unknown shared-user {shared_user_name:?}"))
            })?;
            if shared_user.app_id != pending.app_id {
                return Err(mutation_error(format!(
                    "shared-user {shared_user_name:?} owns appId {}, not {}",
                    shared_user.app_id, pending.app_id
                )));
            }
        }
        for (name, package) in self.packages.iter() {
            if name == &pending.name || package.app_id != pending.app_id {
                continue;
            }
            let compatible_shared = pending
                .shared_user_name
                .as_deref()
                .map(|shared| {
                    package.shared_user && self.shared_user_name(package.app_id) == Some(shared)
                })
                .unwrap_or(false);
            if !compatible_shared {
                return Err(mutation_error(format!(
                    "appId {} is already owned by package {:?}",
                    pending.app_id, name
                )));
            }
        }

        self.reuse_known_certificate_bytes(&mut pending.current_signers, &mut pending.past_signers);
        let mut next_certificate_index = next_certificate_index(&self.contents)?;
        let mut element = self
            .top_level_element("package", "name", &pending.name)
            .cloned()
            .unwrap_or_else(|| PreservedElement {
                name: "package".to_owned(),
                attributes: (BTreeMap::new()).into(),
                contents: Vec::new(),
            });
        set_string_attribute(&mut element, "name", Some(&pending.name));
        set_string_attribute(&mut element, "codePath", Some(&pending.code_path));
        set_string_attribute(&mut element, "volumeUuid", pending.volume_uuid.as_deref());
        element.attributes.insert(
            "publicFlags".to_owned(),
            AttributeValue::Int(pending.public_flags as i32),
        );
        element.attributes.insert(
            "privateFlags".to_owned(),
            AttributeValue::Int(pending.private_flags as i32),
        );
        element.attributes.insert(
            "ft".to_owned(),
            AttributeValue::Long(pending.modified_time_millis),
        );
        // `it` was the pre-API-34 global first-install time. It is an input for recovery only;
        // Android 14 persists the migrated value in each user's package restrictions instead.
        element.attributes.remove("it");
        element.attributes.insert(
            "ut".to_owned(),
            AttributeValue::Long(pending.update_time_millis),
        );
        element.attributes.insert(
            "version".to_owned(),
            AttributeValue::Long(pending.version_code),
        );
        if pending.shared_user_name.is_some() {
            element.attributes.remove("userId");
            element.attributes.insert(
                "sharedUserId".to_owned(),
                AttributeValue::Int(pending.app_id as i32),
            );
        } else {
            element.attributes.remove("sharedUserId");
            element.attributes.insert(
                "userId".to_owned(),
                AttributeValue::Int(pending.app_id as i32),
            );
        }
        set_string_attribute(
            &mut element,
            "installer",
            pending.installer_package.as_deref(),
        );
        set_string_attribute(
            &mut element,
            "installInitiator",
            pending.initiating_package.as_deref(),
        );
        set_string_attribute(
            &mut element,
            "updateOwner",
            pending.update_owner_package.as_deref(),
        );
        set_bool_attribute(
            &mut element,
            "forceQueryable",
            pending.force_queryable_override,
        );
        set_string_attribute(&mut element, "domainSetId", Some(&pending.domain_set_id));
        replace_versioned_library_settings(
            &mut element,
            &pending.uses_sdk_libraries,
            &pending.uses_static_libraries,
        );
        replace_signatures(
            &mut element,
            pending.signing_scheme_version,
            &pending.current_signers,
            &pending.past_signers,
            &pending.past_signer_flags,
            &mut next_certificate_index,
        )?;

        let record = PackageSettingRecord {
            uses_library_keys: self.packages.get(&pending.name)
                .map(|setting| setting.uses_library_keys.clone()).unwrap_or_default(),
            uses_library_files: self.packages.get(&pending.name)
                .map(|setting| setting.uses_library_files.clone()).unwrap_or_default(),
            name: pending.name.clone(),
            code_path: pending.code_path,
            volume_uuid: pending.volume_uuid,
            app_id: pending.app_id,
            shared_user: pending.shared_user_name.is_some(),
            public_flags: pending.public_flags,
            private_flags: pending.private_flags,
            native_library_path: existing_abi.as_ref().and_then(|value| value.0.clone()),
            primary_cpu_abi: existing_abi.as_ref().and_then(|value| value.1.clone()),
            secondary_cpu_abi: existing_abi.as_ref().and_then(|value| value.2.clone()),
            cpu_abi_override: existing_abi.and_then(|value| value.3),
            version_code: pending.version_code,
            modified_time_millis: pending.modified_time_millis,
            legacy_first_install_time_millis,
            last_update_time_millis: pending.update_time_millis,
            loading_progress_bits: self.packages.get(&pending.name)
                .map_or(0.0_f32.to_bits(), |setting| setting.loading_progress_bits),
            loading_completed_time: self.packages.get(&pending.name)
                .map_or(0, |setting| setting.loading_completed_time),
            domain_set_id: Some(pending.domain_set_id),
            installer_package: pending.installer_package,
            initiating_package: pending.initiating_package,
            initiating_package_uninstalled: false,
            update_owner_package: pending.update_owner_package,
            category_override: self.packages.get(&pending.name)
                .map_or(CATEGORY_UNDEFINED, |setting| setting.category_override),
            force_queryable_override: pending.force_queryable_override,
            uses_sdk_libraries: pending.uses_sdk_libraries,
            uses_static_libraries: pending.uses_static_libraries,
            signing_scheme_version: pending.signing_scheme_version,
            current_signers: Arc::new(pending.current_signers),
            past_signers: Arc::new(pending.past_signers),
            past_signer_flags: pending.past_signer_flags,
        };
        self.replace_or_append_top_level("package", "name", &pending.name, element);
        if is_new_package {
            let inserted = insert_array_order(Arc::make_mut(&mut self.package_order), pending.name.clone());
            debug_assert!(inserted);
        }
        Arc::make_mut(&mut self.packages).insert(pending.name, Arc::new(record));
        Ok(())
    }

    /// Snapshots the built-in setting before an update replaces it with a `/data/app` package.
    ///
    /// Android persists this snapshot as `<updated-package>` without signing state. The system APK
    /// remains the authority for its manifest and signing facts and is reconstructed by boot scan.
    pub(crate) fn disable_system_package(
        &mut self,
        name: &str,
    ) -> Result<bool, SettingsMutationError> {
        if self.disabled_system_packages.contains_key(name) {
            return Ok(false);
        }
        let active = self
            .packages
            .get(name)
            .cloned()
            .ok_or_else(|| mutation_error(format!("unknown package {name:?}")))?;
        if !active.is_system() || active.is_updated_system_app() {
            return Ok(false);
        }
        let source = self
            .top_level_element("package", "name", name)
            .cloned()
            .ok_or_else(|| mutation_error(format!("package {name:?} has no persisted element")))?;

        let mut attributes = BTreeMap::from([
            ("name".to_owned(), AttributeValue::String(name.to_owned())),
            (
                "codePath".to_owned(),
                AttributeValue::String(active.code_path.clone()),
            ),
            (
                "ft".to_owned(),
                AttributeValue::Long(active.modified_time_millis),
            ),
            (
                "ut".to_owned(),
                AttributeValue::Long(active.last_update_time_millis),
            ),
            (
                "version".to_owned(),
                AttributeValue::Long(active.version_code),
            ),
        ]);
        attributes.insert(
            if active.shared_user {
                "sharedUserId"
            } else {
                "userId"
            }
            .to_owned(),
            AttributeValue::Int(active.app_id as i32),
        );
        for attribute in [
            "realName",
            "nativeLibraryPath",
            "primaryCpuAbi",
            "secondaryCpuAbi",
            "cpuAbiOverride",
            "loadingProgress",
            "loadingCompletedTime",
            "appMetadataFilePath",
        ] {
            if let Some(value) = source.attributes.get(attribute) {
                attributes.insert(attribute.to_owned(), value.clone());
            }
        }
        let contents = source
            .contents
            .into_iter()
            .filter(|content| {
                matches!(
                    content,
                    PreservedContent::Element(element)
                        if element.name == "uses-sdk-lib" || element.name == "uses-static-lib"
                )
            })
            .collect();
        Arc::make_mut(&mut self.contents)
            .push(PreservedContent::element(PreservedElement {
                name: "updated-package".to_owned(),
                attributes: attributes.into(),
                contents,
            }));
        // disableSystemPackageLPw retains a copy of the live PackageSetting. The reduced
        // writeDisabledSysPackageLPr representation above is only a disk format: do not
        // apply readDisabledSysPackageLPw's defaults until an actual restart/read occurs.
        Arc::make_mut(&mut self.disabled_system_packages).insert(name.to_owned(), active);
        Ok(true)
    }

    /// Replaces the preloaded half of an updated-system-package pair during OTA scan. The active
    /// `/data/app` setting remains untouched; appId/shared-user ownership must stay identical.
    pub(crate) fn upsert_disabled_system_package(
        &mut self,
        pending: PendingPackageSetting,
    ) -> Result<(), SettingsMutationError> {
        let active = self.packages.get(&pending.name).ok_or_else(|| {
            mutation_error(format!(
                "updated system package {:?} is not active",
                pending.name
            ))
        })?;
        if !active.is_system()
            || !active.is_updated_system_app()
            || active.app_id != pending.app_id
            || active.shared_user != pending.shared_user_name.is_some()
            || pending.volume_uuid.is_some()
            || pending.public_flags & FLAG_SYSTEM == 0
            || !pending.code_path.starts_with('/')
        {
            return Err(mutation_error(format!(
                "preloaded setting for {:?} disagrees with active updated package",
                pending.name
            )));
        }
        let legacy_first_install_time_millis = if pending.legacy_first_install_time_millis != 0 {
            pending.legacy_first_install_time_millis
        } else {
            self.disabled_system_packages
                .get(&pending.name)
                .map(|package| package.legacy_first_install_time_millis())
                .or_else(|| {
                    self.packages
                        .get(&pending.name)
                        .map(|package| package.legacy_first_install_time_millis())
                })
                .unwrap_or(0)
        };
        let existing_abi = self
            .disabled_system_packages
            .get(&pending.name)
            .map(|existing| {
                (
                    existing.native_library_path.clone(),
                    existing.primary_cpu_abi.clone(),
                    existing.secondary_cpu_abi.clone(),
                    existing.cpu_abi_override.clone(),
                )
            });
        let mut element = self
            .top_level_element("updated-package", "name", &pending.name)
            .cloned()
            .unwrap_or_else(|| PreservedElement {
                name: "updated-package".to_owned(),
                attributes: (BTreeMap::new()).into(),
                contents: Vec::new(),
            });
        set_string_attribute(&mut element, "name", Some(&pending.name));
        set_string_attribute(&mut element, "codePath", Some(&pending.code_path));
        // API-34's `writeDisabledSysPackageLPr` never writes `volumeUuid`.
        set_string_attribute(&mut element, "volumeUuid", None);
        element.attributes.insert(
            "ft".to_owned(),
            AttributeValue::Long(pending.modified_time_millis),
        );
        element.attributes.remove("it");
        element.attributes.insert(
            "ut".to_owned(),
            AttributeValue::Long(pending.update_time_millis),
        );
        element.attributes.insert(
            "version".to_owned(),
            AttributeValue::Long(pending.version_code),
        );
        if pending.shared_user_name.is_some() {
            element.attributes.remove("userId");
            element.attributes.insert(
                "sharedUserId".to_owned(),
                AttributeValue::Int(pending.app_id as i32),
            );
        } else {
            element.attributes.remove("sharedUserId");
            element.attributes.insert(
                "userId".to_owned(),
                AttributeValue::Int(pending.app_id as i32),
            );
        }
        replace_versioned_library_settings(
            &mut element,
            &pending.uses_sdk_libraries,
            &pending.uses_static_libraries,
        );
        self.replace_or_append_top_level("updated-package", "name", &pending.name, element);
        let name = pending.name.clone();
        let record = PackageSettingRecord {
            uses_library_keys: self.disabled_system_packages.get(&pending.name)
                .map(|setting| setting.uses_library_keys.clone()).unwrap_or_default(),
            uses_library_files: self.disabled_system_packages.get(&pending.name)
                .map(|setting| setting.uses_library_files.clone()).unwrap_or_default(),
            name: pending.name.clone(),
            code_path: pending.code_path,
            volume_uuid: None,
            app_id: pending.app_id,
            shared_user: pending.shared_user_name.is_some(),
            public_flags: FLAG_SYSTEM,
            private_flags: pending.private_flags,
            native_library_path: existing_abi.as_ref().and_then(|value| value.0.clone()),
            primary_cpu_abi: existing_abi.as_ref().and_then(|value| value.1.clone()),
            secondary_cpu_abi: existing_abi.as_ref().and_then(|value| value.2.clone()),
            cpu_abi_override: existing_abi.and_then(|value| value.3),
            version_code: pending.version_code,
            modified_time_millis: pending.modified_time_millis,
            legacy_first_install_time_millis,
            last_update_time_millis: pending.update_time_millis,
            loading_progress_bits: self.disabled_system_packages.get(&pending.name)
                .or_else(|| self.packages.get(&pending.name))
                .map_or(0.0_f32.to_bits(), |setting| setting.loading_progress_bits),
            loading_completed_time: self.disabled_system_packages.get(&pending.name)
                .or_else(|| self.packages.get(&pending.name))
                .map_or(0, |setting| setting.loading_completed_time),
            domain_set_id: None,
            installer_package: None,
            initiating_package: None,
            initiating_package_uninstalled: false,
            update_owner_package: None,
            category_override: CATEGORY_UNDEFINED,
            force_queryable_override: false,
            uses_sdk_libraries: pending.uses_sdk_libraries,
            uses_static_libraries: pending.uses_static_libraries,
            signing_scheme_version: 0,
            current_signers: Arc::new(Vec::new()),
            past_signers: Arc::new(Vec::new()),
            past_signer_flags: Vec::new(),
        };
        Arc::make_mut(&mut self.disabled_system_packages).insert(name, Arc::new(record));
        Ok(())
    }

    /// Original KeySetManager.removeAppKeySetDataLPw for a boot removal, operating on this
    /// Settings authority's preserved key-set graph. Signing/alias references, not upgrade
    /// references, own key sets; public keys are kept while any surviving key set uses them.
    pub fn remove_boot_package_key_sets(&mut self, name: &str) {
        let mut removed_ids = BTreeSet::new();
        for content in Arc::make_mut(&mut self.contents) {
            let PreservedContent::Element(package) = content else { continue; };
            if !element_matches(package, "package", "name", name) { continue; }
            Arc::make_mut(package).contents.retain(|content| {
                let PreservedContent::Element(child) = content else { return true; };
                if matches!(child.name.as_str(), "proper-signing-keyset" | "defined-keyset") {
                    if let Some(id) = child.attributes.get("identifier").and_then(AttributeValue::as_i64) {
                        removed_ids.insert(id);
                    }
                }
                !matches!(child.name.as_str(), "proper-signing-keyset" | "defined-keyset" | "upgrade-keyset")
            });
        }
        let retained_ids: BTreeSet<i64> = self.contents.iter().filter_map(|content| {
            let PreservedContent::Element(package) = content else { return None; };
            (package.name == "package").then_some(package)
        }).flat_map(|package| package.contents.iter()).filter_map(|content| {
            let PreservedContent::Element(child) = content else { return None; };
            matches!(child.name.as_str(), "proper-signing-keyset" | "defined-keyset")
                .then(|| child.attributes.get("identifier").and_then(AttributeValue::as_i64)).flatten()
        }).collect();
        removed_ids.retain(|id| !retained_ids.contains(id));
        for content in Arc::make_mut(&mut self.contents) {
            let PreservedContent::Element(section) = content else { continue; };
            if section.name != "keyset-settings" { continue; }
            let section = Arc::make_mut(section);
            let mut removed_keys = BTreeSet::new();
            let mut retained_keys = BTreeSet::new();
            for content in &mut section.contents {
                let PreservedContent::Element(keysets) = content else { continue; };
                if keysets.name != "keysets" { continue; }
                Arc::make_mut(keysets).contents.retain(|content| {
                    let PreservedContent::Element(keyset) = content else { return true; };
                    let remove = keyset.name == "keyset" && keyset.attributes.get("identifier")
                        .and_then(AttributeValue::as_i64).map_or(false, |id| removed_ids.contains(&id));
                    for content in &keyset.contents {
                        let PreservedContent::Element(key) = content else { continue; };
                        if key.name == "key-id" {
                            if let Some(id) = key.attributes.get("identifier").and_then(AttributeValue::as_i64) {
                                if remove { removed_keys.insert(id); } else { retained_keys.insert(id); }
                            }
                        }
                    }
                    !remove
                });
            }
            removed_keys.retain(|id| !retained_keys.contains(id));
            for content in &mut section.contents {
                let PreservedContent::Element(keys) = content else { continue; };
                if keys.name != "keys" { continue; }
                Arc::make_mut(keys).contents.retain(|content| {
                    let PreservedContent::Element(key) = content else { return true; };
                    key.name != "public-key" || !key.attributes.get("identifier")
                        .and_then(AttributeValue::as_i64).map_or(false, |id| removed_keys.contains(&id))
                });
            }
        }
    }

    /// Original Settings.removePackageLPw slot. Returns whether the appId really became free;
    /// shared-user survivors and disabled-system settings retain their appId/Keystore namespace.
    pub fn remove_boot_system_package(&mut self, name: &str) -> Option<(PackageSettingRecord, bool)> {
        let shared_owner = self.package(name).filter(|setting| setting.has_shared_user())
            .and_then(|setting| self.shared_user_name(setting.app_id())).map(str::to_owned);
        let removed = self.remove_package(name)?;
        Arc::make_mut(&mut self.install_permissions_fixed).remove(name);
        let freed = !self.packages.values().chain(self.disabled_system_packages.values())
            .any(|setting| setting.app_id == removed.app_id);
        Arc::make_mut(&mut self.legacy_permission_states).retain(|(owner, _), _| match owner {
            // A same-name disabled setting is a separate object, not this active state.
            PackageLegacyPermissionOwner::Package(package) => package != name,
            PackageLegacyPermissionOwner::SharedUser(shared) => !freed || shared_owner.as_ref() != Some(shared),
        });
        Some((removed, freed))
    }

    /// Captures the old setting's nullable realName before the removePackage slot.
    pub fn boot_package_real_name(&self, name: &str) -> Option<String> {
        self.top_level_element("package", "name", name)?
            .attributes.get("realName").and_then(AttributeValue::as_string)
    }

    /// Original Settings.removeRenamedPackageLPw(realName), after Permission/preferred cleanup.
    pub fn remove_boot_package_rename(&mut self, real_name: Option<&str>) {
        let Some(real_name) = real_name else { return; };
        Arc::make_mut(&mut self.contents).retain(|content| !top_level_matches(content, "renamed-package", "new", real_name));
    }

    /// Original convertSharedUserSettingsLPw after Permission's uninstall callback. Eligibility
    /// (one active member and optional leaving disabled member) is checked by the parsed owner.
    pub fn convert_boot_shared_user(&mut self, app_id: u32) {
        if !self.shared_users.contains_key(&app_id) { return; }
        let Some(shared_name) = Arc::make_mut(&mut self.shared_users).remove(&app_id) else { return; };
        Arc::make_mut(&mut self.shared_user_records).remove(&shared_name);
        for setting in Arc::make_mut(&mut self.packages).values_mut().chain(Arc::make_mut(&mut self.disabled_system_packages).values_mut()) {
            if setting.app_id == app_id { Arc::make_mut(setting).shared_user = false; }
        }
        for content in Arc::make_mut(&mut self.contents) {
            let PreservedContent::Element(element) = content else { continue; };
            if matches!(element.name.as_str(), "package" | "updated-package")
                && element.attributes.get("sharedUserId").and_then(AttributeValue::as_i64) == Some(i64::from(app_id)) {
                let element = Arc::make_mut(element);
                element.attributes.remove("sharedUserId");
                element.attributes.insert("userId".to_owned(), AttributeValue::Int(app_id as i32));
            }
        }
        Arc::make_mut(&mut self.contents).retain(|content| !top_level_matches(content, "shared-user", "name", &shared_name));
    }

    pub(crate) fn remove_package(&mut self, name: &str) -> Option<PackageSettingRecord> {
        let removed = remove_package_setting(&mut self.packages, name)?;
        Arc::make_mut(&mut self.package_order)
            .retain(|ordered_name| ordered_name != name);
        Arc::make_mut(&mut self.contents)
            .retain(|content| !top_level_matches(content, "package", "name", name));
        self.remove_install_source_references(name);
        if removed.shared_user
            && !self
                .packages
                .values()
                .any(|package| package.app_id == removed.app_id)
            && !self
                .disabled_system_packages
                .values()
                .any(|package| package.app_id == removed.app_id)
        {
            if let Some(shared_name) = Arc::make_mut(&mut self.shared_users).remove(&removed.app_id) {
                Arc::make_mut(&mut self.shared_user_records).remove(&shared_name);
                Arc::make_mut(&mut self.contents).retain(|content| {
                    !top_level_matches(content, "shared-user", "name", &shared_name)
                });
            }
        }
        Some(removed)
    }

    /// InitAppsHelper.cleanupDisabledPackageSettings removes an orphaned preloaded shadow
    /// before the final Package Settings write, including its preserved XML element.
    pub(crate) fn remove_disabled_system_package(
        &mut self,
        name: &str,
    ) -> Option<PackageSettingRecord> {
        let removed = remove_package_setting(&mut self.disabled_system_packages, name)?;
        Arc::make_mut(&mut self.contents)
            .retain(|content| !top_level_matches(content, "updated-package", "name", name));
        if removed.shared_user
            && !self.packages.values().any(|package| package.app_id == removed.app_id)
            && !self.disabled_system_packages.values().any(|package| package.app_id == removed.app_id)
        {
            if let Some(shared_name) = Arc::make_mut(&mut self.shared_users).remove(&removed.app_id) {
                Arc::make_mut(&mut self.shared_user_records).remove(&shared_name);
                Arc::make_mut(&mut self.contents).retain(|content| {
                    !top_level_matches(content, "shared-user", "name", &shared_name)
                });
            }
        }
        Some(removed)
    }

    /// Replaces an updated `/data/app` system package with its already verified preloaded
    /// setting, then removes the `<updated-package>` shadow record.
    pub(crate) fn restore_disabled_system_package(
        &mut self,
        pending: PendingPackageSetting,
    ) -> Result<PackageSettingRecord, SettingsMutationError> {
        let disabled = self
            .disabled_system_packages
            .get(&pending.name)
            .cloned()
            .ok_or_else(|| {
                mutation_error(format!(
                    "package {:?} has no disabled system setting",
                    pending.name
                ))
            })?;
        if disabled.app_id != pending.app_id
            || disabled.shared_user != pending.shared_user_name.is_some()
            || disabled.code_path != pending.code_path
            || disabled.volume_uuid() != pending.volume_uuid.as_deref()
            || !pending.code_path.starts_with('/')
        {
            return Err(mutation_error(format!(
                "restored system setting for {:?} disagrees with its disabled snapshot",
                pending.name
            )));
        }
        if pending.public_flags & FLAG_SYSTEM == 0 {
            return Err(mutation_error(format!(
                "restored package {:?} is not a system package",
                pending.name
            )));
        }

        if Arc::make_mut(&mut self.packages).remove(&pending.name).is_none() {
            return Err(mutation_error(format!(
                "updated package {:?} is not active",
                pending.name
            )));
        }
        Arc::make_mut(&mut self.package_order).retain(|name| name != &pending.name);
        Arc::make_mut(&mut self.contents)
            .retain(|content| !top_level_matches(content, "package", "name", &pending.name));
        self.upsert_package(pending.clone())?;
        Arc::make_mut(&mut self.disabled_system_packages).remove(&pending.name);
        Arc::make_mut(&mut self.contents).retain(|content| {
            !top_level_matches(content, "updated-package", "name", &pending.name)
        });
        self.package(&pending.name).cloned()
            .ok_or_else(|| mutation_error("restored system setting disappeared"))
    }

    fn remove_install_source_references(&mut self, removed_name: &str) {
        for package in Arc::make_mut(&mut self.packages).values_mut() {
            if package.initiating_package.as_deref() == Some(removed_name) {
                Arc::make_mut(package).initiating_package_uninstalled = true;
            }
            if package.installer_package.as_deref() == Some(removed_name) {
                Arc::make_mut(package).installer_package = None;
            }
            if package.update_owner_package.as_deref() == Some(removed_name) {
                Arc::make_mut(package).update_owner_package = None;
            }
        }
        for content in Arc::make_mut(&mut self.contents) {
            let PreservedContent::Element(element) = content else {
                continue;
            };
            if element.name != "package" {
                continue;
            }
            if element
                .attributes
                .get("installInitiator")
                .and_then(AttributeValue::as_string)
                .as_deref()
                == Some(removed_name)
            {
                set_bool_attribute(Arc::make_mut(element), "installInitiatorUninstalled", true);
            }
            if element
                .attributes
                .get("installOriginator")
                .and_then(AttributeValue::as_string)
                .as_deref()
                == Some(removed_name)
            {
                Arc::make_mut(element).attributes.remove("installOriginator");
            }
            if element
                .attributes
                .get("installer")
                .and_then(AttributeValue::as_string)
                .as_deref()
                == Some(removed_name)
            {
                Arc::make_mut(element).attributes.remove("installer");
                set_bool_attribute(Arc::make_mut(element), "isOrphaned", true);
            }
            if element
                .attributes
                .get("updateOwner")
                .and_then(AttributeValue::as_string)
                .as_deref()
                == Some(removed_name)
            {
                Arc::make_mut(element).attributes.remove("updateOwner");
            }
        }
    }

    fn top_level_element(
        &self,
        tag: &str,
        attribute: &str,
        value: &str,
    ) -> Option<&PreservedElement> {
        self.contents.iter().find_map(|content| {
            let PreservedContent::Element(element) = content else {
                return None;
            };
            element_matches(element, tag, attribute, value).then_some(element.as_ref())
        })
    }

    fn replace_or_append_top_level(
        &mut self,
        tag: &str,
        attribute: &str,
        value: &str,
        element: PreservedElement,
    ) {
        let contents = Arc::make_mut(&mut self.contents);
        if let Some(content) = contents.iter_mut()
            .find(|content| top_level_matches(content, tag, attribute, value))
        {
            *content = PreservedContent::element(element);
        } else {
            contents.push(PreservedContent::element(element));
        }
    }

    /// Returns location flags or no result when the package is unknown.
    pub fn location_flags(&self, package_name: &str) -> Option<i32> {
        self.package(package_name)
            .map(PackageSettingRecord::location_flags)
    }

    /// Returns false for unknown packages as required by the audio-capture query contract.
    pub fn is_audio_playback_capture_allowed(&self, package_name: &str) -> bool {
        self.package(package_name)
            .map(PackageSettingRecord::is_audio_playback_capture_allowed)
            .unwrap_or(false)
    }

    /// Returns false for unknown packages, invalid digest lengths, and multi-signer packages.
    pub fn has_sha256_signing_certificate(&self, package_name: &str, certificate: &[u8]) -> bool {
        certificate.len() == 32
            && self
                .package(package_name)
                .map(|package| package.has_sha256_signing_certificate(certificate))
                .unwrap_or(false)
    }
}

pub(crate) fn platform_shared_user_app_id(name: &str) -> Option<u32> {
    match name {
        "android.uid.system" => Some(1_000),
        "android.uid.phone" => Some(1_001),
        "android.uid.bluetooth" => Some(1_002),
        "android.uid.log" => Some(1_007),
        "android.uid.nfc" => Some(1_027),
        "android.uid.se" => Some(1_068),
        "android.uid.networkstack" => Some(1_073),
        "android.uid.uwb" => Some(1_083),
        "android.uid.shell" => Some(2_000),
        _ => None,
    }
}

/// Failure to read or validate PackageManager settings persistence.
#[derive(Debug)]
pub enum SettingsLoadError {
    /// Filesystem or ABX stream failure.
    Io(io::Error),
    /// Text XML tokenizer failure on an upgrade input.
    Xml(xml::reader::Error),
    /// Structurally valid XML that violates Package owner invariants.
    Invalid(String),
}

/// One actual Android read failure, retaining its producer's original Throwable/opaque payload.
#[cfg(target_os = "android")]
#[derive(Debug)]
pub struct SettingsReadFailure {
    /// Only positive IOException/XmlPullParser producer facts enter readSettings' catch.
    pub checked: Option<native_framework::native_xml::FileException>,
    /// Same owned failure, including its cause and eventual release operations.
    pub failure: native_framework::native_handler_runtime::CallbackFailure,
}

#[cfg(target_os = "android")]
impl SettingsReadFailure {
    /// A failure already captured by the real Android stream/parser owner.
    pub fn from_io(error: io::Error,
        checked: Option<native_framework::native_xml::FileException>) -> Self {
        let failure = match native_framework::native_xml::into_uncaught(error) {
            Ok(original) => unsafe {
                native_framework::native_handler_runtime::CallbackFailure::from_uncaught(original)
            },
            Err(original) => native_framework::native_handler_runtime::CallbackFailure::new(original),
        };
        Self { checked, failure }
    }

    /// An unchecked callback is not relabeled as a corrupt candidate.
    pub fn unchecked(failure: native_framework::native_handler_runtime::CallbackFailure) -> Self {
        Self { checked: None, failure }
    }
}

/// Callback boundaries of the original Package XML reader; no Domain authority is stored here.
#[cfg(target_os = "android")]
pub enum SettingsReadEvent {
    /// Original modern DomainVerification sub-reader, on its actual start tag.
    Domain,
    /// Original legacy DomainVerification sub-reader, on its actual start tag.
    LegacyDomain,
    /// Original nested legacy package verification sub-reader.
    PackageDomain(String),
}

/// Original Settings.readLPw execution over one retained Package registry. Per-candidate locals
/// are reset at recursion; already published Package/shared-user fields remain in this owner.
#[cfg(target_os = "android")]
pub struct SettingsReadSession {
    parser: SettingsParser,
}

/// Settings.readLPw's boolean is independent of whether a recursive attempt found a file.
#[cfg(target_os = "android")]
pub struct SettingsReadResult {
    /// Same Settings after original read/finally/pending-package processing.
    pub registry: PackageSettingsRegistry,
    /// False only for the top-level no-file/no-start-tag result, not a caught recursive failure.
    pub read_succeeded: bool,
    /// Last selected candidate, when one was read.
    pub source: Option<super::resilient::ReadSource>,
    /// Candidates removed by the original failRead catch, in order.
    pub discarded: Vec<super::resilient::DiscardedCandidate>,
}

#[cfg(target_os = "android")]
impl SettingsReadSession {
    /// Takes the actual Settings fields, not a second persistence or permission authority.
    pub fn new(registry: PackageSettingsRegistry) -> Self {
        Self { parser: SettingsParser { registry, recovering: true, ..Default::default() } }
    }

    /// PMS adds these original shared users before invoking Settings.readLPw. Their identity
    /// survives every failed candidate just as the same Settings object does.
    pub fn with_platform_shared_users() -> Self {
        let mut session = Self::new(PackageSettingsRegistry::default());
        for name in ["android.uid.system", "android.uid.phone", "android.uid.log", "android.uid.nfc",
            "android.uid.bluetooth", "android.uid.shell", "android.uid.se", "android.uid.networkstack",
            "android.uid.uwb"] {
            let app_id = platform_shared_user_app_id(name).expect("original platform shared user");
            Arc::make_mut(&mut session.parser.registry.shared_users).insert(app_id, name.to_owned());
            // This is the original appId allocation, not an invented signed record. Existing
            // signing reconciliation obtains its concrete record from XML/the verified scan.
        }
        session
    }

    /// Same fields for readLPw's original version-finally and its subsequent consumers.
    pub fn registry(&self) -> &PackageSettingsRegistry { &self.parser.registry }
    /// Same fields for the original missing-file forceCurrent and version-finally operations.
    pub fn registry_mut(&mut self) -> &mut PackageSettingsRegistry { &mut self.parser.registry }

    /// Executes readSettingsLPw/failRead recursion and readLPw's version-finally with the real
    /// Android stream. Only the provided original Domain callback can change Domain state.
    pub fn read_resilient(mut self, system_dir: impl AsRef<Path>,
        mut current_version: impl FnMut() -> Result<PackageVersionInfo, SettingsReadFailure>,
        mut generate_new_id: impl FnMut() -> Result<String, SettingsReadFailure>,
        mut callback: impl FnMut(SettingsReadEvent, &native_framework::native_xml::Element,
            &mut native_framework::native_xml::ResolvedReader) -> Result<(), SettingsReadFailure>)
        -> Result<SettingsReadResult, SettingsReadFailure> {
        use native_framework::native_xml::{FileException, FileInputStream};
        let files = ResilientFileSet::package_settings(system_dir);
        let mut discarded = Vec::new();
        let mut caught_once = false;
        let mut source = None;
        let result = (|| { loop {
            self.begin_candidate();
            let mut atomic = files.begin_read::<FileInputStream>();
            let attempt: Result<bool, SettingsReadFailure> = (|| {
                let stream = atomic.open(|path| {
                    let path: Vec<u16> = path.as_os_str().to_string_lossy().to_utf16_vec();
                    FileInputStream::open(&path).map_err(|error| {
                        let checked = error.is_io().then_some(FileException::Io);
                        SettingsReadFailure::from_io(error.into_io(), checked)
                    })
                }, |error| error.checked == Some(FileException::Io))?;
                source = atomic.source();
                let Some(stream) = stream else {
                    // Unlike readLPw's finally, this branch forceCurrent's both volumes even
                    // when an earlier failed candidate already left VersionInfo objects.
                    let current = current_version()?;
                    self.parser.registry.set_volume_version(None, &current);
                    self.parser.registry.set_volume_version(Some("primary_physical"), &current);
                    return Ok(false);
                };
                let has_root = self.read_candidate(&stream, &mut generate_new_id, &mut callback)?;
                if !has_root {
                    native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                        "PackageManager", "No start tag found in package manager settings");
                    native_framework::native_log_wtf::wtf_message(native_framework::native_log_wtf::SYSTEM,
                        "PackageManager", "No start tag found in package manager settings")
                        .map_err(|error| SettingsReadFailure::unchecked(error.into_callback_failure()))?;
                    return Ok(false);
                }
                stream.close().map_err(|error| {
                    let checked = error.is_io().then_some(FileException::Io);
                    SettingsReadFailure::from_io(error.into_io(), checked)
                })?;
                Ok(true)
            })();
            let attempt = match attempt {
                Err(error) if error.checked.is_some() => {
                    let candidate = atomic.source();
                    let diagnostic = error.failure.to_string();
                    atomic.fail(close_settings_stream_quietly, |path| {
                        let readout = native_throwable_sdk::borrowed_readout(&error.failure);
                        let stack = unsafe { native_framework::native_log_stack_trace::get_stack_trace_string(readout) }
                            .map_err(|error| SettingsReadFailure::unchecked(
                                native_throwable_sdk::callback_failure_from_print_completion(error)))?;
                        let message = format!("Error reading settings, removing {}\n{}",
                            path.display(), String::from_utf16_lossy(&stack));
                        native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM,
                            "PackageManager", &message);
                        Ok(())
                    }, |path| SettingsReadFailure::unchecked(native_throwable_sdk::illegal_state_message(
                        Some(&format!("Failed to remove {}", path.display()).to_utf16_vec()))))?;
                    if let Some(source) = candidate {
                        discarded.push(super::resilient::DiscardedCandidate { source, error: diagnostic });
                    }
                    caught_once = true;
                    // The recursive invocation runs after failRead has cleared/closed its
                    // stream; this outer atomic.close has no remaining read FD or callbacks.
                    atomic.close(close_settings_stream_quietly)?;
                    continue;
                }
                result => result,
            };
            let cleanup = atomic.close(close_settings_stream_quietly);
            break settings_read_twr(attempt, cleanup);
        } })();
        // Java finally replaces an earlier error if this diagnostic/forceCurrent itself fails.
        for volume in [None, Some("primary_physical")] {
            if self.parser.registry.volume_version(volume).is_none() {
                let message = if volume.is_none() { "No internal VersionInfo found in settings, using current." }
                    else { "No external VersionInfo found in settings, using current." };
                native_framework::native_log_wtf::wtf_message(native_framework::native_log_wtf::SYSTEM,
                    "PackageManager", message)
                    .map_err(|error| SettingsReadFailure::unchecked(error.into_callback_failure()))?;
                self.parser.registry.set_volume_version(volume, &current_version()?);
            }
        }
        let read_succeeded = result? || caught_once;
        Ok(SettingsReadResult { registry: self.finish(read_succeeded), read_succeeded, source, discarded })
    }

    /// Recursion clears only the original attempt-local pending/signature tables. The supplied
    /// stream is the exact openRead result and Xml resolves/pulls it without reopen/dup/buffering.
    pub fn read_candidate(&mut self, input: &native_framework::native_xml::FileInputStream,
        mut generate_new_id: impl FnMut() -> Result<String, SettingsReadFailure>,
        mut callback: impl FnMut(SettingsReadEvent, &native_framework::native_xml::Element,
            &mut native_framework::native_xml::ResolvedReader) -> Result<(), SettingsReadFailure>)
        -> Result<bool, SettingsReadFailure> {
        use native_framework::native_xml::{self as xml, Event as PullEvent};
        self.begin_candidate();
        let mut reader = xml::ResolvedReader::resolve_pull_parser(input)
            .map_err(|error| { let kind = xml::file_exception(&error); SettingsReadFailure::from_io(error, kind) })?;
        loop {
            let mut event = reader.next_event().map_err(|error| {
                let kind = xml::file_exception(&error);
                SettingsReadFailure::from_io(error, kind)
            })?;
            if let PullEvent::Start(element) = &mut event {
                if element.depth == 2 && element.name == "version" {
                    let volume = element.string("volumeUuid");
                    let mut version = self.parser.registry.volume_version(volume.as_deref())
                        .unwrap_or(PackageVersionInfo { sdk_version: 0, database_version: 0,
                            build_fingerprint: None, partition_fingerprint: None });
                    // findOrCreateVersion publishes before either strict getter. If the next
                    // getter throws, the fields already assigned remain through failRead.
                    self.parser.registry.set_volume_version(volume.as_deref(), &version);
                    version.sdk_version = element.strict_integer_exception("sdkVersion")
                        .map_err(|error| { let kind = xml::file_exception(&error);
                            SettingsReadFailure::from_io(error, kind) })?;
                    self.parser.registry.set_volume_version(volume.as_deref(), &version);
                    version.database_version = element.strict_integer_exception("databaseVersion")
                        .map_err(|error| { let kind = xml::file_exception(&error);
                            SettingsReadFailure::from_io(error, kind) })?;
                    version.build_fingerprint = element.string("buildFingerprint");
                    version.partition_fingerprint = element.string("fingerprint");
                    self.parser.registry.set_volume_version(volume.as_deref(), &version);
                }
                if element.depth == 2 && matches!(element.name.as_str(), "last-platform-version" | "database-version") {
                    for (volume, field) in [(None, "internal"), (Some("primary_physical"), "external")] {
                        let mut version = self.parser.registry.volume_version(volume)
                            .unwrap_or(PackageVersionInfo { sdk_version: 0, database_version: 0,
                                build_fingerprint: None, partition_fingerprint: None });
                        if element.name == "database-version" {
                            version.database_version = element.integer(field, 0);
                        } else {
                            version.sdk_version = element.integer(field, 0);
                            version.build_fingerprint = element.string("buildFingerprint");
                            version.partition_fingerprint = element.string("fingerprint");
                        }
                        self.parser.registry.set_volume_version(volume, &version);
                    }
                }
                if element.depth == 2 && element.name == "package" {
                    let id = match element.utf16("domainSetId").filter(|units| !units.is_empty()) {
                        Some(units) => match native_framework::native_uuid_client::from_string(&units) {
                            Ok(id) => id,
                            Err(error) if native_throwable_sdk::has_catch_membership(&error,
                                native_throwable_sdk::CatchMembership::NumberFormat) => {
                                // readPackageLPw's header try catches this concrete producer,
                                // reports the malformed package, then skips its whole tag.
                                log::warn!("Error in package manager settings: package {:?} has bad appId {}",
                                    element.string("name"), element.integer("userId", 0));
                                self.parser.skipped_depth = Some(element.depth);
                                continue;
                            }
                            Err(error) => return Err(SettingsReadFailure::unchecked(error)),
                        },
                        None => generate_new_id()?,
                    };
                    if let Some(attribute) = element.attributes.iter_mut().rev()
                        .find(|attribute| attribute.name == "domainSetId") {
                        attribute.value = AttributeValue::String(id);
                    } else {
                        element.attributes.push(xml::Attribute { name: "domainSetId".to_owned(),
                            namespace: None, value: AttributeValue::String(id), binary_type: None });
                        }
                }
                let section = match (element.depth, element.name.as_str()) {
                    (2, "domain-verifications") => Some(SettingsReadEvent::Domain),
                    (2, "domain-verifications-legacy") => Some(SettingsReadEvent::LegacyDomain),
                    (3, "domain-verification") => self.parser.current_package.as_ref()
                        .map(|package| SettingsReadEvent::PackageDomain(package.name.clone())),
                    _ => None,
                };
                if let Some(section) = section {
                    // Domain advances this same cursor as the original virtual sub-reader.
                    // Package neither decodes a second fragment nor stages Domain authority.
                    callback(section, element, &mut reader)?;
                    continue;
                }
            }
            let end_document = matches!(event, PullEvent::EndDocument);
            let root_end = matches!(event, PullEvent::End { depth: 1, .. });
            let event = match event {
                PullEvent::Start(element) => {
                    let mut attributes = BTreeMap::new();
                    let mut attribute_types = BTreeMap::new();
                    for attribute in element.attributes {
                        if let Some(kind) = attribute.binary_type {
                            attribute_types.insert(attribute.name.clone(), kind);
                        }
                        attributes.insert(attribute.name, attribute.value);
                    }
                    Event::Start(Element { name: element.name, depth: element.depth,
                        attributes, attribute_types })
                }
                PullEvent::End { name, depth } => Event::End { name, depth },
                PullEvent::Text(text) => Event::Text(text),
                PullEvent::EndDocument => Event::EndDocument,
            };
            self.parser.consume(event).map_err(|error| SettingsReadFailure::unchecked(
                native_framework::native_handler_runtime::CallbackFailure::new(error)))?;
            if root_end || end_document { return Ok(self.parser.root_seen); }
        }
    }

    /// readLPw resolves only the final attempt's pending shared-user packages after its
    /// version-finally. A failed candidate's pending builders are never retained as packages.
    pub fn finish(mut self, read_succeeded: bool) -> PackageSettingsRegistry {
        if read_succeeded { self.parser.publish_pending_packages(); }
        self.parser.registry
    }

    fn begin_candidate(&mut self) {
        let registry = std::mem::take(&mut self.parser.registry);
        self.parser = SettingsParser { registry, recovering: true, ..Default::default() };
        // The parser's mPastSignatures is fresh. The registry's existing resolved byte pool is
        // only the write projection of already-published SigningDetails, not that transient map.
        for package in Arc::make_mut(&mut self.parser.registry.packages).values_mut() {
            Arc::make_mut(package).legacy_first_install_time_millis = 0;
        }
    }
}

#[cfg(target_os = "android")]
fn close_settings_stream_quietly(stream: Option<native_framework::native_xml::FileInputStream>)
    -> Result<(), SettingsReadFailure> {
    if let Some(stream) = stream {
        if let Err(error) = stream.close() {
            // IoUtils.closeQuietly rethrows RuntimeException; checked close failures are ignored.
            if !error.is_io() {
                return Err(SettingsReadFailure::from_io(error.into_io(), None));
            }
        }
    }
    Ok(())
}

#[cfg(target_os = "android")]
fn settings_read_twr<T>(primary: Result<T, SettingsReadFailure>, cleanup: Result<(), SettingsReadFailure>)
    -> Result<T, SettingsReadFailure> {
    match (primary, cleanup) {
        (Ok(value), Ok(())) => Ok(value),
        (Err(error), Ok(())) | (Ok(_), Err(error)) => Err(error),
        (Err(primary), Err(cleanup)) => {
            if let Some(readout) = native_throwable_sdk::borrowed_readout(&primary.failure) {
                if let Some(cause) = native_throwable_sdk::retained_cause(&cleanup.failure) {
                    unsafe { native_throwable_sdk::add_suppressed(readout, cause) }
                        .map_err(SettingsReadFailure::unchecked)?;
                }
            }
            Err(primary)
        }
    }
}

impl fmt::Display for SettingsLoadError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "package settings I/O/ABX: {error}"),
            Self::Xml(error) => write!(formatter, "package settings XML: {error}"),
            Self::Invalid(message) => write!(formatter, "invalid package settings: {message}"),
        }
    }
}

impl std::error::Error for SettingsLoadError {}

impl From<io::Error> for SettingsLoadError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<xml::reader::Error> for SettingsLoadError {
    fn from(error: xml::reader::Error) -> Self {
        Self::Xml(error)
    }
}

fn parse_abx(bytes: &[u8]) -> Result<PackageSettingsRegistry, SettingsLoadError> {
    let mut reader = super::abx::Reader::new(Cursor::new(bytes))?;
    let mut parser = SettingsParser::default();
    loop {
        let event = reader.next_event()?;
        let done = event == Event::EndDocument;
        parser.consume(event)?;
        if done {
            break;
        }
    }
    parser.finish()
}

fn parse_text_xml(bytes: &[u8]) -> Result<PackageSettingsRegistry, SettingsLoadError> {
    let mut parser = SettingsParser::default();
    let mut depth = 0;
    for event in EventReader::new(Cursor::new(bytes)) {
        match event? {
            XmlEvent::StartElement {
                name, attributes, ..
            } => {
                depth += 1;
                let attributes = attributes
                    .into_iter()
                    .map(|attribute| {
                        (
                            attribute.name.local_name,
                            AttributeValue::String(attribute.value),
                        )
                    })
                    .collect();
                parser.consume(Event::Start(Element {
                    name: name.local_name,
                    attributes,
                    attribute_types: BTreeMap::new(), // Text XML has no ABX wire type facts.
                    depth,
                }))?;
            }
            XmlEvent::EndElement { name } => {
                parser.consume(Event::End {
                    name: name.local_name,
                    depth,
                })?;
                depth = depth
                    .checked_sub(1)
                    .ok_or_else(|| SettingsLoadError::Invalid("text XML depth underflow".into()))?;
            }
            XmlEvent::Characters(text) | XmlEvent::CData(text) | XmlEvent::Whitespace(text) => {
                parser.consume(Event::Text(text))?;
            }
            XmlEvent::EndDocument => parser.consume(Event::EndDocument)?,
            _ => {}
        }
    }
    parser.finish()
}

#[derive(Default)]
struct SettingsParser {
    registry: PackageSettingsRegistry,
    certificate_pool: Vec<Option<CertificateBytes>>,
    current_package: Option<PackageBuilder>,
    current_disabled_system_package: Option<PackageBuilder>,
    current_shared_user: Option<SharedUserBuilder>,
    signatures: Option<SignatureBuilder>,
    element_stack: Vec<PreservedElement>,
    root_seen: bool,
    document_ended: bool,
    // readSettingsLPw mutates the same Settings across failRead recursion. Only pending
    // shared-user packages and per-attempt signature indices are discarded on the next read.
    recovering: bool,
    pending_packages: Vec<(PackageSettingRecord, Option<PreservedElement>)>,
    root_name: Option<String>,
    skipped_depth: Option<usize>,
}

impl SettingsParser {
    fn consume(&mut self, event: Event) -> Result<(), SettingsLoadError> {
        if let Some(skipped) = self.skipped_depth {
            match &event {
                Event::End { depth, .. } if *depth == skipped => self.skipped_depth = None,
                Event::EndDocument => self.skipped_depth = None,
                _ => return Ok(()),
            }
            if !matches!(event, Event::EndDocument) { return Ok(()); }
        }
        let result = match event {
            Event::Start(element) => self.start(element),
            Event::End { name, depth } => self.end(&name, depth),
            Event::Text(text) => {
                if let Some(element) = self.element_stack.last_mut() {
                    element.contents.push(PreservedContent::Text(text));
                }
                Ok(())
            }
            Event::EndDocument => {
                // XmlUtils' nested readers return normally on END_DOCUMENT. Unwind their
                // actual return points, rather than confusing a parser exception with EOF.
                if self.recovering {
                    while let Some(element) = self.element_stack.last() {
                        let name = element.name.clone();
                        let depth = self.element_stack.len() + 1;
                        self.end(&name, depth)?;
                    }
                }
                self.document_ended = true;
                Ok(())
            }
        };
        if result.is_ok() && self.recovering { self.publish_read_prefix(); }
        result
    }

    fn start(&mut self, mut element: Element) -> Result<(), SettingsLoadError> {
        if element.depth > MAX_PRESERVED_DEPTH {
            return Err(invalid(format!(
                "package settings depth {} exceeds {MAX_PRESERVED_DEPTH}",
                element.depth
            )));
        }
        if self.recovering && self.reject_read_header(&element) {
            self.skipped_depth = Some(element.depth);
            return Ok(());
        }
        self.semantic_start(&element)?;
        if element.name == "cert" && (self.recovering || element.attributes.contains_key("key")) {
            if let Some(key) = element.attributes.get("index").and_then(AttributeValue::as_i32)
                .filter(|index| *index >= 0)
                .and_then(|index| self.certificate_pool.get(index as usize))
                .and_then(Option::as_ref) {
                // Keep completed signatures readable after the next recursive invocation
                // clears mPastSignatures. This is the same Signature bytes, not a new verifier.
                element.attributes.insert("key".into(), AttributeValue::Bytes(key.clone()));
            }
        }
        // API-34's `readDisabledSysPackageLPw` ignores this attribute and
        // `writeDisabledSysPackageLPr` never emits it. Do not retain a stale/corrupt
        // `updated-package` value in the next outer settings write.
        if element.depth == 2 && element.name == "updated-package" {
            element.attributes.remove("volumeUuid");
        }
        if element.depth == 1 {
            if self.recovering { Arc::make_mut(&mut self.registry.root_attributes).extend(element.attributes); }
            else { self.registry.root_attributes = Arc::new(element.attributes); }
        } else {
            self.element_stack.push(PreservedElement {
                name: element.name,
                attributes: (element.attributes).into(),
                contents: Vec::new(),
            });
        }
        Ok(())
    }

    fn semantic_start(&mut self, element: &Element) -> Result<(), SettingsLoadError> {
        if element.depth == 1 {
            if self.root_seen || (!self.recovering && element.name != "packages") {
                return Err(invalid(format!(
                    "expected one <packages> root, found <{}>",
                    element.name
                )));
            }
            self.root_seen = true;
            self.root_name = Some(element.name.clone());
            return Ok(());
        }

        if element.depth == 2 && element.name == "package" {
            if self.current_package.is_some() || self.current_disabled_system_package.is_some() {
                return Err(invalid("nested package setting"));
            }
            let mut package = PackageBuilder::from_element(element, self.recovering)?;
            if self.recovering && !package.shared_user {
                if let Some(retained) = self.registry.packages.get(&package.name) {
                    package.retain_existing_header(retained);
                }
            }
            self.current_package = Some(package);
            return Ok(());
        }

        if element.depth == 2 && element.name == "updated-package" {
            if self.current_package.is_some() || self.current_disabled_system_package.is_some() {
                return Err(invalid("nested disabled system package setting"));
            }
            let mut package = PackageBuilder::from_element(element, self.recovering)?;
            package.public_flags = FLAG_SYSTEM;
            package.private_flags = if package.code_path.contains("/priv-app/") {
                PRIVATE_FLAG_PRIVILEGED
            } else {
                0
            };
            package.domain_set_id = None;
            // `readDisabledSysPackageLPw` does not consume this attribute. The matching writer
            // never emits it because a disabled system-image record is always internal.
            package.volume_uuid = None;
            package.installer_package = None;
            package.initiating_package = None;
            package.initiating_package_uninstalled = false;
            package.update_owner_package = None;
            package.force_queryable_override = false;
            // readDisabledSysPackageLPw constructs a fresh PackageSetting and does not read
            // these attributes, although writeDisabledSysPackageLPr emits them.
            package.loading_progress_bits = 0.0_f32.to_bits();
            package.loading_completed_time = 0;
            self.current_disabled_system_package = Some(package);
            return Ok(());
        }

        if element.depth == 2 && element.name == "shared-user" {
            if self.current_shared_user.is_some() {
                return Err(invalid("nested shared-user setting"));
            }
            let name = if self.recovering { element.string("name").expect("validated shared-user") }
                else { required_string(element, "name")? };
            let app_id = required_positive_u32(element, "userId")?;
            if !self.recovering && (self.registry.shared_users.contains_key(&app_id)
                || self.registry.shared_user_records.contains_key(&name)
            ) {
                return Err(invalid(format!("duplicate shared-user appId {app_id}")));
            }
            let mut shared_user = SharedUserBuilder {
                name,
                app_id,
                signing_scheme_version: 0,
                current_signers: Arc::new(Vec::new()),
                past_signers: Arc::new(Vec::new()),
                past_signer_flags: Vec::new(),
                signatures_seen: false,
            };
            if self.recovering {
                if let Some(retained) = self.registry.shared_user_records.get(&shared_user.name) {
                    shared_user.signing_scheme_version = retained.signing_scheme_version;
                    shared_user.current_signers = retained.current_signers.clone();
                    shared_user.past_signers = retained.past_signers.clone();
                    shared_user.past_signer_flags = retained.past_signer_flags.clone();
                }
            }
            self.current_shared_user = Some(shared_user);
            return Ok(());
        }

        if element.depth == 3
            && (element.name == "uses-sdk-lib" || element.name == "uses-static-lib")
        {
            if let (Some(name), Some(version)) = (element.string("name"), element.i64("version")) {
                if version >= 0 {
                    let dependency = VersionedLibrarySetting { name, version };
                    let package = self
                        .current_package
                        .as_mut()
                        .or(self.current_disabled_system_package.as_mut());
                    if let Some(package) = package {
                        if element.name == "uses-sdk-lib" {
                            package.uses_sdk_libraries.push(dependency);
                        } else {
                            package.uses_static_libraries.push(dependency);
                        }
                    }
                }
            }
        }

        if (element.name == "sigs" || element.name == "install-initiator-sigs")
            && self.signatures.is_none()
        {
            let expected = required_nonnegative_usize(element, "count")?;
            let store_to = if element.name != "sigs" || element.depth != 3 {
                SignatureTarget::None
            } else if self.current_package.is_some() || self.current_disabled_system_package.is_some() {
                SignatureTarget::Package
            } else if self.current_shared_user.is_some() {
                SignatureTarget::SharedUser
            } else {
                SignatureTarget::None
            };
            self.signatures = Some(SignatureBuilder {
                top_name: element.name.clone(),
                top_depth: element.depth,
                expected_current: expected,
                scheme_version: element.i32("schemeVersion").unwrap_or(0),
                current: Vec::new(),
                expected_past: None,
                past: Vec::new(),
                past_flags: Vec::new(),
                in_past: false,
                store_to,
            });
            return Ok(());
        }

        if element.name == "pastSigs" {
            let signatures = self
                .signatures
                .as_mut()
                .ok_or_else(|| invalid("pastSigs outside a signature container"))?;
            if element.depth != signatures.top_depth + 1
                || signatures.in_past
                || signatures.expected_past.is_some()
            {
                return Err(invalid("misplaced or duplicate pastSigs"));
            }
            signatures.expected_past = Some(required_nonnegative_usize(element, "count")?);
            signatures.in_past = true;
            return Ok(());
        }

        if element.name == "cert" {
            let (expected_depth, in_past) = match self.signatures.as_ref() {
                Some(signatures) => (
                    signatures.top_depth + if signatures.in_past { 2 } else { 1 },
                    signatures.in_past,
                ),
                None => return Ok(()),
            };
            if element.depth != expected_depth {
                return Err(invalid("misplaced cert in signature container"));
            }
            let index = required_nonnegative_usize(element, "index")?;
            let certificate = self.resolve_certificate(index,
                element.attributes.get("key").and_then(AttributeValue::shared_bytes_hex))?;
            let signatures = self
                .signatures
                .as_mut()
                .expect("signature context checked above");
            if in_past {
                signatures.past.push(certificate);
                signatures
                    .past_flags
                    .push(element.i32("flags").unwrap_or(0) as u32);
            } else {
                signatures.current.push(certificate);
            }
        }
        Ok(())
    }

    fn end(&mut self, name: &str, depth: usize) -> Result<(), SettingsLoadError> {
        self.semantic_end(name, depth)?;
        if depth == 1 {
            if Some(name) != self.root_name.as_deref() || !self.element_stack.is_empty() {
                return Err(invalid("mismatched package settings root end"));
            }
            return Ok(());
        }

        let element = self
            .element_stack
            .pop()
            .ok_or_else(|| invalid(format!("closing <{name}> without a preserved element")))?;
        if element.name != name || depth != self.element_stack.len() + 2 {
            return Err(invalid(format!(
                "mismatched preserved end <{name}> at depth {depth}"
            )));
        }
        if self.recovering && depth == 2 && matches!(name, "last-platform-version" | "database-version") {
            // These old-format fields already updated the actual VersionInfo projection at
            // their getter edges. The original writer emits version records, not stale legacy
            // tags that could overwrite the current version on the next boot.
            return Ok(());
        }
        if let Some(parent) = self.element_stack.last_mut() {
            parent.contents.push(PreservedContent::element(element));
        } else if self.recovering {
            if name == "package" && self.pending_packages.last().map_or(false,
                |(package, _)| element.attributes.get("name").and_then(AttributeValue::as_string)
                    .as_deref() == Some(&package.name)) {
                self.pending_packages.last_mut().expect("pending package").1 = Some(element);
            } else { self.publish_element(element); }
        } else { Arc::make_mut(&mut self.registry.contents).push(PreservedContent::element(element)); }
        Ok(())
    }

    fn semantic_end(&mut self, name: &str, depth: usize) -> Result<(), SettingsLoadError> {
        if name == "pastSigs" {
            let signatures = self
                .signatures
                .as_mut()
                .ok_or_else(|| invalid("closing pastSigs without signature context"))?;
            if !signatures.in_past || depth != signatures.top_depth + 1 {
                return Err(invalid("mismatched pastSigs end tag"));
            }
            if signatures.expected_past != Some(signatures.past.len()) && !self.recovering {
                return Err(invalid(format!(
                    "pastSigs count {:?} does not match {} certs",
                    signatures.expected_past,
                    signatures.past.len()
                )));
            }
            signatures.in_past = false;
            return Ok(());
        }

        let closes_signatures = self
            .signatures
            .as_ref()
            .map(|signatures| name == signatures.top_name && depth == signatures.top_depth)
            .unwrap_or(false);
        if closes_signatures {
            let signatures = self.signatures.take().expect("signature context exists");
            if (signatures.in_past || signatures.current.len() != signatures.expected_current) && !self.recovering {
                return Err(invalid(format!(
                    "signature count {} does not match {} certs",
                    signatures.expected_current,
                    signatures.current.len()
                )));
            }
            match signatures.store_to {
                SignatureTarget::Package => {
                    let package = self
                        .current_package
                        .as_mut()
                        .or(self.current_disabled_system_package.as_mut())
                        .ok_or_else(|| invalid("package signature context lost"))?;
                    if package.signatures_seen && !self.recovering {
                        return Err(invalid("duplicate package sigs"));
                    }
                    package.current_signers = Arc::new(signatures.current);
                    package.past_signers = Arc::new(signatures.past);
                    package.past_signer_flags = signatures.past_flags;
                    package.signing_scheme_version = signatures.scheme_version;
                    package.signatures_seen = true;
                }
                SignatureTarget::SharedUser => {
                    let shared_user = self
                        .current_shared_user
                        .as_mut()
                        .ok_or_else(|| invalid("shared-user signature context lost"))?;
                    if shared_user.signatures_seen && !self.recovering {
                        return Err(invalid("duplicate shared-user sigs"));
                    }
                    shared_user.current_signers = Arc::new(signatures.current);
                    shared_user.past_signers = Arc::new(signatures.past);
                    shared_user.past_signer_flags = signatures.past_flags;
                    shared_user.signing_scheme_version = signatures.scheme_version;
                    shared_user.signatures_seen = true;
                }
                SignatureTarget::None => {}
            }
            return Ok(());
        }

        if name == "package" && depth == 2 {
            if self.signatures.is_some() {
                return Err(invalid("package ended inside signature container"));
            }
            let package = self
                .current_package
                .take()
                .ok_or_else(|| invalid("package end without package start"))?
                .build();
            let name = package.name.clone();
            if self.recovering && package.shared_user {
                self.pending_packages.push((package, None));
                return Ok(());
            }
            if !self.recovering && self.registry.packages.contains_key(&name) {
                return Err(invalid(format!("duplicate package {name:?}")));
            }
            let inserted = insert_array_order(Arc::make_mut(&mut self.registry.package_order), name.clone());
            debug_assert!(inserted || self.recovering);
            Arc::make_mut(&mut self.registry.packages).insert(name, Arc::new(package));
        }
        if name == "updated-package" && depth == 2 {
            if self.signatures.is_some() {
                return Err(invalid(
                    "disabled system package ended inside signature container",
                ));
            }
            let package = self
                .current_disabled_system_package
                .take()
                .ok_or_else(|| invalid("updated-package end without start"))?
                .build();
            let name = package.name.clone();
            if Arc::make_mut(&mut self.registry.disabled_system_packages).insert(name.clone(), Arc::new(package))
                .is_some() && !self.recovering
            {
                return Err(invalid(format!(
                    "duplicate disabled system package {name:?}"
                )));
            }
        }
        if name == "shared-user" && depth == 2 {
            if self.signatures.is_some() {
                return Err(invalid("shared-user ended inside signature container"));
            }
            let shared_user = self
                .current_shared_user
                .take()
                .ok_or_else(|| invalid("shared-user end without shared-user start"))?
                .build();
            let existing_id = Arc::make_mut(&mut self.registry.shared_users).insert(shared_user.app_id, shared_user.name.clone()).is_some();
            let existing_name = Arc::make_mut(&mut self.registry.shared_user_records).insert(shared_user.name.clone(), Arc::new(shared_user)).is_some();
            if (existing_id || existing_name) && !self.recovering {
                return Err(invalid("duplicate shared-user setting"));
            }
        }
        Ok(())
    }

    fn publish_read_prefix(&mut self) {
        if let Some(package) = self.current_package.as_ref().filter(|package| !package.shared_user) {
            let mut package = package.clone().build();
            // originalFirstInstallTimes is updated only when readPackageLPw returns, and is
            // cleared at every recursive readSettings entry, unlike the retained PackageSetting.
            package.legacy_first_install_time_millis = self.registry.packages.get(&package.name)
                .map_or(0, |retained| retained.legacy_first_install_time_millis);
            insert_array_order(Arc::make_mut(&mut self.registry.package_order), package.name.clone());
            Arc::make_mut(&mut self.registry.packages).insert(package.name.clone(), Arc::new(package));
        }
        if let Some(shared_user) = &self.current_shared_user {
            let shared_user = shared_user.clone().build();
            Arc::make_mut(&mut self.registry.shared_users).insert(shared_user.app_id, shared_user.name.clone());
            Arc::make_mut(&mut self.registry.shared_user_records).insert(shared_user.name.clone(), Arc::new(shared_user));
        }
        // Only state-bearing top-level records publish before their closing tag. A disabled
        // system package and a shared-user package remain local until their original put edge.
        let publish = self.element_stack.first().map_or(false, |element| match element.name.as_str() {
            "package" => self.current_package.as_ref().map_or(false, |package| !package.shared_user),
            "shared-user" | "version" | "renamed-package" => true,
            _ => false,
        });
        if !publish { return; }
        let mut stack = self.element_stack.clone();
        let mut element = stack.pop().expect("state-bearing top element");
        while let Some(mut parent) = stack.pop() {
            parent.contents.push(PreservedContent::element(element));
            element = parent;
        }
        if let Some(signature) = &self.signatures {
            // PackageSignatures publishes only after readXml returns. Keep any previous
            // completed signature while its replacement's local builder is still running.
            element.contents.retain(|content| !matches!(content,
                PreservedContent::Element(child) if child.name == signature.top_name));
            if let Some(old) = self.find_element(&element) {
                element.contents.extend(old.contents.iter().filter(|content| matches!(content,
                    PreservedContent::Element(child) if child.name == signature.top_name)).cloned());
            }
        }
        self.publish_element(element);
    }

    fn find_element(&self, element: &PreservedElement) -> Option<&PreservedElement> {
        self.registry.contents.iter().rev().find_map(|content| match content {
            PreservedContent::Element(old) if old.name == element.name &&
                ["name", "volumeUuid", "new"].into_iter().all(|key|
                    old.attributes.get(key) == element.attributes.get(key)) => Some(old.as_ref()),
            _ => None,
        })
    }

    fn publish_element(&mut self, element: PreservedElement) {
        let mut element = element;
        if matches!(element.name.as_str(), "package" | "shared-user") {
            if let Some(old) = self.find_element(&element) {
                // The same PackageSetting/SharedUserSetting is not reconstructed at recursion.
                // Keep its preserved, otherwise unmodelled fields when this candidate has not
                // visited them. A completed new sub-reader replaces its own child projection.
                for (name, value) in &old.attributes {
                    if !element.attributes.contains_key(name) {
                        element.attributes.insert(name.clone(), value.clone());
                    }
                }
                let mut contents = old.contents.iter().filter(|old| match old {
                    PreservedContent::Element(old) => !element.contents.iter().any(|new|
                        matches!(new, PreservedContent::Element(new) if new.name == old.name)),
                    PreservedContent::Text(_) => false,
                }).cloned().collect::<Vec<_>>();
                contents.append(&mut element.contents);
                element.contents = contents;
            }
        }
        self.retain_signature_projection(&mut element);
        if element.name == "package" {
            if let Some(package) = element.attributes.get("name").and_then(AttributeValue::as_string)
                .and_then(|name| self.registry.packages.get(&name)) {
                // addPackageLPw returns the first same-appId object. The preserved write view
                // must describe that object, not the later candidate's rejected ctor arguments.
                element.attributes.insert("codePath".into(), AttributeValue::String(package.code_path.clone()));
                element.attributes.insert("version".into(), AttributeValue::Long(package.version_code));
                element.attributes.insert("publicFlags".into(), AttributeValue::Int(package.public_flags as i32));
                element.attributes.insert("privateFlags".into(), AttributeValue::Int(package.private_flags as i32));
                set_string_attribute(&mut element, "cpuAbiOverride", package.cpu_abi_override.as_deref());
                set_string_attribute(&mut element, "domainSetId", package.domain_set_id.as_deref());
                set_string_attribute(&mut element, "volumeUuid", package.volume_uuid.as_deref());
                set_string_attribute(&mut element, "nativeLibraryPath", package.native_library_path.as_deref());
                set_string_attribute(&mut element, "primaryCpuAbi", package.primary_cpu_abi.as_deref());
                set_string_attribute(&mut element, "secondaryCpuAbi", package.secondary_cpu_abi.as_deref());
                set_string_attribute(&mut element, "installer", package.installer_package.as_deref());
                set_string_attribute(&mut element, "installInitiator", package.initiating_package.as_deref());
                set_string_attribute(&mut element, "updateOwner", package.update_owner_package.as_deref());
                set_bool_attribute(&mut element, "installInitiatorUninstalled", package.initiating_package_uninstalled);
                set_bool_attribute(&mut element, "forceQueryable", package.force_queryable_override);
                if package.category_override == CATEGORY_UNDEFINED {
                    element.attributes.remove("categoryHint");
                } else {
                    element.attributes.insert("categoryHint".into(),
                        AttributeValue::Int(package.category_override));
                }
            }
        }
        let keyed = matches!(element.name.as_str(), "package" | "updated-package" | "shared-user"
            | "version" | "renamed-package" | "last-platform-version" | "database-version");
        if let Some(index) = self.registry.contents.iter().rposition(|content| keyed && matches!(content,
            PreservedContent::Element(old) if old.name == element.name &&
                ["name", "volumeUuid", "new"].into_iter().all(|key|
                    old.attributes.get(key) == element.attributes.get(key)))) {
            Arc::make_mut(&mut self.registry.contents)[index] = PreservedContent::element(element);
        } else { Arc::make_mut(&mut self.registry.contents).push(PreservedContent::element(element)); }
    }

    fn retain_signature_projection(&mut self, element: &mut PreservedElement) {
        if element.name == "cert" {
            if let Some(key) = element.attributes.get("key").and_then(AttributeValue::shared_bytes_hex) {
                let index = match self.registry.certificate_pool.iter().position(|old| old.as_ref() == Some(&key)) {
                    Some(index) => index,
                    None => {
                        let pool = Arc::make_mut(&mut self.registry.certificate_pool);
                        pool.push(Some(key));
                        pool.len() - 1
                    },
                };
                element.attributes.insert("index".into(), AttributeValue::Int(index as i32));
            }
        }
        for content in &mut element.contents {
            if let PreservedContent::Element(child) = content { self.retain_signature_projection(Arc::make_mut(child)); }
        }
    }

    fn reject_read_header(&self, element: &Element) -> bool {
        if element.depth != 2 { return false; }
        let name = element.string("name");
        let rejected = match element.name.as_str() {
            "package" | "updated-package" => {
                let app_id = element.i32("userId").filter(|id| *id > 0).map(|id| id as u32);
                let shared = element.i32("sharedUserId").filter(|id| *id > 0).map(|id| id as u32);
                name.is_none() || element.string("codePath").is_none() || (app_id.is_none() && shared.is_none())
                    || (element.name == "package" && app_id.map_or(false, |id| {
                        if let Some(old) = self.registry.packages.get(name.as_deref().unwrap_or_default()) {
                            old.app_id != id
                        } else {
                            self.registry.shared_users.contains_key(&id)
                                || self.registry.packages.values().any(|old| old.app_id == id)
                        }
                    }))
            }
            "shared-user" => {
                let id = element.i32("userId").filter(|id| *id > 0).map(|id| id as u32);
                name.is_none() || id.is_none() || id.map_or(false, |id| {
                    self.registry.shared_users.get(&id).map_or(false, |old| Some(old) != name.as_ref())
                        || self.registry.shared_user_records.get(name.as_deref().unwrap_or_default())
                            .map_or(false, |old| old.app_id != id)
                        || self.registry.packages.values().any(|old| !old.shared_user && old.app_id == id)
                })
            }
            _ => false,
        };
        if rejected {
            #[cfg(target_os = "android")]
            log::warn!("Error in package manager settings: failure adding <{}> {:?}; keeping original identity",
                element.name, name);
        }
        rejected
    }

    fn publish_pending_packages(&mut self) {
        for (package, element) in std::mem::take(&mut self.pending_packages) {
            if self.registry.shared_users.contains_key(&package.app_id) {
                insert_array_order(Arc::make_mut(&mut self.registry.package_order), package.name.clone());
                Arc::make_mut(&mut self.registry.packages).insert(package.name.clone(), Arc::new(package));
                if let Some(element) = element { self.publish_element(element); }
            } else {
                #[cfg(target_os = "android")]
                log::error!("Bad package setting: package {} has shared uid {} that is not defined as a shared uid",
                    package.name, package.app_id);
            }
        }
    }

    fn resolve_certificate(
        &mut self,
        index: usize,
        key: Option<CertificateBytes>,
    ) -> Result<CertificateBytes, SettingsLoadError> {
        if let Some(key) = key {
            if index < self.certificate_pool.len() {
                return Err(invalid(format!("certificate index {index} redefined")));
            }
            while self.certificate_pool.len() < index {
                self.certificate_pool.push(None);
            }
            self.certificate_pool.push(Some(key.clone()));
            Ok(key)
        } else {
            self.certificate_pool
                .get(index)
                .and_then(Option::as_ref)
                .cloned()
                .ok_or_else(|| invalid(format!("undefined certificate index {index}")))
        }
    }

    fn finish(mut self) -> Result<PackageSettingsRegistry, SettingsLoadError> {
        if !self.root_seen || !self.document_ended {
            return Err(invalid("incomplete package settings document"));
        }
        if self.current_package.is_some()
            || self.current_disabled_system_package.is_some()
            || self.current_shared_user.is_some()
            || self.signatures.is_some()
            || !self.element_stack.is_empty()
        {
            return Err(invalid("unterminated package or signature state"));
        }
        self.registry.certificate_pool = Arc::new(self.certificate_pool);
        Ok(self.registry)
    }
}

fn write_content<W: Write>(writer: &mut Writer<W>, content: &PreservedContent) -> io::Result<()> {
    match content {
        PreservedContent::Text(text) => writer.text(text),
        PreservedContent::Element(element) => {
            writer.start_tag(&element.name)?;
            write_attributes(writer, &element.attributes)?;
            for content in &element.contents {
                write_content(writer, content)?;
            }
            writer.end_tag(&element.name)
        }
    }
}

fn encode_preserved_fragment(element: &PreservedElement) -> io::Result<Vec<u8>> {
    let mut writer = Writer::new(Vec::new())?;
    writer.start_document()?;
    write_content(&mut writer, &PreservedContent::element(element.clone()))?;
    writer.end_document()?;
    writer.into_inner()
}

fn decode_preserved_fragment(bytes: &[u8], expected_root: &str) -> io::Result<PreservedElement> {
    if !bytes.starts_with(ABX_MAGIC) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("<{expected_root}> participant snapshot is not ABX"),
        ));
    }
    let mut reader = super::abx::Reader::new(Cursor::new(bytes))?;
    let mut stack = Vec::<PreservedElement>::new();
    let mut root = None;
    loop {
        match reader.next_event()? {
            Event::Start(element) => {
                if element.depth != stack.len() + 1 {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("invalid <{expected_root}> participant fragment depth"),
                    ));
                }
                stack.push(PreservedElement {
                    name: element.name,
                    attributes: (element.attributes).into(),
                    contents: Vec::new(),
                });
            }
            Event::Text(text) => {
                let current = stack.last_mut().ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("text outside <{expected_root}> participant fragment"),
                    )
                })?;
                current.contents.push(PreservedContent::Text(text));
            }
            Event::End { name, depth } => {
                let element = stack.pop().ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("closing <{name}> without a participant fragment element"),
                    )
                })?;
                if element.name != name || depth != stack.len() + 1 {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("mismatched <{expected_root}> participant fragment"),
                    ));
                }
                if let Some(parent) = stack.last_mut() {
                    parent.contents.push(PreservedContent::element(element));
                } else if root.replace(element).is_some() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("multiple roots in <{expected_root}> participant fragment"),
                    ));
                }
            }
            Event::EndDocument => break,
        }
    }
    if !stack.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("unterminated <{expected_root}> participant fragment"),
        ));
    }
    let root = root.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("empty <{expected_root}> participant fragment"),
        )
    })?;
    if root.name != expected_root {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "expected <{expected_root}> participant fragment, found <{}>",
                root.name
            ),
        ));
    }
    Ok(root)
}

fn replace_domain_verification_contents(
    contents: &[PreservedContent],
    modern: Option<PreservedElement>,
    legacy: Option<PreservedElement>,
) -> Vec<PreservedContent> {
    fn append_participant(
        output: &mut Vec<PreservedContent>,
        modern: &Option<PreservedElement>,
        legacy: &Option<PreservedElement>,
    ) {
        output.extend(modern.clone().map(PreservedContent::element));
        output.extend(legacy.clone().map(PreservedContent::element));
    }

    let mut output = Vec::with_capacity(contents.len() + 2);
    let mut inserted = false;
    for content in contents {
        let name = match content {
            PreservedContent::Element(element) => Some(element.name.as_str()),
            PreservedContent::Text(_) => None,
        };
        if matches!(
            name,
            Some("domain-verifications" | "domain-verifications-legacy")
        ) {
            if !inserted {
                append_participant(&mut output, &modern, &legacy);
                inserted = true;
            }
            continue;
        }
        if !inserted && name == Some("keyset-settings") {
            append_participant(&mut output, &modern, &legacy);
            inserted = true;
        }
        output.push(content.clone());
    }
    if !inserted {
        append_participant(&mut output, &modern, &legacy);
    }
    output
}

fn write_attributes<'a, W: Write>(
    writer: &mut Writer<W>,
    attributes: impl IntoIterator<Item = (&'a String, &'a AttributeValue)>,
) -> io::Result<()> {
    for (name, value) in attributes {
        writer.attribute_value(name, value)?;
    }
    Ok(())
}

/// AOSP rebuilds its process-wide certificate table whenever `packages.xml` is written. A
/// mutation can remove the element that originally carried a certificate's `key` while a later
/// package still refers to its index, so preserving the old indices verbatim would create a
/// dangling security identity. Re-index every signature container in document order against the
/// fully resolved pool captured at read time.
fn canonicalize_signature_indices(
    contents: &mut [PreservedContent],
    original_pool: &[Option<CertificateBytes>],
) -> io::Result<()> {
    let mut source_pool = original_pool.to_vec();
    let mut written = Vec::<CertificateBytes>::new();
    for content in contents {
        canonicalize_content_signatures(content, &mut source_pool, &mut written)?;
    }
    Ok(())
}

fn canonicalize_content_signatures(
    content: &mut PreservedContent,
    source_pool: &mut Vec<Option<CertificateBytes>>,
    written: &mut Vec<CertificateBytes>,
) -> io::Result<()> {
    let PreservedContent::Element(element) = content else {
        return Ok(());
    };
    if element.name == "sigs" || element.name == "install-initiator-sigs" {
        return canonicalize_signature_element(Arc::make_mut(element), source_pool, written);
    }
    for index in 0..element.contents.len() {
        // Walk once in original document order. Borrow untouched text and only
        // clone an element's shallow Arc; copy an ancestor's maps/children only
        // when that descendant actually contains a signature to rewrite.
        let PreservedContent::Element(original) = &element.contents[index] else { continue; };
        let mut child = PreservedContent::Element(original.clone());
        canonicalize_content_signatures(&mut child, source_pool, written)?;
        let PreservedContent::Element(updated) = child else { unreachable!() };
        if !Arc::ptr_eq(original, &updated) {
            Arc::make_mut(element).contents[index] = PreservedContent::Element(updated);
        }
    }
    Ok(())
}

fn canonicalize_signature_element(
    element: &mut PreservedElement,
    source_pool: &mut Vec<Option<CertificateBytes>>,
    written: &mut Vec<CertificateBytes>,
) -> io::Result<()> {
    if element.name == "cert" {
        let source_index = element
            .attributes
            .get("index")
            .and_then(AttributeValue::as_i32)
            .filter(|index| *index >= 0)
            .ok_or_else(|| invalid_data("signature certificate has no nonnegative index"))?
            as usize;
        let explicit_key = element
            .attributes
            .get("key")
            .and_then(AttributeValue::shared_bytes_hex);
        let certificate = if let Some(key) = explicit_key {
            if source_pool.len() <= source_index {
                source_pool.resize(source_index + 1, None);
            }
            if let Some(existing) = &source_pool[source_index] {
                if existing != &key {
                    return Err(invalid_data(format!(
                        "certificate index {source_index} is redefined"
                    )));
                }
            } else {
                source_pool[source_index] = Some(key.clone());
            }
            key
        } else {
            source_pool
                .get(source_index)
                .and_then(Option::as_ref)
                .cloned()
                .ok_or_else(|| {
                    invalid_data(format!(
                        "certificate index {source_index} is undefined during write"
                    ))
                })?
        };

        let (output_index, first_occurrence) = if let Some(index) = written
            .iter()
            .position(|candidate| candidate == &certificate)
        {
            (index, false)
        } else {
            written.push(certificate.clone());
            (written.len() - 1, true)
        };
        let output_index = i32::try_from(output_index)
            .map_err(|_| invalid_data("certificate index space exhausted"))?;
        element
            .attributes
            .insert("index".to_owned(), AttributeValue::Int(output_index));
        if first_occurrence {
            element
                .attributes
                .insert("key".to_owned(), AttributeValue::Bytes(certificate));
        } else {
            element.attributes.remove("key");
        }
        return Ok(());
    }

    for child in &mut element.contents {
        if let PreservedContent::Element(child) = child {
            canonicalize_signature_element(Arc::make_mut(child), source_pool, written)?;
        }
    }
    Ok(())
}

fn invalid_data(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

fn mutation_error(message: impl Into<String>) -> SettingsMutationError {
    SettingsMutationError(message.into())
}

fn validate_signing_state(
    current: &[CertificateBytes],
    past: &[CertificateBytes],
    past_flags: &[u32],
) -> Result<(), SettingsMutationError> {
    if current.is_empty() || current.iter().any(|certificate| certificate.is_empty()) {
        return Err(mutation_error("current signing certificate set is empty"));
    }
    if past.len() != past_flags.len() || past.iter().any(|certificate| certificate.is_empty()) {
        return Err(mutation_error(
            "past signing certificate and capability counts differ",
        ));
    }
    if !past.is_empty() {
        if current.len() != 1 || past.last() != current.first() {
            return Err(mutation_error(
                "rotated signing history must end in the single current signer",
            ));
        }
        let unique = past.iter().collect::<BTreeSet<_>>();
        if unique.len() != past.len() {
            return Err(mutation_error(
                "rotated signing history contains a duplicate",
            ));
        }
    }
    Ok(())
}

fn validate_versioned_library_settings(
    dependencies: &[VersionedLibrarySetting],
    kind: &str,
) -> Result<(), SettingsMutationError> {
    let mut names = BTreeSet::new();
    for dependency in dependencies {
        if dependency.name.is_empty() || dependency.version < 0 {
            return Err(mutation_error(format!(
                "{kind} library setting has an empty name or negative version"
            )));
        }
        if !names.insert(dependency.name.as_str()) {
            return Err(mutation_error(format!(
                "duplicate {kind} library setting {:?}",
                dependency.name
            )));
        }
    }
    Ok(())
}

fn replace_versioned_library_settings(
    element: &mut PreservedElement,
    sdk: &[VersionedLibrarySetting],
    static_libraries: &[VersionedLibrarySetting],
) {
    element.contents.retain(|content| {
        !matches!(
            content,
            PreservedContent::Element(child)
                if child.name == "uses-sdk-lib" || child.name == "uses-static-lib"
        )
    });
    let insertion = element
        .contents
        .iter()
        .position(|content| {
            matches!(
                content,
                PreservedContent::Element(child)
                    if child.name == "sigs" || child.name == "install-initiator-sigs"
            )
        })
        .unwrap_or(element.contents.len());
    let dependencies = sdk
        .iter()
        .map(|dependency| ("uses-sdk-lib", dependency))
        .chain(
            static_libraries
                .iter()
                .map(|dependency| ("uses-static-lib", dependency)),
        )
        .map(|(tag, dependency)| {
            PreservedContent::element(PreservedElement {
                name: tag.to_owned(),
                attributes: (BTreeMap::from([
                    (
                        "name".to_owned(),
                        AttributeValue::String(dependency.name.clone()),
                    ),
                    (
                        "version".to_owned(),
                        AttributeValue::Long(dependency.version),
                    ),
                ])).into(),
                contents: Vec::new(),
            })
        })
        .collect::<Vec<_>>();
    element.contents.splice(insertion..insertion, dependencies);
}

fn set_string_attribute(element: &mut PreservedElement, name: &str, value: Option<&str>) {
    if let Some(value) = value {
        element
            .attributes
            .insert(name.to_owned(), AttributeValue::String(value.to_owned()));
    } else {
        element.attributes.remove(name);
    }
}

fn set_bool_attribute(element: &mut PreservedElement, name: &str, value: bool) {
    if value {
        element
            .attributes
            .insert(name.to_owned(), AttributeValue::Boolean(true));
    } else {
        element.attributes.remove(name);
    }
}

fn element_matches(element: &PreservedElement, tag: &str, attribute: &str, value: &str) -> bool {
    element.name == tag
        && element
            .attributes
            .get(attribute)
            .and_then(AttributeValue::as_string)
            .as_deref()
            == Some(value)
}

fn top_level_matches(content: &PreservedContent, tag: &str, attribute: &str, value: &str) -> bool {
    let PreservedContent::Element(element) = content else {
        return false;
    };
    element_matches(element, tag, attribute, value)
}

fn next_certificate_index(contents: &[PreservedContent]) -> Result<i32, SettingsMutationError> {
    fn visit(
        content: &PreservedContent,
        maximum: &mut Option<i32>,
    ) -> Result<(), SettingsMutationError> {
        let PreservedContent::Element(element) = content else {
            return Ok(());
        };
        if element.name == "cert" {
            if let Some(index) = element
                .attributes
                .get("index")
                .and_then(AttributeValue::as_i32)
            {
                if index < 0 {
                    return Err(mutation_error("negative persisted certificate index"));
                }
                *maximum = Some((*maximum).map_or(index, |value| value.max(index)));
            }
        }
        for child in &element.contents {
            visit(child, maximum)?;
        }
        Ok(())
    }

    let mut maximum = None;
    for content in contents {
        visit(content, &mut maximum)?;
    }
    maximum.map_or(Ok(0), |value| {
        value
            .checked_add(1)
            .ok_or_else(|| mutation_error("certificate index space exhausted"))
    })
}

fn replace_signatures(
    owner: &mut PreservedElement,
    scheme_version: i32,
    current: &[CertificateBytes],
    past: &[CertificateBytes],
    past_flags: &[u32],
    next_index: &mut i32,
) -> Result<(), SettingsMutationError> {
    if scheme_version <= 0 {
        return Err(mutation_error(format!(
            "invalid signing scheme version {scheme_version}"
        )));
    }
    let current_count = i32::try_from(current.len())
        .map_err(|_| mutation_error("too many current signing certificates"))?;
    let past_count = i32::try_from(past.len())
        .map_err(|_| mutation_error("too many past signing certificates"))?;
    owner.contents.retain(
        |content| !matches!(content, PreservedContent::Element(element) if element.name == "sigs"),
    );

    let mut indices = BTreeMap::<CertificateBytes, i32>::new();
    let mut signing = PreservedElement {
        name: "sigs".to_owned(),
        attributes: (BTreeMap::from([
            ("count".to_owned(), AttributeValue::Int(current_count)),
            (
                "schemeVersion".to_owned(),
                AttributeValue::Int(scheme_version),
            ),
        ])).into(),
        contents: Vec::new(),
    };
    for certificate in current {
        signing
            .contents
            .push(PreservedContent::element(certificate_element(
                certificate,
                None,
                &mut indices,
                next_index,
            )?));
    }
    if !past.is_empty() {
        let mut history = PreservedElement {
            name: "pastSigs".to_owned(),
            attributes: (BTreeMap::from([("count".to_owned(), AttributeValue::Int(past_count))])).into(),
            contents: Vec::new(),
        };
        for (certificate, flags) in past.iter().zip(past_flags) {
            history
                .contents
                .push(PreservedContent::element(certificate_element(
                    certificate,
                    Some(*flags),
                    &mut indices,
                    next_index,
                )?));
        }
        signing.contents.push(PreservedContent::element(history));
    }
    owner.contents.push(PreservedContent::element(signing));
    Ok(())
}

fn certificate_element(
    certificate: &CertificateBytes,
    flags: Option<u32>,
    indices: &mut BTreeMap<CertificateBytes, i32>,
    next_index: &mut i32,
) -> Result<PreservedElement, SettingsMutationError> {
    let (index, key) = if let Some(index) = indices.get(certificate) {
        (*index, None)
    } else {
        let index = *next_index;
        *next_index = (*next_index)
            .checked_add(1)
            .ok_or_else(|| mutation_error("certificate index space exhausted"))?;
        indices.insert(certificate.clone(), index);
        (index, Some(certificate.clone()))
    };
    let mut attributes = BTreeMap::from([("index".to_owned(), AttributeValue::Int(index))]);
    if let Some(key) = key {
        attributes.insert("key".to_owned(), AttributeValue::Bytes(key));
    }
    if let Some(flags) = flags {
        attributes.insert("flags".to_owned(), AttributeValue::Int(flags as i32));
    }
    Ok(PreservedElement {
        name: "cert".to_owned(),
        attributes: attributes.into(),
        contents: Vec::new(),
    })
}

struct SignatureBuilder {
    top_name: String,
    top_depth: usize,
    expected_current: usize,
    scheme_version: i32,
    current: Vec<CertificateBytes>,
    expected_past: Option<usize>,
    past: Vec<CertificateBytes>,
    past_flags: Vec<u32>,
    in_past: bool,
    store_to: SignatureTarget,
}

#[derive(Clone, Copy)]
enum SignatureTarget {
    None,
    Package,
    SharedUser,
}

#[derive(Clone)]
struct SharedUserBuilder {
    name: String,
    app_id: u32,
    signing_scheme_version: i32,
    current_signers: Arc<Vec<CertificateBytes>>,
    past_signers: Arc<Vec<CertificateBytes>>,
    past_signer_flags: Vec<u32>,
    signatures_seen: bool,
}

impl SharedUserBuilder {
    fn build(self) -> SharedUserSettingRecord {
        SharedUserSettingRecord {
            name: self.name,
            app_id: self.app_id,
            signing_scheme_version: self.signing_scheme_version,
            current_signers: self.current_signers,
            past_signers: self.past_signers,
            past_signer_flags: self.past_signer_flags,
        }
    }
}

#[derive(Clone)]
struct PackageBuilder {
    name: String,
    code_path: String,
    volume_uuid: Option<String>,
    app_id: u32,
    shared_user: bool,
    public_flags: u32,
    private_flags: u32,
    native_library_path: Option<String>,
    primary_cpu_abi: Option<String>,
    secondary_cpu_abi: Option<String>,
    cpu_abi_override: Option<String>,
    version_code: i64,
    modified_time_millis: i64,
    legacy_first_install_time_millis: i64,
    last_update_time_millis: i64,
    loading_progress_bits: u32,
    loading_completed_time: i64,
    domain_set_id: Option<String>,
    installer_package: Option<String>,
    initiating_package: Option<String>,
    initiating_package_uninstalled: bool,
    update_owner_package: Option<String>,
    category_override: i32,
    force_queryable_override: bool,
    uses_sdk_libraries: Vec<VersionedLibrarySetting>,
    uses_static_libraries: Vec<VersionedLibrarySetting>,
    signing_scheme_version: i32,
    current_signers: Arc<Vec<CertificateBytes>>,
    past_signers: Arc<Vec<CertificateBytes>>,
    past_signer_flags: Vec<u32>,
    signatures_seen: bool,
}

impl PackageBuilder {
    fn retain_existing_header(&mut self, retained: &PackageSettingRecord) {
        self.shared_user = retained.shared_user;
        self.code_path = retained.code_path.clone();
        self.version_code = retained.version_code;
        self.public_flags = retained.public_flags;
        self.private_flags = retained.private_flags;
        self.cpu_abi_override = retained.cpu_abi_override.clone();
        self.domain_set_id = retained.domain_set_id.clone();
        self.uses_sdk_libraries = retained.uses_sdk_libraries.clone();
        self.uses_static_libraries = retained.uses_static_libraries.clone();
        self.signing_scheme_version = retained.signing_scheme_version;
        self.current_signers = retained.current_signers.clone();
        self.past_signers = retained.past_signers.clone();
        self.past_signer_flags = retained.past_signer_flags.clone();
    }
    fn from_element(element: &Element, recovering: bool) -> Result<Self, SettingsLoadError> {
        let name = if recovering { element.string("name").expect("validated package header") }
            else { required_string(element, "name")? };
        let code_path = if recovering { element.string("codePath").expect("validated package header") }
            else { required_string(element, "codePath")? };
        let user_id = if recovering { element.i32("userId").filter(|id| *id > 0).map(|id| id as u32) }
            else { optional_positive_u32(element, "userId")? };
        let shared_user_id = if recovering {
            if user_id.is_some() { None } else {
                element.i32("sharedUserId").filter(|id| *id > 0).map(|id| id as u32)
            }
        } else { optional_positive_u32(element, "sharedUserId")? };
        let (app_id, shared_user) = match (user_id, shared_user_id) {
            (Some(app_id), None) => (app_id, false),
            (None, Some(app_id)) => (app_id, true),
            _ => {
                return Err(invalid(format!(
                    "package {name:?} must define exactly one positive userId/sharedUserId"
                )))
            }
        };

        let (public_flags, private_flags) = read_flags(element)?;
        Ok(Self {
            name,
            code_path,
            volume_uuid: element.string("volumeUuid"),
            app_id,
            shared_user,
            public_flags,
            private_flags,
            native_library_path: element.string("nativeLibraryPath"),
            primary_cpu_abi: element
                .string("primaryCpuAbi")
                .or_else(|| element.string("requiredCpuAbi")),
            secondary_cpu_abi: element.string("secondaryCpuAbi"),
            cpu_abi_override: element.string("cpuAbiOverride"),
            version_code: element.i64("version").unwrap_or(0),
            modified_time_millis: optional_long_hex(element, "ft").unwrap_or(0),
            legacy_first_install_time_millis: optional_long_hex(element, "it").unwrap_or(0),
            last_update_time_millis: optional_long_hex(element, "ut").unwrap_or(0),
            loading_progress_bits: if element.name == "package" {
                loading_progress_attribute(element).to_bits()
            } else { 0.0_f32.to_bits() },
            loading_completed_time: if element.name == "package" {
                optional_long_hex(element, "loadingCompletedTime").unwrap_or(0)
            } else { 0 },
            domain_set_id: element.string("domainSetId"),
            installer_package: element.string("installer"),
            initiating_package: element.string("installInitiator"),
            initiating_package_uninstalled: element
                .boolean("installInitiatorUninstalled")
                .unwrap_or(false),
            update_owner_package: element.string("updateOwner"),
            category_override: if element.name == "package" {
                element.i32("categoryHint").unwrap_or(CATEGORY_UNDEFINED)
            } else { CATEGORY_UNDEFINED },
            force_queryable_override: element.boolean("forceQueryable").unwrap_or(false),
            uses_sdk_libraries: Vec::new(),
            uses_static_libraries: Vec::new(),
            signing_scheme_version: 0,
            current_signers: Arc::new(Vec::new()),
            past_signers: Arc::new(Vec::new()),
            past_signer_flags: Vec::new(),
            signatures_seen: false,
        })
    }

    fn build(self) -> PackageSettingRecord {
        PackageSettingRecord {
            uses_library_files: Vec::new(),
            uses_library_keys: Vec::new(),
            name: self.name,
            code_path: self.code_path,
            volume_uuid: self.volume_uuid,
            app_id: self.app_id,
            shared_user: self.shared_user,
            public_flags: self.public_flags,
            private_flags: self.private_flags,
            native_library_path: self.native_library_path,
            primary_cpu_abi: self.primary_cpu_abi,
            secondary_cpu_abi: self.secondary_cpu_abi,
            cpu_abi_override: self.cpu_abi_override,
            version_code: self.version_code,
            modified_time_millis: self.modified_time_millis,
            legacy_first_install_time_millis: self.legacy_first_install_time_millis,
            last_update_time_millis: self.last_update_time_millis,
            loading_progress_bits: self.loading_progress_bits,
            loading_completed_time: self.loading_completed_time,
            domain_set_id: self.domain_set_id,
            installer_package: self.installer_package,
            initiating_package: self.initiating_package,
            initiating_package_uninstalled: self.initiating_package_uninstalled,
            update_owner_package: self.update_owner_package,
            category_override: self.category_override,
            force_queryable_override: self.force_queryable_override,
            uses_sdk_libraries: self.uses_sdk_libraries,
            uses_static_libraries: self.uses_static_libraries,
            signing_scheme_version: self.signing_scheme_version,
            current_signers: self.current_signers,
            past_signers: self.past_signers,
            past_signer_flags: self.past_signer_flags,
        }
    }
}

// TypedXmlPullParser.getAttributeFloat(name,0): ABX floats retain their raw
// value; legacy string attributes use the original shared Float grammar.
// Missing/malformed/wrong-typed attributes take the original catch default.
fn loading_progress_attribute(element: &Element) -> f32 {
    match element.attributes.get("loadingProgress") {
        Some(AttributeValue::Float(value)) => *value,
        Some(AttributeValue::String(value)) =>
            native_float_client::parse(value).unwrap_or(0.0),
        Some(AttributeValue::Utf16(value)) => String::from_utf16(value).ok()
            .and_then(|value| native_float_client::parse(&value).ok()).unwrap_or(0.0),
        _ => 0.0,
    }
}

fn read_flags(element: &Element) -> Result<(u32, u32), SettingsLoadError> {
    if let Some(public_flags) = element.i32("publicFlags") {
        let private_flags = element.i32("privateFlags").unwrap_or(0);
        return Ok((public_flags as u32, private_flags as u32));
    }
    if let Some(flags) = element.i32("flags") {
        let mut public_flags = flags as u32;
        let mut private_flags = 0;
        if public_flags & PRE_M_FLAG_HIDDEN != 0 {
            private_flags |= PRIVATE_FLAG_HIDDEN;
        }
        if public_flags & PRE_M_FLAG_CANT_SAVE_STATE != 0 {
            private_flags |= PRIVATE_FLAG_CANT_SAVE_STATE;
        }
        if public_flags & PRE_M_FLAG_PRIVILEGED != 0 {
            private_flags |= PRIVATE_FLAG_PRIVILEGED;
        }
        public_flags &= !(PRE_M_FLAG_HIDDEN | PRE_M_FLAG_CANT_SAVE_STATE | PRE_M_FLAG_PRIVILEGED);
        return Ok((public_flags, private_flags));
    }
    let system = element.boolean("system").unwrap_or(true);
    Ok((if system { FLAG_SYSTEM } else { 0 }, 0))
}

fn optional_long_hex(element: &Element, name: &str) -> Option<i64> {
    match element.attributes.get(name)? {
        // Text `packages.xml` encodes Settings' time fields through
        // TypedXmlPullParser#getAttributeLongHex.  Do not let the generic decimal
        // AttributeValue conversion reinterpret a digit-only hexadecimal value.
        AttributeValue::String(text) => {
            let text = text.trim();
            let text = text
                .strip_prefix("0x")
                .or_else(|| text.strip_prefix("0X"))
                .unwrap_or(text);
            i64::from_str_radix(text, 16).ok()
        }
        value => value.as_i64(),
    }
}

fn required_string(element: &Element, name: &str) -> Result<String, SettingsLoadError> {
    element
        .string(name)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| invalid(format!("<{}> has no non-empty {name}", element.name)))
}

fn required_positive_u32(element: &Element, name: &str) -> Result<u32, SettingsLoadError> {
    optional_positive_u32(element, name)?
        .ok_or_else(|| invalid(format!("<{}> has no positive {name}", element.name)))
}

fn optional_positive_u32(element: &Element, name: &str) -> Result<Option<u32>, SettingsLoadError> {
    match element.i32(name) {
        None => Ok(None),
        Some(value) if value > 0 => Ok(Some(value as u32)),
        Some(value) => Err(invalid(format!(
            "<{}> has invalid {name}={value}",
            element.name
        ))),
    }
}

fn required_nonnegative_usize(element: &Element, name: &str) -> Result<usize, SettingsLoadError> {
    match element.i32(name) {
        Some(value) if value >= 0 => Ok(value as usize),
        value => Err(invalid(format!(
            "<{}> has invalid {name}={value:?}",
            element.name
        ))),
    }
}

fn invalid(message: impl Into<String>) -> SettingsLoadError {
    SettingsLoadError::Invalid(message.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn original_loading_fields_keep_float_domain_and_completed_time() {
        let mut settings = PackageSettingsRegistry::parse(br#"<packages>
            <package name="com.example" codePath="/data/app/example"
                publicFlags="0" privateFlags="0" userId="10042"
                loadingProgress="0x1p-1f" loadingCompletedTime="1ab"/>
        </packages>"#.as_slice()).unwrap();
        let record = settings.package("com.example").unwrap();
        assert_eq!(record.loading_progress(), 0.5);
        assert_eq!(record.loading_completed_time(), 0x1ab);
        assert!(record.is_loading());
        settings.set_package_loading_progress("com.example", f32::NAN).unwrap();
        assert!(!settings.package("com.example").unwrap().is_loading());
        settings.set_package_loading_progress("com.example", 1.0).unwrap();
        let mut bytes = Vec::new();
        settings.write_abx(&mut bytes).unwrap();
        let restored = PackageSettingsRegistry::parse(bytes.as_slice()).unwrap();
        let record = restored.package("com.example").unwrap();
        assert_eq!(record.loading_progress(), 1.0);
        assert!(!record.is_loading());
        assert_eq!(record.loading_completed_time(), 0x1ab);
    }

    #[test]
    fn disabled_package_reader_keeps_original_constructor_loading_defaults() {
        let settings = PackageSettingsRegistry::parse(br#"<packages>
            <package name="com.example" codePath="/data/app/example"
                publicFlags="129" privateFlags="0" userId="10042" loadingProgress="bogus"/>
            <updated-package name="com.example" codePath="/system/app/Example.apk"
                userId="10042" loadingProgress="1.0" loadingCompletedTime="ff"/>
        </packages>"#.as_slice()).unwrap();
        assert_eq!(settings.package("com.example").unwrap().loading_progress(), 0.0);
        let disabled = settings.disabled_system_package("com.example").unwrap();
        assert_eq!(disabled.loading_progress(), 0.0);
        assert_eq!(disabled.loading_completed_time(), 0);
    }
    use super::super::abx::Writer;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

    fn domain_fragment(root: &str, child: &str) -> Vec<u8> {
        let mut writer = Writer::new(Vec::new()).unwrap();
        writer.start_document().unwrap();
        writer.start_tag(root).unwrap();
        writer.start_tag(child).unwrap();
        writer.end_tag(child).unwrap();
        writer.end_tag(root).unwrap();
        writer.end_document().unwrap();
        writer.into_inner().unwrap()
    }

    fn settings_fixture() -> Vec<u8> {
        let mut writer = Writer::new(Vec::new()).unwrap();
        writer.start_document().unwrap();
        writer.start_tag("packages").unwrap();

        writer.start_tag("package").unwrap();
        writer
            .attribute_string("name", "com.example.system")
            .unwrap();
        writer
            .attribute_string("codePath", "/product/app/Example")
            .unwrap();
        writer
            .attribute_int("publicFlags", FLAG_SYSTEM as i32)
            .unwrap();
        writer
            .attribute_int(
                "privateFlags",
                (PRIVATE_FLAG_PRODUCT | PRIVATE_FLAG_ALLOW_AUDIO_PLAYBACK_CAPTURE) as i32,
            )
            .unwrap();
        writer.attribute_long("version", 4_000_000_001).unwrap();
        writer.attribute_int("sharedUserId", 1000).unwrap();
        writer
            .attribute_string("installer", "com.example.store")
            .unwrap();
        writer
            .attribute_string("installInitiator", "com.example.initiator")
            .unwrap();
        writer
            .attribute_string("updateOwner", "com.example.owner")
            .unwrap();
        writer.attribute_boolean("forceQueryable", true).unwrap();
        writer.attribute_boolean("isOrphaned", true).unwrap();
        writer.start_tag("sigs").unwrap();
        writer.attribute_int("count", 1).unwrap();
        writer.attribute_int("schemeVersion", 3).unwrap();
        writer.start_tag("cert").unwrap();
        writer.attribute_int("index", 0).unwrap();
        writer
            .attribute_bytes_hex("key", b"current-certificate")
            .unwrap();
        writer.end_tag("cert").unwrap();
        writer.start_tag("pastSigs").unwrap();
        writer.attribute_int("count", 2).unwrap();
        writer.start_tag("cert").unwrap();
        writer.attribute_int("index", 1).unwrap();
        writer
            .attribute_bytes_hex("key", b"past-certificate")
            .unwrap();
        writer.attribute_int("flags", 5).unwrap();
        writer.end_tag("cert").unwrap();
        writer.start_tag("cert").unwrap();
        writer.attribute_int("index", 0).unwrap();
        writer.attribute_int("flags", 0).unwrap();
        writer.end_tag("cert").unwrap();
        writer.end_tag("pastSigs").unwrap();
        writer.end_tag("sigs").unwrap();
        writer.end_tag("package").unwrap();

        writer.start_tag("package").unwrap();
        writer
            .attribute_string("name", "com.example.reused")
            .unwrap();
        writer
            .attribute_string("codePath", "/data/app/reused/base.apk")
            .unwrap();
        writer.attribute_int("publicFlags", 0).unwrap();
        writer.attribute_int("privateFlags", 0).unwrap();
        writer.attribute_int("userId", 10042).unwrap();
        writer.start_tag("sigs").unwrap();
        writer.attribute_int("count", 1).unwrap();
        writer.start_tag("cert").unwrap();
        writer.attribute_int("index", 0).unwrap();
        writer.end_tag("cert").unwrap();
        writer.end_tag("sigs").unwrap();
        writer.end_tag("package").unwrap();

        writer.start_tag("shared-user").unwrap();
        writer
            .attribute_string("name", "android.uid.system")
            .unwrap();
        writer.attribute_int("userId", 1000).unwrap();
        writer.start_tag("sigs").unwrap();
        writer.attribute_int("count", 1).unwrap();
        writer.attribute_int("schemeVersion", 3).unwrap();
        writer.start_tag("cert").unwrap();
        writer.attribute_int("index", 0).unwrap();
        writer.end_tag("cert").unwrap();
        writer.end_tag("sigs").unwrap();
        writer.end_tag("shared-user").unwrap();
        writer.end_tag("packages").unwrap();
        writer.end_document().unwrap();
        writer.into_inner().unwrap()
    }

    #[test]
    fn legacy_signature_comparison_retains_oldest_signer_after_rotation() {
        let registry = PackageSettingsRegistry::parse(settings_fixture().as_slice()).unwrap();
        let mut rotated = registry.package("com.example.system").unwrap().clone();
        let mut original = rotated.clone();
        rotated.current_signers = Arc::new(vec![b"new".to_vec()]);
        rotated.past_signers = Arc::new(vec![b"old".to_vec(), b"new".to_vec()]);
        original.current_signers = Arc::new(vec![b"old".to_vec()]);
        Arc::make_mut(&mut original.past_signers).clear();
        assert!(!rotated.signatures_match_exactly(&original));
        assert!(rotated.signatures_match_for_legacy_api(&original));
        assert!(original.signatures_match_for_legacy_api(&rotated));
        original.current_signers = Arc::new(vec![b"unrelated".to_vec()]);
        assert!(!rotated.signatures_match_for_legacy_api(&original));
        original.current_signers = rotated.current_signers.clone();
        original.past_signers = Arc::new(vec![b"different-oldest".to_vec()]);
        assert!(rotated.signatures_match_for_legacy_api(&original));
        Arc::make_mut(&mut rotated.past_signers).clear();
        Arc::make_mut(&mut original.past_signers).clear();
        rotated.current_signers = Arc::new(vec![b"a".to_vec(), b"b".to_vec()]);
        original.current_signers = Arc::new(vec![b"b".to_vec(), b"a".to_vec()]);
        assert!(rotated.signatures_match_for_legacy_api(&original));
        Arc::make_mut(&mut original.current_signers).pop();
        assert!(!rotated.signatures_match_for_legacy_api(&original));
    }

    #[test]
    fn parses_android_binary_package_flags_shared_users_and_signatures() {
        let registry = PackageSettingsRegistry::parse(settings_fixture().as_slice()).unwrap();
        assert_eq!(registry.len(), 2);
        assert_eq!(registry.shared_user_name(1000), Some("android.uid.system"));
        let shared_user = registry.shared_user("android.uid.system").unwrap();
        assert_eq!(shared_user.app_id(), 1000);
        assert_eq!(shared_user.signing_scheme_version(), 3);
        assert_eq!(
            shared_user.current_signing_certificates(),
            &[CertificateBytes::new(b"current-certificate".to_vec())]
        );

        let package = registry.package("com.example.system").unwrap();
        assert_eq!(package.app_id(), 1000);
        assert!(package.has_shared_user());
        assert_eq!(package.version_code(), 4_000_000_001);
        assert_eq!(package.installer_package(), Some("com.example.store"));
        assert_eq!(package.initiating_package(), Some("com.example.initiator"));
        assert_eq!(package.update_owner_package(), Some("com.example.owner"));
        assert!(package.force_queryable_override());
        assert!(package.is_system());
        assert_eq!(package.location_flags(), LOCATION_SYSTEM | LOCATION_PRODUCT);
        assert!(package.is_audio_playback_capture_allowed());
        assert_eq!(package.signing_scheme_version(), 3);
        assert_eq!(package.past_signing_certificate_flags(), &[5, 0]);
        assert!(package.has_sha256_signing_certificate(&sha256(b"current-certificate")));
        assert!(package.has_sha256_signing_certificate(&sha256(b"past-certificate")));
        assert!(!package.has_sha256_signing_certificate(&[0; 32]));

        // PMS.isPlatformSigned has different trust directions from the scan-time flag.
        // Reuse this parsed Settings fixture for the security-sensitive rotation cases.
        let mut old_platform = package.clone();
        old_platform.current_signers = Arc::new(vec![b"old-platform".to_vec()]);
        Arc::make_mut(&mut old_platform.past_signers).clear();
        old_platform.past_signer_flags.clear();
        let mut rotated = old_platform.clone();
        rotated.current_signers = Arc::new(vec![b"new-platform".to_vec()]);
        rotated.past_signers = Arc::new(vec![b"old-platform".to_vec(), b"new-platform".to_vec()]);
        rotated.past_signer_flags = vec![0, 0];
        assert!(!rotated.signatures_match_exactly(&old_platform));
        assert!(rotated.is_platform_signed_by(&old_platform));
        assert!(!old_platform.is_platform_signed_by(&rotated));
        rotated.past_signer_flags[0] = 4;
        assert!(old_platform.is_platform_signed_by(&rotated));
        rotated.past_signer_flags[0] = 1;
        assert!(!old_platform.is_platform_signed_by(&rotated));
        assert!(rotated.is_platform_signed_by(&rotated));
        let mut multiple = old_platform.clone();
        Arc::make_mut(&mut multiple.current_signers).push(b"other-platform".to_vec());
        let mut reordered = multiple.clone();
        Arc::make_mut(&mut reordered.current_signers).reverse();
        assert!(multiple.is_platform_signed_by(&reordered));
        assert!(!multiple.is_platform_signed_by(&old_platform));
        assert!(!old_platform.is_platform_signed_by(&multiple));
        let mut unknown = rotated.clone();
        Arc::make_mut(&mut unknown.current_signers).clear();
        assert!(!unknown.is_platform_signed_by(&old_platform));
        assert!(!old_platform.is_platform_signed_by(&unknown));

        let reused = registry.package("com.example.reused").unwrap();
        assert_eq!(
            reused.current_signing_certificates(),
            &[CertificateBytes::new(b"current-certificate".to_vec())]
        );

        let mut encoded = Vec::new();
        registry.write_abx(&mut encoded).unwrap();
        let round_trip = PackageSettingsRegistry::parse(encoded.as_slice()).unwrap();
        assert_eq!(round_trip.packages, registry.packages);
        assert_eq!(round_trip.shared_users, registry.shared_users);
        assert_eq!(round_trip.root_attributes, registry.root_attributes);
        assert_eq!(round_trip.contents, registry.contents);
    }

    #[test]
    fn renamed_package_query_preserves_settings_read_and_round_trip_semantics() {
        let registry = PackageSettingsRegistry::parse(br#"<packages>
            <renamed-package new="new.name" old="first.name"/>
            <renamed-package new="new.name" old="original.name"/>
            <renamed-package new="new.name"/>
            <renamed-package old="ignored.name"/>
            <renamed-package new="original.name" old="not.recursive"/>
            <renamed-package new="empty.old" old=""/>
            <renamed-package new="" old="empty.new"/>
            <unrelated><renamed-package new="new.name" old="nested"/></unrelated>
        </packages>"#.as_slice()).unwrap();
        let mut encoded = Vec::new();
        registry.write_abx(&mut encoded).unwrap();
        let restored = PackageSettingsRegistry::parse(encoded.as_slice()).unwrap();
        for settings in [&registry, &restored] {
            assert_eq!(settings.renamed_package("new.name").as_deref(), Some("original.name"));
            assert_eq!(settings.renamed_package("absent"), None);
            assert_eq!(settings.renamed_package("empty.old").as_deref(), Some(""));
            assert_eq!(settings.renamed_package("").as_deref(), Some("empty.new"));
        }
    }

    #[test]
    fn package_volume_uuid_round_trips_without_internal_volume_normalization() {
        let registry = PackageSettingsRegistry::parse(
            br#"<packages>
                <package name="com.example.internal" codePath="/data/app/internal"
                    userId="10001"/>
                <package name="com.example.adopted"
                    codePath="/mnt/expand/private-uuid/app/adopted"
                    volumeUuid="private-uuid" userId="10002"/>
                <package name="com.example.malformed" codePath="/data/app/malformed"
                    volumeUuid="" userId="10003"/>
                <updated-package name="com.example.disabled" codePath="/system/app/Disabled"
                    volumeUuid="must-not-be-consumed" userId="10004"/>
            </packages>"#
                .as_slice(),
        )
        .unwrap();

        // AOSP's `UUID_PRIVATE_INTERNAL` is an absent/null attribute, not an empty string.
        assert_eq!(
            registry
                .package("com.example.internal")
                .unwrap()
                .volume_uuid(),
            None
        );
        assert_eq!(
            registry
                .package("com.example.adopted")
                .unwrap()
                .volume_uuid(),
            Some("private-uuid")
        );
        // Preserve a damaged explicit value so an execution consumer fails closed instead of
        // selecting internal storage by inference.
        assert_eq!(
            registry
                .package("com.example.malformed")
                .unwrap()
                .volume_uuid(),
            Some("")
        );
        // `readDisabledSysPackageLPw` does not read this attribute.
        assert_eq!(
            registry
                .disabled_system_package("com.example.disabled")
                .unwrap()
                .volume_uuid(),
            None
        );

        let mut encoded = Vec::new();
        registry.write_abx(&mut encoded).unwrap();
        let round_trip = PackageSettingsRegistry::parse(encoded.as_slice()).unwrap();
        assert_eq!(round_trip.packages, registry.packages);
        assert_eq!(
            round_trip
                .package("com.example.adopted")
                .unwrap()
                .volume_uuid(),
            Some("private-uuid")
        );
        assert_eq!(
            round_trip
                .package("com.example.malformed")
                .unwrap()
                .volume_uuid(),
            Some("")
        );
        assert!(!round_trip
            .top_level_element("updated-package", "name", "com.example.disabled")
            .unwrap()
            .attributes
            .contains_key("volumeUuid"));
    }

    #[test]
    fn role_iteration_reconstructs_array_map_collision_order() {
        let registry = PackageSettingsRegistry::parse(
            br#"<packages>
                <package name="com.example.BB" codePath="/data/app/bb/base.apk"
                    publicFlags="0" privateFlags="0" userId="10040"/>
                <package name="com.example.Aa" codePath="/data/app/aa/base.apk"
                    publicFlags="0" privateFlags="0" userId="10041"/>
            </packages>"#
                .as_slice(),
        )
        .unwrap();
        assert_eq!(
            registry
                .packages_in_array_map_order()
                .map(|(name, _)| name)
                .collect::<Vec<_>>(),
            ["com.example.BB", "com.example.Aa"]
        );
    }

    #[test]
    fn resilient_settings_write_commits_parseable_main_and_reserve() {
        let registry = PackageSettingsRegistry::parse(settings_fixture().as_slice()).unwrap();
        let serial = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let system_dir = std::env::temp_dir().join(format!(
            "native-package-settings-{}-{serial}",
            std::process::id()
        ));
        fs::create_dir(&system_dir).unwrap();
        fs::write(system_dir.join("packages.xml"), settings_fixture()).unwrap();

        let outcome = registry.write_resilient(&system_dir).unwrap();
        assert!(outcome.reserve_copy_error.is_none());
        let main = PackageSettingsRegistry::load(system_dir.join("packages.xml")).unwrap();
        let reserve =
            PackageSettingsRegistry::load(system_dir.join("packages.xml.reservecopy")).unwrap();
        assert_eq!(main.packages, registry.packages);
        assert_eq!(reserve.packages, registry.packages);
        assert!(!system_dir.join("packages-backup.xml").exists());
        fs::remove_dir_all(system_dir).unwrap();
    }

    #[test]
    fn reads_legacy_text_xml_and_old_combined_flags() {
        let registry = PackageSettingsRegistry::parse(
            br#"<?xml version="1.0"?><packages>
                <package name="legacy" codePath="/system/app/Legacy"
                    flags="1342177281" userId="10042" version="7">
                    <sigs count="1" schemeVersion="1">
                        <cert index="0" key="010203"/>
                    </sigs>
                </package>
                <shared-user name="legacy.shared" userId="10042"/>
            </packages>"#
                .as_slice(),
        )
        .unwrap();
        let package = registry.package("legacy").unwrap();
        assert_eq!(package.location_flags(), LOCATION_SYSTEM);
        assert_eq!(package.signing_scheme_version(), 1);
        assert_eq!(package.current_signing_certificates(), &[CertificateBytes::new(vec![1, 2, 3])]);
        assert_eq!(registry.shared_user_name(10042), Some("legacy.shared"));
    }

    #[test]
    fn distinguishes_modified_time_from_legacy_global_first_install_time() {
        let registry = PackageSettingsRegistry::parse(
            br#"<packages>
                <package name="legacy.time" codePath="/data/app/legacy"
                    publicFlags="0" privateFlags="0" userId="10042"
                    ft="1234" it="5678" ut="9abc"/>
            </packages>"#
                .as_slice(),
        )
        .unwrap();

        let package = registry.package("legacy.time").unwrap();
        assert_eq!(package.modified_time_millis(), 0x1234);
        assert_eq!(package.legacy_first_install_time_millis(), 0x5678);
        assert_eq!(package.last_update_time_millis(), 0x9abc);
    }

    #[test]
    fn abi_projection_mutates_only_unpublished_working_copy_and_round_trips() {
        let original = PackageSettingsRegistry::parse(
            br#"<packages><package name="com.example" codePath="/data/app/example"
                publicFlags="0" privateFlags="0" userId="10042"/></packages>"#
                .as_slice(),
        )
        .unwrap();
        let mut working = original.clone();
        assert!(Arc::ptr_eq(&working.contents, &original.contents));
        assert!(Arc::ptr_eq(&working.root_attributes, &original.root_attributes));
        assert!(Arc::ptr_eq(&working.certificate_pool, &original.certificate_pool));
        let projection = super::super::abi::PackageAbiSettingsProjection::for_test(
            "com.example",
            "/data/app/example/lib",
            Some("x86_64"),
            Some("x86"),
            Some("x86_64"),
        );
        working.apply_package_abi_projection(&projection).unwrap();
        assert!(!Arc::ptr_eq(&working.contents, &original.contents));
        assert!(Arc::ptr_eq(&working.root_attributes, &original.root_attributes));
        assert!(Arc::ptr_eq(&working.certificate_pool, &original.certificate_pool));

        assert_eq!(
            original.package("com.example").unwrap().primary_cpu_abi(),
            None
        );
        let package = working.package("com.example").unwrap();
        assert_eq!(package.native_library_path(), Some("/data/app/example/lib"));
        assert_eq!(package.primary_cpu_abi(), Some("x86_64"));
        assert_eq!(package.secondary_cpu_abi(), Some("x86"));
        assert_eq!(package.cpu_abi_override(), Some("x86_64"));

        let mut encoded = Vec::new();
        working.write_abx(&mut encoded).unwrap();
        let recovered = PackageSettingsRegistry::parse(encoded.as_slice()).unwrap();
        let package = recovered.package("com.example").unwrap();
        assert_eq!(package.native_library_path(), Some("/data/app/example/lib"));
        assert_eq!(package.primary_cpu_abi(), Some("x86_64"));
        assert_eq!(package.secondary_cpu_abi(), Some("x86"));
        assert_eq!(package.cpu_abi_override(), Some("x86_64"));
    }

    #[test]
    fn disabled_system_abi_projection_round_trips_for_updated_package_rollback() {
        let mut working = PackageSettingsRegistry::parse(
            br#"<packages>
                <package name="com.example.system" codePath="/data/app/example"
                    publicFlags="129" privateFlags="0" userId="10042"/>
                <updated-package name="com.example.system"
                    codePath="/system/app/Example/Example.apk" userId="10042"/>
            </packages>"#
                .as_slice(),
        )
        .unwrap();
        let projection = super::super::abi::PackageAbiSettingsProjection::for_test(
            "com.example.system",
            "/system/lib64/Example",
            Some("x86_64"),
            None,
            None,
        );
        working
            .apply_disabled_system_package_abi_projection(&projection)
            .unwrap();
        assert_eq!(
            working
                .disabled_system_package("com.example.system")
                .unwrap()
                .primary_cpu_abi(),
            Some("x86_64")
        );
        assert_eq!(
            working
                .package("com.example.system")
                .unwrap()
                .primary_cpu_abi(),
            None
        );

        let mut encoded = Vec::new();
        working.write_abx(&mut encoded).unwrap();
        let recovered = PackageSettingsRegistry::parse(encoded.as_slice()).unwrap();
        let disabled = recovered
            .disabled_system_package("com.example.system")
            .unwrap();
        assert_eq!(
            disabled.native_library_path(),
            Some("/system/lib64/Example")
        );
        assert_eq!(disabled.primary_cpu_abi(), Some("x86_64"));
    }

    #[test]
    fn mutation_preserves_legacy_time_in_memory_but_does_not_rewrite_global_it() {
        let mut registry = PackageSettingsRegistry::parse(
            br#"<packages>
                <package name="legacy.time" codePath="/data/app/legacy"
                    publicFlags="0" privateFlags="0" userId="10042"
                    ft="1" it="5678" ut="2"/>
            </packages>"#
                .as_slice(),
        )
        .unwrap();

        registry
            .upsert_package(pending_package(
                "legacy.time",
                "/data/app/legacy/new",
                10042,
                None,
                b"current-certificate",
            ))
            .unwrap();

        assert_eq!(
            registry
                .package("legacy.time")
                .unwrap()
                .legacy_first_install_time_millis(),
            0x5678
        );
        let element = registry
            .top_level_element("package", "name", "legacy.time")
            .unwrap();
        assert!(!element.attributes.contains_key("it"));
        assert_eq!(
            element
                .attributes
                .get("ft")
                .and_then(AttributeValue::as_i64),
            Some(0x1234)
        );
    }

    #[test]
    fn indexes_and_round_trips_disabled_system_package_settings() {
        let registry = PackageSettingsRegistry::parse(
            br#"<packages>
                <package name="com.example.updated" codePath="/data/app/updated"
                    publicFlags="129" privateFlags="0" userId="10042" version="11"/>
                <updated-package name="com.example.updated" codePath="/system/priv-app/BuiltIn"
                    userId="10042" ft="a" ut="b" version="7">
                    <uses-static-lib name="com.example.lib" version="3"/>
                </updated-package>
            </packages>"#
                .as_slice(),
        )
        .unwrap();
        assert_eq!(registry.len(), 1);
        assert_eq!(registry.disabled_system_package_count(), 1);
        let active = registry.package("com.example.updated").unwrap();
        assert!(active.is_system());
        assert!(active.is_updated_system_app());
        let disabled = registry
            .disabled_system_package("com.example.updated")
            .unwrap();
        assert_eq!(disabled.code_path(), "/system/priv-app/BuiltIn");
        assert_eq!(disabled.app_id(), 10042);
        assert_eq!(disabled.version_code(), 7);
        assert!(disabled.is_system());
        assert!(!disabled.is_updated_system_app());
        assert_eq!(disabled.private_flags(), PRIVATE_FLAG_PRIVILEGED);
        assert!(disabled.current_signing_certificates().is_empty());

        let mut encoded = Vec::new();
        registry.write_abx(&mut encoded).unwrap();
        let round_trip = PackageSettingsRegistry::parse(encoded.as_slice()).unwrap();
        assert_eq!(
            round_trip.disabled_system_packages,
            registry.disabled_system_packages
        );
        assert_eq!(round_trip.contents, registry.contents);
    }

    #[test]
    fn snapshots_builtin_setting_without_persisting_signatures() {
        let mut registry = PackageSettingsRegistry::parse(
            br#"<packages>
                <package name="com.example.system" codePath="/system/app/BuiltIn"
                    publicFlags="9" privateFlags="8" userId="10042" version="7"
                    ft="a" ut="b" primaryCpuAbi="x86_64">
                    <uses-sdk-lib name="com.example.sdk" version="2"/>
                    <sigs count="1" schemeVersion="3">
                        <cert index="0" key="010203"/>
                    </sigs>
                </package>
            </packages>"#
                .as_slice(),
        )
        .unwrap();
        let original = registry.package("com.example.system").unwrap().clone();
        assert!(registry
            .disable_system_package("com.example.system")
            .unwrap());
        assert!(!registry
            .disable_system_package("com.example.system")
            .unwrap());
        assert_eq!(registry.disabled_system_package("com.example.system"), Some(&original));
        assert_eq!(registry.package("com.example.system"), Some(&original));
        let element = registry
            .top_level_element("updated-package", "name", "com.example.system")
            .unwrap();
        assert_eq!(
            element
                .attributes
                .get("primaryCpuAbi")
                .and_then(AttributeValue::as_string)
                .as_deref(),
            Some("x86_64")
        );
        assert!(element.contents.iter().any(
            |content| matches!(content, PreservedContent::Element(child) if child.name == "uses-sdk-lib")
        ));
        assert!(!element.contents.iter().any(
            |content| matches!(content, PreservedContent::Element(child) if child.name == "sigs")
        ));

        let mut encoded = Vec::new();
        registry.write_abx(&mut encoded).unwrap();
        let round_trip = PackageSettingsRegistry::parse(encoded.as_slice()).unwrap();
        let disabled = round_trip
            .disabled_system_package("com.example.system")
            .unwrap();
        assert_eq!(disabled.version_code(), 7);
        // Restart reconstructs only the disk fields. Boot scan subsequently restores the
        // preloaded APK's flags/signing, independently of the retained pre-restart setting.
        assert_eq!(disabled.public_flags(), FLAG_SYSTEM);
        assert_eq!(disabled.private_flags(), 0);
        assert_eq!(
            disabled.uses_sdk_libraries(),
            &[VersionedLibrarySetting::new("com.example.sdk", 2)]
        );
        assert!(disabled.current_signing_certificates().is_empty());
    }

    #[test]
    fn mutates_and_round_trips_versioned_library_settings() {
        let mut registry = PackageSettingsRegistry::parse(
            br#"<packages>
                <package name="com.example.consumer" codePath="/data/app/old"
                    publicFlags="0" privateFlags="0" userId="10042" version="1">
                    <uses-sdk-lib name="stale.sdk" version="1"/>
                    <uses-static-lib name="stale.static" version="1"/>
                    <sigs count="1" schemeVersion="3">
                        <cert index="0" key="010203"/>
                    </sigs>
                </package>
            </packages>"#
                .as_slice(),
        )
        .unwrap();
        let mut pending = pending_package(
            "com.example.consumer",
            "/data/app/new",
            10042,
            None,
            &[1, 2, 3],
        );
        pending.uses_sdk_libraries = vec![
            VersionedLibrarySetting::new("sdk.one", 2),
            VersionedLibrarySetting::new("sdk.two", 4),
        ];
        pending.uses_static_libraries = vec![VersionedLibrarySetting::new("static.one", 8)];
        let sdk = pending.uses_sdk_libraries.clone();
        let static_libraries = pending.uses_static_libraries.clone();
        registry.upsert_package(pending).unwrap();
        registry.update_package_library_dependencies("com.example.consumer", Vec::new(), Vec::new()).unwrap();
        assert!(registry.package("com.example.consumer").unwrap().uses_sdk_libraries().is_empty());
        assert!(registry.package("com.example.consumer").unwrap().uses_static_libraries().is_empty());
        registry.update_package_library_dependencies("com.example.consumer", sdk, static_libraries).unwrap();

        let package = registry.package("com.example.consumer").unwrap();
        assert_eq!(
            package.uses_sdk_libraries(),
            &[
                VersionedLibrarySetting::new("sdk.one", 2),
                VersionedLibrarySetting::new("sdk.two", 4),
            ]
        );
        assert_eq!(
            package.uses_static_libraries(),
            &[VersionedLibrarySetting::new("static.one", 8)]
        );

        let mut encoded = Vec::new();
        registry.write_abx(&mut encoded).unwrap();
        let round_trip = PackageSettingsRegistry::parse(encoded.as_slice()).unwrap();
        assert_eq!(round_trip.packages, registry.packages);
        let element = round_trip
            .top_level_element("package", "name", "com.example.consumer")
            .unwrap();
        assert!(!element.contents.iter().any(|content| matches!(
            content,
            PreservedContent::Element(child)
                if child.attributes.get("name").and_then(AttributeValue::as_string).as_deref()
                    == Some("stale.sdk")
                    || child.attributes.get("name").and_then(AttributeValue::as_string).as_deref()
                        == Some("stale.static")
        )));
    }

    fn pending_package(
        name: &str,
        code_path: &str,
        app_id: u32,
        shared_user_name: Option<&str>,
        signer: &[u8],
    ) -> PendingPackageSetting {
        PendingPackageSetting {
            name: name.to_owned(),
            code_path: code_path.to_owned(),
            volume_uuid: None,
            app_id,
            shared_user_name: shared_user_name.map(str::to_owned),
            public_flags: 0,
            private_flags: 0,
            version_code: 9,
            installer_package: Some("com.example.store".to_owned()),
            initiating_package: Some("com.example.initiator".to_owned()),
            update_owner_package: None,
            force_queryable_override: false,
            uses_sdk_libraries: Vec::new(),
            uses_static_libraries: Vec::new(),
            signing_scheme_version: 3,
            current_signers: vec![CertificateBytes::new(signer.to_vec())],
            past_signers: Vec::new(),
            past_signer_flags: Vec::new(),
            modified_time_millis: 0x1234,
            legacy_first_install_time_millis: 0,
            update_time_millis: 0x5678,
            domain_set_id: "00000000-0000-0000-0000-000000000001".to_owned(),
        }
    }

    #[test]
    fn mutates_packages_and_shared_users_without_dangling_certificate_indices() {
        let mut registry = PackageSettingsRegistry::parse(settings_fixture().as_slice()).unwrap();
        assert_eq!(
            registry.first_available_app_id(FIRST_APPLICATION_UID),
            Some(10_000)
        );

        let mut updated = pending_package(
            "com.example.system",
            "/mnt/expand/private-uuid/app/updated/base.apk",
            1000,
            Some("android.uid.system"),
            b"rotated-certificate",
        );
        updated.volume_uuid = Some("private-uuid".to_owned());
        registry.upsert_package(updated).unwrap();
        assert_eq!(
            registry
                .top_level_element("package", "name", "com.example.system")
                .unwrap()
                .attributes
                .get("isOrphaned")
                .and_then(AttributeValue::as_bool),
            Some(true)
        );

        registry
            .upsert_shared_user(PendingSharedUserSetting {
                name: "com.example.shared".to_owned(),
                app_id: 10_000,
                signing_scheme_version: 3,
                current_signers: vec![CertificateBytes::new(b"shared-certificate".to_vec())],
                past_signers: Vec::new(),
                past_signer_flags: Vec::new(),
            })
            .unwrap();
        registry
            .upsert_package(pending_package(
                "com.example.member",
                "/data/app/member/base.apk",
                10_000,
                Some("com.example.shared"),
                b"shared-certificate",
            ))
            .unwrap();

        let collision = pending_package(
            "com.example.collision",
            "/data/app/collision/base.apk",
            10_042,
            None,
            b"collision-certificate",
        );
        assert!(registry.upsert_package(collision).is_err());

        let mut invalid_lineage = pending_package(
            "com.example.badlineage",
            "/data/app/badlineage/base.apk",
            10_001,
            None,
            b"new-certificate",
        );
        invalid_lineage.past_signers = vec![b"old-certificate".to_vec()];
        invalid_lineage.past_signer_flags = vec![1];
        assert!(registry.upsert_package(invalid_lineage).is_err());

        let mut encoded = Vec::new();
        registry.write_abx(&mut encoded).unwrap();
        let round_trip = PackageSettingsRegistry::parse(encoded.as_slice()).unwrap();
        assert_eq!(
            round_trip
                .package("com.example.system")
                .unwrap()
                .current_signing_certificates(),
            &[CertificateBytes::new(b"rotated-certificate".to_vec())]
        );
        assert_eq!(
            round_trip
                .package("com.example.system")
                .unwrap()
                .volume_uuid(),
            Some("private-uuid")
        );
        assert_eq!(
            round_trip
                .package("com.example.reused")
                .unwrap()
                .current_signing_certificates(),
            &[CertificateBytes::new(b"current-certificate".to_vec())]
        );
        assert_eq!(
            round_trip
                .shared_user("android.uid.system")
                .unwrap()
                .current_signing_certificates(),
            &[CertificateBytes::new(b"current-certificate".to_vec())]
        );
        assert_eq!(
            round_trip
                .shared_user("com.example.shared")
                .unwrap()
                .current_signing_certificates(),
            &[CertificateBytes::new(b"shared-certificate".to_vec())]
        );

        assert!(registry.remove_package("com.example.member").is_some());
        assert!(registry.shared_user("com.example.shared").is_none());
        assert!(registry.remove_package("com.example.missing").is_none());
        encoded.clear();
        registry.write_abx(&mut encoded).unwrap();
        let removed_round_trip = PackageSettingsRegistry::parse(encoded.as_slice()).unwrap();
        assert!(removed_round_trip.package("com.example.member").is_none());
        assert!(removed_round_trip
            .shared_user("com.example.shared")
            .is_none());
    }

    #[test]
    fn rejects_dangling_certificate_reference() {
        let xml = br#"<packages><package name="bad" codePath="/data/app/bad"
            publicFlags="0" privateFlags="0" userId="10042">
            <sigs count="1" schemeVersion="3"><cert index="8"/></sigs>
        </package></packages>"#;
        assert!(matches!(
            PackageSettingsRegistry::parse(xml.as_slice()),
            Err(SettingsLoadError::Invalid(_))
        ));
    }

    #[test]
    fn domain_participant_moves_state_and_replays_owner_snapshot_in_outer_document() {
        let mut registry = PackageSettingsRegistry::parse(
            br#"<packages>
                <domain-verifications><active/></domain-verifications>
                <domain-verifications-legacy><user-states/></domain-verifications-legacy>
                <keyset-settings/>
            </packages>"#
                .as_slice(),
        )
        .unwrap();
        let recovered = registry
            .take_domain_verification_settings_fragments()
            .unwrap();
        assert!(recovered.modern.is_some());
        assert!(recovered.legacy.is_some());

        let owner_snapshot = PackageDomainVerificationSettingsFragments {
            modern: Some(domain_fragment("domain-verifications", "restored")),
            legacy: Some(domain_fragment(
                "domain-verifications-legacy",
                "user-states",
            )),
        };
        let mut encoded = Vec::new();
        registry
            .write_abx_with_domain_verification(&mut encoded, &owner_snapshot)
            .unwrap();
        let mut round_trip = PackageSettingsRegistry::parse(encoded.as_slice()).unwrap();
        let replayed = round_trip
            .take_domain_verification_settings_fragments()
            .unwrap();
        assert_eq!(replayed, owner_snapshot);
        assert_eq!(
            round_trip
                .take_domain_verification_settings_fragments()
                .unwrap(),
            PackageDomainVerificationSettingsFragments::default()
        );
    }

    #[test]
    fn legacy_domain_status_uses_the_outer_package_and_aosp_status_fallback() {
        let registry = PackageSettingsRegistry::parse(
            br#"<packages>
                <package name="com.example.outer" codePath="/data/app/outer"
                    userId="10001">
                    <domain-verification packageName="com.example.spoofed" status="2">
                        <domain name="example.test"/>
                    </domain-verification>
                    <domain-verification packageName="com.example.spoofed" status="not-an-int"/>
                </package>
                <updated-package name="com.example.disabled" codePath="/system/app/Disabled"
                    userId="10002">
                    <domain-verification packageName="com.example.disabled" status="3"/>
                </updated-package>
            </packages>"#
                .as_slice(),
        )
        .unwrap();

        assert_eq!(
            registry.legacy_domain_verification_statuses(),
            vec![
                PackageLegacyDomainVerificationStatus {
                    package_name: "com.example.outer".to_owned(),
                    status: 2,
                },
                PackageLegacyDomainVerificationStatus {
                    package_name: "com.example.outer".to_owned(),
                    status: -1,
                },
            ]
        );
    }

    #[cfg(target_os = "android")]
    #[test]
    fn loads_live_android_14_package_settings() {
        let registry = PackageSettingsRegistry::load("/data/system/packages.xml").unwrap();
        assert!(registry.len() > 100);
        assert_eq!(registry.shared_user_name(1000), Some("android.uid.system"));

        let launcher = registry.package("com.android.launcher3").unwrap();
        assert!(launcher.code_path().starts_with("/system_ext/"));
        assert_eq!(launcher.location_flags(), LOCATION_SYSTEM);
        assert_eq!(launcher.current_signing_certificates().len(), 1);
        let digest = sha256(&launcher.current_signing_certificates()[0]);
        assert!(registry.has_sha256_signing_certificate("com.android.launcher3", &digest));
        assert!(!registry.has_sha256_signing_certificate("missing", &digest));
    }

    #[cfg(target_os = "android")]
    #[test]
    fn round_trips_every_live_package_setting_in_memory() {
        let registry = PackageSettingsRegistry::load("/data/system/packages.xml").unwrap();
        let mut encoded = Vec::new();
        registry.write_abx(&mut encoded).unwrap();
        let round_trip = PackageSettingsRegistry::parse(encoded.as_slice()).unwrap();
        assert_eq!(round_trip.packages, registry.packages);
        assert_eq!(round_trip.shared_users, registry.shared_users);
        assert_eq!(round_trip.root_attributes, registry.root_attributes);
        assert_eq!(round_trip.contents, registry.contents);
    }
}
