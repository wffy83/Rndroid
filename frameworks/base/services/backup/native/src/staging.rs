// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Per-user files used by API-34 unified restore.

use binder::ParcelFileDescriptor;
use std::collections::btree_map::Entry;
use std::collections::BTreeMap;
use std::fs::{remove_file, File, OpenOptions};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::native_backup::backup_data::{filter_restore_entities, AndroidfwBackupDataEntitySource};
use crate::native_backup::unified_restore::{
    BackupKeyValueStageFilter, BackupRestoreDataStager, BackupRestoreStageCleanup,
    KeyValueRestoreStage, PackageManagerMetadataStage,
};

fn lock<'a, T>(mutex: &'a Mutex<T>, what: &str) -> Result<MutexGuard<'a, T>, String> {
    mutex
        .lock()
        .map_err(|_| format!("Native Backup staging {what} lock poisoned"))
}

/// Existing absolute per-user directories supplied by `UserBackupManagerService` for restore
/// staging.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BackupUserRestorePaths {
    /// API-34 `UserBackupManagerService` data directory used for `.restore`/`.stage` files.
    pub data_dir: PathBuf,
    /// Current transport state directory used for the agent's `.new` state descriptor.
    pub transport_state_dir: PathBuf,
}

#[derive(Default)]
struct UserStagingState {
    paths: BTreeMap<i32, BackupUserRestorePaths>,
    excluded_restore_keys: BTreeMap<(i32, String), Vec<String>>,
}

/// Backup-owned staging authority. The directory identities are attached once from the per-user
/// Backup service; no Package/AMS owner is allowed to synthesize or redirect them.
#[derive(Default)]
pub struct NativeBackupRestoreDataStager {
    state: Mutex<UserStagingState>,
}

impl NativeBackupRestoreDataStager {
    /// Attaches existing absolute Backup-owned directories for a started user exactly once.
    ///
    /// Directory creation, ownership, mode, and SELinux labeling remain with their storage owner.
    pub fn attach_user_paths(
        &self,
        user_id: i32,
        paths: BackupUserRestorePaths,
    ) -> Result<(), String> {
        validate_restore_dir(&paths.data_dir, "data")?;
        validate_restore_dir(&paths.transport_state_dir, "transport state")?;
        let mut state = lock(&self.state, "paths")?;
        match state.paths.entry(user_id) {
            Entry::Occupied(_) => Err(format!(
                "Backup restore staging paths for user {user_id} were attached twice"
            )),
            Entry::Vacant(entry) => {
                entry.insert(paths);
                Ok(())
            }
        }
    }

    /// Replaces `PackageManager`-provided keys that must be filtered from one package's restore.
    pub fn update_excluded_restore_keys(
        &self,
        user_id: i32,
        package_name: String,
        keys: Vec<String>,
    ) -> Result<(), String> {
        if package_name.is_empty() || keys.iter().any(|key| key.as_bytes().contains(&0)) {
            return Err("Backup excluded restore key facts are invalid".to_owned());
        }
        lock(&self.state, "excluded restore keys")?
            .excluded_restore_keys
            .insert((user_id, package_name), keys);
        Ok(())
    }

    /// Drops a stopped user's path and key facts; live stage guards retain their own cleanup paths.
    pub fn detach_user(&self, user_id: i32) -> Result<(), String> {
        let mut state = lock(&self.state, "paths")?;
        state.paths.remove(&user_id);
        state
            .excluded_restore_keys
            .retain(|(owner_user, _), _| *owner_user != user_id);
        Ok(())
    }

    fn snapshot(
        &self,
        user_id: i32,
        package_name: Option<&str>,
    ) -> Result<(BackupUserRestorePaths, Vec<String>), String> {
        let state = lock(&self.state, "paths")?;
        let paths = state
            .paths
            .get(&user_id)
            .cloned()
            .ok_or_else(|| format!("Backup user {user_id} has no restore staging paths"))?;
        let excluded = package_name
            .and_then(|package_name| {
                state
                    .excluded_restore_keys
                    .get(&(user_id, package_name.to_owned()))
            })
            .cloned()
            .unwrap_or_default();
        Ok((paths, excluded))
    }
}

impl BackupRestoreDataStager for NativeBackupRestoreDataStager {
    fn is_user_ready(&self, user_id: i32) -> Result<bool, String> {
        Ok(lock(&self.state, "paths")?.paths.contains_key(&user_id))
    }

