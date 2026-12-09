// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 PermissionController runtime-permission backup and staged-restore authority.
//!
//! `BackupHelper` owns the wire XML, delayed-restore file, certificate-compatibility decision,
//! split-permission expansion, foreground-before-background order, and process-wide serialization.
//! Package, Permission, and AppOps remain separate authorities and are consumed through the narrow
//! live contracts below. This module deliberately contains no package or permission registry.

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{Cursor, ErrorKind, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use xml::attribute::OwnedAttribute;
use xml::reader::{EventReader, XmlEvent as ReadEvent};
use xml::writer::{EmitterConfig, XmlEvent as WriteEvent};

// Android 14's BackupHelper still writes Q through its BuildCompat compatibility branch.
const PLATFORM_VERSION: i32 = 29;
const RUNTIME_PERMISSION_MIN_TARGET_SDK: i32 = 23;
const TAG_BACKUP: &str = "perm-grant-backup";
const TAG_GRANTS: &str = "rt-grants";
const TAG_GRANT: &str = "grant";
const TAG_PERMISSION: &str = "perm";
const TAG_SIGNING: &str = "sign";
const TAG_CURRENT_CERTIFICATE: &str = "curr-cert";
const TAG_PAST_CERTIFICATE: &str = "past-cert";

/// `PackageManager.FLAG_PERMISSION_USER_SET`.
const FLAG_USER_SET: u32 = 1 << 0;
/// `PackageManager.FLAG_PERMISSION_USER_FIXED`.
const FLAG_USER_FIXED: u32 = 1 << 1;
/// `PackageManager.FLAG_PERMISSION_POLICY_FIXED`.
const FLAG_POLICY_FIXED: u32 = 1 << 2;
/// `PackageManager.FLAG_PERMISSION_SYSTEM_FIXED`.
const FLAG_SYSTEM_FIXED: u32 = 1 << 4;
/// `PackageManager.FLAG_PERMISSION_GRANTED_BY_DEFAULT`.
const FLAG_GRANTED_BY_DEFAULT: u32 = 1 << 5;
/// `PackageManager.FLAG_PERMISSION_REVIEW_REQUIRED`.
const FLAG_REVIEW_REQUIRED: u32 = 1 << 6;

/// Package-owned immutable facts for one installed package in PackageManager iteration order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RuntimePermissionBackupPackage {
    /// Package name.
    pub package_name: String,
    /// Full Android UID for the requested user.
    pub uid: u32,
    /// Manifest target SDK.
    pub target_sdk_version: i32,
    /// Whether `ApplicationInfo.FLAG_SYSTEM` is set.
    pub system: bool,
    /// Whether `PackageInfo.signingInfo` is non-null.
    pub signing_info_present: bool,
    /// Requested permissions in manifest order.
    pub requested_permissions: Vec<String>,
    /// SHA-256 certificate digests already computed by Package's signing authority.
    pub current_certificate_digests: Vec<Vec<u8>>,
    /// Oldest-to-current certificate-history digests from Package's signing authority.
    pub past_certificate_digests: Vec<Vec<u8>>,
}

impl RuntimePermissionBackupPackage {
    fn validate(&self, user_id: u32) -> Result<(), RuntimePermissionBackupError> {
        if self.package_name.is_empty() {
            return Err(invalid("Package returned an empty package name"));
        }
        if self.uid / 100_000 != user_id {
            return Err(invalid(format!(
                "Package {} UID {} does not belong to Android user {user_id}",
                self.package_name, self.uid
            )));
        }
        if self.current_certificate_digests.iter().any(Vec::is_empty)
            || self.past_certificate_digests.iter().any(Vec::is_empty)
        {
            return Err(invalid(format!(
                "Package {} returned an empty signing digest",
                self.package_name
            )));
        }
        Ok(())
    }
}

