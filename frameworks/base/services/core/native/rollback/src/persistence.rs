// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 per-rollback JSON, AtomicFile recovery, and package-code backups.

use crate::state::{
    PackageRollbackRecord, RestoreInfo, RollbackRecord, RollbackState, VersionedPackage,
    DATA_POLICY_RESTORE,
};
use chrono::{DateTime, SecondsFormat, TimeZone, Utc};
use native_atomic_file::{
    fail_atomic_write, finish_atomic_write, open_atomic_read,
    start_atomic_write,
};
use serde_json::{json, Map, Value};
use std::fs;
use std::io::{Read, Write};
#[cfg(target_family = "unix")]
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

const METADATA_FILE: &str = "rollback.json";

#[derive(Clone, Debug)]
pub(crate) struct RollbackStore {
    data_dir: PathBuf,
    history_dir: PathBuf,
}

impl RollbackStore {
    pub fn new(data_dir: impl Into<PathBuf>, history_dir: impl Into<PathBuf>) -> Self {
        Self {
            data_dir: data_dir.into(),
            history_dir: history_dir.into(),
        }
    }

    pub fn for_data_root(data_root: impl AsRef<Path>) -> Self {
        Self::new(
            data_root.as_ref().join("rollback"),
            data_root.as_ref().join("rollback-history"),
        )
    }

    pub fn rollback_dir(&self, rollback_id: i32) -> PathBuf {
        self.data_dir.join(rollback_id.to_string())
    }

    pub fn load(&self) -> Result<Vec<RollbackRecord>, String> {
        load_rollbacks(&self.data_dir)
    }

    pub fn load_history(&self) -> Result<Vec<RollbackRecord>, String> {
        load_rollbacks(&self.history_dir)
    }

    pub fn save(&self, rollback: &RollbackRecord) -> Result<(), String> {
        save_to_dir(rollback, &self.rollback_dir(rollback.rollback_id))
    }

    pub fn save_history(&self, rollback: &RollbackRecord) -> Result<(), String> {
        let suffix = rollback.timestamp_millis.div_euclid(1_000);
        let directory = self
            .history_dir
            .join(format!("{}-{suffix:x}", rollback.rollback_id));
        save_to_dir(rollback, &directory)
    }

    pub fn delete(&self, rollback_id: i32) -> Result<(), String> {
        remove_path(&self.rollback_dir(rollback_id))
    }

    pub fn backup_package_code_path(
        &self,
        rollback_id: i32,
        package_name: &str,
        source: impl AsRef<Path>,
        fail_hard_link_for_test: bool,
    ) -> Result<String, String> {
        let source = source.as_ref();
        let target_dir = self.rollback_dir(rollback_id).join(package_name);
        fs::create_dir_all(&target_dir).map_err(|error| format!("create backup dir: {error}"))?;
        let file_name = source
            .file_name()
            .ok_or_else(|| format!("code path has no file name: {}", source.display()))?;
        let target = target_dir.join(file_name);
        // java.nio.file.Files.copy() and Os.link() both reject an existing destination.  Do not
        // silently replace a previously captured rollback artifact: metadata may already name the
        // old version and a replacement would make that rollback non-atomic.
        if target.exists() {
            return Err(format!(
                "rollback code path already exists: {}",
                target.display()
            ));
        }
        let mut linked = false;
        #[cfg(target_family = "unix")]
        {
            let same_device = source.metadata().and_then(|source_meta| {
                target_dir
                    .metadata()
                    .map(|target_meta| source_meta.dev() == target_meta.dev())
            });
            if same_device.unwrap_or(false) {
                match fs::hard_link(source, &target) {
                    Ok(()) => linked = true,
                    Err(error) if fail_hard_link_for_test => {
                        return Err(format!(
                            "hard link {} to {}: {error}",
                            source.display(),
                            target.display()
                        ));
                    }
                    Err(_) => {}
                }
            }
        }
        if !linked {
            let copy_result = (|| {
                let mut input = fs::File::open(source)?;
                let mut output = fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&target)?;
                std::io::copy(&mut input, &mut output)?;
                output.flush()
            })();
            if let Err(error) = copy_result {
                let _ = fs::remove_file(&target);
                return Err(format!(
                    "backup {} to {}: {error}",
                    source.display(),
                    target.display()
                ));
            }
        }
        Ok(target.to_string_lossy().into_owned())
    }

    pub fn package_code_paths(&self, rollback_id: i32, package_name: &str) -> Vec<String> {
        let directory = self.rollback_dir(rollback_id).join(package_name);
        let Ok(entries) = fs::read_dir(directory) else { return Vec::new() };
        entries
            .flatten()
            .filter_map(|entry| {
                entry.file_type().ok().filter(|kind| kind.is_file())?;
                Some(entry.path().to_string_lossy().into_owned())
            })
            .collect()
    }

    pub fn delete_package_code_paths(&self, rollback: &RollbackRecord) -> Result<(), String> {
        for package in &rollback.packages {
            remove_path(
                &self
                    .rollback_dir(rollback.rollback_id)
                    .join(package.package_name()),
            )?;
        }
        Ok(())
    }
}

