// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native `PackageManagerBackupAgent` restore metadata and restore eligibility policy.

use std::collections::BTreeMap;
use std::sync::Arc;

const ANCESTRAL_RECORD_KEY: &str = "@ancestral_record@";
const GLOBAL_METADATA_KEY: &str = "@meta@";
const DEFAULT_HOME_KEY: &str = "@home@";
const ANCESTRAL_RECORD_VERSION: i32 = 1;
const MAX_SIGNATURES: usize = 20;
const SHA256_BYTES: usize = 32;

/// One ordered key/data entity read from an Android backup-data stream.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BackupDataEntity {
    /// Entity key, including reserved PMBA keys such as `@meta@` and `@ancestral_record@`.
    pub key: String,
    /// Exact entity payload bytes after `androidfw` framing has been removed.
    pub data: Vec<u8>,
}

/// Narrow adapter to AOSP's mature `androidfw::BackupDataReader`.
///
/// The adapter owns only entity framing and FD reads; PM metadata interpretation remains here.
pub trait BackupDataEntitySource: Send + Sync + 'static {
    /// Reads the complete ordered entity stream while preserving duplicate and reserved keys.
    fn read_entities(&self) -> Result<Vec<BackupDataEntity>, String>;
}

/// Platform SHA-256 used only to upgrade pre-hashed legacy signature blocks.
pub trait BackupSignatureDigest: Send + Sync + 'static {
    /// Returns the 32-byte SHA-256 digest of one legacy raw signing certificate.
    fn sha256(&self, signature: &[u8]) -> Result<Vec<u8>, String>;
}

/// Per-package source version and signing digests decoded from PMBA metadata.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageRestoreMetadata {
    /// Backed-up long version code, including the API-28 extended-version encoding.
    pub version_code: u64,
    /// SHA-256 digests of every signer recorded in the source dataset.
    pub signer_sha256: Vec<Vec<u8>>,
}

/// Immutable `PackageManagerBackupAgent` source snapshot for one restore set.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageManagerRestoreMetadata {
    /// SDK level written in the dataset's mandatory `@meta@` entity.
    pub stored_sdk_version: i32,
    /// Build incremental string written alongside the stored SDK level.
    pub stored_incremental_version: String,
    packages: BTreeMap<String, PackageRestoreMetadata>,
}

impl PackageManagerRestoreMetadata {
    /// Returns the decoded source facts for `package_name`, if present in the dataset.
    pub fn package(&self, package_name: &str) -> Option<&PackageRestoreMetadata> {
        self.packages.get(package_name)
    }

    /// Returns the number of package records, excluding PMBA reserved metadata entities.
    pub fn package_count(&self) -> usize {
        self.packages.len()
    }
}

/// Strict API-34 decoder for `PackageManagerBackupAgent` restore metadata entities.
pub struct PackageManagerBackupMetadataDecoder {
    digest: Arc<dyn BackupSignatureDigest>,
}

impl PackageManagerBackupMetadataDecoder {
    /// Creates a decoder using the platform digest owner for legacy raw certificate records.
    pub fn new(digest: Arc<dyn BackupSignatureDigest>) -> Self {
        Self { digest }
    }

    /// Mechanical API-34 PMBA restore parsing. Unknown P+ ancestral versions fail closed; legacy
    /// streams without `@ancestral_record@` remain accepted.
    pub fn decode(
        &self,
        source: &dyn BackupDataEntitySource,
    ) -> Result<PackageManagerRestoreMetadata, String> {
        let entities = source.read_entities()?;
        let payload = match entities.first() {
            Some(first) if first.key == ANCESTRAL_RECORD_KEY => {
                let mut decoder = BigEndianDecoder::new(&first.data);
                let version = decoder.i32()?;
                if version != ANCESTRAL_RECORD_VERSION {
                    return Err(format!(
                        "unsupported PackageManager backup ancestral version {version}"
                    ));
                }
                &entities[1..]
            }
            _ => entities.as_slice(),
        };

        let mut stored_sdk_version = None;
        let mut stored_incremental_version = None;
        let mut packages = BTreeMap::new();
        for entity in payload {
            match entity.key.as_str() {
                ANCESTRAL_RECORD_KEY => {
                    return Err("PackageManager backup ancestral record was not first".to_owned())
                }
                GLOBAL_METADATA_KEY => {
                    let mut decoder = BigEndianDecoder::new(&entity.data);
                    stored_sdk_version = Some(decoder.i32()?);
                    stored_incremental_version = Some(decoder.java_utf()?);
                }
                DEFAULT_HOME_KEY => {
                    // Home restoration is a separate PMBA consumer and does not authorize app data.
                }
                package_name => {
                    if let Some(metadata) = self.decode_package(&entity.data)? {
                        packages.insert(package_name.to_owned(), metadata);
                    }
                }
            }
        }

        Ok(PackageManagerRestoreMetadata {
            stored_sdk_version: stored_sdk_version.ok_or_else(|| {
                "PackageManager restore metadata has no global metadata entity".to_owned()
            })?,
            stored_incremental_version: stored_incremental_version.ok_or_else(|| {
                "PackageManager restore metadata has no incremental version".to_owned()
            })?,
            packages,
        })
    }