/// One live Permission/AppOps state used by API-34 `AppPermissions` backup policy.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RuntimePermissionBackupPermission {
    /// Permission name.
    pub permission_name: String,
    /// Stable foreground group name.
    pub group_name: String,
    /// Whether this permission belongs to the linked background subgroup.
    pub background: bool,
    /// Raw Permission grant.
    pub granted: bool,
    /// Raw Permission flags.
    pub flags: u32,
    /// Whether API-34 `Permission.affectsAppOp()` applies to this permission.
    pub affects_app_op: bool,
    /// Exact API-34 `Permission.isAppOpAllowed()` predicate, including linked-background
    /// foreground raw-mode handling.
    pub app_op_allowed: bool,
}

impl RuntimePermissionBackupPermission {
    fn granted_including_app_op(&self) -> bool {
        self.granted && (!self.affects_app_op || self.app_op_allowed)
    }
}

/// API-34 split-permission compatibility rule.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RuntimePermissionBackupSplit {
    /// Old permission name.
    pub split_permission: String,
    /// SDK at which the split took effect.
    pub target_sdk: i32,
    /// Newly introduced permission names in platform order.
    pub new_permissions: Vec<String>,
}

/// One PermissionController-owned restore operation applied through real Permission/AppOps owners.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RuntimePermissionRestoreMutation {
    /// Permission name.
    pub permission_name: String,
    /// Group used for fixed and final granted-group semantics.
    pub group_name: String,
    /// Background subgroup marker; false batches are applied first.
    pub background: bool,
    /// Live grant observed immediately before this restore.
    pub expected_granted: bool,
    /// Live flags observed immediately before this restore.
    pub expected_flags: u32,
    /// Backup grant value.
    pub granted: bool,
    /// Backup user-set value written after a grant/revoke.
    pub user_set: bool,
    /// Backup user-fixed value supplied to the grant/revoke operation.
    pub user_fixed: bool,
    /// Clears review-required before the fixed-group check.
    pub clear_review_required: bool,
}

/// Package authority consumed by this PermissionController owner.
pub trait RuntimePermissionBackupPackageSource: Send + Sync + 'static {
    /// Returns installed packages in API-34 `getInstalledPackages` order for exactly one user.
    fn installed_packages_for_runtime_permission_backup(
        &self,
        user_id: u32,
    ) -> Result<Vec<RuntimePermissionBackupPackage>, String>;

    /// Requeries one package for initial or delayed restore; absent means not installed.
    fn runtime_permission_backup_package(
        &self,
        user_id: u32,
        package_name: &str,
    ) -> Result<Option<RuntimePermissionBackupPackage>, String>;
}

/// Permission/AppOps authority boundary consumed by `BackupHelper` semantics.
pub trait RuntimePermissionBackupPermissionSource: Send + Sync + 'static {
    /// Returns platform split rules in PermissionManager order.
    fn runtime_permission_backup_splits(&self)
        -> Result<Vec<RuntimePermissionBackupSplit>, String>;

    /// Returns requested Permission states in Package request order with the exact
    /// `AppPermissionGroup` AppOps-allowed predicate.
    fn runtime_permission_backup_snapshot(
        &self,
        user_id: u32,
        package: &RuntimePermissionBackupPackage,
    ) -> Result<Vec<RuntimePermissionBackupPermission>, String>;

    /// Applies one package's foreground-then-background staged plan. Permission owns the stale
    /// check, fixed/user-set policy, final granted-group user-fixed clearing, persistence,
    /// listeners, and UID-kill ordering; it returns AppOps requests for this client to submit.
    fn apply_runtime_permission_restore(
        &self,
        user_id: u32,
        package: &RuntimePermissionBackupPackage,
        mutations: &[RuntimePermissionRestoreMutation],
    ) -> Result<(), String>;
}