    fn package_manager_metadata_stage(
        &self,
        user_id: i32,
        _operation_id: u64,
    ) -> Result<PackageManagerMetadataStage, String> {
        let (paths, _) = self.snapshot(user_id, None)?;
        let path = paths.data_dir.join("@pm@.restore");
        let transport_file = open_restore_output(&path)?;
        let reader_file = match open_restore_input(&path) {
            Ok(file) => file,
            Err(error) => {
                let _ = remove_file(&path);
                return Err(error);
            }
        };
        Ok(PackageManagerMetadataStage {
            transport_output: ParcelFileDescriptor::new(transport_file),
            entities: Arc::new(AndroidfwBackupDataEntitySource::new(
                ParcelFileDescriptor::new(reader_file),
            )),
            cleanup: Box::new(StagePathCleanup::new(vec![path])),
        })
    }

    fn key_value_stage(
        &self,
        user_id: i32,
        _operation_id: u64,
        package_name: &str,
    ) -> Result<KeyValueRestoreStage, String> {
        let (paths, excluded_keys) = self.snapshot(user_id, Some(package_name))?;
        let prefix = package_name;
        let download_path = paths.data_dir.join(format!("{prefix}.stage"));
        let agent_path = paths.data_dir.join(format!("{prefix}.restore"));
        let new_state_path = paths.transport_state_dir.join(format!("{prefix}.new"));

        let transport_file = open_restore_output(&download_path)?;
        let filter_input = match open_restore_input(&download_path) {
            Ok(file) => file,
            Err(error) => {
                let _ = remove_file(&download_path);
                return Err(error);
            }
        };
        let filter_output = match open_restore_output(&agent_path) {
            Ok(file) => file,
            Err(error) => {
                let _ = remove_file(&download_path);
                return Err(error);
            }
        };
        let agent_input = match open_restore_input(&agent_path) {
            Ok(file) => file,
            Err(error) => {
                let _ = remove_file(&download_path);
                let _ = remove_file(&agent_path);
                return Err(error);
            }
        };
        let agent_new_state = match open_restore_output(&new_state_path) {
            Ok(file) => file,
            Err(error) => {
                let _ = remove_file(&download_path);
                let _ = remove_file(&agent_path);
                return Err(error);
            }
        };
        let cleanup = StagePathCleanup::new(vec![download_path, agent_path, new_state_path]);
        Ok(KeyValueRestoreStage {
            transport_output: ParcelFileDescriptor::new(transport_file),
            agent_input: ParcelFileDescriptor::new(agent_input),
            agent_new_state: ParcelFileDescriptor::new(agent_new_state),
            filter: Box::new(AndroidfwKeyValueStageFilter {
                input: ParcelFileDescriptor::new(filter_input),
                output: ParcelFileDescriptor::new(filter_output),
                excluded_keys,
                finished: false,
                _cleanup: cleanup,
            }),
            widget_data: None,
        })
    }

    fn stop_user(&self, user_id: i32) -> Result<(), String> {
        self.detach_user(user_id)
    }
}

fn validate_restore_dir(path: &Path, what: &str) -> Result<(), String> {
    if !path.is_absolute() || !path.is_dir() {
        return Err(format!(
            "Backup restore {what} directory {} is not an existing absolute directory",
            path.display()
        ));
    }
    Ok(())
}

fn open_restore_output(path: &Path) -> Result<File, String> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .map_err(|error| format!("open Backup restore output {}: {error}", path.display()))
}

fn open_restore_input(path: &Path) -> Result<File, String> {
    OpenOptions::new()
        .read(true)
        .open(path)
        .map_err(|error| format!("open Backup restore input {}: {error}", path.display()))
}

struct StagePathCleanup {
    paths: Vec<PathBuf>,
}

impl StagePathCleanup {
    fn new(paths: Vec<PathBuf>) -> Self {
        Self { paths }
    }
}

impl BackupRestoreStageCleanup for StagePathCleanup {}

impl Drop for StagePathCleanup {
    fn drop(&mut self) {
        for path in &self.paths {
            let _ = remove_file(path);
        }
    }
}

struct AndroidfwKeyValueStageFilter {
    input: ParcelFileDescriptor,
    output: ParcelFileDescriptor,
    excluded_keys: Vec<String>,
    finished: bool,
    _cleanup: StagePathCleanup,
}

impl BackupKeyValueStageFilter for AndroidfwKeyValueStageFilter {
    fn finish_transport_write(&mut self) -> Result<Option<Vec<u8>>, String> {
        if self.finished {
            return Err("Backup key/value restore stage was filtered twice".to_owned());
        }
        self.finished = true;
        filter_restore_entities(&self.input, &self.output, &self.excluded_keys)
    }
}
