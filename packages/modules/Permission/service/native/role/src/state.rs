// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Per-user Role state corresponding to Android 14's `RoleUserState`.

use super::persistence::{insert_array_set_string, put_array_map_role_record};
use super::{RoleRecord, RolesFiles, RolesReadError, RolesState};
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard};

pub const VERSION_UNDEFINED: i32 = -1;

/// Platform-owned migration input used only when the Permission APEX authority is absent.
pub trait LegacyRoleStateSource: Send + Sync {
    /// Returns the complete legacy state from the platform Role helper.
    ///
    /// An empty map is a valid migrated state.  It must therefore be distinct from an
    /// unavailable Settings/Package migration authority: the latter is returned as an error so
    /// Role never publishes a synthetic empty first-boot state.
    fn legacy_roles(&self, user_id: u32) -> Result<Vec<RoleRecord>, String>;
}

/// Result of reading the pre-modularization platform `roles.xml`.
///
/// Android 14's `RoleServicePlatformHelperImpl` intentionally treats a missing, malformed, or
/// unreadable legacy file alike: it falls through to the older Settings/Package migration.  An
/// error from the *owner call* is different--it means the platform migration authority was not
/// available and must not be converted into an invented empty role state.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LegacyRoleFileState {
    /// `/data/system/users/<user>/roles.xml` was read and parsed successfully.
    Present(Vec<RoleRecord>),
    /// The file did not exist, so the Settings/Package migration is required.
    Absent,
    /// The file existed but could not be read or parsed, so AOSP falls back to Settings/Package.
    UnreadableOrMalformed,
}

/// Role-owned legacy migration source.
///
/// The concrete production implementation owns the pre-modularization `AtomicFile` below
/// `/data/system/users`. It receives only the individual Secure Settings, Package, and resource
/// facts whose authority remains outside Role. In particular, `legacy_default_role_state()` is
/// allowed to return an empty vector: no legacy holder is a valid migration result and is not an
/// owner-unavailable sentinel.
pub trait RoleLegacyPlatformStateSource: Send + Sync + 'static {
    /// Classifies and, when available, returns the legacy platform roles file.
    fn read_legacy_roles_file(&self, user_id: u32) -> Result<LegacyRoleFileState, String>;

    /// Executes `readFromLegacySettings(userId)` as one platform-owner operation.
    fn legacy_default_role_state(&self, user_id: u32) -> Result<Vec<RoleRecord>, String>;
}

/// Role-owned adapter over the real platform migration authority.
///
/// It contains no Settings, Package, or platform file state.  Keeping the fallback decision here
/// makes the APEX `RoleUserState` recovery order explicit while leaving every underlying fact and
/// the legacy-browser side effect with its original platform owner.
pub struct PlatformLegacyRoleStateAdapter {
    platform: Arc<dyn RoleLegacyPlatformStateSource>,
}

impl PlatformLegacyRoleStateAdapter {
    pub fn new(platform: Arc<dyn RoleLegacyPlatformStateSource>) -> Self {
        Self { platform }
    }
}

impl LegacyRoleStateSource for PlatformLegacyRoleStateAdapter {
    fn legacy_roles(&self, user_id: u32) -> Result<Vec<RoleRecord>, String> {
        let file_state = self.platform.read_legacy_roles_file(user_id)?;
        match file_state {
            LegacyRoleFileState::Present(roles) => Ok(roles),
            LegacyRoleFileState::Absent | LegacyRoleFileState::UnreadableOrMalformed => {
                self.platform.legacy_default_role_state(user_id)
            }
        }
    }
}

/// Failure while constructing a per-user Role authority.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RoleUserStateLoadError {
    Persistence(RolesReadError),
    LegacyMigration(String),
}

impl fmt::Display for RoleUserStateLoadError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Persistence(error) => error.fmt(formatter),
            Self::LegacyMigration(error) => {
                write!(formatter, "legacy Role migration authority failed: {error}")
            }
        }
    }
}

impl std::error::Error for RoleUserStateLoadError {}

