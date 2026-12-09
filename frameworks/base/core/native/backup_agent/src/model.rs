// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/backup/BackupAgent.java
// Copyright (C) 2009 The Android Open Source Project

//! Framework-owned immutable BackupAgent request facts and validation.

/// Original Android per-user UID range.
pub const ANDROID_USER_RANGE: u32 = 100_000;
/// Original first application app-ID.
pub const FIRST_APPLICATION_UID: u32 = 10_000;
/// Original system user identifier.
pub const SYSTEM_USER_ID: i32 = 0;

/// API-34 `ApplicationThreadConstants.BACKUP_MODE_INCREMENTAL`.
pub const BACKUP_MODE_INCREMENTAL: i32 = 0;
/// API-34 `ApplicationThreadConstants.BACKUP_MODE_FULL`.
pub const BACKUP_MODE_FULL: i32 = 1;
/// API-34 `ApplicationThreadConstants.BACKUP_MODE_RESTORE`.
pub const BACKUP_MODE_RESTORE: i32 = 2;
/// API-34 `ApplicationThreadConstants.BACKUP_MODE_RESTORE_FULL`.
pub const BACKUP_MODE_RESTORE_FULL: i32 = 3;

/// Backup/restore destination passed to `BackupAgent.onCreate`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AgentBackupDestination {
    /// Original cloud-backup destination.
    Cloud,
    /// Original device-transfer destination.
    DeviceTransfer,
}

/// AMS bind mode for all API-34 backup-agent paths.
///
/// The mode belongs to the real AMS `BackupRecord`/process launch.  The adapter only transports
/// it; it never derives a mode from a descriptor, operation token, or process identity.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum AgentOperationMode {
    /// Original incremental key/value backup mode.
    KeyValueBackup,
    /// Original full-backup mode.
    FullBackup,
    /// Original key/value restore mode.
    KeyValueRestore,
    /// Original full-restore mode.
    FullRestore,
}

impl AgentOperationMode {
    /// Returns the original ApplicationThread backup mode constant.
    pub fn application_thread_mode(self) -> i32 {
        match self {
            Self::KeyValueBackup => BACKUP_MODE_INCREMENTAL,
            Self::FullBackup => BACKUP_MODE_FULL,
            Self::KeyValueRestore => BACKUP_MODE_RESTORE,
            Self::FullRestore => BACKUP_MODE_RESTORE_FULL,
        }
    }

    /// Only a newly attached full-restore/full-backup process receives the restricted base
    /// Application and omits providers. Reusing an already attached normal process does not
    /// retroactively rebind it in restricted mode.
    pub fn restricted_if_new_process(self) -> bool {
        matches!(self, Self::FullBackup | Self::FullRestore)
    }

    /// Reports whether this operation requires a manifest-declared agent.
    pub fn requires_declared_agent(self) -> bool {
        matches!(self, Self::KeyValueBackup | Self::KeyValueRestore)
    }

    /// Reports whether this is a backup rather than a restore operation.
    pub fn is_backup(self) -> bool {
        matches!(self, Self::KeyValueBackup | Self::FullBackup)
    }
}

/// Current Package/User/Storage facts consumed at the AMS bind boundary.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AgentPackageFacts {
    /// Package whose application agent is being invoked.
    pub package_name: String,
    /// Original application process name.
    pub process_name: String,
    /// Package-owned UID supplied at the bind boundary.
    pub package_uid: u32,
    /// User whose backup operation this call targets.
    pub target_user_id: i32,
    /// User whose application process hosts this agent.
    pub instantiated_user_id: i32,
    /// Nullable manifest-declared backup agent name.
    pub backup_agent_name: Option<String>,
    /// Package-owned final seinfo used by AMS's ordinary app-process launch. The adapter neither
    /// derives nor overrides SELinux identity.
    pub se_info: String,
    /// Current Package component-enabled fact.
    pub component_enabled: bool,
    /// Package's original shared-UID classification.
    pub shared_uid: bool,
    /// Manifest direct-boot fact retained for AMS process/component resolution. Backup and
    /// restore both require the target user's CE key before an app-agent Binder is exposed.
    pub direct_boot_aware: bool,
    /// Original platform/SystemUI singleton classification.
    pub platform_or_system_ui_singleton: bool,
    /// Current User owner running-state fact.
    pub target_user_running: bool,
    /// Current User owner unlocked-state fact.
    pub target_user_unlocked: bool,
    /// Current Storage owner device-encrypted readiness fact.
    pub device_encrypted_storage_ready: bool,
    /// Current Storage owner credential-encrypted readiness fact.
    pub credential_encrypted_storage_ready: bool,
    /// AMS isolation fact for the selected target process.
    pub process_isolated: bool,
    /// Original SDK-sandbox process classification.
    pub sdk_sandbox: bool,
    /// Original core-UID classification of this package.
    pub core_uid: bool,
    /// Package/AMS policy fact for the API-34 full-backup teardown. This is true exactly when
    /// `tearDownAgentAndKill()` must kill the backup host after unbinding; the adapter does not
    /// derive exceptions such as `com.android.backupconfirm` from a package string.
    pub kill_after_backup: bool,
    /// Original policy controlling teardown after restore.
    pub kill_after_restore: bool,
    /// Original policy allowing the clear-user-data operation.
    pub allow_clear_user_data: bool,
    /// Original policy allowing clear-user-data after restore failure.
    pub allow_clear_user_data_on_failed_restore: bool,
}