    fn decode_package(&self, bytes: &[u8]) -> Result<Option<PackageRestoreMetadata>, String> {
        let mut decoder = BigEndianDecoder::new(bytes);
        let version32 = decoder.i32()?;
        let version_code = if version32 == i32::MIN {
            decoder.u64()?
        } else if version32 < 0 {
            return Err("PackageManager metadata has a negative package version".to_owned());
        } else {
            version32 as u64
        };
        let count = decoder.i32()?;
        let count = usize::try_from(count)
            .map_err(|_| "PackageManager metadata has negative signature count".to_owned())?;
        if count == 0 {
            return Ok(None);
        }
        if count > MAX_SIGNATURES {
            return Err(format!(
                "PackageManager metadata signature count {count} is invalid"
            ));
        }
        let mut signatures = Vec::with_capacity(count);
        let mut all_hashed = true;
        for _ in 0..count {
            let length = decoder.i32()?;
            let length = usize::try_from(length)
                .map_err(|_| "PackageManager metadata has negative signature length".to_owned())?;
            let signature = decoder.take(length)?.to_vec();
            all_hashed &= signature.len() == SHA256_BYTES;
            signatures.push(signature);
        }
        let signer_sha256 = if all_hashed {
            signatures
        } else {
            signatures
                .iter()
                .map(|signature| self.digest.sha256(signature))
                .collect::<Result<Vec<_>, _>>()?
        };
        if signer_sha256
            .iter()
            .any(|signature| signature.len() != SHA256_BYTES)
        {
            return Err("PackageManager signature digest was not SHA-256".to_owned());
        }
        Ok(Some(PackageRestoreMetadata {
            version_code,
            signer_sha256,
        }))
    }
}

/// Operation-scoped restore destination controlling API-34 allow-backup policy exceptions.
///
/// Callers derive this from the current transport flags for a new operation, or from the persisted
/// ancestral destination when restore-at-install selects the ancestral token. It is not a Package
/// fact and is never cached in [`InstalledRestorePackageFacts`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BackupDestination {
    /// Ordinary ancestral/cloud restore, which strictly honors `FLAG_ALLOW_BACKUP`.
    Cloud,
    /// Device-to-device transfer, where a Package/Compat-approved allow-backup exception may apply.
    DeviceTransfer,
}

/// Effective per-user Package enabled override used by Backup eligibility.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BackupApplicationEnabledState {
    /// No explicit user override; eligibility follows the manifest/application enabled fact.
    Default,
    /// Explicitly enabled for this user.
    Enabled,
    /// Explicitly disabled for this user.
    Disabled,
    /// Disabled by the user through `PackageManager`.
    DisabledUser,
    /// Disabled-until-used and therefore ineligible until `PackageManager` enables it.
    DisabledUntilUsed,
}

