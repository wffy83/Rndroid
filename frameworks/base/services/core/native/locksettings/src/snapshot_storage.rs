// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! RecoverySnapshotStorage construction/remove path, using the original Environment/File owners.
//! Snapshot put/get/serialization are not exposed yet; no cache can be populated on this path.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_file_path_client::{FilePath, PathError, QueryError, OperationError};
use native_monitor_client::Monitor;

/// Retains each original Environment/File failure and its owned policy payload.
#[derive(Debug)]
pub enum SnapshotError {
    /// Environment root initialization.
    Environment(native_framework::native_environment_root::Failure),
    /// File value construction.
    Path(PathError),
    /// Recursive mkdir operation.
    Directory(OperationError),
    /// Original File.delete query.
    Delete(QueryError),
}
/// One original snapshot store, not a process-global cache or database-owned storage substitute.
pub struct RecoverySnapshotStorage { monitor: Monitor, root: FilePath }
impl RecoverySnapshotStorage {
    /// newInstance creates an independent store at Environment data/system, without disk I/O.
    pub fn new_instance() -> Result<Self, SnapshotError> {
        let data = native_framework::native_environment_root::data_path().map_err(SnapshotError::Environment)?;
        let root = FilePath::new(Some(data)).map_err(SnapshotError::Path)?
            .child(Some(&"system".to_utf16_vec())).map_err(SnapshotError::Path)?;
        Ok(Self { monitor: Monitor::new(), root })
    }
    /// Original synchronized remove. On the admitted construction/remove-only path the cache
    /// has no entries; preserve mkdirs then file deletion, ignoring only their boolean results.
    pub fn remove(&self, uid: i32) -> Result<(), SnapshotError> {
        let _guard = self.monitor.enter();
        let folder = self.root.child(Some(&"recoverablekeystore/snapshots/".to_utf16_vec())).map_err(SnapshotError::Path)?;
        let _ = folder.mkdirs().map_err(SnapshotError::Directory)?;
        let file = folder.child(Some(&format!("{uid}.xml").to_utf16_vec()))
            .map_err(SnapshotError::Path)?;
        let _ = file.delete().map_err(SnapshotError::Delete)?;
        Ok(())
    }
}