fn load_rollbacks(root: &Path) -> Result<Vec<RollbackRecord>, String> {
    fs::create_dir_all(root)
        .map_err(|error| format!("create rollback root {}: {error}", root.display()))?;
    let entries = fs::read_dir(root)
        .map_err(|error| format!("read rollback root {}: {error}", root.display()))?;
    let mut rollbacks = Vec::new();
    for entry in entries {
        // AOSP treats each rollback directory as an independent recovery unit. A damaged or
        // concurrently removed child must not hide every other valid rollback or prevent the
        // RollbackManager authority from starting.
        let Ok(entry) = entry else { continue };
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else { continue };
        if !file_type.is_dir() {
            continue;
        }
        match load_one(&path) {
            Ok(rollback) => rollbacks.push(rollback),
            Err(_error) => {
                // RollbackStore.loadRollbacks logs and best-effort removes a corrupt child, then
                // continues loading its siblings. Keeping the root readable is the authority-level
                // invariant; inability to remove one corrupt child is not a global readiness error.
                let _ = remove_path(&path);
            }
        }
    }
    Ok(rollbacks)
}

fn load_one(directory: &Path) -> Result<RollbackRecord, String> {
    let path = directory.join(METADATA_FILE);
    let mut file = open_atomic_read(&path).map_err(|error| format!("open rollback: {error}"))?;
    let mut text = String::new();
    file.read_to_string(&mut text)
        .map_err(|error| format!("read rollback: {error}"))?;
    let value: Value = serde_json::from_str(&text).map_err(|error| error.to_string())?;
    rollback_from_json(&value)
}

fn save_to_dir(rollback: &RollbackRecord, directory: &Path) -> Result<(), String> {
    let path = directory.join(METADATA_FILE);
    let value = rollback_to_json(rollback)?;
    let bytes = serde_json::to_vec(&value).map_err(|error| error.to_string())?;
    let (mut output, _) =
        start_atomic_write(&path).map_err(|error| format!("start rollback write: {error}"))?;
    let result = output.write_all(&bytes).and_then(|()| output.flush());
    if let Err(error) = result {
        if native_atomic_file::is_io_error(&error) {
            fail_atomic_write(&path, &output).map_err(|error| error.to_string())?;
        }
        return Err(format!("write rollback: {error}"));
    }
    finish_atomic_write(&path, &output).map_err(|error| error.to_string())
}

fn rollback_to_json(rollback: &RollbackRecord) -> Result<Value, String> {
    let timestamp = Utc
        .timestamp_millis_opt(rollback.timestamp_millis)
        .single()
        .ok_or_else(|| "timestamp outside supported range".to_owned())?
        .to_rfc3339_opts(SecondsFormat::AutoSi, true);
    let mut value = json!({
        "info": {
            "rollbackId": rollback.rollback_id,
            "packages": rollback.packages.iter().map(package_to_json).collect::<Vec<_>>(),
            "isStaged": rollback.staged,
            "causePackages": rollback.cause_packages.iter().map(versioned_to_json).collect::<Vec<_>>(),
            "committedSessionId": rollback.committed_session_id,
        },
        "timestamp": timestamp,
        "originalSessionId": rollback.original_session_id,
        "state": rollback.state.as_str(),
        "stateDescription": rollback.state_description,
        "restoreUserDataInProgress": rollback.restore_user_data_in_progress,
        "userId": rollback.user_id,
        "extensionVersions": rollback.extension_versions.iter().map(|(sdk, extension)| {
            json!({"sdkVersion": sdk, "extensionVersion": extension})
        }).collect::<Vec<_>>(),
    });
    if let Some(installer) = &rollback.installer_package_name {
        if let Some(object) = value.as_object_mut() {
            object.insert(
                "installerPackageName".to_owned(),
                Value::String(installer.clone()),
            );
        }
    }
    Ok(value)
}

