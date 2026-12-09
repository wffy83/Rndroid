// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Package-owned facts projected to Backup without exporting Package locks or registry state.
//!
//! Android 14's Backup service queries `PackageManagerInternal` and `PackageManager` snapshots.
//! These operations deliberately copy one package's raw facts while holding one Package snapshot
//! read lock. Eligibility, user/profile lifecycle, Compat changes, and SystemConfig policy remain
//! with their existing owners and are joined only by the process-local Backup adapter.

use super::{package_signing_facts, PackageSnapshot, PackageSnapshotAuthority, PER_USER_RANGE};
use openssl::sha::sha256;
use std::fmt;
use std::sync::{Arc, RwLock, Weak};

const INSTALLED_DATA_CAPABILITY: u32 = 1;

#[derive(Clone)]
struct PackageBackupDataChangedAuthorityIdentity(Weak<RwLock<PackageSnapshot>>);

impl fmt::Debug for PackageBackupDataChangedAuthorityIdentity {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("PackageBackupDataChangedAuthorityIdentity")
    }
}

impl PartialEq for PackageBackupDataChangedAuthorityIdentity {
    fn eq(&self, other: &Self) -> bool {
        Weak::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for PackageBackupDataChangedAuthorityIdentity {}

/// Raw PackageManager fields for one `UserBackupManagerService` key/value participant check.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageBackupDataChangedPackageFacts {
    /// Exact queried package name.
    pub package_name: String,
    /// Android user whose installed state was read.
    pub user_id: u32,
    /// Full multi-user Linux UID derived from the live Package setting.
    pub uid: u32,
    /// Per-user installed bit.
    pub installed: bool,
    /// Root-manifest `allowBackup` bit.
    pub allow_backup: bool,
    /// Whether the root manifest declares a non-null backup agent.
    pub has_backup_agent: bool,
    /// Root-manifest `fullBackupOnly` bit.
    pub full_backup_only: bool,
}

/// Generation-bound result of one requested-package dataChanged query, including absence.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageBackupDataChangedPackageProjection {
    authority_identity: PackageBackupDataChangedAuthorityIdentity,
    package_generation: u64,
    /// Raw facts, or `None` when the exact package is absent from this generation.
    pub facts: Option<PackageBackupDataChangedPackageFacts>,
}

impl PackageBackupDataChangedPackageProjection {
    /// Nonzero Package publication generation covering presence and every returned field.
    pub fn package_generation(&self) -> u64 {
        self.package_generation
    }
}

/// Generation-bound answer to Backup's caller-UID participant-set existence check.
#[derive(Debug, Eq, PartialEq)]
pub struct PackageBackupDataChangedUidParticipants {
    authority_identity: PackageBackupDataChangedAuthorityIdentity,
    package_generation: u64,
    /// Android user whose installed package state was read.
    pub user_id: u32,
    /// Exact full Android UID supplied by Backup.
    pub uid: u32,
    /// Whether any installed package under this UID declares an eligible key/value agent.
    pub has_key_value_participant: bool,
}

impl PackageBackupDataChangedUidParticipants {
    /// Nonzero Package publication generation covering this membership answer.
    pub fn package_generation(&self) -> u64 {
        self.package_generation
    }
}

/// Fully parsed component identity used for the SystemConfig transport allowlist lookup.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct PackageBackupComponentName {
    /// Manifest package hosting the component.
    pub package_name: String,
    /// Fully-qualified component class name.
    pub class_name: String,
}

impl PackageBackupComponentName {
    /// Creates a component already parsed by the component owner.
    pub fn new(
        package_name: impl Into<String>,
        class_name: impl Into<String>,
    ) -> Result<Self, String> {
        let package_name = package_name.into();
        let class_name = class_name.into();
        if package_name.is_empty() || class_name.is_empty() {
            return Err("Backup transport component has an empty package or class".to_owned());
        }
        Ok(Self {
            package_name,
            class_name,
        })
    }

    /// Android flattened component spelling consumed by `SystemConfig`.
    pub fn flattened(&self) -> String {
        format!("{}/{}", self.package_name, self.class_name)
    }
}

