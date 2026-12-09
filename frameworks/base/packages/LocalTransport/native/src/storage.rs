// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 LocalTransport datastore and stateful backup/restore sessions.

use crate::backup_data::{read_operations, write_entities, KeyValueOperation};
use base64::engine::{general_purpose::STANDARD, Engine};
use binder::ParcelFileDescriptor;
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub(crate) const CURRENT_SET_TOKEN: i64 = 1;
pub(crate) const KEY_VALUE_QUOTA: u64 = 5 * 1024 * 1024;
pub(crate) const FULL_BACKUP_QUOTA: u64 = 25 * 1024 * 1024;
pub(crate) const TRANSPORT_OK: i32 = 0;
pub(crate) const NO_MORE_DATA: i32 = -1;
pub(crate) const TRANSPORT_ERROR: i32 = -1000;
const TRANSPORT_NOT_INITIALIZED: i32 = -1001;
pub(crate) const TRANSPORT_PACKAGE_REJECTED: i32 = -1002;
pub(crate) const TRANSPORT_QUOTA_EXCEEDED: i32 = -1005;
pub(crate) const TRANSPORT_NON_INCREMENTAL_BACKUP_REQUIRED: i32 = -1006;

pub(crate) const FLAG_INCREMENTAL: i32 = 1 << 1;
pub(crate) const FLAG_NON_INCREMENTAL: i32 = 1 << 2;
pub(crate) const FLAG_DATA_NOT_CHANGED: i32 = 1 << 3;

const INCREMENTAL_DIR: &str = "_delta";
const FULL_DIR: &str = "_full";
const FULL_CHUNK_BYTES: usize = 2 * 1024;
const POSSIBLE_RESTORE_SETS: [i64; 8] = [2, 3, 4, 5, 6, 7, 8, 9];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct LocalTransportParameters {
    pub fake_encryption: bool,
    pub non_incremental_only: bool,
    pub device_transfer: bool,
    pub encrypted: bool,
    pub log_agent_results: bool,
}

impl LocalTransportParameters {
    pub(crate) fn parse(setting: Option<&str>) -> Self {
        let mut parameters = Self {
            fake_encryption: false,
            non_incremental_only: false,
            device_transfer: false,
            encrypted: false,
            log_agent_results: false,
        };
        let Some(setting) = setting.filter(|setting| !setting.is_empty()) else {
            return parameters;
        };
        // KeyValueListParser clears its complete map when any non-terminal entry lacks `=`.
        // LocalTransport then calls update() on that empty parser, so all five values return to
        // their documented false defaults rather than retaining a partially parsed prefix.
        let last_index = setting.split(',').count().saturating_sub(1);
        for (index, item) in setting.split(',').enumerate() {
            if index == last_index && item.is_empty() && setting.ends_with(',') {
                continue;
            }
            let Some((key, value)) = item.split_once('=') else {
                return Self {
                    fake_encryption: false,
                    non_incremental_only: false,
                    device_transfer: false,
                    encrypted: false,
                    log_agent_results: false,
                };
            };
            let enabled = java_trim(value).eq_ignore_ascii_case("true");
            match java_trim(key) {
                "fake_encryption_flag" => parameters.fake_encryption = enabled,
                "non_incremental_only" => parameters.non_incremental_only = enabled,
                "is_device_transfer" => parameters.device_transfer = enabled,
                "is_encrypted" => parameters.encrypted = enabled,
                "log_agent_results" => parameters.log_agent_results = enabled,
                _ => {}
            }
        }
        parameters
    }
}

