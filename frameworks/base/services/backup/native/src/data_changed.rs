// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 `BackupManager.dataChanged` staging owned by `BackupManagerService`.
//!
//! Target selection runs on the caller thread, then the accepted mutation is posted to the one
//! existing per-user Backup Handler.  The Handler owns pending-request deduplication, the current
//! crash journal, and KeyValueBackupJob submission ordering.  This module creates no thread,
//! transport, package cache, permission cache, or user registry.

use std::collections::BTreeSet;
use std::fs::{create_dir_all, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::native_backup::{BackupInstallRestoreAuthority, SYSTEM_UID, USER_SYSTEM};

const JOURNAL_PREFIX: &str = "journal";
const MAX_JOURNAL_CREATE_ATTEMPTS: u32 = 128;

fn lock<'a, T>(mutex: &'a Mutex<T>, what: &str) -> Result<MutexGuard<'a, T>, String> {
    mutex
        .lock()
        .map_err(|_| format!("Native Backup dataChanged {what} lock poisoned"))
}

/// Binder caller facts captured at the Backup entry boundary without clearing identity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BackupDataChangedCallerIdentity {
    /// Binder calling PID, or the real process PID for a local Binder call.
    pub pid: i32,
    /// Full Android calling UID.
    pub uid: u32,
    /// User derived from the calling UID.
    pub user_id: i32,
}

/// Package-owned raw facts used to identify one API-34 key/value backup participant.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BackupDataChangedPackageFacts {
    /// Full per-user package UID.
    pub uid: u32,
    /// Whether the package is installed for the queried user.
    pub installed: bool,
    /// Raw `ApplicationInfo.FLAG_ALLOW_BACKUP` value.
    pub allow_backup: bool,
    /// Whether the manifest declares a backup agent.
    pub has_backup_agent: bool,
    /// Raw `ApplicationInfo.FLAG_FULL_BACKUP_ONLY` value.
    pub full_backup_only: bool,
}

impl BackupDataChangedPackageFacts {
    fn is_key_value_participant(self) -> bool {
        self.installed && self.allow_backup && self.has_backup_agent && !self.full_backup_only
    }
}

/// Live PackageManager facts required by `UserBackupManagerService.dataChangedTargets`.
pub trait BackupDataChangedPackageSource: Send + Sync + 'static {
    /// Returns raw facts for one exact package, or `None` when it is not installed/present.
    fn package_facts(
        &self,
        user_id: i32,
        package_name: &str,
    ) -> Result<Option<BackupDataChangedPackageFacts>, String>;

    /// Reports whether the UID has any installed key/value participant for this user.
    ///
    /// API 34 distinguishes a missing UID participant set (`targets == null`) from a nonmatching
    /// requested package in an existing set; only the latter still posts and schedules the job.
    fn uid_has_key_value_participant(&self, user_id: i32, uid: u32) -> Result<bool, String>;
}

/// PermissionManager's raw `Context.checkPermission(BACKUP, pid, uid)` projection.
pub trait BackupDataChangedPermissionSource: Send + Sync + 'static {
    /// Returns the current grant result for `android.permission.BACKUP`.
    fn has_backup_permission(&self, pid: i32, uid: u32) -> Result<bool, String>;
}

/// Existing KeyValueBackupJob owner used after Handler-side staging.
pub trait BackupKeyValueJobScheduler: Send + Sync + 'static {
    /// Applies API-34 `KeyValueBackupJob.schedule(userId, ...)` idempotently.
    fn schedule(&self, user_id: i32) -> Result<(), String>;
}

/// Dependencies attached while the real per-user Backup service is constructed.
#[derive(Clone)]
pub struct BackupDataChangedDependencies {
    /// Live PackageManager participant facts.
    pub packages: Arc<dyn BackupDataChangedPackageSource>,
    /// Live PermissionManager BACKUP grant projection.
    pub permissions: Arc<dyn BackupDataChangedPermissionSource>,
    /// Existing JobScheduler-backed KeyValueBackupJob authority.
    pub key_value_job: Arc<dyn BackupKeyValueJobScheduler>,
    /// Exact `UserBackupManagerFiles.getBaseStateDir(userId)` directory.
    pub base_state_dir: PathBuf,
}