fn rollback_from_json(value: &Value) -> Result<RollbackRecord, String> {
    let object = json_object(value)?;
    let info = json_object(required(object, "info")?)?;
    let timestamp = string(required(object, "timestamp")?)?;
    let timestamp_millis = DateTime::parse_from_rfc3339(timestamp)
        .map_err(|error| format!("timestamp: {error}"))?
        .timestamp_millis();
    let original_session_id = match optional_i32(object, "originalSessionId")? {
        Some(value) => value,
        None => optional_i32(object, "stagedSessionId")?.unwrap_or(-1),
    };
    Ok(RollbackRecord {
        rollback_id: integer_i32(required(info, "rollbackId")?)?,
        packages: array(required(info, "packages")?)?
            .iter()
            .map(package_from_json)
            .collect::<Result<_, _>>()?,
        staged: boolean(required(info, "isStaged")?)?,
        cause_packages: array(required(info, "causePackages")?)?
            .iter()
            .map(versioned_from_json)
            .collect::<Result<_, _>>()?,
        committed_session_id: integer_i32(required(info, "committedSessionId")?)?,
        timestamp_millis,
        original_session_id,
        // Android 14 deliberately did not persist package session ids.
        package_session_ids: Vec::new(),
        state: RollbackState::parse(string(required(object, "state")?)?)?,
        state_description: optional_string(object, "stateDescription").unwrap_or_default(),
        restore_user_data_in_progress: boolean(required(object, "restoreUserDataInProgress")?)?,
        user_id: optional_i32(object, "userId")?.unwrap_or(0),
        // Android 14's optString(..., "") compatibility path materializes a missing legacy
        // installer as the empty string.  Commit then resolves the current installer.
        installer_package_name: Some(
            optional_string(object, "installerPackageName").unwrap_or_default(),
        ),
        extension_versions: optional_array(object, "extensionVersions")
            .unwrap_or(&[])
            .iter()
            .map(|entry| {
                let entry = json_object(entry)?;
                Ok((
                    integer_i32(required(entry, "sdkVersion")?)?,
                    integer_i32(required(entry, "extensionVersion")?)?,
                ))
            })
            .collect::<Result<_, String>>()?,
    })
}

fn versioned_to_json(package: &VersionedPackage) -> Value {
    json!({"packageName": package.package_name, "longVersionCode": package.version_code})
}

fn versioned_from_json(value: &Value) -> Result<VersionedPackage, String> {
    let object = json_object(value)?;
    Ok(VersionedPackage {
        package_name: string(required(object, "packageName")?)?.to_owned(),
        version_code: integer(required(object, "longVersionCode")?)?,
    })
}

fn package_to_json(package: &PackageRollbackRecord) -> Value {
    json!({
        "versionRolledBackFrom": versioned_to_json(&package.version_rolled_back_from),
        "versionRolledBackTo": versioned_to_json(&package.version_rolled_back_to),
        "pendingBackups": package.pending_backups,
        "pendingRestores": package.pending_restores.iter().map(|restore| json!({
            "userId": restore.user_id,
            "appId": restore.app_id,
            "seInfo": restore.se_info,
        })).collect::<Vec<_>>(),
        "isApex": package.is_apex,
        "isApkInApex": package.is_apk_in_apex,
        "installedUsers": package.snapshotted_users,
        "rollbackDataPolicy": package.rollback_data_policy,
    })
}

fn package_from_json(value: &Value) -> Result<PackageRollbackRecord, String> {
    let object = json_object(value)?;
    Ok(PackageRollbackRecord {
        version_rolled_back_from: versioned_from_json(required(object, "versionRolledBackFrom")?)?,
        version_rolled_back_to: versioned_from_json(required(object, "versionRolledBackTo")?)?,
        pending_backups: int_array(required(object, "pendingBackups")?)?,
        pending_restores: array(required(object, "pendingRestores")?)?
            .iter()
            .map(|value| {
                let value = json_object(value)?;
                Ok(RestoreInfo {
                    user_id: integer_i32(required(value, "userId")?)?,
                    app_id: integer_i32(required(value, "appId")?)?,
                    se_info: string(required(value, "seInfo")?)?.to_owned(),
                })
            })
            .collect::<Result<_, String>>()?,
        is_apex: boolean(required(object, "isApex")?)?,
        is_apk_in_apex: boolean(required(object, "isApkInApex")?)?,
        snapshotted_users: int_array(required(object, "installedUsers")?)?,
        rollback_data_policy: optional_i32(object, "rollbackDataPolicy")?
            .unwrap_or(DATA_POLICY_RESTORE),
    })
}

fn required<'a>(object: &'a Map<String, Value>, key: &str) -> Result<&'a Value, String> {
    object.get(key).ok_or_else(|| format!("missing {key}"))
}