/// One coherent, owned Package snapshot for Backup restore and agent dispatch.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageBackupRestoreProjection {
    /// Requested manifest package name.
    pub package_name: String,
    /// Android user whose package restrictions were read.
    pub user_id: u32,
    /// Full multi-user Linux UID.
    pub uid: u32,
    /// Package/shared-user appId.
    pub app_id: u32,
    /// Whether the package remains installed for this user.
    pub installed: bool,
    /// Effective application enabled state after manifest and user restrictions.
    pub application_enabled: bool,
    /// Raw `PackageManager.COMPONENT_ENABLED_STATE_*` value.
    pub enabled_state: i32,
    /// Per-user stopped bit.
    pub stopped: bool,
    /// Per-user instant-app bit.
    pub instant_app: bool,
    /// Root-manifest `coreApp` bit.
    pub core_app: bool,
    /// Persisted `ApplicationInfo.FLAG_SYSTEM` bit, including updated system apps.
    pub system_app: bool,
    /// Persisted updated-system-app bit.
    pub updated_system_app: bool,
    /// Persisted `ApplicationInfo.PRIVATE_FLAG_PRIVILEGED` bit.
    pub privileged: bool,
    /// OEM partition provenance.
    pub oem: bool,
    /// ODM partition provenance.
    pub odm: bool,
    /// Vendor partition provenance.
    pub vendor: bool,
    /// Product partition provenance.
    pub product: bool,
    /// System-ext partition provenance.
    pub system_ext: bool,
    /// Composed unsigned Android long version code.
    pub version_code: u64,
    /// Manifest target SDK.
    pub target_sdk_version: i32,
    /// Manifest `allowBackup` bit.
    pub allow_backup: bool,
    /// Manifest `restoreAnyVersion` bit.
    pub restore_any_version: bool,
    /// Manifest `killAfterRestore` bit.
    pub kill_after_restore: bool,
    /// Manifest `fullBackupOnly` bit.
    pub full_backup_only: bool,
    /// Manifest debuggable bit.
    pub debuggable: bool,
    /// Fully-qualified backup-agent component.
    pub backup_agent_component: Option<PackageBackupComponentName>,
    /// Effective process in which the backup agent runs.
    pub backup_agent_process_name: Option<String>,
    /// `ApplicationInfo.dataExtractionRulesRes`.
    pub data_extraction_rules_resource_id: u32,
    /// `ApplicationInfo.fullBackupContent` (`-1`, zero, or a resource ID).
    pub full_backup_content: i32,
    /// Explicit installer package from Package settings.
    pub installer_package_name: Option<String>,
    /// Current signer certificate bytes in persisted order.
    pub current_signing_certificates: Vec<crate::native_package_state::settings::CertificateBytes>,
    /// SHA-256 of each current signer in the same order.
    pub current_signing_certificate_sha256: Vec<Vec<u8>>,
    /// Oldest-to-current signing lineage when rotation is present.
    pub past_signing_certificates: Vec<crate::native_package_state::settings::CertificateBytes>,
    /// Signing capabilities paired with the past lineage.
    pub past_signing_certificate_capabilities: Vec<u32>,
}

/// Package half of a transport-host trust decision.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageBackupTransportHostProjection {
    /// Parsed transport component requested by Backup.
    pub component: PackageBackupComponentName,
    /// Whether the host package is currently installed for the requested user.
    pub installed: bool,
    /// Full host UID for the requested user.
    pub uid: u32,
    /// Host appId.
    pub app_id: u32,
    /// Exact `PRIVATE_FLAG_PRIVILEGED` fact used by `TransportManager`.
    pub privileged: bool,
    /// System-image package bit retained separately from privileged status.
    pub system_app: bool,
    /// Updated-system-app bit retained for diagnostics and parity checks.
    pub updated_system_app: bool,
}