/// Live Package/User/Compat facts used by API-34 `BackupEligibilityRules`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InstalledRestorePackageFacts {
    /// Canonical installed package name returned by the live Package authority.
    pub package_name: String,
    /// Concrete Android user for this per-user Package snapshot.
    pub user_id: i32,
    /// Full per-user UID used to distinguish core/system UID packages from applications.
    pub uid: u32,
    /// Whether this user is a profile, which narrows the allowed core-package restore set.
    pub profile_user: bool,
    /// Currently installed long version code used for restore downgrade checks.
    pub version_code: u64,
    /// Whether the target is a trusted system image application for signature policy.
    pub system_app: bool,
    /// Manifest `FLAG_ALLOW_BACKUP` value from the installed application.
    pub allow_backup: bool,
    /// Package/Compat decision permitting `allow_backup == false` only for device transfer.
    pub ignore_allow_backup_for_device_transfer: bool,
    /// Whether the installed application is instant and therefore never restore eligible.
    pub instant_app: bool,
    /// Manifest/application enabled fact consulted when no per-user override exists.
    pub application_enabled: bool,
    /// Effective per-user enabled override from Package state.
    pub enabled_state: BackupApplicationEnabledState,
    /// Declared backup-agent class; core UID packages require one to receive restore data.
    pub backup_agent_name: Option<String>,
    /// Whether the application accepts only full-stream rather than key/value backup data.
    pub full_backup_only: bool,
    /// Manifest `FLAG_RESTORE_ANY_VERSION`, allowing source data from a newer app version.
    pub restore_any_version: bool,
    /// Current raw signing certificates passed to the transport's package snapshot.
    pub current_signer_certificates: Vec<Vec<u8>>,
    /// Current signer SHA-256 digests used for multi-signer equality checks.
    pub current_signer_sha256: Vec<Vec<u8>>,
}

/// Package authority query required for signing-key rotation. This is the Native equivalent of
/// `PackageManagerInternal.isDataRestoreSafe()`; Backup must not reproduce Package signing state.
pub trait BackupPackageRestoreFactsSource: Send + Sync + 'static {
    /// Reports whether Package/User/signing facts can be queried consistently for this user.
    fn is_user_ready(&self, user_id: i32) -> Result<bool, String>;

    /// Returns one current installed-package snapshot or `None` when the package is absent.
    fn installed_package(
        &self,
        user_id: i32,
        package_name: &str,
    ) -> Result<Option<InstalledRestorePackageFacts>, String>;

    /// Delegates single-signer signing-lineage validation to Package's signing authority.
    fn is_data_restore_safe(
        &self,
        user_id: i32,
        package_name: &str,
        stored_signer_sha256: &[u8],
    ) -> Result<bool, String>;
}

/// Ordered reason that a source package record can or cannot be restored.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RestoreEligibility {
    /// Installed identity, policy, version, and signing lineage all permit restore.
    Eligible,
    /// No installed package exists for the requested user/name pair.
    PackageMissing,
    /// Allow-backup, instant/core-package, enabled, or user-facing-data policy rejected the app.
    AppIneligible,
    /// Source data is newer than the installed package without `FLAG_RESTORE_ANY_VERSION`.
    SourceVersionTooNew,
    /// The stored signer set is not safe for the installed signing identity or lineage.
    SignatureMismatch,
}

/// API-34 restore eligibility policy over live Package-owned facts.
pub struct BackupEligibilityRules {
    packages: Arc<dyn BackupPackageRestoreFactsSource>,
}

impl BackupEligibilityRules {
    /// Creates policy backed by the one authoritative Package/User/signing source.
    pub fn new(packages: Arc<dyn BackupPackageRestoreFactsSource>) -> Self {
        Self { packages }
    }

    /// Evaluates app policy, version compatibility, and source signer safety.
    pub fn evaluate(
        &self,
        destination: BackupDestination,
        skip_user_facing_data: bool,
        user_id: i32,
        package_name: &str,
        metadata: &PackageRestoreMetadata,
    ) -> Result<RestoreEligibility, String> {
        let Some(package) = self.packages.installed_package(user_id, package_name)? else {
            return Ok(RestoreEligibility::PackageMissing);
        };
        if package.package_name != package_name || package.user_id != user_id {
            return Err("Backup Package facts changed requested package identity".to_owned());
        }
        if !self.app_is_eligible_for_restore(destination, skip_user_facing_data, &package) {
            return Ok(RestoreEligibility::AppIneligible);
        }
        if metadata.version_code > package.version_code && !package.restore_any_version {
            return Ok(RestoreEligibility::SourceVersionTooNew);
        }
        if !self.signatures_match(&package, &metadata.signer_sha256)? {
            return Ok(RestoreEligibility::SignatureMismatch);
        }
        Ok(RestoreEligibility::Eligible)
    }

