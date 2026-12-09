// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 RollbackManager authority and state transitions.

use native_rollback_manager_aidl::aidl::com::android::server::rollback::nativerollback::NativePackageRollbackInfo::NativePackageRollbackInfo;
use native_rollback_manager_aidl::aidl::com::android::server::rollback::nativerollback::NativeRollbackInfo::NativeRollbackInfo;
use native_rollback_manager_aidl::aidl::com::android::server::rollback::nativerollback::NativeVersionedPackage::NativeVersionedPackage;
use rand::{rngs::OsRng, Rng};
use std::collections::{BTreeMap, BTreeSet};

pub const STATUS_SUCCESS: i32 = 0;
pub const STATUS_FAILURE: i32 = 1;
pub const STATUS_FAILURE_ROLLBACK_UNAVAILABLE: i32 = 2;
pub const STATUS_FAILURE_INSTALL: i32 = 3;

pub const DATA_POLICY_RESTORE: i32 = 0;
pub const DATA_POLICY_WIPE: i32 = 1;
pub const DATA_POLICY_RETAIN: i32 = 2;

pub const STORAGE_DE: i32 = 1;
pub const STORAGE_CE: i32 = 2;

pub const INSTALL_ENABLE_ROLLBACK: i32 = 0x0004_0000;
pub const INSTALL_INSTANT_APP: i32 = 0x0000_0800;
pub const INSTALL_APEX: i32 = 0x0002_0000;
const USER_ALL: i32 = -1;
const USER_SYSTEM: i32 = 0;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RollbackState {
    Enabling,
    Available,
    Committed,
    Deleted,
}