impl PackageSnapshotAuthority {
    /// Copies one requested package's raw `dataChangedTargets` fields from one live generation.
    pub fn backup_data_changed_package_projection(
        &self,
        user_id: u32,
        package_name: &str,
    ) -> Result<PackageBackupDataChangedPackageProjection, String> {
        validate_data_changed_package_name(package_name)?;
        let snapshot = self.snapshot.read().map_err(|_| {
            "Package snapshot read lock poisoned for Backup dataChanged package facts".to_owned()
        })?;
        ensure_data_changed_snapshot_ready(&snapshot, user_id)?;
        let authority_identity =
            PackageBackupDataChangedAuthorityIdentity(Arc::downgrade(&self.snapshot));
        let facts = data_changed_package_facts(&snapshot, user_id, package_name)?;
        Ok(PackageBackupDataChangedPackageProjection {
            authority_identity,
            package_generation: snapshot.generation,
            facts,
        })
    }

    /// Computes whether the exact caller UID has any key/value participant in one generation.
    pub fn backup_data_changed_uid_participants(
        &self,
        user_id: u32,
        uid: u32,
    ) -> Result<PackageBackupDataChangedUidParticipants, String> {
        let snapshot = self.snapshot.read().map_err(|_| {
            "Package snapshot read lock poisoned for Backup dataChanged UID participants".to_owned()
        })?;
        ensure_data_changed_snapshot_ready(&snapshot, user_id)?;
        let uid_user_id = uid / PER_USER_RANGE;
        if uid_user_id != user_id {
            return Err(format!(
                "Backup dataChanged UID {uid} belongs to user {uid_user_id}, not routed user {user_id}"
            ));
        }
        let app_id = uid % PER_USER_RANGE;
        let mut has_key_value_participant = false;
        for (package_name, setting) in snapshot.settings.packages() {
            if setting.app_id() != app_id {
                continue;
            }
            let facts =
                data_changed_package_facts(&snapshot, user_id, package_name)?.ok_or_else(|| {
                    format!(
                        "Package setting references absent dataChanged package {package_name:?}"
                    )
                })?;
            if facts.installed
                && facts.allow_backup
                && facts.has_backup_agent
                && !facts.full_backup_only
            {
                has_key_value_participant = true;
                break;
            }
        }
        Ok(PackageBackupDataChangedUidParticipants {
            authority_identity: PackageBackupDataChangedAuthorityIdentity(Arc::downgrade(
                &self.snapshot,
            )),
            package_generation: snapshot.generation,
            user_id,
            uid,
            has_key_value_participant,
        })
    }

    /// Revalidates requested-package facts against the same authority and current generation.
    pub fn backup_data_changed_package_projection_is_current(
        &self,
        projection: &PackageBackupDataChangedPackageProjection,
    ) -> Result<bool, String> {
        self.backup_data_changed_generation_is_current(
            &projection.authority_identity,
            projection.package_generation,
        )
    }

    /// Revalidates a caller-UID participant answer before Backup consumes it.
    pub fn backup_data_changed_uid_participants_are_current(
        &self,
        participants: &PackageBackupDataChangedUidParticipants,
    ) -> Result<bool, String> {
        self.backup_data_changed_generation_is_current(
            &participants.authority_identity,
            participants.package_generation,
        )
    }

    fn backup_data_changed_generation_is_current(
        &self,
        identity: &PackageBackupDataChangedAuthorityIdentity,
        generation: u64,
    ) -> Result<bool, String> {
        if generation == 0 || !Weak::ptr_eq(&identity.0, &Arc::downgrade(&self.snapshot)) {
            return Ok(false);
        }
        Ok(self
            .snapshot
            .read()
            .map_err(|_| {
                "Package snapshot read lock poisoned for Backup dataChanged revalidation".to_owned()
            })?
            .generation
            == generation)
    }

    /// Copies PackageManagerInternal's trusted Backup facts from one snapshot generation.
    ///
    /// Unknown users fail closed. A package removed before the read returns `None`; removal after
    /// the read cannot alter the owned result. An uninstalled per-user package remains present in
    /// the raw projection so Backup's adapter can expose PackageManager's installed-only view.
    pub fn backup_restore_projection(
        &self,
        user_id: u32,
        package_name: &str,
    ) -> Result<Option<PackageBackupRestoreProjection>, String> {
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned for Backup projection".to_owned())?;
        backup_restore_projection(&snapshot, user_id, package_name)
    }