impl AgentPackageFacts {
    /// Checks these original package and user bind facts without acquiring owner state.
    pub fn validate_for_agent(&self, requested_user_id: i32) -> Result<(), String> {
        if self.package_name.is_empty() || self.process_name.is_empty() || self.se_info.is_empty() {
            return Err("Backup agent package/process/SELinux identity is empty".to_owned());
        }
        if self.package_uid > i32::MAX as u32 {
            return Err("Backup package UID exceeds AIDL int range".to_owned());
        }
        if requested_user_id < 0 || self.target_user_id != requested_user_id {
            return Err(format!(
                "Backup target user {} does not match request {requested_user_id}",
                self.target_user_id
            ));
        }
        if self.process_isolated || self.sdk_sandbox {
            return Err(
                "Backup agents must not run as isolated or SDK-sandbox processes".to_owned(),
            );
        }
        if !self.component_enabled {
            return Err(format!(
                "Backup agent component for {} is disabled",
                self.package_name
            ));
        }
        if !self.target_user_running || !self.target_user_unlocked {
            return Err(format!(
                "Backup target user {requested_user_id} is not running and unlocked"
            ));
        }
        if !self.device_encrypted_storage_ready || !self.credential_encrypted_storage_ready {
            return Err(format!(
                "Backup target user {requested_user_id} agent storage is not ready"
            ));
        }
        let expected_instantiated_user = if self.platform_or_system_ui_singleton {
            SYSTEM_USER_ID
        } else {
            requested_user_id
        };
        if self.instantiated_user_id != expected_instantiated_user {
            return Err(format!(
                "Backup agent instantiated user {} must be {expected_instantiated_user}",
                self.instantiated_user_id
            ));
        }
        let uid_user = i32::try_from(self.package_uid / ANDROID_USER_RANGE)
            .map_err(|_| "Backup package UID user exceeds Android int".to_owned())?;
        if !self.platform_or_system_ui_singleton && uid_user != requested_user_id {
            return Err(format!(
                "Backup package UID {} belongs to user {uid_user}, not {requested_user_id}",
                self.package_uid
            ));
        }
        if self.core_uid != (self.package_uid % ANDROID_USER_RANGE < FIRST_APPLICATION_UID) {
            return Err("Backup Package core-UID classification is inconsistent".to_owned());
        }
        Ok(())
    }
}

/// Immutable Backup-to-AMS request before AMS allocates its real `BackupRecord` generation.
///
/// There is intentionally no `connection_generation` here.  Only AMS can allocate that value
/// while publishing the real target process and callback.  The returned [`AgentBindSpec`] carries
/// the generation that ActivityThread and OperationStorage must use thereafter.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AgentBindRequest {
    /// Immutable Package/User/Storage facts supplied at the bind boundary.
    pub package: AgentPackageFacts,
    /// Original backup or restore operation mode.
    pub mode: AgentOperationMode,
    /// Original backup destination.
    pub destination: AgentBackupDestination,
}

impl AgentBindRequest {
    /// Checks the immutable bind request or AMS-issued bind specification.
    pub fn validate(&self) -> Result<(), String> {
        self.package
            .validate_for_agent(self.package.target_user_id)?;
        if self.mode.requires_declared_agent() && self.package.backup_agent_name.is_none() {
            return Err(format!(
                "key/value agent target {} has no declared agent",
                self.package.package_name
            ));
        }
        Ok(())
    }
}

/// Immutable AMS-issued request sent to the application-thread backup seam.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AgentBindSpec {
    /// AMS-issued connection generation selecting this agent.
    pub connection_generation: u64,
    /// Immutable Package/User/Storage facts supplied at the bind boundary.
    pub package: AgentPackageFacts,
    /// Original backup or restore operation mode.
    pub mode: AgentOperationMode,
    /// Original backup destination.
    pub destination: AgentBackupDestination,
}

impl AgentBindSpec {
    /// Checks the immutable bind request or AMS-issued bind specification.
    pub fn validate(&self) -> Result<(), String> {
        if self.connection_generation == 0 || self.connection_generation > i64::MAX as u64 {
            return Err("Backup agent connection generation is outside AIDL long range".to_owned());
        }
        AgentBindRequest {
            package: self.package.clone(),
            mode: self.mode,
            destination: self.destination,
        }
        .validate()
    }

    /// Checks that this issued specification retains the requested package, mode and destination.
    pub fn matches_request(&self, request: &AgentBindRequest) -> bool {
        self.package == request.package
            && self.mode == request.mode
            && self.destination == request.destination
    }
}