impl RollbackState {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Enabling => "enabling",
            Self::Available => "available",
            Self::Committed => "committed",
            Self::Deleted => "deleted",
        }
    }

    pub(crate) fn parse(value: &str) -> Result<Self, String> {
        match value {
            "enabling" => Ok(Self::Enabling),
            "available" => Ok(Self::Available),
            "committed" => Ok(Self::Committed),
            "deleted" => Ok(Self::Deleted),
            _ => Err(format!("invalid rollback state {value}")),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VersionedPackage {
    pub package_name: String,
    pub version_code: i64,
}

impl VersionedPackage {
    pub fn from_aidl(value: &NativeVersionedPackage) -> Self {
        Self {
            package_name: value.packageName.clone(),
            version_code: value.versionCode,
        }
    }

    fn to_aidl(&self) -> NativeVersionedPackage {
        NativeVersionedPackage {
            packageName: self.package_name.clone(),
            versionCode: self.version_code,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RestoreInfo {
    pub user_id: i32,
    pub app_id: i32,
    pub se_info: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageRollbackRecord {
    pub version_rolled_back_from: VersionedPackage,
    pub version_rolled_back_to: VersionedPackage,
    pub pending_backups: Vec<i32>,
    pub pending_restores: Vec<RestoreInfo>,
    pub is_apex: bool,
    pub is_apk_in_apex: bool,
    pub snapshotted_users: Vec<i32>,
    pub rollback_data_policy: i32,
}

impl PackageRollbackRecord {
    pub fn package_name(&self) -> &str {
        &self.version_rolled_back_from.package_name
    }

    fn to_aidl(&self) -> NativePackageRollbackInfo {
        NativePackageRollbackInfo {
            versionRolledBackFrom: self.version_rolled_back_from.to_aidl(),
            versionRolledBackTo: self.version_rolled_back_to.to_aidl(),
            isApex: self.is_apex,
            isApkInApex: self.is_apk_in_apex,
            rollbackDataPolicy: self.rollback_data_policy,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RollbackRecord {
    pub rollback_id: i32,
    pub packages: Vec<PackageRollbackRecord>,
    pub staged: bool,
    pub cause_packages: Vec<VersionedPackage>,
    pub committed_session_id: i32,
    pub timestamp_millis: i64,
    pub original_session_id: i32,
    pub package_session_ids: Vec<i32>,
    pub state: RollbackState,
    pub state_description: String,
    pub restore_user_data_in_progress: bool,
    pub user_id: i32,
    pub installer_package_name: Option<String>,
    pub extension_versions: BTreeMap<i32, i32>,
}

impl RollbackRecord {
    pub fn to_aidl(&self) -> NativeRollbackInfo {
        NativeRollbackInfo {
            rollbackId: self.rollback_id,
            packages: self
                .packages
                .iter()
                .map(PackageRollbackRecord::to_aidl)
                .collect(),
            staged: self.staged,
            causePackages: self
                .cause_packages
                .iter()
                .map(VersionedPackage::to_aidl)
                .collect(),
            committedSessionId: self.committed_session_id,
        }
    }

    pub fn includes_package(&self, package_name: &str) -> bool {
        self.packages
            .iter()
            .any(|package| package.package_name() == package_name)
    }

    pub fn includes_session(&self, session_id: i32) -> bool {
        self.original_session_id == session_id || self.package_session_ids.contains(&session_id)
    }

    pub fn all_packages_enabled(&self) -> bool {
        self.packages
            .iter()
            .filter(|package| !package.is_apk_in_apex)
            .count()
            == self.package_session_ids.len()
    }

    pub fn package_names(&self) -> Vec<String> {
        self.packages
            .iter()
            .map(|package| package.package_name().to_owned())
            .collect()
    }

    pub fn apex_package_names(&self) -> Vec<String> {
        self.packages
            .iter()
            .filter(|package| package.is_apex)
            .map(|package| package.package_name().to_owned())
            .collect()
    }
}

#[derive(Clone, Debug)]
pub struct InstallSession {
    pub session_id: i32,
    pub parent_session_id: Option<i32>,
    pub child_session_ids: Vec<i32>,
    pub user_id: i32,
    pub installer_package_name: Option<String>,
    pub staged: bool,
    pub multi_package: bool,
    pub install_flags: i32,
    pub rollback_data_policy: i32,
    pub resolved_base_code_path: Option<String>,
    pub package_name: Option<String>,
    pub version_code: i64,
    pub manifest_rollback_data_policy: i32,
    pub staged_applied: bool,
    pub staged_failed: bool,
}

#[derive(Clone, Debug)]
pub struct InstalledPackage {
    pub package_name: String,
    pub version_code: i64,
    pub source_dir: String,
    pub split_source_dirs: Vec<String>,
    pub apks_in_apex: Vec<VersionedPackage>,
}

#[derive(Clone, Debug)]
pub struct CommitPackage {
    pub package_name: String,
    pub required_installed_version: i64,
    pub installer_package_name: Option<String>,
    pub is_apex: bool,
    pub code_paths: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct CommitPlan {
    pub rollback_id: i32,
    pub user_id: i32,
    pub caller_package_name: String,
    pub staged: bool,
    pub packages: Vec<CommitPackage>,
}

#[derive(Clone, Debug)]
pub struct DataOperation {
    pub rollback_id: i32,
    pub package_name: String,
    pub user_id: i32,
    pub app_id: i32,
    pub se_info: String,
    pub storage_flags: i32,
    pub policy: i32,
    pub is_apex: bool,
}

pub struct RollbackAuthority {
    rollbacks: Vec<RollbackRecord>,
    allocated_ids: BTreeSet<i32>,
    lifetime_millis: i64,
    relative_boot_time_millis: i64,
}

impl RollbackAuthority {
    pub fn new(
        rollbacks: Vec<RollbackRecord>,
        default_lifetime_millis: i64,
        wall_clock_millis: i64,
        elapsed_realtime_millis: i64,
    ) -> Self {
        let allocated_ids = rollbacks
            .iter()
            .map(|rollback| rollback.rollback_id)
            .collect();
        Self {
            rollbacks,
            allocated_ids,
            lifetime_millis: default_lifetime_millis,
            relative_boot_time_millis: wall_clock_millis - elapsed_realtime_millis,
        }
    }

    pub fn snapshot(&self) -> Vec<RollbackRecord> {
        self.rollbacks.clone()
    }

    pub fn reload(&mut self, rollbacks: Vec<RollbackRecord>) {
        self.allocated_ids
            .extend(rollbacks.iter().map(|rollback| rollback.rollback_id));
        self.rollbacks = rollbacks;
    }

    pub fn available(&self) -> Vec<NativeRollbackInfo> {
        self.rollbacks
            .iter()
            .filter(|rollback| rollback.state == RollbackState::Available)
            .map(RollbackRecord::to_aidl)
            .collect()
    }

    pub fn committed(&self) -> Vec<NativeRollbackInfo> {
        self.rollbacks
            .iter()
            .filter(|rollback| rollback.state == RollbackState::Committed)
            .map(RollbackRecord::to_aidl)
            .collect()
    }

    pub fn find_by_id(&self, rollback_id: i32) -> Option<&RollbackRecord> {
        self.rollbacks
            .iter()
            .find(|rollback| rollback.rollback_id == rollback_id)
    }

    pub fn find_by_id_mut(&mut self, rollback_id: i32) -> Option<&mut RollbackRecord> {
        self.rollbacks
            .iter_mut()
            .find(|rollback| rollback.rollback_id == rollback_id)
    }

    pub fn find_for_session(&self, session_id: i32) -> Option<&RollbackRecord> {
        self.rollbacks
            .iter()
            .find(|rollback| rollback.includes_session(session_id))
    }

    pub fn create(
        &mut self,
        parent: &InstallSession,
        extension_versions: BTreeMap<i32, i32>,
        now_millis: i64,
    ) -> Result<i32, String> {
        let rollback_id = self.allocate_id()?;
        let package_session_ids = if parent.multi_package {
            parent.child_session_ids.clone()
        } else {
            vec![parent.session_id]
        };
        self.rollbacks.push(RollbackRecord {
            rollback_id,
            packages: Vec::new(),
            staged: parent.staged,
            cause_packages: Vec::new(),
            committed_session_id: -1,
            timestamp_millis: now_millis,
            original_session_id: parent.session_id,
            package_session_ids,
            state: RollbackState::Enabling,
            state_description: String::new(),
            restore_user_data_in_progress: false,
            user_id: if parent.user_id == USER_ALL {
                USER_SYSTEM
            } else {
                parent.user_id
            },
            installer_package_name: parent.installer_package_name.clone(),
            extension_versions,
        });
        Ok(rollback_id)
    }

    fn allocate_id(&mut self) -> Result<i32, String> {
        for _ in 0..33 {
            let id = OsRng.gen_range(1..i32::MAX);
            if self.allocated_ids.insert(id) {
                return Ok(id);
            }
        }
        Err("failed to allocate rollback ID".to_owned())
    }

    pub fn add_package(
        &mut self,
        rollback_id: i32,
        package: PackageRollbackRecord,
    ) -> Result<bool, String> {
        let rollback = self
            .find_by_id_mut(rollback_id)
            .ok_or_else(|| format!("unknown rollback {rollback_id}"))?;
        if rollback.state != RollbackState::Enabling {
            return Err("rollback is not enabling".to_owned());
        }
        rollback.packages.push(package);
        Ok(rollback.all_packages_enabled())
    }

    pub fn complete_enable(&mut self, rollback_id: i32) -> Result<RollbackRecord, String> {
        let rollback = self
            .find_by_id_mut(rollback_id)
            .ok_or_else(|| format!("unknown rollback {rollback_id}"))?;
        if !rollback.all_packages_enabled() {
            return Err("not all packages enabled".to_owned());
        }
        Ok(rollback.clone())
    }

    pub fn make_available(
        &mut self,
        rollback_id: i32,
        now_millis: i64,
    ) -> Result<RollbackRecord, String> {
        let rollback = self
            .find_by_id_mut(rollback_id)
            .ok_or_else(|| format!("unknown rollback {rollback_id}"))?;
        if rollback.state == RollbackState::Deleted {
            return Err("cannot make deleted rollback available".to_owned());
        }
        rollback.state = RollbackState::Available;
        rollback.state_description.clear();
        rollback.timestamp_millis = now_millis;
        Ok(rollback.clone())
    }

    pub fn mark_commit_started(
        &mut self,
        rollback_id: i32,
        committed_session_id: i32,
    ) -> Result<RollbackRecord, String> {
        let rollback = self
            .find_by_id_mut(rollback_id)
            .ok_or_else(|| format!("unknown rollback {rollback_id}"))?;
        if rollback.state != RollbackState::Available {
            return Err("rollback unavailable".to_owned());
        }
        rollback.state = RollbackState::Committed;
        rollback.state_description.clear();
        rollback.committed_session_id = committed_session_id;
        rollback.restore_user_data_in_progress = true;
        Ok(rollback.clone())
    }

    pub fn complete_commit(
        &mut self,
        rollback_id: i32,
        committed_session_id: i32,
        success: bool,
        cause_packages: Vec<VersionedPackage>,
    ) -> Result<RollbackRecord, String> {
        let rollback = self
            .find_by_id_mut(rollback_id)
            .ok_or_else(|| format!("unknown rollback {rollback_id}"))?;
        if !success {
            rollback.state = RollbackState::Available;
            rollback.state_description = "Commit failed".to_owned();
            rollback.restore_user_data_in_progress = false;
            rollback.committed_session_id = -1;
        } else {
            // reloadPersistedData can replace the in-memory record while PackageInstaller owns an
            // in-flight commit.  Its completion still belongs to this rollback and session.
            rollback.state = RollbackState::Committed;
            rollback.state_description.clear();
            rollback.committed_session_id = committed_session_id;
            rollback.restore_user_data_in_progress = true;
            if !rollback.staged {
                rollback.restore_user_data_in_progress = false;
            }
            rollback.cause_packages.extend(cause_packages);
        }
        Ok(rollback.clone())
    }

    pub fn set_restore_complete(&mut self, rollback_id: i32) -> Option<RollbackRecord> {
        let rollback = self.find_by_id_mut(rollback_id)?;
        rollback.restore_user_data_in_progress = false;
        Some(rollback.clone())
    }

    pub fn remove(&mut self, rollback_id: i32, reason: &str) -> Option<RollbackRecord> {
        let index = self
            .rollbacks
            .iter()
            .position(|rollback| rollback.rollback_id == rollback_id)?;
        let mut rollback = self.rollbacks.remove(index);
        rollback.state = RollbackState::Deleted;
        rollback.state_description = reason.to_owned();
        Some(rollback)
    }

    pub fn remove_for_package(&mut self, package_name: &str, reason: &str) -> Vec<RollbackRecord> {
        let ids: Vec<_> = self
            .rollbacks
            .iter()
            .filter(|rollback| rollback.includes_package(package_name))
            .map(|rollback| rollback.rollback_id)
            .collect();
        ids.into_iter()
            .filter_map(|id| self.remove(id, reason))
            .collect()
    }

    pub fn replace_package(
        &mut self,
        package_name: &str,
        installed_version: i64,
    ) -> Vec<RollbackRecord> {
        let ids: Vec<_> = self
            .rollbacks
            .iter()
            .filter(|rollback| rollback.state == RollbackState::Available)
            .filter(|rollback| {
                rollback.packages.iter().any(|package| {
                    package.package_name() == package_name
                        && package.version_rolled_back_from.version_code != installed_version
                })
            })
            .map(|rollback| rollback.rollback_id)
            .collect();
        ids.into_iter()
            .filter_map(|id| self.remove(id, &format!("Package {package_name} replaced")))
            .collect()
    }

    pub fn set_lifetime(&mut self, lifetime_millis: i64, default_millis: i64) {
        self.lifetime_millis = if lifetime_millis < 0 {
            default_millis
        } else {
            lifetime_millis
        };
    }

    pub fn lifetime_millis(&self) -> i64 {
        self.lifetime_millis
    }

    pub fn expire(&mut self, now_millis: i64) -> (Vec<RollbackRecord>, Option<i64>) {
        let ids: Vec<_> = self
            .rollbacks
            .iter()
            .filter(|rollback| {
                matches!(
                    rollback.state,
                    RollbackState::Available | RollbackState::Committed
                ) && now_millis
                    >= rollback
                        .timestamp_millis
                        .saturating_add(self.lifetime_millis)
            })
            .map(|rollback| rollback.rollback_id)
            .collect();
        let expired = ids
            .into_iter()
            .filter_map(|id| self.remove(id, "Expired by timeout"))
            .collect();
        let next = self
            .rollbacks
            .iter()
            .filter(|rollback| {
                matches!(
                    rollback.state,
                    RollbackState::Available | RollbackState::Committed
                )
            })
            .map(|rollback| {
                rollback
                    .timestamp_millis
                    .saturating_add(self.lifetime_millis)
            })
            .min();
        (expired, next)
    }

    pub fn next_expiration_millis(&self) -> Option<i64> {
        self.rollbacks
            .iter()
            .filter(|rollback| {
                matches!(
                    rollback.state,
                    RollbackState::Available | RollbackState::Committed
                )
            })
            .map(|rollback| {
                rollback
                    .timestamp_millis
                    .saturating_add(self.lifetime_millis)
            })
            .min()
    }

    pub fn on_time_changed(&mut self, wall_clock_millis: i64, elapsed_realtime_millis: i64) {
        let relative = wall_clock_millis - elapsed_realtime_millis;
        let difference = relative - self.relative_boot_time_millis;
        self.relative_boot_time_millis = relative;
        for rollback in &mut self.rollbacks {
            rollback.timestamp_millis = rollback.timestamp_millis.saturating_add(difference);
        }
    }
}

pub fn rollback_data_policy(session_policy: i32, manifest_policy: i32) -> i32 {
    if manifest_policy != DATA_POLICY_RESTORE {
        manifest_policy
    } else {
        session_policy
    }
}