    /// Implements the Package-owned part of
    /// `PackageManagerInternal.isDataRestoreSafe(..., INSTALLED_DATA)`.
    pub fn is_backup_data_restore_safe(
        &self,
        user_id: u32,
        package_name: &str,
        restoring_signer_sha256: &[u8],
    ) -> Result<bool, String> {
        if restoring_signer_sha256.len() != 32 {
            return Ok(false);
        }
        let snapshot = self.snapshot.read().map_err(|_| {
            "Package snapshot read lock poisoned for restore signature check".to_owned()
        })?;
        if !snapshot.user_states.contains_user(user_id) {
            return Err(format!("Backup references unknown Android user {user_id}"));
        }
        let Some(setting) = snapshot.settings.package(package_name) else {
            return Ok(false);
        };
        let Some(user_state) = snapshot.user_states.state(user_id, package_name) else {
            return Err(format!(
                "Package restrictions disappeared for {package_name:?} user {user_id}"
            ));
        };
        if !user_state.installed || snapshot.packages.package(package_name).is_none() {
            return Ok(false);
        }
        let signing = package_signing_facts(&snapshot.settings, setting)?;
        Ok(has_signer_with_installed_data_capability(
            &signing,
            restoring_signer_sha256,
        ))
    }

    /// Copies the Package half of API-34 `TransportManager.isTransportTrusted` from one read.
    /// SystemConfig's component allowlist is intentionally not accepted or cached here.
    pub fn backup_transport_host_projection(
        &self,
        user_id: u32,
        component: PackageBackupComponentName,
    ) -> Result<Option<PackageBackupTransportHostProjection>, String> {
        let snapshot = self.snapshot.read().map_err(|_| {
            "Package snapshot read lock poisoned for Backup transport projection".to_owned()
        })?;
        if !snapshot.user_states.contains_user(user_id) {
            return Err(format!(
                "Backup transport references unknown Android user {user_id}"
            ));
        }
        let Some(setting) = snapshot.settings.package(&component.package_name) else {
            return Ok(None);
        };
        let Some(record) = snapshot.packages.package(&component.package_name) else {
            return Ok(None);
        };
        validate_package_identity(setting.app_id(), record.app_id(), &component.package_name)?;
        let state = snapshot
            .user_states
            .state(user_id, &component.package_name)
            .ok_or_else(|| {
                format!(
                    "Package restrictions disappeared for transport host {:?} user {user_id}",
                    component.package_name
                )
            })?;
        let uid = package_uid(user_id, setting.app_id(), &component.package_name)?;
        Ok(Some(PackageBackupTransportHostProjection {
            component,
            installed: state.installed,
            uid,
            app_id: setting.app_id(),
            privileged: setting.is_privileged(),
            system_app: setting.is_system(),
            updated_system_app: setting.is_updated_system_app(),
        }))
    }
}

fn ensure_data_changed_snapshot_ready(
    snapshot: &PackageSnapshot,
    user_id: u32,
) -> Result<(), String> {
    if snapshot.generation == 0 {
        return Err("Package generation is zero for Backup dataChanged facts".to_owned());
    }
    if snapshot.manifests.is_none() {
        return Err("Package manifest authority is unavailable for Backup dataChanged".to_owned());
    }
    if !snapshot.user_states.contains_user(user_id) {
        return Err(format!(
            "Backup dataChanged references unknown Android user {user_id}"
        ));
    }
    Ok(())
}

fn data_changed_package_facts(
    snapshot: &PackageSnapshot,
    user_id: u32,
    package_name: &str,
) -> Result<Option<PackageBackupDataChangedPackageFacts>, String> {
    let setting = snapshot.settings.package(package_name);
    let record = snapshot.packages.package(package_name);
    let manifest = snapshot
        .manifests
        .as_ref()
        .ok_or_else(|| {
            "Package manifest authority is unavailable for Backup dataChanged".to_owned()
        })?
        .package(package_name);
    if setting.is_none() && record.is_none() && manifest.is_none() {
        return Ok(None);
    }
    let setting = setting.ok_or_else(|| {
        format!("Backup dataChanged package {package_name:?} has no Package setting")
    })?;
    let record = record.ok_or_else(|| {
        format!("Backup dataChanged package {package_name:?} has no runtime record")
    })?;
    let manifest = manifest.ok_or_else(|| {
        format!("Backup dataChanged package {package_name:?} has no active manifest")
    })?;
    validate_package_identity(setting.app_id(), record.app_id(), package_name)?;
    if record.version_code != setting.version_code()
        || setting.version_code() != manifest.version_code
    {
        return Err(format!(
            "Backup dataChanged package {package_name:?} has inconsistent version facts"
        ));
    }
    let state = snapshot
        .user_states
        .registry(user_id)
        .ok_or_else(|| format!("Package restrictions disappeared for Android user {user_id}"))?
        .state(package_name);
    Ok(Some(PackageBackupDataChangedPackageFacts {
        package_name: package_name.to_owned(),
        user_id,
        uid: package_uid(user_id, setting.app_id(), package_name)?,
        installed: state.installed,
        allow_backup: manifest.allow_backup,
        has_backup_agent: manifest.backup_agent_name.is_some(),
        full_backup_only: manifest.full_backup_only,
    }))
}