    /// Evaluates app and version policy for full-stream dispatch before agent-level signing checks.
    pub fn evaluate_app_and_version(
        &self,
        destination: BackupDestination,
        skip_user_facing_data: bool,
        user_id: i32,
        package_name: &str,
        metadata: &PackageRestoreMetadata,
    ) -> Result<RestoreEligibility, String> {
        let Some(package) = self.packages.installed_package(user_id, package_name)? else {
            return Ok(RestoreEligibility::PackageMissing);
        };
        if package.package_name != package_name || package.user_id != user_id {
            return Err("Backup Package facts changed requested package identity".to_owned());
        }
        if !self.app_is_eligible_for_restore(destination, skip_user_facing_data, &package) {
            return Ok(RestoreEligibility::AppIneligible);
        }
        if metadata.version_code > package.version_code && !package.restore_any_version {
            return Ok(RestoreEligibility::SourceVersionTooNew);
        }
        Ok(RestoreEligibility::Eligible)
    }

    /// Exposes the same live installed-package snapshot used by eligibility and transport setup.
    pub fn installed_package(
        &self,
        user_id: i32,
        package_name: &str,
    ) -> Result<Option<InstalledRestorePackageFacts>, String> {
        self.packages.installed_package(user_id, package_name)
    }

    /// Reports whether the underlying Package facts source is ready for this user.
    pub fn is_user_ready(&self, user_id: i32) -> Result<bool, String> {
        self.packages.is_user_ready(user_id)
    }

    /// Applies destination and user-facing-data app policy without version or signer checks.
    pub fn app_is_eligible_for_restore(
        &self,
        destination: BackupDestination,
        skip_user_facing_data: bool,
        package: &InstalledRestorePackageFacts,
    ) -> bool {
        self.app_is_eligible(destination, package)
            && !(skip_user_facing_data && package.package_name == "com.android.wallpaperbackup")
    }

    fn app_is_eligible(
        &self,
        destination: BackupDestination,
        package: &InstalledRestorePackageFacts,
    ) -> bool {
        let backup_allowed = package.allow_backup
            || (destination == BackupDestination::DeviceTransfer
                && !package.system_app
                && package.ignore_allow_backup_for_device_transfer);
        if !backup_allowed
            || package.instant_app
            || package.package_name == "com.android.sharedstoragebackup"
        {
            return false;
        }
        if package.uid % 100_000 < 10_000 {
            if package.user_id != 0 {
                let allowed = if package.profile_user {
                    matches!(package.package_name.as_str(), "@pm@" | "android")
                } else {
                    matches!(
                        package.package_name.as_str(),
                        "@pm@"
                            | "android"
                            | "com.android.providers.settings"
                            | "com.android.wallpaperbackup"
                    )
                };
                if !allowed {
                    return false;
                }
            }
            if package.backup_agent_name.is_none() {
                return false;
            }
        }
        match package.enabled_state {
            BackupApplicationEnabledState::Disabled
            | BackupApplicationEnabledState::DisabledUser
            | BackupApplicationEnabledState::DisabledUntilUsed => return false,
            BackupApplicationEnabledState::Default if !package.application_enabled => return false,
            _ => {}
        }
        true
    }

    fn signatures_match(
        &self,
        package: &InstalledRestorePackageFacts,
        stored: &[Vec<u8>],
    ) -> Result<bool, String> {
        if package.system_app {
            return Ok(true);
        }
        if stored.is_empty() || package.current_signer_sha256.is_empty() {
            return Ok(false);
        }
        if stored.len() == 1 {
            return self.packages.is_data_restore_safe(
                package.user_id,
                &package.package_name,
                &stored[0],
            );
        }
        Ok(stored
            .iter()
            .all(|source| package.current_signer_sha256.contains(source)))
    }
}