/// Result of constructing one per-user owner.
pub struct LoadedRoleUserState {
    pub state: RoleUserState,
    /// AOSP schedules an initial delayed write after importing legacy/default state.
    pub schedule_initial_write: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RoleUserStateMutation {
    /// This transition changed state and was the first pending mutation since the last snapshot.
    pub schedule_write: bool,
    /// The underlying state changed.
    pub changed: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RoleHolderMutation {
    /// False only when the role name is unavailable.
    pub role_known: bool,
    pub changed: bool,
    pub schedule_write: bool,
    /// A holder-change listener event is emitted only for a real set change.
    pub notify_holders_changed: bool,
}

struct RoleUserStateInner {
    version: i32,
    packages_hash: Option<String>,
    bypassing_role_qualification: bool,
    roles: Vec<RoleRecord>,
    write_scheduled: bool,
    destroyed: bool,
}

/// Lock-protected Role authority for one Android user.
pub struct RoleUserState {
    user_id: u32,
    inner: Mutex<RoleUserStateInner>,
}

impl RoleUserState {
    pub fn load(
        user_id: u32,
        files: &RolesFiles,
        legacy_source: &dyn LegacyRoleStateSource,
        bypassing_role_qualification: bool,
    ) -> Result<LoadedRoleUserState, RoleUserStateLoadError> {
        let persisted = files.read().map_err(RoleUserStateLoadError::Persistence)?;
        let (version, packages_hash, roles, schedule_initial_write) = match persisted {
            Some(read) => (
                read.state.version(),
                read.state.packages_hash().map(str::to_owned),
                read.state.roles().to_vec(),
                false,
            ),
            None => (
                VERSION_UNDEFINED,
                None,
                legacy_source
                    .legacy_roles(user_id)
                    .map_err(RoleUserStateLoadError::LegacyMigration)?,
                true,
            ),
        };
        Ok(LoadedRoleUserState {
            state: Self {
                user_id,
                inner: Mutex::new(RoleUserStateInner {
                    version,
                    packages_hash,
                    bypassing_role_qualification,
                    roles: RolesState::new(version, None, roles).roles().to_vec(),
                    write_scheduled: schedule_initial_write,
                    destroyed: false,
                }),
            },
            schedule_initial_write,
        })
    }

    pub fn from_state(user_id: u32, state: RolesState, bypassing_role_qualification: bool) -> Self {
        Self {
            user_id,
            inner: Mutex::new(RoleUserStateInner {
                version: state.version(),
                packages_hash: state.packages_hash().map(str::to_owned),
                roles: state.roles().to_vec(),
                bypassing_role_qualification,
                write_scheduled: false,
                destroyed: false,
            }),
        }
    }

    pub fn user_id(&self) -> u32 {
        self.user_id
    }

    pub fn version(&self) -> i32 {
        lock_unpoisoned(&self.inner).version
    }

    pub fn set_version(&self, version: i32) -> RoleUserStateMutation {
        let mut inner = lock_unpoisoned(&self.inner);
        if inner.version == version {
            return RoleUserStateMutation::default();
        }
        inner.version = version;
        mutation_with_write(&mut inner)
    }

    pub fn packages_hash(&self) -> Option<String> {
        lock_unpoisoned(&self.inner).packages_hash.clone()
    }

    pub fn set_packages_hash(&self, packages_hash: Option<String>) -> RoleUserStateMutation {
        let mut inner = lock_unpoisoned(&self.inner);
        if inner.packages_hash == packages_hash {
            return RoleUserStateMutation::default();
        }
        inner.packages_hash = packages_hash;
        mutation_with_write(&mut inner)
    }

    pub fn is_bypassing_role_qualification(&self) -> bool {
        lock_unpoisoned(&self.inner).bypassing_role_qualification
    }

    pub fn set_bypassing_role_qualification(&self, bypassing: bool) -> RoleUserStateMutation {
        let mut inner = lock_unpoisoned(&self.inner);
        if inner.bypassing_role_qualification == bypassing {
            return RoleUserStateMutation::default();
        }
        inner.bypassing_role_qualification = bypassing;
        mutation_with_write(&mut inner)
    }

    pub fn is_role_available(&self, role_name: &str) -> bool {
        lock_unpoisoned(&self.inner)
            .roles
            .iter()
            .any(|role| role.name() == role_name)
    }

    pub fn role_holders(&self, role_name: &str) -> Option<Vec<String>> {
        lock_unpoisoned(&self.inner)
            .roles
            .iter()
            .find(|role| role.name() == role_name)
            .map(|role| role.holders().to_vec())
    }

    /// Returns only the first `ArraySet.valueAt(0)` holder for one available role.
    ///
    /// This is the local equivalent of `ArraySet.valueAt(0)` used by DevicePolicy's single-role
    /// lookup. Unlike [`Self::role_holders`], it does not materialize the remaining holder list
    /// or a whole roles snapshot.
    pub fn first_role_holder(&self, role_name: &str) -> Option<String> {
        lock_unpoisoned(&self.inner)
            .roles
            .iter()
            .find(|role| role.name() == role_name)
            .and_then(|role| role.holders().first())
            .cloned()
    }

    pub fn add_role_name(&self, role_name: impl Into<String>) -> RoleUserStateMutation {
        let role_name = role_name.into();
        let mut inner = lock_unpoisoned(&self.inner);
        if inner.roles.iter().any(|role| role.name() == role_name) {
            return RoleUserStateMutation::default();
        }
        put_array_map_role_record(&mut inner.roles, RoleRecord::new(role_name, []));
        mutation_with_write(&mut inner)
    }

    /// Replaces the availability set while preserving AOSP ArrayMap order for retained roles.
    /// Removed holders do not emit holder callbacks on this controller-only reconciliation path.
    pub fn set_role_names(&self, role_names: &[String]) -> RoleUserStateMutation {
        let mut inner = lock_unpoisoned(&self.inner);
        let original_len = inner.roles.len();
        inner
            .roles
            .retain(|role| role_names.iter().any(|name| name == role.name()));
        let mut changed = inner.roles.len() != original_len;
        for role_name in role_names {
            if !inner.roles.iter().any(|role| role.name() == role_name) {
                put_array_map_role_record(&mut inner.roles, RoleRecord::new(role_name.clone(), []));
                changed = true;
            }
        }
        if changed {
            mutation_with_write(&mut inner)
        } else {
            RoleUserStateMutation::default()
        }
    }

    pub fn add_role_holder(&self, role_name: &str, package_name: &str) -> RoleHolderMutation {
        let mut inner = lock_unpoisoned(&self.inner);
        let Some(index) = inner.roles.iter().position(|role| role.name() == role_name) else {
            return RoleHolderMutation::default();
        };
        if !insert_array_set_string(inner.roles[index].holders_mut(), package_name.to_owned()) {
            return RoleHolderMutation {
                role_known: true,
                ..RoleHolderMutation::default()
            };
        }
        let schedule_write = schedule_write_locked(&mut inner);
        RoleHolderMutation {
            role_known: true,
            changed: true,
            schedule_write,
            notify_holders_changed: true,
        }
    }

    pub fn remove_role_holder(&self, role_name: &str, package_name: &str) -> RoleHolderMutation {
        let mut inner = lock_unpoisoned(&self.inner);
        let Some(index) = inner.roles.iter().position(|role| role.name() == role_name) else {
            return RoleHolderMutation::default();
        };
        let Some(holder_index) = inner.roles[index]
            .holders()
            .iter()
            .position(|holder| holder == package_name)
        else {
            return RoleHolderMutation {
                role_known: true,
                ..RoleHolderMutation::default()
            };
        };
        inner.roles[index].holders_mut().remove(holder_index);
        let schedule_write = schedule_write_locked(&mut inner);
        RoleHolderMutation {
            role_known: true,
            changed: true,
            schedule_write,
            notify_holders_changed: true,
        }
    }

    pub fn held_roles(&self, package_name: &str) -> Vec<String> {
        lock_unpoisoned(&self.inner)
            .roles
            .iter()
            .filter(|role| role.holders().iter().any(|holder| holder == package_name))
            .map(|role| role.name().to_owned())
            .collect()
    }

    pub fn roles_and_holders(&self) -> Vec<RoleRecord> {
        lock_unpoisoned(&self.inner).roles.clone()
    }

    /// Captures one delayed write under the state lock and reopens scheduling for later changes.
    pub fn prepare_write(&self) -> Option<RolesState> {
        let mut inner = lock_unpoisoned(&self.inner);
        if inner.destroyed {
            return None;
        }
        inner.write_scheduled = false;
        let packages_hash = if inner.bypassing_role_qualification {
            None
        } else {
            inner.packages_hash.clone()
        };
        Some(RolesState::new(
            inner.version,
            packages_hash,
            inner.roles.clone(),
        ))
    }

    /// Runs Role-owned callback/file cleanup under the state lock, then marks the owner destroyed.
    /// This preserves `RoleUserState.destroy()` ordering against an in-flight background write.
    pub fn destroy_with<F>(&self, cleanup: F) -> Result<(), RoleUserStateError>
    where
        F: FnOnce(),
    {
        let mut inner = lock_unpoisoned(&self.inner);
        if inner.destroyed {
            return Err(RoleUserStateError::AlreadyDestroyed);
        }
        cleanup();
        inner.destroyed = true;
        Ok(())
    }

    pub fn mark_destroyed(&self) -> Result<(), RoleUserStateError> {
        self.destroy_with(|| {})
    }

    pub fn is_destroyed(&self) -> bool {
        lock_unpoisoned(&self.inner).destroyed
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RoleUserStateError {
    AlreadyDestroyed,
}

impl fmt::Display for RoleUserStateError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AlreadyDestroyed => {
                formatter.write_str("RoleUserState has already been destroyed")
            }
        }
    }
}

impl std::error::Error for RoleUserStateError {}

fn mutation_with_write(inner: &mut RoleUserStateInner) -> RoleUserStateMutation {
    RoleUserStateMutation {
        schedule_write: schedule_write_locked(inner),
        changed: true,
    }
}

fn schedule_write_locked(inner: &mut RoleUserStateInner) -> bool {
    if inner.destroyed || inner.write_scheduled {
        return false;
    }
    inner.write_scheduled = true;
    true
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    struct Legacy {
        calls: AtomicUsize,
    }

    impl LegacyRoleStateSource for Legacy {
        fn legacy_roles(&self, _user_id: u32) -> Result<Vec<RoleRecord>, String> {
            self.calls.fetch_add(1, Ordering::Relaxed);
            Ok(vec![RoleRecord::new("legacy", ["holder".to_owned()])])
        }
    }

    fn temporary_directory(name: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "native-role-state-{name}-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn fresh() -> RoleUserState {
        RoleUserState::from_state(
            10,
            RolesState::new(
                1,
                Some("hash".to_owned()),
                [RoleRecord::new("one", ["a".to_owned()])],
            ),
            false,
        )
    }

    #[test]
    fn persisted_state_wins_without_initial_write_or_legacy_access() {
        let root = temporary_directory("persisted");
        let files = RolesFiles::for_user(&root, 10);
        let persisted = RolesState::new(
            7,
            Some("persisted".to_owned()),
            [RoleRecord::new("role", ["package".to_owned()])],
        );
        files.write(&persisted).unwrap();
        let legacy = Legacy {
            calls: AtomicUsize::new(0),
        };
        let loaded = RoleUserState::load(10, &files, &legacy, true).unwrap();
        assert!(!loaded.schedule_initial_write);
        assert_eq!(legacy.calls.load(Ordering::Relaxed), 0);
        assert_eq!(loaded.state.version(), 7);
        assert_eq!(loaded.state.role_holders("role").unwrap(), ["package"]);
        assert!(loaded.state.is_bypassing_role_qualification());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn absent_apex_state_imports_legacy_and_coalesces_initial_write() {
        let root = temporary_directory("legacy");
        let files = RolesFiles::for_user(&root, 10);
        let legacy = Legacy {
            calls: AtomicUsize::new(0),
        };
        let loaded = RoleUserState::load(10, &files, &legacy, false).unwrap();
        assert!(loaded.schedule_initial_write);
        assert_eq!(legacy.calls.load(Ordering::Relaxed), 1);
        assert_eq!(loaded.state.version(), VERSION_UNDEFINED);
        assert_eq!(loaded.state.role_holders("legacy").unwrap(), ["holder"]);
        assert!(!loaded.state.set_version(3).schedule_write);
        assert_eq!(loaded.state.prepare_write().unwrap().version(), 3);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn holder_mutations_match_unknown_idempotent_and_notification_semantics() {
        let state = fresh();
        assert_eq!(
            state.add_role_holder("missing", "b"),
            RoleHolderMutation::default()
        );
        assert_eq!(
            state.add_role_holder("one", "a"),
            RoleHolderMutation {
                role_known: true,
                ..RoleHolderMutation::default()
            }
        );
        let added = state.add_role_holder("one", "b");
        assert!(added.role_known && added.changed && added.schedule_write);
        assert!(added.notify_holders_changed);
        assert!(!state.remove_role_holder("one", "a").schedule_write);
        assert_eq!(state.role_holders("one").unwrap(), ["b"]);
        assert_eq!(state.prepare_write().unwrap().roles()[0].holders(), ["b"]);
    }

    #[test]
    fn role_name_reconciliation_preserves_retained_order_and_adds_in_array_map_order() {
        let state = RoleUserState::from_state(
            0,
            RolesState::new(
                1,
                None,
                [
                    RoleRecord::new("one", ["a".to_owned()]),
                    RoleRecord::new("two", ["b".to_owned()]),
                ],
            ),
            false,
        );
        let mutation =
            state.set_role_names(&["two".to_owned(), "three".to_owned(), "three".to_owned()]);
        assert!(mutation.changed && mutation.schedule_write);
        let roles = state.roles_and_holders();
        assert_eq!(
            roles.iter().map(RoleRecord::name).collect::<Vec<_>>(),
            ["two", "three"]
        );
        assert_eq!(roles[0].holders(), ["b"]);
        assert!(roles[1].holders().is_empty());
    }

    #[test]
    fn mutations_keep_array_map_and_array_set_value_at_order() {
        let state = RoleUserState::from_state(
            0,
            RolesState::new(1, None, [RoleRecord::new("z", ["z".to_owned()])]),
            false,
        );
        assert!(state.add_role_name("a").changed);
        assert!(state.add_role_holder("z", "a").changed);
        assert_eq!(
            state
                .roles_and_holders()
                .iter()
                .map(RoleRecord::name)
                .collect::<Vec<_>>(),
            ["a", "z"]
        );
        assert_eq!(state.role_holders("z").unwrap(), ["a", "z"]);
        assert_eq!(state.first_role_holder("z").as_deref(), Some("a"));
    }

    #[test]
    fn bypass_is_runtime_only_and_forces_next_persisted_hash_to_null() {
        let state = fresh();
        assert!(state.set_bypassing_role_qualification(true).schedule_write);
        let snapshot = state.prepare_write().unwrap();
        assert_eq!(snapshot.packages_hash(), None);
        assert_eq!(state.packages_hash().as_deref(), Some("hash"));
        assert!(state.set_bypassing_role_qualification(false).schedule_write);
        assert_eq!(state.prepare_write().unwrap().packages_hash(), Some("hash"));
    }

    #[test]
    fn destroyed_state_rejects_second_destroy_and_never_prepares_or_schedules_writes() {
        let state = fresh();
        state.mark_destroyed().unwrap();
        assert_eq!(
            state.mark_destroyed(),
            Err(RoleUserStateError::AlreadyDestroyed)
        );
        assert!(state.prepare_write().is_none());
        let mutation = state.set_version(9);
        assert!(mutation.changed);
        assert!(!mutation.schedule_write);
    }
}