fn validate_data_changed_package_name(package_name: &str) -> Result<(), String> {
    if package_name.is_empty() || package_name.as_bytes().contains(&0) {
        Err("Backup dataChanged package query has invalid package identity".to_owned())
    } else {
        Ok(())
    }
}

fn backup_restore_projection(
    snapshot: &PackageSnapshot,
    user_id: u32,
    package_name: &str,
) -> Result<Option<PackageBackupRestoreProjection>, String> {
    if !snapshot.user_states.contains_user(user_id) {
        return Err(format!("Backup references unknown Android user {user_id}"));
    }
    let Some(setting) = snapshot.settings.package(package_name) else {
        return Ok(None);
    };
    let Some(record) = snapshot.packages.package(package_name) else {
        return Ok(None);
    };
    validate_package_identity(setting.app_id(), record.app_id(), package_name)?;
    let manifests = snapshot.manifests.as_ref().ok_or_else(|| {
        "Package manifest authority is not ready for Backup projection".to_owned()
    })?;
    let manifest = manifests.package(package_name).ok_or_else(|| {
        format!("active package {package_name:?} has no reconciled Backup manifest")
    })?;
    if setting.version_code() != manifest.version_code {
        return Err(format!(
            "Package {package_name:?} settings version {} disagrees with manifest version {}",
            setting.version_code(),
            manifest.version_code
        ));
    }
    let registry = snapshot
        .user_states
        .registry(user_id)
        .ok_or_else(|| format!("Package restrictions disappeared for Android user {user_id}"))?;
    let state = registry.state(package_name);
    let manifest_enabled = manifest.application_enabled.unwrap_or(true);
    let signing = package_signing_facts(&snapshot.settings, setting)?;
    if signing.past_signing_certificates().len() != signing.past_signing_certificate_flags().len() {
        return Err(format!(
            "Package {package_name:?} signing lineage and capability counts disagree"
        ));
    }
    let current_signing_certificates = signing.current_signing_certificates().to_vec();
    let current_signing_certificate_sha256 = current_signing_certificates
        .iter()
        .map(|certificate| sha256(certificate).to_vec())
        .collect();
    Ok(Some(PackageBackupRestoreProjection {
        package_name: package_name.to_owned(),
        user_id,
        uid: package_uid(user_id, setting.app_id(), package_name)?,
        app_id: setting.app_id(),
        installed: state.installed,
        application_enabled: registry.is_application_enabled(package_name, manifest_enabled),
        enabled_state: registry.enabled_state(package_name),
        stopped: registry.is_stopped(package_name),
        instant_app: state.instant_app,
        core_app: manifest.core_app,
        system_app: setting.is_system(),
        updated_system_app: setting.is_updated_system_app(),
        privileged: setting.is_privileged(),
        oem: setting.is_oem(),
        odm: setting.is_odm(),
        vendor: setting.is_vendor(),
        product: setting.is_product(),
        system_ext: setting.is_system_ext(),
        version_code: manifest.version_code as u64,
        target_sdk_version: manifest.target_sdk_version,
        allow_backup: manifest.allow_backup,
        restore_any_version: manifest.restore_any_version,
        kill_after_restore: manifest.kill_after_restore,
        full_backup_only: manifest.full_backup_only,
        debuggable: manifest.debuggable,
        backup_agent_component: manifest.backup_agent_name.as_ref().map(|class_name| {
            PackageBackupComponentName {
                package_name: package_name.to_owned(),
                class_name: class_name.clone(),
            }
        }),
        backup_agent_process_name: manifest
            .backup_agent_name
            .as_ref()
            .map(|_| manifest.process_name.clone()),
        data_extraction_rules_resource_id: manifest.data_extraction_rules_resource_id,
        full_backup_content: manifest.full_backup_content,
        installer_package_name: setting.installer_package().map(str::to_owned),
        current_signing_certificates,
        current_signing_certificate_sha256,
        past_signing_certificates: signing.past_signing_certificates().to_vec(),
        past_signing_certificate_capabilities: signing.past_signing_certificate_flags().to_vec(),
    }))
}

