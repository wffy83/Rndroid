// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AppOps-owned `AtomicFile` storage for `/data/system/appops.xml`.

use super::{AppOpCatalog, AppOpsState};
use native_framework::native_atomic_file::{appended_path, open_atomic_read, start_atomic_write};
use std::fmt;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

/// Android `AtomicFile` paths for the AppOps mode authority.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppOpsFiles {
    base: PathBuf,
}

impl AppOpsFiles {
    /// Creates an AppOps file owner for one explicit authority path.
    pub fn new(base: impl Into<PathBuf>) -> Self {
        Self { base: base.into() }
    }

    /// Resolves Android 14's `/data/system/appops.xml` below an explicit data root.
    pub fn for_data_root(data_root: impl AsRef<Path>) -> Self {
        Self::new(data_root.as_ref().join("system/appops.xml"))
    }

    /// Authoritative AppOps mode path.
    pub fn base_path(&self) -> &Path {
        &self.base
    }

    /// In-progress `AtomicFile` path.
    pub fn new_path(&self) -> PathBuf {
        appended_path(&self.base, ".new")
    }

    /// Legacy pre-Android-11 backup path honored by `AtomicFile` recovery.
    pub fn legacy_backup_path(&self) -> PathBuf {
        appended_path(&self.base, ".bak")
    }

    /// Reads ABX or text XML after applying Android `AtomicFile.openRead` recovery.
    ///
    /// An absent authority returns an empty state carrying `NO_FILE_VERSION`.
    pub fn read(&self, catalog: &AppOpCatalog) -> Result<AppOpsState, AppOpsReadError> {
        let mut input = match open_atomic_read(&self.base) {
            Ok(input) => input,
            Err(error) if native_framework::native_atomic_file::is_file_not_found(&error) => {
                native_framework::native_log_output::info_record(native_framework::native_log_output::SYSTEM,
                    "LegacyAppOpsServiceInterfaceImpl",
                    &format!("No existing app ops {}; starting empty", self.base.display()));
                return Ok(AppOpsState::default())
            }
            Err(error) => return Err(AppOpsReadError(Box::new(error))),
        };
        let mut bytes = Vec::new();
        input
            .read_to_end(&mut bytes)
            .map_err(|error| AppOpsReadError(Box::new(error)))?;
        AppOpsState::parse(bytes.as_slice(), catalog)
            .map_err(|error| AppOpsReadError(Box::new(error)))
    }

    /// Serializes ABX v4, fsyncs it, and atomically replaces the authority.
    pub fn write(&self, state: &AppOpsState) -> io::Result<()> {
        let (mut output, new) = start_atomic_write(&self.base)?;
        if let Err(error) = state
            .write_abx(&mut output)
            .and_then(|()| output.sync_all())
        {
            let _ = output.sync_all();
            drop(output);
            let _ = fs::remove_file(new);
            return Err(error);
        }
        drop(output);
        fs::rename(new, &self.base)
    }

    /// Deletes base, in-progress, and legacy-backup files.
    pub fn delete(&self) {
        let _ = fs::remove_file(&self.base);
        let _ = fs::remove_file(self.new_path());
        let _ = fs::remove_file(self.legacy_backup_path());
    }
}

/// AppOps authority open or parse failure.
#[derive(Debug)]
pub struct AppOpsReadError(Box<dyn std::error::Error + Send + Sync>);

impl fmt::Display for AppOpsReadError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, formatter)
    }
}

impl std::error::Error for AppOpsReadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> { Some(self.0.as_ref()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{AppOpCatalog, CURRENT_VERSION, MODE_DEFAULT, MODE_FOREGROUND, NO_FILE_VERSION};
    #[cfg(target_family = "unix")]
    use std::os::unix::fs::PermissionsExt;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn catalog() -> AppOpCatalog {
        AppOpCatalog::api34(MODE_DEFAULT).unwrap()
    }

    fn temporary_directory(name: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "native-appops-{name}-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn absent_authority_returns_no_file_version() {
        let root = temporary_directory("absent");
        let files = AppOpsFiles::for_data_root(&root);
        assert_eq!(
            files.read(&catalog()).unwrap().version_at_boot(),
            NO_FILE_VERSION
        );
        // FileInputStream(directory) also throws FileNotFoundException. The original
        // checking-service catch is not an errno/ENOENT test and does not parse this file.
        fs::create_dir_all(files.base_path()).unwrap();
        assert_eq!(files.read(&catalog()).unwrap().version_at_boot(), NO_FILE_VERSION);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn open_read_restores_legacy_backup_and_removes_stale_new() {
        let root = temporary_directory("recovery");
        let files = AppOpsFiles::for_data_root(&root);
        fs::create_dir_all(files.base_path().parent().unwrap()).unwrap();
        fs::write(
            files.base_path(),
            br#"<app-ops v="4"><uid n="10123"><op n="26" m="1"/></uid></app-ops>"#,
        )
        .unwrap();
        fs::write(
            files.legacy_backup_path(),
            br#"<app-ops v="3"><uid n="10123"><op n="26" m="4"/></uid></app-ops>"#,
        )
        .unwrap();
        fs::write(files.new_path(), b"incomplete").unwrap();

        let state = files.read(&catalog()).unwrap();
        assert_eq!(state.version_at_boot(), 3);
        assert_eq!(state.uid_modes()[&10_123][&26], MODE_FOREGROUND);
        assert!(!files.legacy_backup_path().exists());
        assert!(!files.new_path().exists());
        // A corrupt checking file must fail, retaining its parser source rather than
        // becoming NO_FILE_VERSION or an untyped diagnostic string.
        fs::write(files.base_path(), b"not xml").unwrap();
        let error = files.read(&catalog()).unwrap_err();
        assert!(std::error::Error::source(&error).unwrap().is::<super::super::AppOpsParseError>());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn write_commits_abx_v4_and_round_trips_non_default_modes() {
        let root = temporary_directory("write");
        let files = AppOpsFiles::for_data_root(&root);
        let catalog = catalog();
        let mut state = AppOpsState::default();
        assert!(state
            .set_uid_mode(10_123, 26, MODE_FOREGROUND, &catalog)
            .unwrap());
        files.write(&state).unwrap();

        let bytes = fs::read(files.base_path()).unwrap();
        assert!(bytes.starts_with(b"ABX\0"));
        assert!(!files.new_path().exists());
        let restored = files.read(&catalog).unwrap();
        assert_eq!(restored.version_at_boot(), CURRENT_VERSION);
        assert_eq!(restored.uid_modes()[&10_123][&26], MODE_FOREGROUND);
        #[cfg(target_family = "unix")]
        assert_eq!(
            fs::metadata(files.base_path())
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        fs::remove_dir_all(root).unwrap();
    }
}
