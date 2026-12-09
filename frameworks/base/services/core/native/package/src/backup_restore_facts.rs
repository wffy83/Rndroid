// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Process-local adapter joining Package raw facts to Backup's frozen restore contract.
//!
//! This file is intentionally a separate crate root. Package service cannot depend on Backup
//! because Backup's install path already consumes Package service. Integration links this adapter
//! after both owner crates and supplies the live User, Compat, and SystemConfig projections.

use crate::native_backup::{
    BackupApplicationEnabledState, BackupDataChangedPackageFacts, BackupDataChangedPackageSource,
    BackupPackageRestoreFactsSource, InstalledRestorePackageFacts,
};
use crate::native_package_service::{
    backup_projection::{PackageBackupComponentName, PackageBackupTransportHostProjection},
    PackageSnapshotAuthority,
};
use crate::native_package_state::user_state::{
    COMPONENT_ENABLED_STATE_DEFAULT, COMPONENT_ENABLED_STATE_DISABLED,
    COMPONENT_ENABLED_STATE_DISABLED_UNTIL_USED, COMPONENT_ENABLED_STATE_DISABLED_USER,
    COMPONENT_ENABLED_STATE_ENABLED,
};
use std::sync::Arc;

/// Live Package-owned raw facts for `UserBackupManagerService.dataChangedTargets`.
///
/// The source retains only Package's existing snapshot authority. Every query reads a fresh
/// immutable generation and revalidates that generation immediately before returning; it owns no
/// participant map, cache, thread, Backup policy, or permission state.
#[derive(Clone)]
pub struct NativeBackupDataChangedPackageSource {
    packages: PackageSnapshotAuthority,
}

impl NativeBackupDataChangedPackageSource {
    /// Creates the narrow Backup adapter over Package's one live snapshot authority.
    pub fn new(packages: PackageSnapshotAuthority) -> Self {
        Self { packages }
    }
}

impl BackupDataChangedPackageSource for NativeBackupDataChangedPackageSource {
    fn package_facts(
        &self,
        user_id: i32,
        package_name: &str,
    ) -> Result<Option<BackupDataChangedPackageFacts>, String> {
        let user_id = checked_user_id(user_id)?;
        let projection = self
            .packages
            .backup_data_changed_package_projection(user_id, package_name)?;
        if !self
            .packages
            .backup_data_changed_package_projection_is_current(&projection)?
        {
            return Err(format!(
                "Package generation {} changed before Backup consumed dataChanged facts for {package_name:?}",
                projection.package_generation()
            ));
        }
        let Some(facts) = projection.facts else {
            return Ok(None);
        };
        Ok(Some(BackupDataChangedPackageFacts {
            uid: facts.uid,
            installed: facts.installed,
            allow_backup: facts.allow_backup,
            has_backup_agent: facts.has_backup_agent,
            full_backup_only: facts.full_backup_only,
        }))
    }

    fn uid_has_key_value_participant(&self, user_id: i32, uid: u32) -> Result<bool, String> {
        let user_id = checked_user_id(user_id)?;
        let participants = self
            .packages
            .backup_data_changed_uid_participants(user_id, uid)?;
        if !self
            .packages
            .backup_data_changed_uid_participants_are_current(&participants)?
        {
            return Err(format!(
                "Package generation {} changed before Backup consumed dataChanged UID {uid} membership",
                participants.package_generation()
            ));
        }
        Ok(participants.has_key_value_participant)
    }
}

/// Live User facts which do not belong in Package's per-package restrictions registry.
pub trait BackupRestoreUserFactsSource: Send + Sync + 'static {
    /// Whether Backup may query this user's fully restored owner state.
    fn is_user_ready(&self, user_id: u32) -> Result<bool, String>;

    /// Whether this user is an Android profile rather than a full secondary user.
    fn is_profile_user(&self, user_id: u32) -> Result<bool, String>;
}

/// PlatformCompat fact used by Backup's device-transfer `allowBackup` exception.
pub trait BackupRestoreCompatFactsSource: Send + Sync + 'static {
    /// Evaluates the API-34 compat change for this exact package/UID/target-SDK generation.
    fn ignore_allow_backup_for_device_transfer(
        &self,
        package_name: &str,
        uid: u32,
        target_sdk_version: i32,
    ) -> Result<bool, String>;
}

/// SystemConfig's boot-complete backup-transport component allowlist.
pub trait BackupTransportAllowlistSource: Send + Sync + 'static {
    /// Returns the exact component membership from the shared SystemConfig owner snapshot.
    fn is_backup_transport_allowlisted(
        &self,
        component: &PackageBackupComponentName,
    ) -> Result<bool, String>;
}

/// Raw facts consumed by API-34 `TransportManager.isTransportTrusted`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BackupTransportTrustFacts {
    /// Whether the exact flattened component appears in SystemConfig's allowlist.
    pub component_allowlisted: bool,
    /// Package-owned host facts. This is `None` when the component is not allowlisted (the AOSP
    /// short circuit) or when its host package is absent.
    pub host: Option<PackageBackupTransportHostProjection>,
}

/// Frozen Backup restore-facts implementation over Package, User, and PlatformCompat authorities.
pub struct NativeBackupPackageRestoreFactsSource {
    packages: PackageSnapshotAuthority,
    users: Arc<dyn BackupRestoreUserFactsSource>,
    compat: Arc<dyn BackupRestoreCompatFactsSource>,
}