/// PermissionController application-private owner of `delayed_restore_permissions.xml`.
pub trait RuntimePermissionStagedBackupStore: Send + Sync + 'static {
    /// Confirms that this application-private store is attached to `user_id` before restore can
    /// touch Package, Permission, or AppOps. A multi-user application host overrides this when
    /// it has a real per-user Context/storage route; the one-user attachment deliberately fails
    /// closed rather than restoring permissions and discovering an unwritable delayed file last.
    fn ensure_staged_runtime_permission_backup_user(&self, user_id: u32) -> Result<(), String>;

    /// Reads the user-scoped file; `None` is the original file-not-found state.
    fn read_staged_runtime_permission_backup(
        &self,
        user_id: u32,
    ) -> Result<Option<Vec<u8>>, String>;

    /// Replaces the user-scoped private file, including with an empty backup document.
    fn replace_staged_runtime_permission_backup(
        &self,
        user_id: u32,
        bytes: &[u8],
    ) -> Result<(), String>;
}

/// Real app-private staged file owned by one user-specific PermissionController process.
///
/// The path is derived once from ActivityThread's Package/Storage-verified application data facts.
/// It does not resolve another user's storage and does not create an alternate persistence format.
pub struct ApplicationPrivateRuntimePermissionStagedBackupStore {
    user_id: u32,
    files_dir: PathBuf,
}

impl ApplicationPrivateRuntimePermissionStagedBackupStore {
    /// Binds the original `delayed_restore_permissions.xml` location to one application user.
    pub fn new(user_id: u32, application_data_dir: PathBuf) -> Result<Self, String> {
        if !application_data_dir.is_absolute() {
            return Err(
                "PermissionController application data directory is not absolute".to_owned(),
            );
        }
        Ok(Self {
            user_id,
            files_dir: application_data_dir.join("files"),
        })
    }

    fn validate_user(&self, user_id: u32) -> Result<(), String> {
        if user_id == self.user_id {
            Ok(())
        } else {
            Err(format!(
                "staged runtime-permission store belongs to user {}, not user {user_id}",
                self.user_id
            ))
        }
    }

    fn path(&self) -> PathBuf {
        self.files_dir.join("delayed_restore_permissions.xml")
    }
}

impl RuntimePermissionStagedBackupStore for ApplicationPrivateRuntimePermissionStagedBackupStore {
    fn ensure_staged_runtime_permission_backup_user(&self, user_id: u32) -> Result<(), String> {
        self.validate_user(user_id)
    }

    fn read_staged_runtime_permission_backup(
        &self,
        user_id: u32,
    ) -> Result<Option<Vec<u8>>, String> {
        self.validate_user(user_id)?;
        match fs::read(self.path()) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(format!("cannot read delayed restore file: {error}")),
        }
    }

    fn replace_staged_runtime_permission_backup(
        &self,
        user_id: u32,
        bytes: &[u8],
    ) -> Result<(), String> {
        self.validate_user(user_id)?;
        fs::create_dir_all(&self.files_dir).map_err(|error| {
            format!("cannot create PermissionController files directory: {error}")
        })?;
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(self.path())
            .map_err(|error| format!("cannot replace delayed restore file: {error}"))?;
        file.write_all(bytes)
            .map_err(|error| format!("cannot write delayed restore file: {error}"))?;
        file.flush()
            .map_err(|error| format!("cannot flush delayed restore file: {error}"))
    }
}

/// Failure from the PermissionController-owned portion of backup or restore.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RuntimePermissionBackupError {
    /// Malformed input or inconsistent owner projection.
    Invalid(String),
    /// A real external authority failed.
    Owner(String),
    /// XML or application-private file operation failed.
    Io(String),
}

impl fmt::Display for RuntimePermissionBackupError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(message) => {
                write!(formatter, "invalid runtime-permission backup: {message}")
            }
            Self::Owner(message) => write!(
                formatter,
                "runtime-permission backup owner failed: {message}"
            ),
            Self::Io(message) => {
                write!(formatter, "runtime-permission backup I/O failed: {message}")
            }
        }
    }
}

impl std::error::Error for RuntimePermissionBackupError {}

// BackupHelper.sLock is static, not a field of each helper or Service instance. In particular,
// an old Binder endpoint may outlive its Service while another instance is constructed.
static STAGED_BACKUP_LOCK: Mutex<()> = Mutex::new(());