/// `KeyValueListParser` delegates key/value cleanup to `String.trim()`, which removes only
/// UTF-16 code units up to U+0020 rather than Rust's broader Unicode whitespace set.
fn java_trim(value: &str) -> &str {
    value.trim_matches(|character: char| character <= '\u{20}')
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct RestoreSetFacts {
    pub token: i64,
    pub device: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum RestoreDescription {
    NoMorePackages,
    KeyValue(String),
    FullStream(String),
}

struct FullBackupState {
    session_id: i64,
    package_name: String,
    input: File,
    // API-34 LocalTransport does not open/truncate the target archive until its first
    // sendBackupData() call. In particular, a zero-data full-backup session must leave an
    // existing archive untouched when finishBackup() runs.
    output: Option<File>,
    temporary_path: PathBuf,
    final_path: PathBuf,
    bytes: u64,
    failed: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum GenericBackupPassOperation {
    Initialize,
    KeyValue,
    Clear,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum BackupPassKind {
    Generic(GenericBackupPassOperation),
    Full { full_backup_session_id: i64 },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct ActiveBackupPass {
    backup_pass_id: i64,
    kind: BackupPassKind,
}

/// One API-34 `finishBackup()` transaction owned by this process-static LocalTransport.
///
/// Binder serializes each endpoint call through the store mutex.  Keeping this small state next
/// to the full-backup file state therefore preserves the Java transport's one-current-operation
/// behavior without creating an independent session manager or an executor. The frozen typed
/// AIDL does not carry the client Binder generation or a client-death terminal event; those stay
/// enforced by the caller-side transport adapter and must not be guessed from operation IDs,
/// callback Binder identities, or process identity here.
#[derive(Default)]
struct BackupPassState {
    active: Option<ActiveBackupPass>,
}

impl BackupPassState {
    fn begin_generic(
        &mut self,
        backup_pass_id: i64,
        operation: GenericBackupPassOperation,
    ) -> bool {
        if backup_pass_id <= 0 {
            return false;
        }
        match self.active {
            None => {
                self.active = Some(ActiveBackupPass {
                    backup_pass_id,
                    kind: BackupPassKind::Generic(operation),
                });
                true
            }
            // KeyValueBackupTask can initialize a new dataset and then send its first
            // key/value record before the one matching finishBackup(). No other generic
            // transition is an API-34 pass continuation.
            Some(ActiveBackupPass {
                backup_pass_id: active_id,
                kind: BackupPassKind::Generic(GenericBackupPassOperation::Initialize),
            }) if active_id == backup_pass_id
                && operation == GenericBackupPassOperation::KeyValue =>
            {
                self.active = Some(ActiveBackupPass {
                    backup_pass_id,
                    kind: BackupPassKind::Generic(operation),
                });
                true
            }
            Some(_) => false,
        }
    }

    fn complete_generic(
        &mut self,
        backup_pass_id: i64,
        operation: GenericBackupPassOperation,
        keep_open: bool,
    ) -> bool {
        let expected = ActiveBackupPass {
            backup_pass_id,
            kind: BackupPassKind::Generic(operation),
        };
        if self.active != Some(expected) {
            return false;
        }
        if !keep_open {
            self.active = None;
        }
        true
    }

    fn begin_full(&mut self, backup_pass_id: i64, full_backup_session_id: i64) -> bool {
        if backup_pass_id <= 0
            || full_backup_session_id <= 0
            || backup_pass_id == full_backup_session_id
            || self.active.is_some()
        {
            return false;
        }
        self.active = Some(ActiveBackupPass {
            backup_pass_id,
            kind: BackupPassKind::Full {
                full_backup_session_id,
            },
        });
        true
    }

    fn full_session_matches(&self, full_backup_session_id: i64) -> bool {
        matches!(
            self.active,
            Some(ActiveBackupPass {
                kind: BackupPassKind::Full {
                    full_backup_session_id: active_session_id,
                },
                ..
            }) if full_backup_session_id > 0 && active_session_id == full_backup_session_id
        )
    }

    fn take_for_finish(&mut self, backup_pass_id: i64) -> Option<BackupPassKind> {
        if backup_pass_id <= 0
            || self.active.as_ref().map(|active| active.backup_pass_id) != Some(backup_pass_id)
        {
            return None;
        }
        self.active.take().map(|active| active.kind)
    }

    fn take_full_for_cancel(&mut self, full_backup_session_id: i64) -> Option<i64> {
        if !self.full_session_matches(full_backup_session_id) {
            return None;
        }
        self.active.take().map(|active| active.backup_pass_id)
    }

    fn retire(&mut self) {
        self.active = None;
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum RestoreType {
    KeyValue,
    FullStream,
}

struct RestoreState {
    session_id: i64,
    packages: Vec<String>,
    next_index: usize,
    current_index: Option<usize>,
    current_type: Option<RestoreType>,
    incremental_dir: PathBuf,
    full_dir: PathBuf,
    full_stream: Option<File>,
    full_eof: bool,
    full_failed: bool,
}

pub(crate) struct LocalTransportStore {
    root: PathBuf,
    current_incremental_dir: PathBuf,
    current_full_dir: PathBuf,
    backup_pass: BackupPassState,
    full_backup: Option<FullBackupState>,
    restore: Option<RestoreState>,
}

impl LocalTransportStore {
    pub(crate) fn open(root: PathBuf) -> Result<Self, String> {
        if !root.is_absolute() {
            return Err("LocalTransport files directory must be absolute".to_owned());
        }
        let current = root.join(CURRENT_SET_TOKEN.to_string());
        let current_incremental_dir = current.join(INCREMENTAL_DIR);
        let current_full_dir = current.join(FULL_DIR);
        // ContextImpl.getFilesDir() returns an AppData-owned, prepared directory. LocalTransport
        // may create only its transport-set children; it must not recreate/chmod/relabel app data.
        require_real_directory(&root)?;
        optional_real_directory(&current)?;
        optional_real_directory(&current_incremental_dir)?;
        optional_real_directory(&current_full_dir)?;
        fs::create_dir_all(&current_incremental_dir)
            .map_err(|error| format!("creating LocalTransport delta directory failed: {error}"))?;
        fs::create_dir_all(&current_full_dir)
            .map_err(|error| format!("creating LocalTransport full directory failed: {error}"))?;
        require_real_directory(&current)?;
        require_real_directory(&current_incremental_dir)?;
        require_real_directory(&current_full_dir)?;
        remove_interrupted_full_backups(&current_full_dir)?;
        remove_interrupted_key_backups(&current_incremental_dir)?;
        Ok(Self {
            root,
            current_incremental_dir,
            current_full_dir,
            backup_pass: BackupPassState::default(),
            full_backup: None,
            restore: None,
        })
    }

    /// Starts `initializeDevice()` in a caller-owned `finishBackup()` pass.
    pub(crate) fn initialize_device(&mut self, backup_pass_id: i64) -> i32 {
        if !self
            .backup_pass
            .begin_generic(backup_pass_id, GenericBackupPassOperation::Initialize)
        {
            return TRANSPORT_ERROR;
        }
        let status = self.initialize_device_storage();
        if !self.backup_pass.complete_generic(
            backup_pass_id,
            GenericBackupPassOperation::Initialize,
            status == TRANSPORT_OK,
        ) {
            self.backup_pass.retire();
            return TRANSPORT_ERROR;
        }
        status
    }

    fn initialize_device_storage(&mut self) -> i32 {
        if self.discard_full_backup() != TRANSPORT_OK {
            return TRANSPORT_ERROR;
        }
        self.finish_restore();
        let current = self.root.join(CURRENT_SET_TOKEN.to_string());
        if remove_path(&current).is_err()
            || fs::create_dir_all(&self.current_incremental_dir).is_err()
            || fs::create_dir_all(&self.current_full_dir).is_err()
            || require_real_directory(&current).is_err()
            || require_real_directory(&self.current_incremental_dir).is_err()
            || require_real_directory(&self.current_full_dir).is_err()
            || sync_directory(&current).is_err()
            || sync_directory(&self.root).is_err()
        {
            return TRANSPORT_ERROR;
        }
        TRANSPORT_OK
    }

    /// Starts `performBackup()` in a caller-owned `finishBackup()` pass.
    pub(crate) fn perform_key_value_backup(
        &mut self,
        backup_pass_id: i64,
        package_name: &str,
        input: &ParcelFileDescriptor,
        flags: i32,
        parameters: LocalTransportParameters,
    ) -> i32 {
        // A full stream without its associated pass is a terminal-state inconsistency (for
        // example a missing external connection-loss signal). Do not mutate key/value storage
        // beneath it; initialization is the only API-34 operation that intentionally resets it.
        if self.full_backup.is_some() {
            return TRANSPORT_ERROR;
        }
        if !self
            .backup_pass
            .begin_generic(backup_pass_id, GenericBackupPassOperation::KeyValue)
        {
            return TRANSPORT_ERROR;
        }
        let status = self.perform_key_value_backup_storage(package_name, input, flags, parameters);
        // API-34's ordinary key/value path finishes only TRANSPORT_OK. Its explicit
        // FLAG_DATA_NOT_CHANGED path instead finishes every result except transport-error and
        // not-initialized; retain this one pass exactly until that matching finish arrives.
        let keep_open = if flags & FLAG_DATA_NOT_CHANGED != 0 {
            status != TRANSPORT_ERROR && status != TRANSPORT_NOT_INITIALIZED
        } else {
            status == TRANSPORT_OK
        };
        if !self.backup_pass.complete_generic(
            backup_pass_id,
            GenericBackupPassOperation::KeyValue,
            keep_open,
        ) {
            self.backup_pass.retire();
            return TRANSPORT_ERROR;
        }
        status
    }

    fn perform_key_value_backup_storage(
        &mut self,
        package_name: &str,
        input: &ParcelFileDescriptor,
        flags: i32,
        parameters: LocalTransportParameters,
    ) -> i32 {
        if validate_package_name(package_name).is_err() {
            return TRANSPORT_ERROR;
        }
        if flags & FLAG_DATA_NOT_CHANGED != 0 {
            return TRANSPORT_OK;
        }
        let package_dir = self.current_incremental_dir.join(package_name);
        let had_data = match fs::symlink_metadata(&package_dir) {
            Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => true,
            Ok(_) => return TRANSPORT_ERROR,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
            Err(_) => return TRANSPORT_ERROR,
        };
        if fs::create_dir_all(&package_dir).is_err()
            || require_real_directory(&package_dir).is_err()
        {
            return TRANSPORT_ERROR;
        }
        if flags & FLAG_INCREMENTAL != 0 && (parameters.non_incremental_only || !had_data) {
            return TRANSPORT_NON_INCREMENTAL_BACKUP_REQUIRED;
        }
        if flags & FLAG_NON_INCREMENTAL != 0 && had_data {
            if self.clear_package_storage(package_name) != TRANSPORT_OK
                || fs::create_dir_all(&package_dir).is_err()
                || require_real_directory(&package_dir).is_err()
            {
                return TRANSPORT_ERROR;
            }
        }

        let operations = match read_operations(input) {
            Ok(operations) => operations,
            Err(_) => return TRANSPORT_ERROR,
        };
        let mut sizes = match key_sizes(&package_dir) {
            Ok(sizes) => sizes,
            Err(_) => return TRANSPORT_ERROR,
        };
        for operation in &operations {
            let encoded = STANDARD.encode(operation.key.as_bytes());
            if !safe_encoded_key(&encoded) {
                return TRANSPORT_ERROR;
            }
            match &operation.value {
                Some(value) => {
                    sizes.insert(encoded, value.len() as u64);
                }
                None => {
                    sizes.remove(&encoded);
                }
            }
        }
        let updated_size = match sizes
            .values()
            .try_fold(0_u64, |sum, size| sum.checked_add(*size))
        {
            Some(size) => size,
            None => return TRANSPORT_QUOTA_EXCEEDED,
        };
        if updated_size > KEY_VALUE_QUOTA {
            return TRANSPORT_QUOTA_EXCEEDED;
        }

        for (index, operation) in operations.iter().enumerate() {
            let encoded = STANDARD.encode(operation.key.as_bytes());
            let target = package_dir.join(&encoded);
            if let Some(value) = &operation.value {
                let temporary = package_dir.join(format!(".native-local-{index}.tmp"));
                let result = (|| -> Result<(), std::io::Error> {
                    // A stale or hostile final-component symlink must never be followed while
                    // materializing a key.  `remove_path` unlinks any previous owner-local
                    // recovery artifact, and `create_new` makes a racing replacement fail
                    // closed rather than opening it through the link.
                    remove_path(&temporary)
                        .map_err(|error| std::io::Error::new(std::io::ErrorKind::Other, error))?;
                    let mut file = OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&temporary)?;
                    file.write_all(value)?;
                    file.sync_all()?;
                    fs::rename(&temporary, &target)?;
                    sync_directory(&package_dir)?;
                    Ok(())
                })();
                if result.is_err() {
                    let _ = fs::remove_file(&temporary);
                    return TRANSPORT_ERROR;
                }
            } else if target.exists() {
                if fs::remove_file(&target).is_err() || sync_directory(&package_dir).is_err() {
                    return TRANSPORT_ERROR;
                }
            }
        }
        TRANSPORT_OK
    }

    /// Starts `clearBackupData()` in a caller-owned `finishBackup()` pass.
    pub(crate) fn clear_package(&mut self, backup_pass_id: i64, package_name: &str) -> i32 {
        if self.full_backup.is_some() {
            return TRANSPORT_ERROR;
        }
        if !self
            .backup_pass
            .begin_generic(backup_pass_id, GenericBackupPassOperation::Clear)
        {
            return TRANSPORT_ERROR;
        }
        let status = self.clear_package_storage(package_name);
        // PerformClearTask calls finishBackup() from its finally block even when clearBackupData
        // returned an error, so this pass remains finishable for every completed clear result.
        if !self.backup_pass.complete_generic(
            backup_pass_id,
            GenericBackupPassOperation::Clear,
            true,
        ) {
            self.backup_pass.retire();
            return TRANSPORT_ERROR;
        }
        status
    }

    fn clear_package_storage(&mut self, package_name: &str) -> i32 {
        if validate_package_name(package_name).is_err() {
            return TRANSPORT_ERROR;
        }
        if self
            .full_backup
            .as_ref()
            .map(|state| state.package_name.as_str())
            == Some(package_name)
            && self.discard_full_backup() != TRANSPORT_OK
        {
            return TRANSPORT_ERROR;
        }
        let delta = self.current_incremental_dir.join(package_name);
        let full = self.current_full_dir.join(package_name);
        let temporary = interrupted_full_path(&self.current_full_dir, package_name);
        if remove_path(&delta).is_err()
            || remove_path(&full).is_err()
            || remove_path(&temporary).is_err()
            || sync_directory(&self.current_incremental_dir).is_err()
            || sync_directory(&self.current_full_dir).is_err()
        {
            TRANSPORT_ERROR
        } else {
            TRANSPORT_OK
        }
    }

    fn check_full_backup_size_value(size: i64) -> i32 {
        if size <= 0 {
            TRANSPORT_PACKAGE_REJECTED
        } else if size as u64 > FULL_BACKUP_QUOTA {
            TRANSPORT_QUOTA_EXCEEDED
        } else {
            TRANSPORT_OK
        }
    }

    /// Runs `checkFullBackupSize()` only for the full stream currently bound to the active pass.
    pub(crate) fn check_full_backup_size(&self, full_backup_session_id: i64, size: i64) -> i32 {
        if !self.full_session_matches(full_backup_session_id) {
            return TRANSPORT_ERROR;
        }
        Self::check_full_backup_size_value(size)
    }

    fn full_session_matches(&self, session_id: i64) -> bool {
        self.backup_pass.full_session_matches(session_id)
            && self.full_backup.as_ref().map(|state| state.session_id) == Some(session_id)
    }

    /// Starts `performFullBackup()` with the distinct pass and stream IDs frozen in the typed
    /// transport contract.
    pub(crate) fn start_full_backup(
        &mut self,
        backup_pass_id: i64,
        full_backup_session_id: i64,
        package_name: &str,
        socket: &ParcelFileDescriptor,
    ) -> i32 {
        if !self
            .backup_pass
            .begin_full(backup_pass_id, full_backup_session_id)
        {
            return TRANSPORT_ERROR;
        }
        let status = self.start_full_backup_storage(full_backup_session_id, package_name, socket);
        if status != TRANSPORT_OK {
            // performFullBackup() has no matching finish/cancel after a non-OK start result.
            self.backup_pass.retire();
        }
        status
    }

    fn start_full_backup_storage(
        &mut self,
        full_backup_session_id: i64,
        package_name: &str,
        socket: &ParcelFileDescriptor,
    ) -> i32 {
        if validate_package_name(package_name).is_err() || self.full_backup.is_some() {
            return TRANSPORT_ERROR;
        }
        let input = match socket.as_ref().try_clone() {
            Ok(input) => input,
            Err(_) => return TRANSPORT_ERROR,
        };
        let temporary_path = interrupted_full_path(&self.current_full_dir, package_name);
        let final_path = self.current_full_dir.join(package_name);
        if remove_path(&temporary_path).is_err() {
            return TRANSPORT_ERROR;
        }
        self.full_backup = Some(FullBackupState {
            session_id: full_backup_session_id,
            package_name: package_name.to_owned(),
            input,
            output: None,
            temporary_path,
            final_path,
            bytes: 0,
            failed: false,
        });
        TRANSPORT_OK
    }

    pub(crate) fn send_full_backup_data(
        &mut self,
        full_backup_session_id: i64,
        byte_count: i32,
    ) -> i32 {
        if !self.full_session_matches(full_backup_session_id) {
            return TRANSPORT_ERROR;
        }
        let Some(state) = self.full_backup.as_mut() else {
            return TRANSPORT_ERROR;
        };
        if state.session_id != full_backup_session_id || byte_count < 0 || state.failed {
            return TRANSPORT_ERROR;
        }
        let byte_count = byte_count as u64;
        let Some(new_size) = state.bytes.checked_add(byte_count) else {
            state.failed = true;
            return TRANSPORT_QUOTA_EXCEEDED;
        };
        if new_size > FULL_BACKUP_QUOTA {
            state.failed = true;
            return TRANSPORT_QUOTA_EXCEEDED;
        }
        if state.output.is_none() {
            match OpenOptions::new()
                .write(true)
                // `start_full_backup` removed the prior owner-local temporary path.  Do not
                // follow a path inserted between that cleanup and the first data packet.
                .create_new(true)
                .open(&state.temporary_path)
            {
                Ok(output) => state.output = Some(output),
                Err(_) => {
                    state.failed = true;
                    return TRANSPORT_ERROR;
                }
            }
        }
        let mut remaining = byte_count as usize;
        let mut buffer = vec![0_u8; remaining.min(4096)];
        while remaining != 0 {
            let count = buffer.len().min(remaining);
            if state.input.read_exact(&mut buffer[..count]).is_err()
                || state
                    .output
                    .as_mut()
                    .expect("full backup output was opened before reading")
                    .write_all(&buffer[..count])
                    .is_err()
            {
                state.failed = true;
                return TRANSPORT_ERROR;
            }
            remaining -= count;
        }
        state.bytes = new_size;
        TRANSPORT_OK
    }

    /// Consumes exactly the active API-34 `finishBackup()` pass.
    ///
    /// The pass is removed before filesystem teardown so a failing flush/rename cannot make the
    /// same token finishable again. This also keeps a late callback or repeated finish from
    /// reviving a canceled full stream.
    pub(crate) fn finish_backup_pass(&mut self, backup_pass_id: i64) -> i32 {
        let Some(kind) = self.backup_pass.take_for_finish(backup_pass_id) else {
            return TRANSPORT_ERROR;
        };
        match kind {
            BackupPassKind::Generic(_) => {
                if self.full_backup.is_some() {
                    let _ = self.discard_full_backup();
                    TRANSPORT_ERROR
                } else {
                    TRANSPORT_OK
                }
            }
            BackupPassKind::Full {
                full_backup_session_id,
            } => {
                if self.full_backup.as_ref().map(|state| state.session_id)
                    != Some(full_backup_session_id)
                {
                    let _ = self.discard_full_backup();
                    return TRANSPORT_ERROR;
                }
                self.finish_full_backup()
            }
        }
    }

    fn finish_full_backup(&mut self) -> i32 {
        let Some(mut state) = self.full_backup.take() else {
            return TRANSPORT_ERROR;
        };
        let completed = if state.failed {
            false
        } else if let Some(mut output) = state.output.take() {
            let flushed = output.flush().is_ok() && output.sync_all().is_ok();
            drop(output);
            flushed
        } else {
            // `performFullBackup()` followed by `finishBackup()` without any data does not open
            // a tarball in the Java authority.
            return TRANSPORT_OK;
        };
        if !completed
            || fs::rename(&state.temporary_path, &state.final_path).is_err()
            || sync_directory(&self.current_full_dir).is_err()
        {
            let _ = fs::remove_file(&state.temporary_path);
            return TRANSPORT_ERROR;
        }
        TRANSPORT_OK
    }

    fn discard_full_backup(&mut self) -> i32 {
        if let Some(state) = self.full_backup.take() {
            drop(state.output);
            if (fs::remove_file(&state.temporary_path).is_err() && state.temporary_path.exists())
                || (fs::remove_file(&state.final_path).is_err() && state.final_path.exists())
                || sync_directory(&self.current_full_dir).is_err()
            {
                return TRANSPORT_ERROR;
            }
        }
        TRANSPORT_OK
    }

    /// Cancels only the full stream bound to the current pass and consumes that pair.
    pub(crate) fn cancel_full_backup_session(&mut self, full_backup_session_id: i64) -> i32 {
        if self
            .backup_pass
            .take_full_for_cancel(full_backup_session_id)
            .is_none()
        {
            return TRANSPORT_ERROR;
        }
        if self.full_backup.as_ref().map(|state| state.session_id) != Some(full_backup_session_id) {
            let _ = self.discard_full_backup();
            return TRANSPORT_ERROR;
        }
        self.discard_full_backup()
    }

    /// Retires state that belongs to a terminal typed transport connection without completing a
    /// backup pass.  In particular this deliberately does not call `finish_backup_pass()`: a
    /// connection loss must never turn an in-progress full stream into a committed archive.
    ///
    /// The Java authority's full-backup target is only materialized after the first data packet.
    /// A terminal connection therefore removes its owner-local in-progress file only and leaves
    /// any pre-existing completed archive untouched.  Restore state owns its stream descriptor,
    /// so dropping it closes that descriptor before a later connection may start another restore.
    pub(crate) fn retire_transport_connection(&mut self) -> i32 {
        self.backup_pass.retire();
        self.finish_restore();
        self.discard_unfinished_full_backup()
    }

    fn discard_unfinished_full_backup(&mut self) -> i32 {
        let Some(state) = self.full_backup.take() else {
            return TRANSPORT_OK;
        };
        let temporary_path = state.temporary_path.clone();
        // Dropping both duplicated socket input and any unflushed output happens before deleting
        // the temporary path.  Do not touch `state.final_path`: it may be an archive from the
        // preceding successful backup and this terminal path never commits a new one.
        drop(state);
        if (fs::remove_file(&temporary_path).is_err() && temporary_path.exists())
            || sync_directory(&self.current_full_dir).is_err()
        {
            TRANSPORT_ERROR
        } else {
            TRANSPORT_OK
        }
    }

    pub(crate) fn available_restore_sets(
        &self,
        parameters: LocalTransportParameters,
    ) -> Vec<RestoreSetFacts> {
        let device = if parameters.device_transfer {
            "D2D"
        } else {
            "flash"
        };
        let mut result = POSSIBLE_RESTORE_SETS
            .iter()
            .copied()
            .filter(|token| self.root.join(token.to_string()).exists())
            .map(|token| RestoreSetFacts {
                token,
                device: device.to_owned(),
            })
            .collect::<Vec<_>>();
        result.push(RestoreSetFacts {
            token: CURRENT_SET_TOKEN,
            device: device.to_owned(),
        });
        result
    }

    pub(crate) fn start_restore(
        &mut self,
        session_id: i64,
        token: i64,
        packages: Vec<String>,
    ) -> i32 {
        if session_id <= 0
            || token <= 0
            || self.restore.is_some()
            || packages
                .iter()
                .any(|package| validate_package_name(package).is_err())
        {
            return TRANSPORT_ERROR;
        }
        let set = self.root.join(token.to_string());
        let incremental_dir = set.join(INCREMENTAL_DIR);
        let full_dir = set.join(FULL_DIR);
        if optional_real_directory(&set).is_err()
            || optional_real_directory(&incremental_dir).is_err()
            || optional_real_directory(&full_dir).is_err()
        {
            return TRANSPORT_ERROR;
        }
        self.restore = Some(RestoreState {
            session_id,
            packages,
            next_index: 0,
            current_index: None,
            current_type: None,
            incremental_dir,
            full_dir,
            full_stream: None,
            full_eof: false,
            full_failed: false,
        });
        TRANSPORT_OK
    }

    pub(crate) fn next_restore_package(
        &mut self,
        session_id: i64,
    ) -> Result<RestoreDescription, i32> {
        let Some(state) = self.restore.as_mut() else {
            return Err(TRANSPORT_ERROR);
        };
        if state.session_id != session_id {
            return Err(TRANSPORT_ERROR);
        }
        state.full_stream = None;
        state.full_eof = false;
        state.full_failed = false;
        state.current_index = None;
        state.current_type = None;
        while state.next_index < state.packages.len() {
            let index = state.next_index;
            state.next_index += 1;
            let package = &state.packages[index];
            if directory_has_regular_file(&state.incremental_dir.join(package)) {
                state.current_index = Some(index);
                state.current_type = Some(RestoreType::KeyValue);
                return Ok(RestoreDescription::KeyValue(package.clone()));
            }
            let full = state.full_dir.join(package);
            if fs::symlink_metadata(&full).map(|metadata| {
                metadata.is_file() && !metadata.file_type().is_symlink() && metadata.len() > 0
            }) == Ok(true)
            {
                state.current_index = Some(index);
                state.current_type = Some(RestoreType::FullStream);
                return Ok(RestoreDescription::FullStream(package.clone()));
            }
        }
        Ok(RestoreDescription::NoMorePackages)
    }

    pub(crate) fn write_restore_data(
        &mut self,
        session_id: i64,
        output: &ParcelFileDescriptor,
    ) -> i32 {
        let Some(state) = self.restore.as_ref() else {
            return TRANSPORT_ERROR;
        };
        if state.session_id != session_id || state.current_type != Some(RestoreType::KeyValue) {
            return TRANSPORT_ERROR;
        }
        let Some(index) = state.current_index else {
            return TRANSPORT_ERROR;
        };
        let package_dir = state.incremental_dir.join(&state.packages[index]);
        let entities = match restore_entities(&package_dir) {
            Ok(entities) if !entities.is_empty() => entities,
            _ => return TRANSPORT_ERROR,
        };
        match write_entities(output, &entities) {
            Ok(()) => TRANSPORT_OK,
            Err(_) => TRANSPORT_ERROR,
        }
    }

    pub(crate) fn write_next_full_restore_chunk(
        &mut self,
        session_id: i64,
        output: &ParcelFileDescriptor,
    ) -> i32 {
        let Some(state) = self.restore.as_mut() else {
            return TRANSPORT_ERROR;
        };
        if state.session_id != session_id || state.current_type != Some(RestoreType::FullStream) {
            return TRANSPORT_ERROR;
        }
        let Some(index) = state.current_index else {
            return TRANSPORT_ERROR;
        };
        if state.full_eof {
            return NO_MORE_DATA;
        }
        if state.full_failed {
            return TRANSPORT_ERROR;
        }
        if state.full_stream.is_none() {
            state.full_stream =
                match open_regular_file(&state.full_dir.join(&state.packages[index])) {
                    Ok(file) => Some(file),
                    Err(_) => return TRANSPORT_PACKAGE_REJECTED,
                };
        }
        let mut buffer = [0_u8; FULL_CHUNK_BYTES];
        let count = match state
            .full_stream
            .as_mut()
            .expect("full stream established")
            .read(&mut buffer)
        {
            Ok(0) => {
                state.full_stream = None;
                state.full_eof = true;
                return NO_MORE_DATA;
            }
            Ok(count) => count,
            Err(_) => {
                state.full_stream = None;
                state.full_failed = true;
                return TRANSPORT_ERROR;
            }
        };
        let mut output = output.as_ref();
        if output.write_all(&buffer[..count]).is_err() {
            state.full_stream = None;
            state.full_failed = true;
            TRANSPORT_ERROR
        } else {
            count as i32
        }
    }

    pub(crate) fn abort_full_restore(&mut self, session_id: i64) -> i32 {
        let Some(state) = self.restore.as_mut() else {
            return TRANSPORT_ERROR;
        };
        if state.session_id != session_id || state.current_type != Some(RestoreType::FullStream) {
            return TRANSPORT_ERROR;
        }
        state.full_stream = None;
        state.full_eof = false;
        state.full_failed = false;
        state.current_type = None;
        TRANSPORT_OK
    }

    pub(crate) fn finish_restore_session(&mut self, session_id: i64) -> i32 {
        if self.restore.as_ref().map(|state| state.session_id) != Some(session_id) {
            return TRANSPORT_ERROR;
        }
        self.finish_restore();
        TRANSPORT_OK
    }

    pub(crate) fn finish_restore(&mut self) {
        self.restore = None;
    }
}

fn validate_package_name(package_name: &str) -> Result<(), String> {
    if package_name == "@pm@" {
        return Ok(());
    }
    if package_name.is_empty()
        || package_name.contains('\0')
        || package_name.contains('/')
        || package_name.contains('\\')
        || package_name == "."
        || package_name == ".."
    {
        return Err("invalid LocalTransport package name".to_owned());
    }
    Ok(())
}

fn safe_encoded_key(key: &str) -> bool {
    !key.is_empty() && !key.contains('/') && key != "." && key != ".."
}

fn key_sizes(directory: &Path) -> Result<BTreeMap<String, u64>, String> {
    let mut result = BTreeMap::new();
    for entry in fs::read_dir(directory).map_err(|error| error.to_string())? {
        let entry = entry.map_err(|error| error.to_string())?;
        let kind = entry.file_type().map_err(|error| error.to_string())?;
        if kind.is_file() {
            let metadata = entry.metadata().map_err(|error| error.to_string())?;
            let name = entry
                .file_name()
                .into_string()
                .map_err(|_| "LocalTransport key filename is not UTF-8".to_owned())?;
            if !name.starts_with(".native-local-") {
                result.insert(name, metadata.len());
            }
        }
    }
    Ok(result)
}

fn restore_entities(directory: &Path) -> Result<Vec<KeyValueOperation>, String> {
    require_real_directory(directory)?;
    let mut result = Vec::new();
    let mut total_size = 0_u64;
    for entry in fs::read_dir(directory).map_err(|error| error.to_string())? {
        let entry = entry.map_err(|error| error.to_string())?;
        let kind = entry.file_type().map_err(|error| error.to_string())?;
        if !kind.is_file() {
            continue;
        }
        let metadata = entry.metadata().map_err(|error| error.to_string())?;
        total_size = total_size
            .checked_add(metadata.len())
            .ok_or_else(|| "LocalTransport restore data size overflow".to_owned())?;
        if total_size > KEY_VALUE_QUOTA {
            return Err("LocalTransport restore data exceeds key/value quota".to_owned());
        }
        let encoded = entry
            .file_name()
            .into_string()
            .map_err(|_| "LocalTransport key filename is not UTF-8".to_owned())?;
        if encoded.starts_with(".native-local-") {
            continue;
        }
        let key = STANDARD
            .decode(encoded.as_bytes())
            .map_err(|error| format!("invalid LocalTransport Base64 key: {error}"))?;
        let key = String::from_utf8(key)
            .map_err(|_| "LocalTransport decoded key is not UTF-8".to_owned())?;
        let value = fs::read(entry.path()).map_err(|error| error.to_string())?;
        result.push(KeyValueOperation {
            key,
            value: Some(value),
        });
    }
    // Java String.compareTo orders UTF-16 code units, including surrogate pairs.
    result.sort_by(|left, right| java_string_cmp(&left.key, &right.key));
    Ok(result)
}

fn directory_has_regular_file(directory: &Path) -> bool {
    if require_real_directory(directory).is_err() {
        return false;
    }
    fs::read_dir(directory)
        .ok()
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .any(|entry| {
            !entry
                .file_name()
                .to_string_lossy()
                .starts_with(".native-local-")
                && entry.file_type().map(|kind| kind.is_file()) == Ok(true)
        })
}

fn open_regular_file(path: &Path) -> Result<File, String> {
    let metadata = fs::symlink_metadata(path).map_err(|error| error.to_string())?;
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        return Err("LocalTransport full-restore archive is not a regular file".to_owned());
    }
    File::open(path).map_err(|error| error.to_string())
}

fn interrupted_full_path(directory: &Path, package_name: &str) -> PathBuf {
    directory.join(format!(".{package_name}.inprogress"))
}

fn remove_interrupted_full_backups(directory: &Path) -> Result<(), String> {
    for entry in fs::read_dir(directory).map_err(|error| error.to_string())? {
        let entry = entry.map_err(|error| error.to_string())?;
        let name = entry.file_name();
        if name.to_string_lossy().starts_with('.')
            && name.to_string_lossy().ends_with(".inprogress")
        {
            remove_path(&entry.path())?;
        }
    }
    Ok(())
}

fn remove_interrupted_key_backups(directory: &Path) -> Result<(), String> {
    for package in fs::read_dir(directory).map_err(|error| error.to_string())? {
        let package = package.map_err(|error| error.to_string())?;
        if package
            .file_type()
            .map_err(|error| error.to_string())?
            .is_dir()
        {
            for entry in fs::read_dir(package.path()).map_err(|error| error.to_string())? {
                let entry = entry.map_err(|error| error.to_string())?;
                let name = entry.file_name();
                if name.to_string_lossy().starts_with(".native-local-")
                    && name.to_string_lossy().ends_with(".tmp")
                {
                    remove_path(&entry.path())?;
                }
            }
        }
    }
    Ok(())
}

fn remove_path(path: &Path) -> Result<(), String> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.to_string()),
    };
    if metadata.is_dir() && !metadata.file_type().is_symlink() {
        fs::remove_dir_all(path).map_err(|error| error.to_string())
    } else {
        fs::remove_file(path).map_err(|error| error.to_string())
    }
}

fn require_real_directory(path: &Path) -> Result<(), String> {
    let metadata = fs::symlink_metadata(path).map_err(|error| error.to_string())?;
    if metadata.is_dir() && !metadata.file_type().is_symlink() {
        Ok(())
    } else {
        Err(format!(
            "LocalTransport storage component {} is not a real directory",
            path.display()
        ))
    }
}

fn optional_real_directory(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => Ok(()),
        Ok(_) => Err(format!(
            "LocalTransport restore component {} is not a real directory",
            path.display()
        )),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.to_string()),
    }
}