struct BigEndianDecoder<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> BigEndianDecoder<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, offset: 0 }
    }

    fn take(&mut self, length: usize) -> Result<&'a [u8], String> {
        let end = self
            .offset
            .checked_add(length)
            .ok_or_else(|| "PackageManager metadata offset overflow".to_owned())?;
        let value = self
            .bytes
            .get(self.offset..end)
            .ok_or_else(|| "PackageManager metadata is truncated".to_owned())?;
        self.offset = end;
        Ok(value)
    }

    fn i32(&mut self) -> Result<i32, String> {
        let bytes: [u8; 4] = self
            .take(4)?
            .try_into()
            .map_err(|_| "invalid PackageManager i32".to_owned())?;
        Ok(i32::from_be_bytes(bytes))
    }

    fn u64(&mut self) -> Result<u64, String> {
        let bytes: [u8; 8] = self
            .take(8)?
            .try_into()
            .map_err(|_| "invalid PackageManager u64".to_owned())?;
        Ok(u64::from_be_bytes(bytes))
    }

    fn java_utf(&mut self) -> Result<String, String> {
        let length: [u8; 2] = self
            .take(2)?
            .try_into()
            .map_err(|_| "invalid PackageManager UTF length".to_owned())?;
        let length = usize::from(u16::from_be_bytes(length));
        decode_modified_utf8(self.take(length)?)
    }
}