impl NativeBackupPackageRestoreFactsSource {
    /// Constructs the adapter with every non-Package authority required by API-34 eligibility.
    pub fn new(
        packages: PackageSnapshotAuthority,
        users: Arc<dyn BackupRestoreUserFactsSource>,
        compat: Arc<dyn BackupRestoreCompatFactsSource>,
    ) -> Self {
        Self {
            packages,
            users,
            compat,
        }
    }
}

impl BackupPackageRestoreFactsSource for NativeBackupPackageRestoreFactsSource {
    fn is_user_ready(&self, user_id: i32) -> Result<bool, String> {
        self.users.is_user_ready(checked_user_id(user_id)?)
    }

    fn installed_package(
        &self,
        user_id: i32,
        package_name: &str,
    ) -> Result<Option<InstalledRestorePackageFacts>, String> {
        let user_id = checked_user_id(user_id)?;
        if !self.users.is_user_ready(user_id)? {
            return Err(format!(
                "Backup queried Package facts before user {user_id} was ready"
            ));
        }
        let Some(package) = self
            .packages
            .backup_restore_projection(user_id, package_name)?
        else {
            return Ok(None);
        };
        if !package.installed {
            return Ok(None);
        }
        let profile_user = self.users.is_profile_user(user_id)?;
        let ignore_allow_backup_for_device_transfer =
            self.compat.ignore_allow_backup_for_device_transfer(
                &package.package_name,
                package.uid,
                package.target_sdk_version,
            )?;
        Ok(Some(InstalledRestorePackageFacts {
            package_name: package.package_name,
            user_id: user_id as i32,
            uid: package.uid,
            profile_user,
            version_code: package.version_code,
            system_app: package.system_app,
            allow_backup: package.allow_backup,
            ignore_allow_backup_for_device_transfer,
            instant_app: package.instant_app,
            application_enabled: package.application_enabled,
            enabled_state: enabled_state(package.enabled_state)?,
            backup_agent_name: package
                .backup_agent_component
                .map(|component| component.class_name),
            full_backup_only: package.full_backup_only,
            restore_any_version: package.restore_any_version,
            current_signer_certificates: package.current_signing_certificates.into_iter()
                .map(|certificate| certificate.as_ref().clone()).collect(),
            current_signer_sha256: package.current_signing_certificate_sha256,
        }))
    }

    fn is_data_restore_safe(
        &self,
        user_id: i32,
        package_name: &str,
        stored_signer_sha256: &[u8],
    ) -> Result<bool, String> {
        let user_id = checked_user_id(user_id)?;
        if !self.users.is_user_ready(user_id)? {
            return Err(format!(
                "Backup checked a restore signature before user {user_id} was ready"
            ));
        }
        self.packages
            .is_backup_data_restore_safe(user_id, package_name, stored_signer_sha256)
    }
}

/// Joins SystemConfig membership with Package's host facts without deciding trust in Package.
pub struct NativeBackupTransportTrustFactsSource {
    packages: PackageSnapshotAuthority,
    allowlist: Arc<dyn BackupTransportAllowlistSource>,
}

impl NativeBackupTransportTrustFactsSource {
    /// Constructs the transport facts adapter from the two original authorities.
    pub fn new(
        packages: PackageSnapshotAuthority,
        allowlist: Arc<dyn BackupTransportAllowlistSource>,
    ) -> Self {
        Self {
            packages,
            allowlist,
        }
    }

    /// Returns raw component-membership and host-package facts for Backup's trust policy.
    pub fn facts(
        &self,
        user_id: i32,
        component: PackageBackupComponentName,
    ) -> Result<BackupTransportTrustFacts, String> {
        let user_id = checked_user_id(user_id)?;
        let component_allowlisted = self.allowlist.is_backup_transport_allowlisted(&component)?;
        if !component_allowlisted {
            return Ok(BackupTransportTrustFacts {
                component_allowlisted: false,
                host: None,
            });
        }
        let host = self
            .packages
            .backup_transport_host_projection(user_id, component)?;
        Ok(BackupTransportTrustFacts {
            component_allowlisted,
            host,
        })
    }
}

fn checked_user_id(user_id: i32) -> Result<u32, String> {
    u32::try_from(user_id).map_err(|_| format!("Backup references negative Android user {user_id}"))
}

fn enabled_state(value: i32) -> Result<BackupApplicationEnabledState, String> {
    match value {
        COMPONENT_ENABLED_STATE_DEFAULT => Ok(BackupApplicationEnabledState::Default),
        COMPONENT_ENABLED_STATE_ENABLED => Ok(BackupApplicationEnabledState::Enabled),
        COMPONENT_ENABLED_STATE_DISABLED => Ok(BackupApplicationEnabledState::Disabled),
        COMPONENT_ENABLED_STATE_DISABLED_USER => Ok(BackupApplicationEnabledState::DisabledUser),
        COMPONENT_ENABLED_STATE_DISABLED_UNTIL_USED => {
            Ok(BackupApplicationEnabledState::DisabledUntilUsed)
        }
        _ => Err(format!(
            "Package restrictions contain invalid application enabled state {value}"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_negative_user_identity() {
        assert!(checked_user_id(-1).is_err());
    }

    #[test]
    fn maps_all_persisted_enabled_states() {
        assert_eq!(
            enabled_state(COMPONENT_ENABLED_STATE_DEFAULT).unwrap(),
            BackupApplicationEnabledState::Default
        );
        assert_eq!(
            enabled_state(COMPONENT_ENABLED_STATE_DISABLED_UNTIL_USED).unwrap(),
            BackupApplicationEnabledState::DisabledUntilUsed
        );
        assert!(enabled_state(99).is_err());
    }
}