/// BackupHelper state; all instances in the PermissionController image share the delayed-file
/// lock, including across Service recreation. No worker or copied owner state is introduced.
pub struct RuntimePermissionBackupAuthority {
    packages: Arc<dyn RuntimePermissionBackupPackageSource>,
    permissions: Arc<dyn RuntimePermissionBackupPermissionSource>,
    staged_store: Arc<dyn RuntimePermissionStagedBackupStore>,
}

impl RuntimePermissionBackupAuthority {
    /// Constructs the owner from live authorities; no state is copied at construction.
    pub fn new(
        packages: Arc<dyn RuntimePermissionBackupPackageSource>,
        permissions: Arc<dyn RuntimePermissionBackupPermissionSource>,
        staged_store: Arc<dyn RuntimePermissionStagedBackupStore>,
    ) -> Self {
        Self {
            packages,
            permissions,
            staged_store,
        }
    }

    /// Implements `BackupHelper.writeState` for one Android user.
    pub fn get_runtime_permission_backup(
        &self,
        user_id: u32,
    ) -> Result<Vec<u8>, RuntimePermissionBackupError> {
        validate_user_id(user_id)?;
        let packages = self
            .packages
            .installed_packages_for_runtime_permission_backup(user_id)
            .map_err(owner)?;
        let mut backup_packages = Vec::new();
        let mut names = BTreeSet::new();
        for package in packages {
            package.validate(user_id)?;
            if !names.insert(package.package_name.clone()) {
                return Err(invalid(format!(
                    "Package returned duplicate installed package {}",
                    package.package_name
                )));
            }
            let permissions = self
                .permissions
                .runtime_permission_backup_snapshot(user_id, &package)
                .map_err(owner)?;
            let states = backup_permission_states(&package, permissions)?;
            if !states.is_empty() {
                backup_packages.push(BackupPackageState::from_live(package, states));
            }
        }
        write_backup(&backup_packages)
    }

    /// Implements `BackupHelper.restoreState`: installed packages are applied, absent packages
    /// replace the delayed file, and incompatible installed packages are discarded.
    pub fn stage_and_apply_runtime_permission_backup(
        &self,
        user_id: u32,
        bytes: &[u8],
    ) -> Result<(), RuntimePermissionBackupError> {
        validate_user_id(user_id)?;
        // This must precede parsing and, crucially, the first live Permission/AppOps mutation.
        // The current application host has only one verified app-private storage attachment;
        // D05 supplies a real multi-user attachment before cross-user staged restore can publish.
        self.staged_store
            .ensure_staged_runtime_permission_backup_user(user_id)
            .map_err(io)?;
        let splits = self
            .permissions
            .runtime_permission_backup_splits()
            .map_err(owner)?;
        let parsed = parse_backup(bytes, &splits)?;
        let mut delayed = Vec::new();
        for state in parsed.packages {
            let package = self
                .packages
                .runtime_permission_backup_package(user_id, &state.package_name)
                .map_err(owner)?;
            let Some(package) = package else {
                delayed.push(state);
                continue;
            };
            package.validate(user_id)?;
            if signatures_compatible(&package, state.signing.as_ref()) {
                self.restore_package(user_id, &package, &state)?;
            }
        }
        let delayed_bytes = write_backup(&delayed)?;
        let _guard = lock_unpoisoned(&STAGED_BACKUP_LOCK);
        self.staged_store
            .replace_staged_runtime_permission_backup(user_id, &delayed_bytes)
            .map_err(io)
    }