fn sync_directory(path: &Path) -> Result<(), std::io::Error> {
    File::open(path)?.sync_all()
}

fn java_string_cmp(left: &str, right: &str) -> Ordering {
    left.encode_utf16().cmp(right.encode_utf16())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parameters_match_api34_secure_setting_keys() {
        let parameters = LocalTransportParameters::parse(Some(
            "fake_encryption_flag=true,non_incremental_only=true,is_device_transfer=true,\
             is_encrypted=true,log_agent_results=true,unknown=true",
        ));
        assert!(parameters.fake_encryption);
        assert!(parameters.non_incremental_only);
        assert!(parameters.device_transfer);
        assert!(parameters.encrypted);
        assert!(parameters.log_agent_results);
    }

    #[test]
    fn malformed_setting_resets_the_complete_key_value_parser() {
        let malformed = LocalTransportParameters::parse(Some(
            "is_encrypted=true,non_incremental_only=true,malformed",
        ));
        assert!(!malformed.encrypted);
        assert!(!malformed.non_incremental_only);

        let trailing_delimiter =
            LocalTransportParameters::parse(Some("is_encrypted=true,non_incremental_only=false,"));
        assert!(trailing_delimiter.encrypted);
        assert!(!trailing_delimiter.non_incremental_only);
    }

    #[test]
    fn package_and_encoded_key_cannot_escape_storage_root() {
        assert!(validate_package_name("com.example.app").is_ok());
        assert!(validate_package_name("../escape").is_err());
        assert!(!safe_encoded_key("/absolute"));
        assert!(!safe_encoded_key("nested/name"));
    }

    #[test]
    fn quotas_match_api34_local_transport() {
        assert_eq!(KEY_VALUE_QUOTA, 5 * 1024 * 1024);
        assert_eq!(FULL_BACKUP_QUOTA, 25 * 1024 * 1024);
        assert_eq!(LocalTransportStore::check_full_backup_size_value(0), -1002);
        assert_eq!(
            LocalTransportStore::check_full_backup_size_value(FULL_BACKUP_QUOTA as i64 + 1),
            -1005
        );
    }

    #[test]
    fn full_backup_binds_distinct_stream_and_finish_pass_ids() {
        let mut state = BackupPassState::default();
        assert!(state.begin_full(101, 202));
        assert!(state.full_session_matches(202));
        assert!(!state.full_session_matches(101));
        assert_eq!(state.take_for_finish(202), None);
        assert!(state.full_session_matches(202));
        assert_eq!(
            state.take_for_finish(101),
            Some(BackupPassKind::Full {
                full_backup_session_id: 202,
            })
        );
        assert_eq!(state.take_for_finish(101), None);
        assert!(!state.begin_full(303, 303));
    }

    #[test]
    fn cancel_consumes_full_pair_and_rejects_late_finish() {
        let mut state = BackupPassState::default();
        assert!(state.begin_full(301, 302));
        assert_eq!(state.take_full_for_cancel(302), Some(301));
        assert_eq!(state.take_for_finish(301), None);
        assert_eq!(state.take_full_for_cancel(302), None);
    }

    #[test]
    fn generic_pass_preserves_only_api34_finish_paths() {
        let mut state = BackupPassState::default();
        assert!(state.begin_generic(401, GenericBackupPassOperation::Initialize));
        assert!(state.complete_generic(401, GenericBackupPassOperation::Initialize, true));
        assert!(state.begin_generic(401, GenericBackupPassOperation::KeyValue));
        assert!(state.complete_generic(401, GenericBackupPassOperation::KeyValue, true));
        assert!(!state.begin_generic(401, GenericBackupPassOperation::KeyValue));
        assert!(!state.begin_generic(402, GenericBackupPassOperation::Clear));
        assert_eq!(
            state.take_for_finish(401),
            Some(BackupPassKind::Generic(
                GenericBackupPassOperation::KeyValue
            ))
        );

        assert!(state.begin_generic(402, GenericBackupPassOperation::KeyValue));
        assert!(state.complete_generic(402, GenericBackupPassOperation::KeyValue, false));
        assert_eq!(state.take_for_finish(402), None);

        assert!(state.begin_generic(403, GenericBackupPassOperation::Clear));
        assert!(state.complete_generic(403, GenericBackupPassOperation::Clear, true));
        assert_eq!(
            state.take_for_finish(403),
            Some(BackupPassKind::Generic(GenericBackupPassOperation::Clear))
        );
    }

    #[test]
    fn mismatched_or_retired_passes_cannot_consume_live_state() {
        let mut state = BackupPassState::default();
        assert!(state.begin_full(501, 502));
        assert_eq!(state.take_for_finish(503), None);
        assert_eq!(state.take_full_for_cancel(503), None);
        assert!(state.full_session_matches(502));

        state.retire();
        assert_eq!(state.take_for_finish(501), None);
        assert_eq!(state.take_full_for_cancel(502), None);
    }

    #[test]
    fn terminal_connection_discards_only_in_progress_full_archive() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "native-localtransport-terminal-{}-{nonce}",
            std::process::id()
        ));
        let incremental = root
            .join(CURRENT_SET_TOKEN.to_string())
            .join(INCREMENTAL_DIR);
        let full = root.join(CURRENT_SET_TOKEN.to_string()).join(FULL_DIR);
        std::fs::create_dir_all(&incremental).unwrap();
        std::fs::create_dir_all(&full).unwrap();

        let package_name = "com.example.transport";
        let temporary = interrupted_full_path(&full, package_name);
        let completed = full.join(package_name);
        std::fs::write(&temporary, b"in-progress archive").unwrap();
        std::fs::write(&completed, b"previous completed archive").unwrap();

        let mut backup_pass = BackupPassState::default();
        assert!(backup_pass.begin_full(601, 602));
        let mut store = LocalTransportStore {
            root: root.clone(),
            current_incremental_dir: incremental.clone(),
            current_full_dir: full.clone(),
            backup_pass,
            full_backup: Some(FullBackupState {
                session_id: 602,
                package_name: package_name.to_owned(),
                input: File::open(&completed).unwrap(),
                output: None,
                temporary_path: temporary.clone(),
                final_path: completed.clone(),
                bytes: 19,
                failed: false,
            }),
            restore: Some(RestoreState {
                session_id: 603,
                packages: vec![package_name.to_owned()],
                next_index: 0,
                current_index: Some(0),
                current_type: Some(RestoreType::FullStream),
                incremental_dir: incremental,
                full_dir: full,
                full_stream: Some(File::open(&completed).unwrap()),
                full_eof: false,
                full_failed: false,
            }),
        };

        assert_eq!(store.retire_transport_connection(), TRANSPORT_OK);
        assert!(!temporary.exists());
        assert_eq!(
            std::fs::read(&completed).unwrap(),
            b"previous completed archive"
        );
        assert!(store.restore.is_none());
        assert_eq!(store.backup_pass.take_for_finish(601), None);

        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn restore_key_order_matches_java_utf16_not_unicode_scalar_order() {
        assert_eq!(java_string_cmp("\u{10000}", "\u{e000}"), Ordering::Less);
        assert!("\u{10000}" > "\u{e000}");
    }
}