#[derive(Default)]
struct DataChangedState {
    pending: BTreeSet<String>,
    journal: Option<PathBuf>,
}

/// One user's `UserBackupManagerService` data-changed state.
pub(in crate::native_backup) struct UserBackupDataChangedAuthority {
    user_id: i32,
    dependencies: BackupDataChangedDependencies,
    journal_dir: PathBuf,
    state: Mutex<DataChangedState>,
}

impl UserBackupDataChangedAuthority {
    pub(in crate::native_backup) fn new(
        user_id: i32,
        dependencies: BackupDataChangedDependencies,
    ) -> Result<Arc<Self>, String> {
        if user_id < 0 {
            return Err(format!("invalid Backup dataChanged user {user_id}"));
        }
        if !dependencies.base_state_dir.is_absolute() {
            return Err("Backup dataChanged base state directory must be absolute".to_owned());
        }
        let journal_dir = dependencies.base_state_dir.join("pending");
        create_dir_all(&journal_dir).map_err(|error| {
            format!(
                "create Backup user {user_id} pending journal directory {}: {error}",
                journal_dir.display()
            )
        })?;
        Ok(Arc::new(Self {
            user_id,
            dependencies,
            journal_dir,
            state: Mutex::new(DataChangedState::default()),
        }))
    }

    /// Reproduces `dataChangedTargets` before the Handler post.
    ///
    /// `Ok(None)` is API 34's unprivileged `targets == null` no-op. `Ok(Some(stage))` means the
    /// Handler must run and schedule KeyValueBackupJob; `stage` says whether the requested package
    /// itself is in the selected participant set.
    pub(in crate::native_backup) fn select_target(
        &self,
        caller: BackupDataChangedCallerIdentity,
        package_name: &str,
    ) -> Result<Option<bool>, String> {
        if caller.user_id != self.user_id {
            return Err(format!(
                "Backup dataChanged caller user {} does not match service user {}",
                caller.user_id, self.user_id
            ));
        }
        if caller.pid <= 0 {
            return Err("Backup dataChanged caller PID must be positive".to_owned());
        }
        if package_name.is_empty() || package_name.as_bytes().contains(&0) {
            return Err("Backup dataChanged package name is empty or contains NUL".to_owned());
        }
        let privileged = self
            .dependencies
            .permissions
            .has_backup_permission(caller.pid, caller.uid)?;
        if privileged {
            let requested_participates = self
                .dependencies
                .packages
                .package_facts(self.user_id, package_name)?
                .map(BackupDataChangedPackageFacts::is_key_value_participant)
                .unwrap_or(false);
            return Ok(Some(requested_participates));
        }
        if !self
            .dependencies
            .packages
            .uid_has_key_value_participant(self.user_id, caller.uid)?
        {
            return Ok(None);
        }
        let package = self
            .dependencies
            .packages
            .package_facts(self.user_id, package_name)?;
        let requested_participates = package
            .map(BackupDataChangedPackageFacts::is_key_value_participant)
            .unwrap_or(false);
        let requested_belongs_to_caller = match package {
            Some(facts) => facts.uid == caller.uid,
            None => false,
        };
        Ok(Some(requested_participates && requested_belongs_to_caller))
    }

    /// Runs only on this user's existing Backup Handler.
    pub(in crate::native_backup) fn record_and_schedule(&self, package_name: String, stage: bool) {
        if stage {
            let mut state = match lock(&self.state, "pending queue") {
                Ok(state) => state,
                Err(_) => return,
            };
            if state.pending.insert(package_name.clone())
                && append_to_journal(&self.journal_dir, &mut state.journal, &package_name).is_err()
            {
                // API 34 logs the I/O failure, drops the current journal, and retains the
                // in-memory request so this backup pass can still run.
                state.journal = None;
            }
        }

        // KeyValueBackupJob owns idempotence and scheduling policy. API 34 does not start a
        // transport from dataChanged and exposes no synchronous JobScheduler result to the app.
        let _ = self.dependencies.key_value_job.schedule(self.user_id);
    }
}