fn json_object(value: &Value) -> Result<&Map<String, Value>, String> {
    value
        .as_object()
        .ok_or_else(|| "expected object".to_owned())
}

fn array(value: &Value) -> Result<&[Value], String> {
    value
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| "expected array".to_owned())
}

fn optional_array<'a>(object: &'a Map<String, Value>, key: &str) -> Option<&'a [Value]> {
    object.get(key).and_then(Value::as_array).map(Vec::as_slice)
}

fn string(value: &Value) -> Result<&str, String> {
    value.as_str().ok_or_else(|| "expected string".to_owned())
}

fn boolean(value: &Value) -> Result<bool, String> {
    value.as_bool().ok_or_else(|| "expected boolean".to_owned())
}

fn integer(value: &Value) -> Result<i64, String> {
    value.as_i64().ok_or_else(|| "expected integer".to_owned())
}

fn integer_i32(value: &Value) -> Result<i32, String> {
    i32::try_from(integer(value)?).map_err(|_| "integer outside Android signed range".to_owned())
}

fn optional_i32(object: &Map<String, Value>, key: &str) -> Result<Option<i32>, String> {
    object.get(key).map(integer_i32).transpose()
}

fn optional_string(object: &Map<String, Value>, key: &str) -> Option<String> {
    object.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn int_array(value: &Value) -> Result<Vec<i32>, String> {
    array(value)?.iter().map(integer_i32).collect()
}

fn remove_path(path: &Path) -> Result<(), String> {
    fn remove(file: &native_file_path_client::FilePath) -> std::io::Result<()> {
        if file.is_directory()? {
            // The original foreach does not turn a null listFiles into an empty directory.
            let children = file.list_files()?.ok_or_else(||
                std::io::Error::from(native_file_path_client::PathError::Null))?;
            for child in children { remove(&child)?; }
        }
        if file.exists()? { let _ = file.delete()?; }
        Ok(())
    }
    native_file_path_client::FilePath::from_native_path(path)
        .and_then(|file| remove(&file))
        .map_err(|error| format!("remove rollback path {}: {error}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::{rngs::OsRng, Rng};
    use std::collections::BTreeMap;

    fn test_root(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "native-rollback-store-{name}-{}-{}",
            std::process::id(),
            OsRng.gen::<u64>()
        ))
    }

    fn record(rollback_id: i32) -> RollbackRecord {
        RollbackRecord {
            rollback_id,
            packages: vec![PackageRollbackRecord {
                version_rolled_back_from: VersionedPackage {
                    package_name: "com.test.module".to_owned(),
                    version_code: 12,
                },
                version_rolled_back_to: VersionedPackage {
                    package_name: "com.test.module".to_owned(),
                    version_code: 9,
                },
                pending_backups: vec![10],
                pending_restores: vec![RestoreInfo {
                    user_id: 11,
                    app_id: 10_123,
                    se_info: "platform".to_owned(),
                }],
                is_apex: true,
                is_apk_in_apex: false,
                snapshotted_users: vec![0, 10, 11],
                rollback_data_policy: DATA_POLICY_RESTORE,
            }],
            staged: true,
            cause_packages: vec![VersionedPackage {
                package_name: "com.test.cause".to_owned(),
                version_code: 7,
            }],
            committed_session_id: 212,
            timestamp_millis: 1_700_000_000_123,
            original_session_id: 211,
            // API 34 does not persist child package session ids.
            package_session_ids: Vec::new(),
            state: RollbackState::Committed,
            state_description: "committed".to_owned(),
            restore_user_data_in_progress: true,
            user_id: 10,
            installer_package_name: Some("com.test.installer".to_owned()),
            extension_versions: BTreeMap::from([(30, 8), (33, 5)]),
        }
    }

    #[test]
    fn aosp_json_round_trip_preserves_authority_fields() {
        let root = test_root("round-trip");
        let store = RollbackStore::new(root.join("active"), root.join("history"));
        let expected = record(42);

        store.save(&expected).unwrap();
        assert_eq!(store.load().unwrap(), vec![expected]);

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn corrupt_child_is_discarded_without_hiding_valid_sibling() {
        let root = test_root("corrupt-child");
        let active = root.join("active");
        let store = RollbackStore::new(active.clone(), root.join("history"));
        let expected = record(42);
        store.save(&expected).unwrap();
        let corrupt = active.join("99");
        fs::create_dir_all(&corrupt).unwrap();
        fs::write(corrupt.join(METADATA_FILE), b"not-json").unwrap();

        assert_eq!(store.load().unwrap(), vec![expected]);
        assert!(!corrupt.exists());

        fs::remove_dir_all(root).unwrap();
    }
}