fn decode_modified_utf8(bytes: &[u8]) -> Result<String, String> {
    let mut utf16 = Vec::with_capacity(bytes.len());
    let mut offset = 0;
    while offset < bytes.len() {
        let first = bytes[offset];
        if first & 0x80 == 0 {
            if first == 0 {
                return Err("PackageManager modified UTF-8 contains raw NUL".to_owned());
            }
            utf16.push(u16::from(first));
            offset += 1;
        } else if first & 0xe0 == 0xc0 {
            let second = *bytes
                .get(offset + 1)
                .ok_or_else(|| "PackageManager modified UTF-8 is truncated".to_owned())?;
            if second & 0xc0 != 0x80 {
                return Err("PackageManager modified UTF-8 has invalid continuation".to_owned());
            }
            let value = (u16::from(first & 0x1f) << 6) | u16::from(second & 0x3f);
            if value != 0 && value < 0x80 {
                return Err("PackageManager modified UTF-8 is overlong".to_owned());
            }
            utf16.push(value);
            offset += 2;
        } else if first & 0xf0 == 0xe0 {
            let second = *bytes
                .get(offset + 1)
                .ok_or_else(|| "PackageManager modified UTF-8 is truncated".to_owned())?;
            let third = *bytes
                .get(offset + 2)
                .ok_or_else(|| "PackageManager modified UTF-8 is truncated".to_owned())?;
            if second & 0xc0 != 0x80 || third & 0xc0 != 0x80 {
                return Err("PackageManager modified UTF-8 has invalid continuation".to_owned());
            }
            let value = (u16::from(first & 0x0f) << 12)
                | (u16::from(second & 0x3f) << 6)
                | u16::from(third & 0x3f);
            if value < 0x800 {
                return Err("PackageManager modified UTF-8 is overlong".to_owned());
            }
            utf16.push(value);
            offset += 3;
        } else {
            return Err("PackageManager metadata uses invalid modified UTF-8".to_owned());
        }
    }
    String::from_utf16(&utf16)
        .map_err(|_| "PackageManager modified UTF-8 has invalid surrogate pairs".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct NoLegacyDigest;

    impl BackupSignatureDigest for NoLegacyDigest {
        fn sha256(&self, _signature: &[u8]) -> Result<Vec<u8>, String> {
            Err("legacy digest unexpectedly requested".to_owned())
        }
    }

    struct Entities(Vec<BackupDataEntity>);

    impl BackupDataEntitySource for Entities {
        fn read_entities(&self) -> Result<Vec<BackupDataEntity>, String> {
            Ok(self.0.clone())
        }
    }

    #[derive(Clone)]
    struct PackageFacts(InstalledRestorePackageFacts);

    impl BackupPackageRestoreFactsSource for PackageFacts {
        fn is_user_ready(&self, user_id: i32) -> Result<bool, String> {
            Ok(self.0.user_id == user_id)
        }

        fn installed_package(
            &self,
            user_id: i32,
            package_name: &str,
        ) -> Result<Option<InstalledRestorePackageFacts>, String> {
            Ok(
                (self.0.user_id == user_id && self.0.package_name == package_name)
                    .then(|| self.0.clone()),
            )
        }

        fn is_data_restore_safe(
            &self,
            _user_id: i32,
            _package_name: &str,
            stored_signer_sha256: &[u8],
        ) -> Result<bool, String> {
            Ok(stored_signer_sha256 == [7_u8; 32])
        }
    }

    fn installed_package() -> InstalledRestorePackageFacts {
        InstalledRestorePackageFacts {
            package_name: "com.example.app".to_owned(),
            user_id: 10,
            uid: 1_010_001,
            profile_user: false,
            version_code: 10,
            system_app: false,
            allow_backup: true,
            ignore_allow_backup_for_device_transfer: false,
            instant_app: false,
            application_enabled: true,
            enabled_state: BackupApplicationEnabledState::Default,
            backup_agent_name: Some(".Agent".to_owned()),
            full_backup_only: false,
            restore_any_version: false,
            current_signer_certificates: vec![vec![9; 64]],
            current_signer_sha256: vec![vec![7; 32]],
        }
    }

    fn metadata_entity(package_name: &str, version: i32, hash: [u8; 32]) -> BackupDataEntity {
        let mut data = Vec::new();
        data.extend_from_slice(&version.to_be_bytes());
        data.extend_from_slice(&1_i32.to_be_bytes());
        data.extend_from_slice(&32_i32.to_be_bytes());
        data.extend_from_slice(&hash);
        BackupDataEntity {
            key: package_name.to_owned(),
            data,
        }
    }

    #[test]
    fn pm_metadata_requires_global_metadata() {
        let source = Entities(vec![metadata_entity("com.example.app", 7, [3; 32])]);
        let decoder = PackageManagerBackupMetadataDecoder::new(Arc::new(NoLegacyDigest));
        assert!(decoder.decode(&source).is_err());
    }

    #[test]
    fn java_modified_utf8_preserves_nul_and_surrogate_pairs() {
        assert_eq!(decode_modified_utf8(&[0xc0, 0x80]).unwrap(), "\0");
        assert_eq!(
            decode_modified_utf8(&[0xed, 0xa0, 0xbd, 0xed, 0xb8, 0x80]).unwrap(),
            "😀"
        );
    }

    #[test]
    fn pm_metadata_decodes_hashed_package_record() {
        let mut global = 34_i32.to_be_bytes().to_vec();
        global.extend_from_slice(&3_u16.to_be_bytes());
        global.extend_from_slice(b"UP1");
        let source = Entities(vec![
            BackupDataEntity {
                key: GLOBAL_METADATA_KEY.to_owned(),
                data: global,
            },
            metadata_entity("com.example.app", 7, [3; 32]),
        ]);
        let decoder = PackageManagerBackupMetadataDecoder::new(Arc::new(NoLegacyDigest));
        let metadata = decoder.decode(&source).unwrap();
        assert_eq!(metadata.stored_sdk_version, 34);
        assert_eq!(metadata.package("com.example.app").unwrap().version_code, 7);
    }

    #[test]
    fn restore_policy_rejects_newer_data_without_restore_any_version() {
        let rules = BackupEligibilityRules::new(Arc::new(PackageFacts(installed_package())));
        let metadata = PackageRestoreMetadata {
            version_code: 11,
            signer_sha256: vec![vec![7; 32]],
        };
        assert_eq!(
            rules
                .evaluate(
                    BackupDestination::Cloud,
                    false,
                    10,
                    "com.example.app",
                    &metadata,
                )
                .unwrap(),
            RestoreEligibility::SourceVersionTooNew
        );
    }

    #[test]
    fn single_signer_restore_delegates_rotation_to_package_authority() {
        let rules = BackupEligibilityRules::new(Arc::new(PackageFacts(installed_package())));
        let metadata = PackageRestoreMetadata {
            version_code: 9,
            signer_sha256: vec![vec![7; 32]],
        };
        assert_eq!(
            rules
                .evaluate(
                    BackupDestination::Cloud,
                    false,
                    10,
                    "com.example.app",
                    &metadata,
                )
                .unwrap(),
            RestoreEligibility::Eligible
        );
    }
}