/// Backup-owned projection installed into the SettingsProvider V2 dependency table.
#[derive(Clone)]
pub struct NativeBackupSettingsProviderProjection {
    authority: Arc<BackupInstallRestoreAuthority>,
    caller: BackupDataChangedCallerIdentity,
}

impl NativeBackupSettingsProviderProjection {
    /// Binds the exact local-Binder SettingsProvider caller identity to Backup user 0.
    ///
    /// SettingsProvider is a `singleUser` provider in the system process under
    /// `android.uid.system`; Integration must supply the actual process PID. No Binder identity is
    /// cleared or synthesized by this projection.
    pub fn new(
        authority: Arc<BackupInstallRestoreAuthority>,
        caller: BackupDataChangedCallerIdentity,
    ) -> Result<Self, String> {
        if caller.pid <= 0 || caller.uid != SYSTEM_UID || caller.user_id != USER_SYSTEM {
            return Err(format!(
                "SettingsProvider Backup caller must be live system uid/user0, got pid={} uid={} user={}",
                caller.pid, caller.uid, caller.user_id
            ));
        }
        Ok(Self { authority, caller })
    }

    /// Applies one exact `BackupManager.dataChanged(package)` effect.
    pub fn data_changed(&self, package_name: &str) -> Result<(), String> {
        self.authority.data_changed(self.caller, package_name)
    }
}

fn append_to_journal(
    journal_dir: &Path,
    current: &mut Option<PathBuf>,
    package_name: &str,
) -> Result<(), String> {
    if current.is_none() {
        *current = Some(create_journal(journal_dir)?);
    }
    let path = current
        .as_ref()
        .ok_or_else(|| "Backup data-changed journal path disappeared".to_owned())?;
    let encoded = encode_java_write_utf(package_name)?;
    let mut file = OpenOptions::new()
        .append(true)
        .open(path)
        .map_err(|error| {
            format!(
                "open Backup data-changed journal {}: {error}",
                path.display()
            )
        })?;
    file.write_all(&encoded)
        .and_then(|()| file.sync_all())
        .map_err(|error| {
            format!(
                "append Backup data-changed journal {}: {error}",
                path.display()
            )
        })
}

fn create_journal(journal_dir: &Path) -> Result<PathBuf, String> {
    let epoch_nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| format!("Backup journal clock before Unix epoch: {error}"))?
        .as_nanos();
    for attempt in 0..MAX_JOURNAL_CREATE_ATTEMPTS {
        let path = journal_dir.join(format!(
            "{JOURNAL_PREFIX}{:x}-{:x}-{attempt}.tmp",
            std::process::id(),
            epoch_nanos
        ));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => {
                file.sync_all().map_err(|error| {
                    format!(
                        "sync new Backup data-changed journal {}: {error}",
                        path.display()
                    )
                })?;
                return Ok(path);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => {
                return Err(format!(
                    "create Backup data-changed journal {}: {error}",
                    path.display()
                ))
            }
        }
    }
    Err("could not allocate a unique Backup data-changed journal".to_owned())
}

fn encode_java_write_utf(value: &str) -> Result<Vec<u8>, String> {
    let mut payload = Vec::with_capacity(value.len());
    for unit in value.encode_utf16() {
        match unit {
            0 => payload.extend_from_slice(&[0xc0, 0x80]),
            0x0001..=0x007f => payload.push(unit as u8),
            0x0080..=0x07ff => {
                payload.push((0xc0 | (unit >> 6)) as u8);
                payload.push((0x80 | (unit & 0x3f)) as u8);
            }
            _ => {
                payload.push((0xe0 | (unit >> 12)) as u8);
                payload.push((0x80 | ((unit >> 6) & 0x3f)) as u8);
                payload.push((0x80 | (unit & 0x3f)) as u8);
            }
        }
    }
    let length = u16::try_from(payload.len())
        .map_err(|_| "Backup dataChanged package name exceeds Java writeUTF limit".to_owned())?;
    let mut encoded = Vec::with_capacity(payload.len() + 2);
    encoded.extend_from_slice(&length.to_be_bytes());
    encoded.extend_from_slice(&payload);
    Ok(encoded)
}