    /// Implements `BackupHelper.restoreDelayedState`. A missing/malformed staged file reports no
    /// remaining state, while a missing or signature-incompatible requested package remains staged.
    pub fn apply_staged_runtime_permission_backup(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<bool, RuntimePermissionBackupError> {
        validate_user_id(user_id)?;
        self.staged_store
            .ensure_staged_runtime_permission_backup_user(user_id)
            .map_err(io)?;
        let _guard = lock_unpoisoned(&STAGED_BACKUP_LOCK);
        let Some(bytes) = self
            .staged_store
            .read_staged_runtime_permission_backup(user_id)
            .map_err(io)?
        else {
            return Ok(false);
        };
        let splits = self
            .permissions
            .runtime_permission_backup_splits()
            .map_err(owner)?;
        let mut parsed = parse_backup(&bytes, &splits)?;
        // `IPermissionController` requires non-null, not non-empty, package names. Rust AIDL
        // already rejects null; an empty name therefore behaves like Java's failed PackageManager
        // requery and leaves all staged entries in place.
        let package = (!package_name.is_empty())
            .then(|| {
                self.packages
                    .runtime_permission_backup_package(user_id, package_name)
            })
            .transpose()
            .map_err(owner)?
            .flatten();
        if let Some(package) = package {
            package.validate(user_id)?;
            if let Some(index) = parsed.packages.iter().position(|state| {
                state.package_name == package_name
                    && signatures_compatible(&package, state.signing.as_ref())
            }) {
                self.restore_package(user_id, &package, &parsed.packages[index])?;
                parsed.packages.remove(index);
                let remaining = write_backup(&parsed.packages)?;
                self.staged_store
                    .replace_staged_runtime_permission_backup(user_id, &remaining)
                    .map_err(io)?;
            }
        }
        Ok(!parsed.packages.is_empty())
    }

    fn restore_package(
        &self,
        user_id: u32,
        package: &RuntimePermissionBackupPackage,
        backup: &BackupPackageState,
    ) -> Result<(), RuntimePermissionBackupError> {
        let live = self
            .permissions
            .runtime_permission_backup_snapshot(user_id, package)
            .map_err(owner)?;
        let live = validate_permission_snapshot(package, live)?;
        let mut mutations = Vec::new();
        for background in [false, true] {
            for saved in &backup.permissions {
                let Some(current) = live.get(&saved.permission_name) else { continue };
                if current.background != background {
                    continue;
                }
                mutations.push(RuntimePermissionRestoreMutation {
                    permission_name: saved.permission_name.clone(),
                    group_name: current.group_name.clone(),
                    background,
                    expected_granted: current.granted,
                    expected_flags: current.flags,
                    granted: saved.granted,
                    user_set: saved.user_set,
                    user_fixed: saved.user_fixed,
                    clear_review_required: saved.was_reviewed,
                });
            }
        }
        self.permissions
            .apply_runtime_permission_restore(user_id, package, &mutations)
            .map_err(owner)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct BackupDocument {
    packages: Vec<BackupPackageState>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct BackupPackageState {
    package_name: String,
    permissions: Vec<BackupPermissionState>,
    signing: Option<BackupSigningState>,
}

impl BackupPackageState {
    fn from_live(
        package: RuntimePermissionBackupPackage,
        permissions: Vec<BackupPermissionState>,
    ) -> Self {
        let signing = if package.signing_info_present {
            Some(BackupSigningState {
                current: package.current_certificate_digests,
                past: package.past_certificate_digests,
            })
        } else {
            None
        };
        Self {
            package_name: package.package_name,
            permissions,
            signing,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct BackupPermissionState {
    permission_name: String,
    granted: bool,
    user_set: bool,
    user_fixed: bool,
    was_reviewed: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct BackupSigningState {
    current: Vec<Vec<u8>>,
    past: Vec<Vec<u8>>,
}

fn backup_permission_states(
    package: &RuntimePermissionBackupPackage,
    permissions: Vec<RuntimePermissionBackupPermission>,
) -> Result<Vec<BackupPermissionState>, RuntimePermissionBackupError> {
    let live = validate_permission_snapshot(package, permissions)?;
    let mut groups = Vec::<String>::new();
    for requested in &package.requested_permissions {
        if let Some(permission) = live.get(requested) {
            if !groups.contains(&permission.group_name) {
                groups.push(permission.group_name.clone());
            }
        }
    }
    let mut states = Vec::new();
    for group in groups {
        for background in [false, true] {
            for requested in &package.requested_permissions {
                let Some(permission) = live.get(requested) else { continue };
                if permission.group_name != group || permission.background != background {
                    continue;
                }
                if let Some(state) = backup_permission_state(package, permission) {
                    states.push(state);
                }
            }
        }
    }
    Ok(states)
}

fn backup_permission_state(
    package: &RuntimePermissionBackupPackage,
    permission: &RuntimePermissionBackupPermission,
) -> Option<BackupPermissionState> {
    let flags = permission.flags;
    if flags & (FLAG_POLICY_FIXED | FLAG_SYSTEM_FIXED) != 0 {
        return None;
    }
    let user_set = flags & FLAG_USER_SET != 0;
    if !user_set && flags & FLAG_GRANTED_BY_DEFAULT != 0 {
        return None;
    }
    let granted = permission.granted_including_app_op();
    let supports_runtime = package.target_sdk_version >= RUNTIME_PERMISSION_MIN_TARGET_SDK;
    let non_default = if supports_runtime { granted } else { !granted };
    let was_reviewed = !supports_runtime && flags & FLAG_REVIEW_REQUIRED == 0;
    let user_fixed = flags & FLAG_USER_FIXED != 0;
    if non_default || user_set || user_fixed || was_reviewed {
        Some(BackupPermissionState {
            permission_name: permission.permission_name.clone(),
            granted,
            user_set,
            user_fixed,
            was_reviewed,
        })
    } else {
        None
    }
}

fn validate_permission_snapshot(
    package: &RuntimePermissionBackupPackage,
    permissions: Vec<RuntimePermissionBackupPermission>,
) -> Result<BTreeMap<String, RuntimePermissionBackupPermission>, RuntimePermissionBackupError> {
    let requested = package
        .requested_permissions
        .iter()
        .collect::<BTreeSet<_>>();
    let mut result = BTreeMap::new();
    for permission in permissions {
        if permission.permission_name.is_empty() || permission.group_name.is_empty() {
            return Err(invalid(format!(
                "Package {} returned an empty permission/group",
                package.package_name
            )));
        }
        if !permission.affects_app_op && permission.app_op_allowed {
            return Err(invalid(format!(
                "Permission {} for package {} has inconsistent AppOps facts",
                permission.permission_name, package.package_name
            )));
        }
        if !requested.contains(&permission.permission_name) {
            return Err(invalid(format!(
                "Permission returned unrequested permission {} for package {}",
                permission.permission_name, package.package_name
            )));
        }
        if result
            .insert(permission.permission_name.clone(), permission)
            .is_some()
        {
            return Err(invalid(format!(
                "Duplicate permission state for package {}",
                package.package_name
            )));
        }
    }
    Ok(result)
}

fn signatures_compatible(
    installed: &RuntimePermissionBackupPackage,
    backup: Option<&BackupSigningState>,
) -> bool {
    let Some(backup) = backup else { return true };
    if backup.current.is_empty() || installed.current_certificate_digests.is_empty() {
        return false;
    }
    if backup.current.len() != installed.current_certificate_digests.len() {
        return false;
    }
    if installed.system {
        return true;
    }
    if backup.current.len() > 1 {
        return backup
            .current
            .iter()
            .all(|digest| installed.current_certificate_digests.contains(digest))
            && installed
                .current_certificate_digests
                .iter()
                .all(|digest| backup.current.contains(digest));
    }
    let backed = backup.current.first().expect("nonempty checked");
    let restored = installed
        .current_certificate_digests
        .first()
        .expect("nonempty checked");
    backed == restored
        || backup.past.iter().any(|digest| digest == restored)
        || installed
            .past_certificate_digests
            .iter()
            .take(installed.past_certificate_digests.len().saturating_sub(1))
            .any(|digest| digest == backed)
}

fn parse_backup(
    bytes: &[u8],
    splits: &[RuntimePermissionBackupSplit],
) -> Result<BackupDocument, RuntimePermissionBackupError> {
    let parser = EventReader::new(Cursor::new(bytes));
    let mut platform_version = 28;
    let mut packages = Vec::new();
    let mut current_package: Option<BackupPackageState> = None;
    let mut current_signing: Option<BackupSigningState> = None;
    let mut saw_root = false;
    let mut saw_grants = false;
    let mut ignored_depth = 0_u32;
    for event in parser {
        match event.map_err(|error| invalid(error.to_string()))? {
            ReadEvent::StartElement { .. } if ignored_depth > 0 => {
                ignored_depth = ignored_depth.saturating_add(1);
            }
            ReadEvent::EndElement { .. } if ignored_depth > 0 => {
                ignored_depth -= 1;
            }
            _ if ignored_depth > 0 => {}
            ReadEvent::StartElement {
                name, attributes, ..
            } => match name.local_name.as_str() {
                TAG_BACKUP if !saw_root => {
                    saw_root = true;
                    platform_version = attribute(&attributes, "version")
                        .and_then(|value| value.parse().ok())
                        .unwrap_or(28);
                }
                TAG_GRANTS if saw_root => saw_grants = true,
                TAG_GRANT if saw_grants && current_package.is_none() => {
                    let package_name = required_attribute(&attributes, "pkg")?;
                    current_package = Some(BackupPackageState {
                        package_name,
                        permissions: Vec::new(),
                        signing: None,
                    });
                }
                TAG_PERMISSION if current_package.is_some() => {
                    let name = required_attribute(&attributes, "name")?;
                    let saved = BackupPermissionState {
                        permission_name: name.clone(),
                        granted: bool_attribute(&attributes, "g"),
                        user_set: bool_attribute(&attributes, "set"),
                        user_fixed: bool_attribute(&attributes, "fixed"),
                        was_reviewed: bool_attribute(&attributes, "was-reviewed"),
                    };
                    let package = current_package.as_mut().expect("checked");
                    package.permissions.push(saved.clone());
                    for split in splits {
                        if platform_version < split.target_sdk && split.split_permission == name {
                            package.permissions.extend(split.new_permissions.iter().map(
                                |new_name| {
                                    let mut expanded = saved.clone();
                                    expanded.permission_name = new_name.clone();
                                    expanded
                                },
                            ));
                        }
                    }
                }
                TAG_SIGNING if current_package.is_some() => {
                    current_signing = Some(BackupSigningState {
                        current: Vec::new(),
                        past: Vec::new(),
                    });
                }
                TAG_CURRENT_CERTIFICATE if current_signing.is_some() => {
                    let digest = decode_digest(&attributes)?;
                    current_signing
                        .as_mut()
                        .expect("checked")
                        .current
                        .push(digest);
                }
                TAG_PAST_CERTIFICATE if current_signing.is_some() => {
                    let digest = decode_digest(&attributes)?;
                    current_signing.as_mut().expect("checked").past.push(digest);
                }
                _ => ignored_depth = 1,
            },
            ReadEvent::EndElement { name } if name.local_name == TAG_SIGNING => {
                if let Some(signing) = current_signing.take() {
                    if let Some(package) = current_package.as_mut() {
                        package.signing = Some(signing);
                    }
                }
            }
            ReadEvent::EndElement { name } if name.local_name == TAG_GRANT => {
                if let Some(package) = current_package.take() {
                    packages.push(package);
                }
            }
            _ => {}
        }
    }
    if !saw_root || !saw_grants {
        return Err(invalid("missing perm-grant-backup/rt-grants"));
    }
    Ok(BackupDocument { packages })
}

fn write_backup(packages: &[BackupPackageState]) -> Result<Vec<u8>, RuntimePermissionBackupError> {
    let mut bytes = Vec::new();
    {
        let mut writer = EmitterConfig::new()
            .normalize_empty_elements(false)
            .create_writer(&mut bytes);
        writer
            .write(
                WriteEvent::start_element(TAG_BACKUP)
                    .attr("version", &PLATFORM_VERSION.to_string()),
            )
            .map_err(|e| io(e.to_string()))?;
        writer
            .write(WriteEvent::start_element(TAG_GRANTS))
            .map_err(|e| io(e.to_string()))?;
        for package in packages {
            if package.permissions.is_empty() {
                continue;
            }
            writer
                .write(WriteEvent::start_element(TAG_GRANT).attr("pkg", &package.package_name))
                .map_err(|e| io(e.to_string()))?;
            for permission in &package.permissions {
                let mut event = WriteEvent::start_element(TAG_PERMISSION)
                    .attr("name", &permission.permission_name);
                if permission.granted {
                    event = event.attr("g", "true");
                }
                if permission.user_set {
                    event = event.attr("set", "true");
                }
                if permission.user_fixed {
                    event = event.attr("fixed", "true");
                }
                if permission.was_reviewed {
                    event = event.attr("was-reviewed", "true");
                }
                writer.write(event).map_err(|e| io(e.to_string()))?;
                writer
                    .write(WriteEvent::end_element())
                    .map_err(|e| io(e.to_string()))?;
            }
            if let Some(signing) = &package.signing {
                writer
                    .write(WriteEvent::start_element(TAG_SIGNING))
                    .map_err(|e| io(e.to_string()))?;
                for digest in &signing.current {
                    let encoded = STANDARD.encode(digest);
                    writer
                        .write(
                            WriteEvent::start_element(TAG_CURRENT_CERTIFICATE)
                                .attr("digest", &encoded),
                        )
                        .map_err(|e| io(e.to_string()))?;
                    writer
                        .write(WriteEvent::end_element())
                        .map_err(|e| io(e.to_string()))?;
                }
                for digest in &signing.past {
                    let encoded = STANDARD.encode(digest);
                    writer
                        .write(
                            WriteEvent::start_element(TAG_PAST_CERTIFICATE)
                                .attr("digest", &encoded),
                        )
                        .map_err(|e| io(e.to_string()))?;
                    writer
                        .write(WriteEvent::end_element())
                        .map_err(|e| io(e.to_string()))?;
                }
                writer
                    .write(WriteEvent::end_element())
                    .map_err(|e| io(e.to_string()))?;
            }
            writer
                .write(WriteEvent::end_element())
                .map_err(|e| io(e.to_string()))?;
        }
        writer
            .write(WriteEvent::end_element())
            .map_err(|e| io(e.to_string()))?;
        writer
            .write(WriteEvent::end_element())
            .map_err(|e| io(e.to_string()))?;
    }
    Ok(bytes)
}

fn attribute<'a>(attributes: &'a [OwnedAttribute], name: &str) -> Option<&'a str> {
    attributes
        .iter()
        .find(|attribute| attribute.name.local_name == name)
        .map(|attribute| attribute.value.as_str())
}

fn required_attribute(
    attributes: &[OwnedAttribute],
    name: &str,
) -> Result<String, RuntimePermissionBackupError> {
    attribute(attributes, name)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| invalid(format!("missing {name} attribute")))
}

fn bool_attribute(attributes: &[OwnedAttribute], name: &str) -> bool {
    attribute(attributes, name) == Some("true")
}

fn decode_digest(attributes: &[OwnedAttribute]) -> Result<Vec<u8>, RuntimePermissionBackupError> {
    let encoded = required_attribute(attributes, "digest")?;
    let decoded = STANDARD
        .decode(encoded)
        .map_err(|error| invalid(format!("invalid certificate digest: {error}")))?;
    if decoded.is_empty() {
        return Err(invalid("empty certificate digest"));
    }
    Ok(decoded)
}

fn validate_user_id(user_id: u32) -> Result<(), RuntimePermissionBackupError> {
    if user_id > i32::MAX as u32 {
        Err(invalid(format!(
            "Android user ID {user_id} exceeds Binder range"
        )))
    } else {
        Ok(())
    }
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn invalid(message: impl Into<String>) -> RuntimePermissionBackupError {
    RuntimePermissionBackupError::Invalid(message.into())
}

fn owner(message: impl Into<String>) -> RuntimePermissionBackupError {
    RuntimePermissionBackupError::Owner(message.into())
}

fn io(message: impl Into<String>) -> RuntimePermissionBackupError {
    RuntimePermissionBackupError::Io(message.into())
}