fn validate_package_identity(
    setting_app_id: u32,
    record_app_id: u32,
    package_name: &str,
) -> Result<(), String> {
    if setting_app_id >= PER_USER_RANGE {
        return Err(format!(
            "Package setting {package_name:?} has invalid appId {setting_app_id}"
        ));
    }
    if record_app_id != setting_app_id {
        return Err(format!(
            "Package record {package_name:?} appId {record_app_id} disagrees with settings appId {setting_app_id}"
        ));
    }
    Ok(())
}

fn package_uid(user_id: u32, app_id: u32, package_name: &str) -> Result<u32, String> {
    user_id
        .checked_mul(PER_USER_RANGE)
        .and_then(|base| base.checked_add(app_id))
        .ok_or_else(|| format!("UID overflow for package {package_name:?} user {user_id}"))
}

fn has_signer_with_installed_data_capability(
    signing: &super::PackageSigningFacts,
    expected_sha256: &[u8],
) -> bool {
    let current = signing.current_signing_certificates();
    if current.len() == 1 && sha256(&current[0]).as_slice() == expected_sha256 {
        return true;
    }
    let past = signing.past_signing_certificates();
    let capabilities = signing.past_signing_certificate_flags();
    past.len() > 1
        && past[..past.len() - 1]
            .iter()
            .zip(capabilities.iter())
            .any(|(certificate, flags)| {
                sha256(certificate).as_slice() == expected_sha256
                    && flags & INSTALLED_DATA_CAPABILITY == INSTALLED_DATA_CAPABILITY
            })
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::PackageSigningFacts;
    use crate::native_package_state::user_state::COMPONENT_ENABLED_STATE_DEFAULT;

    #[test]
    fn installed_data_accepts_current_single_signer() {
        let signing = PackageSigningFacts {
            signing_scheme_version: 3,
            current_signing_certificates: vec![b"current".to_vec()],
            past_signing_certificates: Vec::new(),
            past_signing_certificate_flags: Vec::new(),
        };
        assert!(has_signer_with_installed_data_capability(
            &signing,
            &sha256(b"current")
        ));
    }

    #[test]
    fn installed_data_requires_past_signer_capability() {
        let signing = PackageSigningFacts {
            signing_scheme_version: 3,
            current_signing_certificates: vec![b"current".to_vec()],
            past_signing_certificates: vec![b"past".to_vec(), b"current".to_vec()],
            past_signing_certificate_flags: vec![0, 0],
        };
        assert!(!has_signer_with_installed_data_capability(
            &signing,
            &sha256(b"past")
        ));
        let signing = PackageSigningFacts {
            past_signing_certificate_flags: vec![INSTALLED_DATA_CAPABILITY, 0],
            ..signing
        };
        assert!(has_signer_with_installed_data_capability(
            &signing,
            &sha256(b"past")
        ));
    }

    #[test]
    fn transport_component_preserves_flattened_identity() {
        let component = PackageBackupComponentName::new(
            "com.android.localtransport",
            "com.android.localtransport.LocalTransport",
        )
        .unwrap();
        assert_eq!(
            component.flattened(),
            "com.android.localtransport/com.android.localtransport.LocalTransport"
        );
    }

    #[test]
    fn enabled_default_constant_matches_package_state() {
        assert_eq!(COMPONENT_ENABLED_STATE_DEFAULT, 0);
    }
}
