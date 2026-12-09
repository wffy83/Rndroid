// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Package uninstall reconciliation before Permission/AppData/Keystore and broadcast consumers.
//!
//! Android distinguishes uninstalling one user's package state from removing the global package.
//! This owner-local transaction follows that boundary: it never publishes Package state while
//! external destructive hooks are pending, and it returns the exact scopes those hooks must
//! complete before commit.

use super::features::FeatureRegistry;
use super::install::{
    manifest_private_flags, manifest_public_flags, resolve_persistent_feature, SigningState,
    CERT_CAPABILITY_INSTALLED_DATA, CERT_CAPABILITY_ROLLBACK,
};
use super::manifest::{PackageManifest, PackageManifestRegistry};
use super::package_list::{InstallSource, PackageRecord, PackageRegistry};
use super::settings::{
    PackageDomainSetIdSource, PackageDomainVerificationSettingsFragments, PackageSettingsRegistry,
    PendingPackageSetting, VersionedLibrarySetting,
};
use super::shared_libraries::{
    IncomingLibraryPackage, ProviderSigning, SharedLibraryError, SharedLibraryErrorKind,
    SharedLibraryRegistry,
};
use super::signing::verify_package_signing;
use super::user_state::PackageUserStates;
use std::fmt;
use std::path::{Path, PathBuf};

const FLAG_SYSTEM: u32 = 1;
const PRIVATE_FLAG_PRIVILEGED: u32 = 1 << 3;
const PRIVATE_FLAG_OEM: u32 = 1 << 17;
const PRIVATE_FLAG_VENDOR: u32 = 1 << 18;
const PRIVATE_FLAG_PRODUCT: u32 = 1 << 19;
const PRIVATE_FLAG_SYSTEM_EXT: u32 = 1 << 21;
const PRIVATE_FLAG_ODM: u32 = 1 << 30;

/// Authorized uninstall switches after Binder permission, policy, and user-restriction checks.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RemovalFlags {
    /// Remove the package for every known Android user.
    pub all_users: bool,
    /// Preserve application data. Retained-data packages need a separate active/cached state and
    /// remain fail-closed until that Package state is implemented.
    pub keep_data: bool,
    /// Apply the privileged per-user system-package uninstall semantics.
    pub delete_system_app: bool,
}

/// One caller-authorized package removal request.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RemovalRequest {
    /// Internal Package setting name after renamed/static-library resolution.
    pub package_name: String,
    /// Target Android user when `all_users` is false.
    pub user_id: u32,
    /// Exact installed version precondition; `None` selects the active version.
    pub required_version_code: Option<i64>,
    /// Authorized removal behavior.
    pub flags: RemovalFlags,
}

/// Permission/AppData-derived packages.list fields for a restored system-image package.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RestoredPackageRuntimeInfo {
    /// User-zero credential- or device-protected data directory.
    pub data_dir: String,
    /// Final SELinux `seinfo`, including the restored target SDK.
    pub seinfo: String,
    /// Supplementary GIDs recalculated by the Permission owner.
    pub gids: Vec<u32>,
}

/// Whether the transaction retains global Package identity or removes it completely.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RemovalKind {
    /// Only per-user installed state is cleared.
    UserOnly,
    /// Global setting, manifest, provider registry, and packages.list row are removed.
    Full,
    /// Updated `/data/app` code is removed and the verified system-image package is restored.
    SystemUpdateRollback,
}

/// User scope passed to the external owner hook.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RemovalUserScope {
    /// Exact affected Android users.
    Users(Vec<u32>),
    /// Every current and future user-owned data namespace for the removed appId.
    AllUsers,
}

/// Mandatory destructive hooks which must succeed (or apply AOSP best-effort policy) before the
/// reconciled Package state may be published.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RemovalExternalActions {
    destroy_app_data: Option<RemovalUserScope>,
    clear_keystore: Option<RemovalUserScope>,
    uninstall_permissions: Option<RemovalUserScope>,
    destroy_profiles: bool,
    prepare_restored_app_data: bool,
    remove_code_path_after_broadcast: Option<PathBuf>,
}

impl RemovalExternalActions {
    /// AppData owner deletion scope for CE, DE, and external application data.
    pub fn destroy_app_data(&self) -> Option<&RemovalUserScope> {
        self.destroy_app_data.as_ref()
    }

    /// Keystore namespace deletion scope.
    pub fn clear_keystore(&self) -> Option<&RemovalUserScope> {
        self.clear_keystore.as_ref()
    }

    /// Permission owner uninstall callback scope.
    pub fn uninstall_permissions(&self) -> Option<&RemovalUserScope> {
        self.uninstall_permissions.as_ref()
    }

    /// Whether app profiles must be removed.
    pub fn destroy_profiles(&self) -> bool {
        self.destroy_profiles
    }

    /// Whether a restored system-image package must have its installed users' data verified and
    /// recreated after rollback. Android performs this even when a same-version rollback keeps
    /// existing data so ownership, labels, and the 32-bit native-library link are repaired.
    pub fn prepare_restored_app_data(&self) -> bool {
        self.prepare_restored_app_data
    }

    /// Code path retired only after PackageRemoved consumers have observed the event.
    pub fn remove_code_path_after_broadcast(&self) -> Option<&Path> {
        self.remove_code_path_after_broadcast.as_deref()
    }
}

/// Immutable uninstall result waiting for external hooks and owner-state publication.
#[derive(Clone, Debug)]
pub struct ReconciledRemoval {
    package_name: String,
    app_id: u32,
    kind: RemovalKind,
    affected_users: Vec<u32>,
    app_id_released: bool,
    actions: RemovalExternalActions,
    settings: PackageSettingsRegistry,
    manifests: PackageManifestRegistry,
    user_states: PackageUserStates,
    shared_libraries: SharedLibraryRegistry,
    package_list: PackageRegistry,
}

/// Non-fatal reserve-copy/fs-verity diagnostics for one per-user restrictions commit.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RemovalUserWriteOutcome {
    /// Android user whose restrictions became durable.
    pub user_id: u32,
    /// Reserve-copy failure after the main file committed.
    pub reserve_copy_error: Option<String>,
    /// fs-verity failure after the main/reserve file committed.
    pub integrity_error: Option<String>,
}

/// Durable Package removal commit diagnostics.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RemovalCommitOutcome {
    /// Global packages.xml reserve-copy failure after its main file committed.
    pub settings_reserve_copy_error: Option<String>,
    /// Global packages.xml fs-verity failure after its main/reserve file committed.
    pub settings_integrity_error: Option<String>,
    /// Per-user restriction write diagnostics for changed users.
    pub user_writes: Vec<RemovalUserWriteOutcome>,
}

/// Mutable Package-owned documents participating in one durable removal commit.
///
/// The caller keeps these borrows under Package's install and mutation locks. This helper owns no
/// additional state: it only groups the already-live Package documents so their durable write and
/// in-memory publication cannot drift into separate transactions.
pub struct RemovalFilesystemState<'a> {
    settings: &'a mut PackageSettingsRegistry,
    manifests: &'a mut PackageManifestRegistry,
    user_states: &'a mut PackageUserStates,
    shared_libraries: &'a mut SharedLibraryRegistry,
    package_list: &'a mut PackageRegistry,
}

impl<'a> RemovalFilesystemState<'a> {
    /// Borrows the complete Package-owned state that the reconciled removal may publish.
    pub fn new(
        settings: &'a mut PackageSettingsRegistry,
        manifests: &'a mut PackageManifestRegistry,
        user_states: &'a mut PackageUserStates,
        shared_libraries: &'a mut SharedLibraryRegistry,
        package_list: &'a mut PackageRegistry,
    ) -> Self {
        Self {
            settings,
            manifests,
            user_states,
            shared_libraries,
            package_list,
        }
    }
}

/// One Package outer-settings removal transaction.
///
/// DomainVerification fragments, when present, are only participant bytes for the same
/// `packages.xml` `ResilientAtomicFile` commit. Package still owns the file, recovery ordering,
/// Package documents, and subsequent live-state publication.
pub struct RemovalFilesystemCommit<'a> {
    state: RemovalFilesystemState<'a>,
    system_dir: &'a Path,
    domain_verification_fragments: Option<&'a PackageDomainVerificationSettingsFragments>,
}

impl<'a> RemovalFilesystemCommit<'a> {
    /// Creates a removal commit targeting Package's existing system settings directory.
    pub fn new(state: RemovalFilesystemState<'a>, system_dir: &'a Path) -> Self {
        Self {
            state,
            system_dir,
            domain_verification_fragments: None,
        }
    }

    /// Inserts DomainVerification's already-prepared post-delete sections into this one outer
    /// `packages.xml` commit. The caller must acknowledge its opaque Domain token only after
    /// this function succeeds.
    pub fn with_domain_verification(
        mut self,
        fragments: &'a PackageDomainVerificationSettingsFragments,
    ) -> Self {
        self.domain_verification_fragments = Some(fragments);
        self
    }
}

impl ReconciledRemoval {
    /// Removed internal package name.
    pub fn package_name(&self) -> &str {
        &self.package_name
    }

    /// Package appId before removal.
    pub fn app_id(&self) -> u32 {
        self.app_id
    }

    /// Per-user or complete removal result.
    pub fn kind(&self) -> RemovalKind {
        self.kind
    }

    /// Users whose installed state transitions from true to false.
    pub fn affected_users(&self) -> &[u32] {
        &self.affected_users
    }

    /// Whether no package/shared-user setting retains this appId.
    pub fn app_id_released(&self) -> bool {
        self.app_id_released
    }

    /// Mandatory downstream owner work before commit.
    pub fn external_actions(&self) -> &RemovalExternalActions {
        &self.actions
    }

    /// Reconciled global settings snapshot.
    pub fn settings(&self) -> &PackageSettingsRegistry {
        &self.settings
    }

    /// Reconciled active manifest snapshot.
    pub fn manifests(&self) -> &PackageManifestRegistry {
        &self.manifests
    }

    /// Reconciled per-user restrictions.
    pub fn user_states(&self) -> &PackageUserStates {
        &self.user_states
    }

    /// Reconciled provider/dependency snapshot.
    pub fn shared_libraries(&self) -> &SharedLibraryRegistry {
        &self.shared_libraries
    }

    /// Reconciled native packages.list snapshot.
    pub fn package_list(&self) -> &PackageRegistry {
        &self.package_list
    }
}

/// Stable failure category corresponding to PackageManager delete results or fail-closed owner
/// state checks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RemovalErrorKind {
    /// No active Package setting exists.
    UnknownPackage,
    /// Exact version precondition did not match.
    VersionMismatch,
    /// User owner did not publish the requested user.
    UnknownUser,
    /// Package is already uninstalled for the requested user.
    NotInstalled,
    /// Immutable system package cannot be globally removed.
    SystemPackage,
    /// Updated-system rollback needs the preloaded restore transaction.
    SystemRestoreRequired,
    /// One installed consumer still depends on this SDK/static library provider.
    UsedSharedLibrary,
    /// `DELETE_KEEP_DATA` needs retained-package state not represented by this transaction.
    KeepDataUnsupported,
    /// Preloaded APK manifest or signing verification failed.
    InvalidPackage,
    /// Package filesystem I/O failed.
    Io,
    /// Package settings, manifests, library state, and packages.list disagree.
    InvalidState,
}

/// Package removal failure with stable category and owner diagnostic.
/// - original / member / exact unchecked journal producer / final propagated error holder.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RemovalError {
    kind: RemovalErrorKind,
    message: String,
    original: Option<native_handler_runtime::CallbackFailure>,
    durable: bool,
}

impl RemovalError {
    /// Stable result category.
    pub fn kind(&self) -> RemovalErrorKind {
        self.kind
    }
    /// Same uncaught packages.list producer, retained through removal.
    pub fn original_failure(&self) -> Option<&native_handler_runtime::CallbackFailure> {
        self.original.as_ref()
    }
    /// The outer Package files committed; the caller must retain their live prefix.
    pub fn is_durable_commit(&self) -> bool { self.durable }
    fn journal(error: std::io::Error) -> Self {
        Self { kind: RemovalErrorKind::Io, message: "packages.list failed".to_owned(),
            original: Some(super::package_list::journal_callback_failure(error)), durable: true }
    }
}

impl fmt::Display for RemovalError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "package removal {:?}: {}",
            self.kind, self.message
        )
    }
}

impl std::error::Error for RemovalError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.original.as_ref().map(|error| error as &(dyn std::error::Error + 'static))
    }
}

/// Reconciles an authorized normal uninstall without mutating any published owner snapshot.
/// Permission/AppData/Keystore hooks described by `external_actions` must complete before calling
/// `commit_removal_state`.
pub fn reconcile_removal(
    request: RemovalRequest,
    settings: &PackageSettingsRegistry,
    manifests: &PackageManifestRegistry,
    user_states: &PackageUserStates,
    shared_libraries: &SharedLibraryRegistry,
    package_list: &PackageRegistry,
) -> Result<ReconciledRemoval, RemovalError> {
    if request.flags.keep_data {
        return Err(failure(
            RemovalErrorKind::KeepDataUnsupported,
            "retained-data package state is not implemented",
        ));
    }
    let setting = settings
        .package(&request.package_name)
        .cloned()
        .ok_or_else(|| failure(RemovalErrorKind::UnknownPackage, "package is not installed"))?;
    if request
        .required_version_code
        .map_or(false, |required| required != setting.version_code())
    {
        return Err(failure(
            RemovalErrorKind::VersionMismatch,
            format!(
                "required version {:?} differs from active version {}",
                request.required_version_code,
                setting.version_code()
            ),
        ));
    }
    if manifests.package(&request.package_name).is_none() {
        return Err(failure(
            RemovalErrorKind::InvalidState,
            "active package has no manifest snapshot",
        ));
    }
    if package_list.package(&request.package_name).is_none() {
        return Err(failure(
            RemovalErrorKind::InvalidState,
            "active package has no packages.list row",
        ));
    }

    let known_users = user_states.user_ids().collect::<Vec<_>>();
    if known_users.is_empty() {
        return Err(failure(
            RemovalErrorKind::InvalidState,
            "User owner published no Android users",
        ));
    }
    if !request.flags.all_users && !user_states.contains_user(request.user_id) {
        return Err(failure(
            RemovalErrorKind::UnknownUser,
            format!("unknown Android user {}", request.user_id),
        ));
    }
    let affected_users = if request.flags.all_users {
        known_users
            .iter()
            .copied()
            .filter(|user_id| {
                user_states
                    .state(*user_id, &request.package_name)
                    .map_or(false, |state| state.installed)
            })
            .collect::<Vec<_>>()
    } else if user_states
        .state(request.user_id, &request.package_name)
        .map_or(false, |state| state.installed)
    {
        vec![request.user_id]
    } else {
        return Err(failure(
            RemovalErrorKind::NotInstalled,
            format!(
                "package {:?} is not installed for user {}",
                request.package_name, request.user_id
            ),
        ));
    };
    if affected_users.is_empty() {
        return Err(failure(
            RemovalErrorKind::NotInstalled,
            format!(
                "package {:?} is not installed for any user",
                request.package_name
            ),
        ));
    }

    if setting.is_system() {
        if setting.is_updated_system_app() && !request.flags.delete_system_app {
            return Err(failure(
                RemovalErrorKind::SystemRestoreRequired,
                "updated-system uninstall must restore its disabled preloaded package",
            ));
        }
        if request.flags.all_users || !request.flags.delete_system_app {
            return Err(failure(
                RemovalErrorKind::SystemPackage,
                "immutable system package may only be hidden for one user",
            ));
        }
    }

    // Android refuses removal of an SDK/static provider for every affected user that still has a
    // client. Discard this candidate registry for user-only removal; it is reused for a full
    // removal below.
    let dependency_users = if request.flags.all_users {
        known_users.as_slice()
    } else {
        affected_users.as_slice()
    };
    let affected_registry = shared_libraries
        .reconcile_removal(&request.package_name, |candidate| {
            dependency_users.iter().any(|user_id| {
                user_states
                    .state(*user_id, candidate)
                    .map_or(false, |state| state.installed)
            })
        })
        .map_err(removal_library_error)?;

    let mut next_user_states = user_states.clone();
    for user_id in &affected_users {
        next_user_states
            .registry_mut(*user_id)
            .expect("affected users were validated")
            .mark_uninstalled(&request.package_name)
            .map_err(|error| failure(RemovalErrorKind::InvalidState, error.to_string()))?;
    }

    let full_remove =
        !setting.is_system() && !next_user_states.is_installed_for_any_user(&request.package_name);
    let (kind, next_settings, next_manifests, next_shared_libraries, next_package_list) =
        if full_remove {
            // A final-user removal also checks consumers installed for every other known user.
            let next_shared_libraries = if request.flags.all_users {
                affected_registry
            } else {
                shared_libraries
                    .reconcile_removal(&request.package_name, |candidate| {
                        user_states.is_installed_for_any_user(candidate)
                    })
                    .map_err(removal_library_error)?
            };
            let mut next_settings = settings.clone();
            next_settings
                .remove_package(&request.package_name)
                .ok_or_else(|| {
                    failure(
                        RemovalErrorKind::InvalidState,
                        "package setting disappeared during removal",
                    )
                })?;
            let mut next_manifests = manifests.clone();
            next_manifests
                .remove(&request.package_name)
                .ok_or_else(|| {
                    failure(
                        RemovalErrorKind::InvalidState,
                        "package manifest disappeared during removal",
                    )
                })?;
            for user_id in next_user_states.user_ids().collect::<Vec<_>>() {
                next_user_states
                    .registry_mut(user_id)
                    .expect("known user disappeared")
                    .remove_state(&request.package_name);
            }
            let mut next_package_list = package_list.clone();
            next_package_list
                .remove(&request.package_name)
                .ok_or_else(|| {
                    failure(
                        RemovalErrorKind::InvalidState,
                        "packages.list row disappeared during removal",
                    )
                })?;
            (
                RemovalKind::Full,
                next_settings,
                next_manifests,
                next_shared_libraries,
                next_package_list,
            )
        } else {
            (
                RemovalKind::UserOnly,
                settings.clone(),
                manifests.clone(),
                shared_libraries.clone(),
                package_list.clone(),
            )
        };

    let app_id_released = kind == RemovalKind::Full
        && !next_settings
            .packages()
            .any(|(_, package)| package.app_id() == setting.app_id());
    let scope = if kind == RemovalKind::Full {
        RemovalUserScope::AllUsers
    } else {
        RemovalUserScope::Users(affected_users.clone())
    };
    Ok(ReconciledRemoval {
        package_name: request.package_name,
        app_id: setting.app_id(),
        kind,
        affected_users,
        app_id_released,
        actions: RemovalExternalActions {
            destroy_app_data: Some(scope.clone()),
            clear_keystore: Some(scope.clone()),
            uninstall_permissions: Some(scope),
            destroy_profiles: true,
            prepare_restored_app_data: false,
            remove_code_path_after_broadcast: (kind == RemovalKind::Full)
                .then(|| PathBuf::from(setting.code_path())),
        },
        settings: next_settings,
        manifests: next_manifests,
        user_states: next_user_states,
        shared_libraries: next_shared_libraries,
        package_list: next_package_list,
    })
}

/// Verifies the disabled system-image APK and reconciles removal of its `/data/app` update back to
/// the preloaded package. This is the normal Android "uninstall updates" path and applies to all
/// users even when initiated by one administrator user. `domain_set_ids` is the one live
/// DomainVerification allocator for the restored package's new `domainSetId`; an error aborts
/// before the next Package settings snapshot is built.
#[allow(clippy::too_many_arguments)]
pub fn reconcile_updated_system_removal(
    request: RemovalRequest,
    restored_runtime: RestoredPackageRuntimeInfo,
    features: &FeatureRegistry,
    framework_res_apk: impl AsRef<Path>,
    settings: &PackageSettingsRegistry,
    manifests: &PackageManifestRegistry,
    user_states: &PackageUserStates,
    shared_libraries: &SharedLibraryRegistry,
    package_list: &PackageRegistry,
    domain_set_ids: &dyn PackageDomainSetIdSource,
) -> Result<ReconciledRemoval, RemovalError> {
    let disabled = settings
        .disabled_system_package(&request.package_name)
        .ok_or_else(|| {
            failure(
                RemovalErrorKind::SystemRestoreRequired,
                "updated package has no disabled system setting",
            )
        })?;
    let restored_manifest = PackageManifest::scan(disabled.code_path(), framework_res_apk)
        .map_err(|error| failure(RemovalErrorKind::InvalidPackage, error.to_string()))?;
    let verified = verify_package_signing(Path::new(disabled.code_path()), 34)
        .map_err(|error| failure(RemovalErrorKind::InvalidPackage, error.to_string()))?;
    let restored_signing = SigningState::from_verified(&verified)
        .map_err(|error| failure(RemovalErrorKind::InvalidPackage, error.to_string()))?;
    reconcile_updated_system_removal_from_facts_with_domain_set_ids(
        request,
        restored_runtime,
        restored_manifest,
        restored_signing,
        features,
        settings,
        manifests,
        user_states,
        shared_libraries,
        package_list,
        domain_set_ids,
    )
}

#[allow(clippy::too_many_arguments)]
fn reconcile_updated_system_removal_from_facts_with_domain_set_ids(
    request: RemovalRequest,
    restored_runtime: RestoredPackageRuntimeInfo,
    mut restored_manifest: PackageManifest,
    restored_signing: SigningState,
    features: &FeatureRegistry,
    settings: &PackageSettingsRegistry,
    manifests: &PackageManifestRegistry,
    user_states: &PackageUserStates,
    shared_libraries: &SharedLibraryRegistry,
    package_list: &PackageRegistry,
    domain_set_ids: &dyn PackageDomainSetIdSource,
) -> Result<ReconciledRemoval, RemovalError> {
    if request.flags.keep_data || request.flags.delete_system_app {
        return Err(failure(
            RemovalErrorKind::InvalidState,
            "system-update rollback does not accept keep-data or delete-system-app flags",
        ));
    }
    let active = settings
        .package(&request.package_name)
        .cloned()
        .ok_or_else(|| failure(RemovalErrorKind::UnknownPackage, "package is not installed"))?;
    if !active.is_system() || !active.is_updated_system_app() {
        return Err(failure(
            RemovalErrorKind::SystemRestoreRequired,
            "package is not an updated system application",
        ));
    }
    if request
        .required_version_code
        .map_or(false, |required| required != active.version_code())
    {
        return Err(failure(
            RemovalErrorKind::VersionMismatch,
            format!(
                "required version {:?} differs from active version {}",
                request.required_version_code,
                active.version_code()
            ),
        ));
    }
    let disabled = settings
        .disabled_system_package(&request.package_name)
        .cloned()
        .ok_or_else(|| {
            failure(
                RemovalErrorKind::InvalidState,
                "updated system package has no disabled setting",
            )
        })?;
    if disabled.app_id() != active.app_id()
        || disabled.has_shared_user() != active.has_shared_user()
        || restored_manifest.package_name != request.package_name
        || restored_manifest.version_code != disabled.version_code()
        || restored_manifest.base_apk_path.as_os_str().is_empty()
    {
        return Err(failure(
            RemovalErrorKind::InvalidState,
            "active, disabled, and verified preloaded package identities disagree",
        ));
    }
    let active_manifest = manifests.package(&request.package_name).ok_or_else(|| {
        failure(
            RemovalErrorKind::InvalidState,
            "updated package has no active manifest snapshot",
        )
    })?;
    if active_manifest.version_code != active.version_code() {
        return Err(failure(
            RemovalErrorKind::InvalidState,
            "updated manifest and setting versions disagree",
        ));
    }
    let shared_user_name = if disabled.has_shared_user() {
        Some(
            settings
                .shared_user_name(disabled.app_id())
                .ok_or_else(|| {
                    failure(
                        RemovalErrorKind::InvalidState,
                        "disabled system package has an unresolved shared appId",
                    )
                })?
                .to_owned(),
        )
    } else {
        None
    };
    if restored_manifest.shared_user_id != shared_user_name {
        return Err(failure(
            RemovalErrorKind::InvalidState,
            "preloaded manifest and disabled setting disagree on shared-user ownership",
        ));
    }
    let active_signing = SigningState::from_package(&active);
    if !active_signing.check_capability(&restored_signing, CERT_CAPABILITY_INSTALLED_DATA)
        && !restored_signing.check_capability(&active_signing, CERT_CAPABILITY_ROLLBACK)
    {
        return Err(failure(
            RemovalErrorKind::InvalidPackage,
            "preloaded and updated packages have incompatible signing identities",
        ));
    }

    let known_users = user_states.user_ids().collect::<Vec<_>>();
    if known_users.is_empty() {
        return Err(failure(
            RemovalErrorKind::InvalidState,
            "User owner published no Android users",
        ));
    }
    if !request.flags.all_users && !user_states.contains_user(request.user_id) {
        return Err(failure(
            RemovalErrorKind::UnknownUser,
            format!("unknown Android user {}", request.user_id),
        ));
    }
    let affected_users = known_users
        .iter()
        .copied()
        .filter(|user_id| {
            user_states
                .state(*user_id, &request.package_name)
                .map_or(false, |state| state.installed)
        })
        .collect::<Vec<_>>();
    if affected_users.is_empty()
        || (!request.flags.all_users && !affected_users.contains(&request.user_id))
    {
        return Err(failure(
            RemovalErrorKind::NotInstalled,
            "updated system package is not installed for the requested user",
        ));
    }

    // Match DeletePackageHelper: versioned providers cannot be removed while any user's package
    // consumes them, even if the preloaded package might declare a similarly named provider.
    shared_libraries
        .reconcile_removal(&request.package_name, |candidate| {
            user_states.is_installed_for_any_user(candidate)
        })
        .map_err(removal_library_error)?;

    resolve_persistent_feature(&mut restored_manifest, features);
    let restored_public_flags = FLAG_SYSTEM | manifest_public_flags(&restored_manifest, false);
    let restored_private_flags = manifest_private_flags(&restored_manifest)
        | system_path_private_flags(Path::new(disabled.code_path()));
    let restored_provider_signing = ProviderSigning::new(
        restored_signing.current.clone(),
        restored_signing.past.clone(),
    );
    let pending = PendingPackageSetting {
        name: request.package_name.clone(),
        code_path: disabled.code_path().to_owned(),
        // The disabled-system record is the authoritative preloaded PackageSetting. API-34
        // reconstructs it as internal (normally `None`) rather than copying the removed update.
        volume_uuid: disabled.volume_uuid().map(str::to_owned),
        app_id: disabled.app_id(),
        shared_user_name,
        public_flags: restored_public_flags,
        private_flags: restored_private_flags,
        version_code: restored_manifest.version_code,
        installer_package: None,
        initiating_package: None,
        update_owner_package: None,
        force_queryable_override: false,
        uses_sdk_libraries: restored_manifest
            .uses_sdk_libraries
            .iter()
            .map(|dependency| VersionedLibrarySetting::new(&dependency.name, dependency.version))
            .collect(),
        uses_static_libraries: restored_manifest
            .uses_static_libraries
            .iter()
            .map(|dependency| VersionedLibrarySetting::new(&dependency.name, dependency.version))
            .collect(),
        signing_scheme_version: restored_signing.scheme_version,
        current_signers: restored_signing.current,
        past_signers: restored_signing.past,
        past_signer_flags: restored_signing.past_flags,
        modified_time_millis: disabled.modified_time_millis(),
        legacy_first_install_time_millis: disabled.legacy_first_install_time_millis(),
        update_time_millis: disabled.last_update_time_millis(),
        domain_set_id: domain_set_ids.generate_new_id().map_err(|error| {
            failure(
                RemovalErrorKind::InvalidState,
                format!("allocate DomainVerification domainSetId: {error}"),
            )
        })?,
    };
    let mut next_settings = settings.clone();
    next_settings
        .restore_disabled_system_package(pending)
        .map_err(|error| failure(RemovalErrorKind::InvalidState, error.to_string()))?;

    // Parsing and feature adjustment are complete. Both published Package indices
    // retain this one restored object, as they do for an ordinary install.
    let restored_manifest = std::sync::Arc::new(restored_manifest);
    let mut next_manifests = manifests.clone();
    next_manifests
        .remove(&request.package_name)
        .ok_or_else(|| {
            failure(
                RemovalErrorKind::InvalidState,
                "updated manifest disappeared during rollback",
            )
        })?;
    next_manifests
        .insert(restored_manifest.clone())
        .map_err(|error| failure(RemovalErrorKind::InvalidState, error.to_string()))?;

    let library_batch = shared_libraries
        .reconcile_incoming(&[IncomingLibraryPackage {
            manifest: &restored_manifest,
            signing: restored_provider_signing,
            system: true,
            updated_system: false,
            preloaded: None,
        }])
        .map_err(removal_library_error)?;

    if restored_runtime.data_dir.is_empty() || restored_runtime.seinfo.is_empty() {
        return Err(failure(
            RemovalErrorKind::InvalidState,
            "restored package runtime data_dir and seinfo must be non-empty",
        ));
    }
    let install_source = if restored_private_flags & PRIVATE_FLAG_PRODUCT != 0 {
        InstallSource::Product
    } else {
        InstallSource::System
    };
    let mut next_package_list = package_list.clone();
    next_package_list
        .upsert(PackageRecord {
            name: request.package_name.clone(),
            uid: active.app_id(),
            debuggable: restored_manifest.debuggable,
            data_dir: restored_runtime.data_dir,
            seinfo: restored_runtime.seinfo,
            gids: restored_runtime.gids,
            profileable_from_shell: restored_manifest.profileable_from_shell,
            version_code: restored_manifest.version_code,
            profileable: restored_manifest.profileable,
            install_source,
        })
        .map_err(|error| failure(RemovalErrorKind::InvalidState, error.to_string()))?;

    let clear_data =
        disabled.version_code() < active.version_code() || disabled.app_id() != active.app_id();
    Ok(ReconciledRemoval {
        package_name: request.package_name,
        app_id: active.app_id(),
        kind: RemovalKind::SystemUpdateRollback,
        affected_users,
        app_id_released: false,
        actions: RemovalExternalActions {
            destroy_app_data: clear_data.then_some(RemovalUserScope::AllUsers),
            clear_keystore: clear_data.then_some(RemovalUserScope::AllUsers),
            uninstall_permissions: None,
            destroy_profiles: clear_data,
            prepare_restored_app_data: true,
            remove_code_path_after_broadcast: Some(PathBuf::from(active.code_path())),
        },
        settings: next_settings,
        manifests: next_manifests,
        user_states: user_states.clone(),
        shared_libraries: library_batch.registry,
        package_list: next_package_list,
    })
}

fn system_path_private_flags(path: &Path) -> u32 {
    let mut flags = 0;
    if path.to_string_lossy().contains("/priv-app/") {
        flags |= PRIVATE_FLAG_PRIVILEGED;
    }
    if path.starts_with("/vendor") {
        flags |= PRIVATE_FLAG_VENDOR;
    } else if path.starts_with("/odm") {
        flags |= PRIVATE_FLAG_ODM;
    } else if path.starts_with("/oem") {
        flags |= PRIVATE_FLAG_OEM;
    } else if path.starts_with("/product") {
        flags |= PRIVATE_FLAG_PRODUCT;
    } else if path.starts_with("/system_ext") {
        flags |= PRIVATE_FLAG_SYSTEM_EXT;
    }
    flags
}

/// Publishes an already reconciled removal after all mandatory external hooks have completed.
pub fn commit_removal_state(
    removal: &ReconciledRemoval,
    settings: &mut PackageSettingsRegistry,
    manifests: &mut PackageManifestRegistry,
    user_states: &mut PackageUserStates,
    shared_libraries: &mut SharedLibraryRegistry,
    package_list: &mut PackageRegistry,
) {
    *settings = removal.settings.clone();
    *manifests = removal.manifests.clone();
    *user_states = removal.user_states.clone();
    *shared_libraries = removal.shared_libraries.clone();
    *package_list = removal.package_list.clone();
}

/// Durably commits the reconciled Package documents after external removal hooks complete. Code
/// cleanup remains deferred until PackageRemoved broadcast consumers have observed the removal.
pub fn commit_removal_filesystem(
    removal: &ReconciledRemoval,
    commit: RemovalFilesystemCommit<'_>,
) -> Result<RemovalCommitOutcome, RemovalError> {
    let RemovalFilesystemCommit {
        state:
            RemovalFilesystemState {
                settings,
                manifests,
                user_states,
                shared_libraries,
                package_list,
            },
        system_dir,
        domain_verification_fragments,
    } = commit;
    let changed_users = match removal.kind {
        RemovalKind::UserOnly => removal.affected_users.clone(),
        RemovalKind::Full => removal.user_states.user_ids().collect(),
        RemovalKind::SystemUpdateRollback => Vec::new(),
    };
    let global_changed = removal.kind != RemovalKind::UserOnly;

    // Exercise every serializer before the first resilient-file mutation.
    for user_id in &changed_users {
        let mut serialized = Vec::new();
        removal
            .user_states
            .registry(*user_id)
            .ok_or_else(|| {
                failure(
                    RemovalErrorKind::InvalidState,
                    format!("reconciled state omitted user {user_id}"),
                )
            })?
            .write_abx(&mut serialized)
            .map_err(|error| failure(RemovalErrorKind::InvalidState, error.to_string()))?;
    }
    if global_changed {
        let mut serialized = Vec::new();
        match domain_verification_fragments {
            Some(fragments) => removal
                .settings
                .write_abx_with_domain_verification(&mut serialized, fragments),
            None => removal.settings.write_abx(&mut serialized),
        }
        .map_err(|error| failure(RemovalErrorKind::InvalidState, error.to_string()))?;
        serialized.clear();
        removal
            .package_list
            .write(&mut serialized)
            .map_err(|error| failure(RemovalErrorKind::InvalidState, error.to_string()))?;
    }

    let mut attempted_users = Vec::new();
    let mut user_writes = Vec::new();
    for user_id in &changed_users {
        attempted_users.push(*user_id);
        let outcome = match removal
            .user_states
            .registry(*user_id)
            .expect("changed user was prevalidated")
            .write_resilient(system_dir, *user_id)
        {
            Ok(outcome) => outcome,
            Err(error) => {
                let rollback = restore_user_documents(user_states, &attempted_users, system_dir);
                return Err(failure(
                    RemovalErrorKind::Io,
                    append_rollback(
                        format!("failed to write restrictions for user {user_id}: {error}"),
                        rollback,
                    ),
                ));
            }
        };
        user_writes.push(RemovalUserWriteOutcome {
            user_id: *user_id,
            reserve_copy_error: outcome.reserve_copy_error,
            integrity_error: outcome.integrity_error,
        });
    }

    let mut settings_reserve_copy_error = None;
    let mut settings_integrity_error = None;
    if global_changed {
        let settings_write = match domain_verification_fragments {
            Some(fragments) => removal
                .settings
                .write_resilient_with_domain_verification(system_dir, fragments),
            None => removal.settings.write_resilient(system_dir),
        };
        match settings_write {
            Ok(outcome) => {
                settings_reserve_copy_error = outcome.reserve_copy_error;
                settings_integrity_error = outcome.integrity_error;
            }
            Err(error) => {
                let rollback = restore_user_documents(user_states, &attempted_users, system_dir);
                return Err(failure(
                    RemovalErrorKind::Io,
                    append_rollback(
                        format!("failed to write global package settings: {error}"),
                        rollback,
                    ),
                ));
            }
        }
    }

    commit_removal_state(
        removal,
        settings,
        manifests,
        user_states,
        shared_libraries,
        package_list,
    );
    // Same-owner state follows the already authoritative outer files before
    // propagating a later journal failure. No preceding durable prefix rolls back.
    if global_changed {
        package_list.write_journaled(system_dir).map_err(RemovalError::journal)?;
    }
    Ok(RemovalCommitOutcome {
        settings_reserve_copy_error,
        settings_integrity_error,
        user_writes,
    })
}

fn restore_user_documents(
    previous: &PackageUserStates,
    user_ids: &[u32],
    system_dir: &Path,
) -> Vec<String> {
    let mut failures = Vec::new();
    for user_id in user_ids.iter().rev() {
        let Some(registry) = previous.registry(*user_id) else {
            failures.push(format!("previous state omitted user {user_id}"));
            continue;
        };
        if let Err(error) = registry.write_resilient(system_dir, *user_id) {
            failures.push(format!(
                "failed to restore restrictions for user {user_id}: {error}"
            ));
        }
    }
    failures
}

fn append_rollback(mut message: String, rollback: Vec<String>) -> String {
    if !rollback.is_empty() {
        message.push_str("; rollback failures: ");
        message.push_str(&rollback.join("; "));
    }
    message
}

fn removal_library_error(error: SharedLibraryError) -> RemovalError {
    let kind = if error.kind() == SharedLibraryErrorKind::LibraryInUse {
        RemovalErrorKind::UsedSharedLibrary
    } else {
        RemovalErrorKind::InvalidState
    };
    failure(kind, error.to_string())
}

fn failure(kind: RemovalErrorKind, message: impl Into<String>) -> RemovalError {
    RemovalError {
        kind,
        message: message.into(),
        original: None,
        durable: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(not(target_os = "android"))]
    use super::super::abx::Writer;
    use super::super::manifest::VersionedLibraryDependency;
    use super::super::shared_libraries::{IncomingLibraryPackage, ProviderSigning, SharedLibraryConfig};
    use super::super::user_state::PackageUserStateRegistry;
    use openssl::sha::sha256;
    #[cfg(not(target_os = "android"))]
    use std::fs;
    #[cfg(not(target_os = "android"))]
    use std::sync::atomic::{AtomicU64, Ordering};

    #[cfg(not(target_os = "android"))]
    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

    fn settings(names: &[(&str, u32)]) -> PackageSettingsRegistry {
        let packages = names
            .iter()
            .enumerate()
            .map(|(index, (name, app_id))| {
                format!(
                    "<package name=\"{name}\" codePath=\"/data/app/{name}\" userId=\"{app_id}\" publicFlags=\"0\" privateFlags=\"0\" version=\"1\"><sigs count=\"1\" schemeVersion=\"3\"><cert index=\"{index}\" key=\"{:02x}\"/></sigs></package>",
                    index + 1
                )
            })
            .collect::<String>();
        PackageSettingsRegistry::parse(format!("<packages>{packages}</packages>").as_bytes())
            .unwrap()
    }

    fn manifests(names: &[&str]) -> PackageManifestRegistry {
        let mut manifests = PackageManifestRegistry::default();
        for name in names {
            manifests
                .insert(PackageManifest {
                    package_name: (*name).to_owned(),
                    manifest_package_name: (*name).to_owned(),
                    base_apk_path: PathBuf::from(format!("/data/app/{name}/base.apk")),
                    target_sdk_version: 34,
                    ..PackageManifest::default()
                })
                .unwrap();
        }
        manifests
    }

    fn user_states(ids: &[u32]) -> PackageUserStates {
        let mut users = PackageUserStates::default();
        for id in ids {
            users.insert(*id, PackageUserStateRegistry::default());
        }
        users
    }

    fn package_list(names: &[(&str, u32)]) -> PackageRegistry {
        let rows = names
            .iter()
            .map(|(name, app_id)| {
                format!(
                    "{name} {app_id} 0 /data/user/0/{name} default:targetSdkVersion=34 none 0 1 1 @null\n"
                )
            })
            .collect::<String>();
        PackageRegistry::parse(rows.as_bytes()).unwrap()
    }

    fn request(name: &str, user_id: u32) -> RemovalRequest {
        RemovalRequest {
            package_name: name.to_owned(),
            user_id,
            required_version_code: None,
            flags: RemovalFlags::default(),
        }
    }

    struct TestDomainSetIdSource;

    impl PackageDomainSetIdSource for TestDomainSetIdSource {
        fn generate_new_id(&self) -> Result<String, String> {
            Ok("00000000-0000-4000-8000-000000000007".to_owned())
        }
    }

    #[cfg(not(target_os = "android"))]
    fn temporary_root(label: &str) -> PathBuf {
        let serial = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "native-package-removal-{label}-{}-{serial}",
            std::process::id()
        ));
        fs::create_dir_all(root.join("users/0")).unwrap();
        root
    }

    #[cfg(not(target_os = "android"))]
    fn domain_fragment(root: &str, child: &str) -> Vec<u8> {
        let mut writer = Writer::new(Vec::new()).unwrap();
        writer.start_document().unwrap();
        writer.start_tag(root).unwrap();
        writer.start_tag(child).unwrap();
        writer.end_tag(child).unwrap();
        writer.end_tag(root).unwrap();
        writer.end_document().unwrap();
        writer.into_inner().unwrap()
    }

    #[test]
    fn one_user_uninstall_retains_global_package_until_last_user() {
        let names = [("com.example.app", 10042)];
        let settings = settings(&names);
        let manifests = manifests(&["com.example.app"]);
        let users = user_states(&[0, 10]);
        let libraries = SharedLibraryRegistry::from_config(&SharedLibraryConfig::new(34));
        let packages = package_list(&names);

        let first = reconcile_removal(
            request("com.example.app", 0),
            &settings,
            &manifests,
            &users,
            &libraries,
            &packages,
        )
        .unwrap();
        assert_eq!(first.kind(), RemovalKind::UserOnly);
        assert!(
            !first
                .user_states()
                .state(0, "com.example.app")
                .unwrap()
                .installed
        );
        assert!(
            first
                .user_states()
                .state(10, "com.example.app")
                .unwrap()
                .installed
        );
        assert!(first.settings().package("com.example.app").is_some());
        assert_eq!(
            first.external_actions().destroy_app_data(),
            Some(&RemovalUserScope::Users(vec![0]))
        );

        let last = reconcile_removal(
            request("com.example.app", 10),
            first.settings(),
            first.manifests(),
            first.user_states(),
            first.shared_libraries(),
            first.package_list(),
        )
        .unwrap();
        assert_eq!(last.kind(), RemovalKind::Full);
        assert!(last.settings().package("com.example.app").is_none());
        assert!(last.manifests().package("com.example.app").is_none());
        assert!(last.package_list().package("com.example.app").is_none());
        assert!(last.app_id_released());
        assert_eq!(
            last.external_actions().destroy_app_data(),
            Some(&RemovalUserScope::AllUsers)
        );
        assert_eq!(
            last.external_actions().remove_code_path_after_broadcast(),
            Some(Path::new("/data/app/com.example.app"))
        );
    }

    #[test]
    fn versioned_provider_removal_is_blocked_for_user_with_installed_consumer() {
        let names = [
            ("com.example.provider", 10042),
            ("com.example.consumer", 10043),
        ];
        let settings = settings(&names);
        let mut manifests = manifests(&["com.example.provider", "com.example.consumer"]);
        let certificate = b"provider";
        let mut provider = manifests.package("com.example.provider").unwrap().clone();
        provider.sdk_library_name = Some("com.example.sdk".to_owned());
        provider.sdk_library_version_major = 1;
        let mut consumer = manifests.package("com.example.consumer").unwrap().clone();
        consumer
            .uses_sdk_libraries
            .push(VersionedLibraryDependency {
                name: "com.example.sdk".to_owned(),
                version: 1,
                certificate_digests: vec![sha256(certificate)
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect()],
            });
        manifests.remove("com.example.provider");
        manifests.remove("com.example.consumer");
        manifests.insert(provider.clone()).unwrap();
        manifests.insert(consumer.clone()).unwrap();
        let libraries = SharedLibraryRegistry::from_config(&SharedLibraryConfig::new(34))
            .reconcile_incoming(&[
                IncomingLibraryPackage {
                    manifest: &provider,
                    signing: ProviderSigning::new(vec![certificate.to_vec()], Vec::new()),
                    system: false,
                    updated_system: false,
                    preloaded: None,
                },
                IncomingLibraryPackage {
                    manifest: &consumer,
                    signing: ProviderSigning::new(vec![b"consumer".to_vec()], Vec::new()),
                    system: false,
                    updated_system: false,
                    preloaded: None,
                },
            ])
            .unwrap()
            .registry;
        let error = reconcile_removal(
            request("com.example.provider", 0),
            &settings,
            &manifests,
            &user_states(&[0]),
            &libraries,
            &package_list(&names),
        )
        .unwrap_err();
        assert_eq!(error.kind(), RemovalErrorKind::UsedSharedLibrary);
    }

    #[test]
    fn commit_only_publishes_after_reconciliation() {
        let names = [("com.example.app", 10042)];
        let mut settings = settings(&names);
        let mut manifests = manifests(&["com.example.app"]);
        let mut users = user_states(&[0]);
        let mut libraries = SharedLibraryRegistry::from_config(&SharedLibraryConfig::new(34));
        let mut packages = package_list(&names);
        let removal = reconcile_removal(
            request("com.example.app", 0),
            &settings,
            &manifests,
            &users,
            &libraries,
            &packages,
        )
        .unwrap();
        assert!(settings.package("com.example.app").is_some());
        commit_removal_state(
            &removal,
            &mut settings,
            &mut manifests,
            &mut users,
            &mut libraries,
            &mut packages,
        );
        assert!(settings.package("com.example.app").is_none());
        assert!(packages.package("com.example.app").is_none());
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn filesystem_commit_persists_full_removal_without_deleting_code() {
        let names = [("com.example.app", 10042)];
        let mut settings = settings(&names);
        let mut manifests = manifests(&["com.example.app"]);
        let mut users = user_states(&[0]);
        let mut libraries = SharedLibraryRegistry::from_config(&SharedLibraryConfig::new(34));
        let mut packages = package_list(&names);
        let removal = reconcile_removal(
            request("com.example.app", 0),
            &settings,
            &manifests,
            &users,
            &libraries,
            &packages,
        )
        .unwrap();
        let root = temporary_root("commit");
        let outcome = commit_removal_filesystem(
            &removal,
            RemovalFilesystemCommit::new(
                RemovalFilesystemState::new(
                    &mut settings,
                    &mut manifests,
                    &mut users,
                    &mut libraries,
                    &mut packages,
                ),
                root.as_path(),
            ),
        )
        .unwrap();
        assert!(settings.is_empty());
        assert!(PackageSettingsRegistry::load(root.join("packages.xml"))
            .unwrap()
            .is_empty());
        assert!(
            PackageUserStateRegistry::load(root.join("users/0/package-restrictions.xml"))
                .unwrap()
                .is_empty()
        );
        assert!(PackageRegistry::load(root.join("packages.list"))
            .unwrap()
            .is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn filesystem_commit_keeps_prepared_domain_fragments_in_the_same_outer_write() {
        let names = [("com.example.app", 10042)];
        let mut settings = settings(&names);
        let mut manifests = manifests(&["com.example.app"]);
        let mut users = user_states(&[0]);
        let mut libraries = SharedLibraryRegistry::from_config(&SharedLibraryConfig::new(34));
        let mut packages = package_list(&names);
        let removal = reconcile_removal(
            request("com.example.app", 0),
            &settings,
            &manifests,
            &users,
            &libraries,
            &packages,
        )
        .unwrap();
        let fragments = PackageDomainVerificationSettingsFragments {
            modern: Some(domain_fragment("domain-verifications", "active")),
            legacy: Some(domain_fragment(
                "domain-verifications-legacy",
                "user-states",
            )),
        };
        let root = temporary_root("domain-fragments");

        commit_removal_filesystem(
            &removal,
            RemovalFilesystemCommit::new(
                RemovalFilesystemState::new(
                    &mut settings,
                    &mut manifests,
                    &mut users,
                    &mut libraries,
                    &mut packages,
                ),
                root.as_path(),
            )
            .with_domain_verification(&fragments),
        )
        .unwrap();

        let mut persisted = PackageSettingsRegistry::load(root.join("packages.xml")).unwrap();
        assert!(persisted.is_empty());
        assert_eq!(
            persisted
                .take_domain_verification_settings_fragments()
                .unwrap(),
            fragments
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn filesystem_failure_does_not_publish_reconciled_removal() {
        let names = [("com.example.app", 10042)];
        let mut settings = settings(&names);
        let mut manifests = manifests(&["com.example.app"]);
        let mut users = user_states(&[0]);
        let mut libraries = SharedLibraryRegistry::from_config(&SharedLibraryConfig::new(34));
        let mut packages = package_list(&names);
        let removal = reconcile_removal(
            request("com.example.app", 0),
            &settings,
            &manifests,
            &users,
            &libraries,
            &packages,
        )
        .unwrap();
        let error = commit_removal_filesystem(
            &removal,
            RemovalFilesystemCommit::new(
                RemovalFilesystemState::new(
                    &mut settings,
                    &mut manifests,
                    &mut users,
                    &mut libraries,
                    &mut packages,
                ),
                std::path::Path::new("/proc/native-package-removal-unwritable"),
            ),
        )
        .unwrap_err();
        assert_eq!(error.kind(), RemovalErrorKind::Io);
        assert!(settings.package("com.example.app").is_some());
        assert!(manifests.package("com.example.app").is_some());
        assert!(packages.package("com.example.app").is_some());
    }

    #[test]
    fn updated_system_removal_restores_verified_preload_for_all_users() {
        let settings = PackageSettingsRegistry::parse(
            br#"<packages>
                <package name="com.example.system" codePath="/data/app/com.example.system"
                    userId="10042" publicFlags="129" privateFlags="0" version="9"
                    ft="10" ut="20">
                    <sigs count="1" schemeVersion="3">
                        <cert index="0" key="010203"/>
                    </sigs>
                </package>
                <updated-package name="com.example.system"
                    codePath="/system/priv-app/Example" userId="10042"
                    version="7" ft="10" ut="11"/>
            </packages>"#
                .as_slice(),
        )
        .unwrap();
        let mut manifests = PackageManifestRegistry::default();
        manifests
            .insert(PackageManifest {
                package_name: "com.example.system".to_owned(),
                manifest_package_name: "com.example.system".to_owned(),
                version_code: 9,
                base_apk_path: PathBuf::from("/data/app/com.example.system/base.apk"),
                target_sdk_version: 34,
                has_code: true,
                ..PackageManifest::default()
            })
            .unwrap();
        let restored_manifest = PackageManifest {
            package_name: "com.example.system".to_owned(),
            manifest_package_name: "com.example.system".to_owned(),
            version_code: 7,
            base_apk_path: PathBuf::from("/system/priv-app/Example/Example.apk"),
            target_sdk_version: 34,
            has_code: true,
            ..PackageManifest::default()
        };
        let users = user_states(&[0, 10]);
        let libraries = SharedLibraryRegistry::from_config(&SharedLibraryConfig::new(34));
        let packages = package_list(&[("com.example.system", 10042)]);
        let removal = reconcile_updated_system_removal_from_facts_with_domain_set_ids(
            request("com.example.system", 0),
            RestoredPackageRuntimeInfo {
                data_dir: "/data/user/0/com.example.system".to_owned(),
                seinfo: "platform:targetSdkVersion=34".to_owned(),
                gids: vec![3002],
            },
            restored_manifest,
            SigningState {
                scheme_version: 3,
                current: vec![vec![1, 2, 3]],
                past: Vec::new(),
                past_flags: Vec::new(),
            },
            &FeatureRegistry::default(),
            &settings,
            &manifests,
            &users,
            &libraries,
            &packages,
            &TestDomainSetIdSource,
        )
        .unwrap();

        assert_eq!(removal.kind(), RemovalKind::SystemUpdateRollback);
        assert_eq!(removal.affected_users(), [0, 10]);
        let restored = removal.settings().package("com.example.system").unwrap();
        assert_eq!(restored.code_path(), "/system/priv-app/Example");
        assert_eq!(restored.version_code(), 7);
        assert!(restored.is_system());
        assert!(!restored.is_updated_system_app());
        assert_eq!(removal.settings().disabled_system_package_count(), 0);
        assert_eq!(
            removal
                .manifests()
                .package("com.example.system")
                .unwrap()
                .version_code,
            7
        );
        assert_eq!(
            removal
                .package_list()
                .package("com.example.system")
                .unwrap()
                .install_source,
            InstallSource::System
        );
        assert_eq!(
            removal.external_actions().destroy_app_data(),
            Some(&RemovalUserScope::AllUsers)
        );
        assert!(removal.external_actions().uninstall_permissions().is_none());
        assert!(removal.external_actions().prepare_restored_app_data());
        assert_eq!(
            removal
                .external_actions()
                .remove_code_path_after_broadcast(),
            Some(Path::new("/data/app/com.example.system"))
        );
        assert!(
            removal
                .user_states()
                .state(0, "com.example.system")
                .unwrap()
                .installed
        );
    }

    #[cfg(target_os = "android")]
    #[test]
    fn live_reference_system_package_removal_preflight_is_read_only() {
        let settings = PackageSettingsRegistry::load("/data/system/packages.xml").unwrap();
        let manifests = PackageManifestRegistry::scan_settings(
            &settings,
            "/system/framework/framework-res.apk",
        )
        .unwrap();
        let config = super::super::shared_libraries::SharedLibraryConfigLoad::read_android_device()
            .unwrap()
            .config;
        let libraries = SharedLibraryRegistry::from_config(&config).with_installed(
            &settings,
            &manifests,
            &PackageManifestRegistry::default(),
            &manifests.packages().map(|(name, _)| name.to_owned()).collect::<Vec<_>>(),
        )
        .unwrap();
        let mut users = PackageUserStates::default();
        users.insert(
            0,
            PackageUserStateRegistry::load("/data/system/users/0/package-restrictions.xml")
                .unwrap(),
        );
        let packages = PackageRegistry::load("/data/system/packages.list").unwrap();
        let mut removal_request = request("com.android.launcher3", 0);
        removal_request.flags.delete_system_app = true;
        let removal = reconcile_removal(
            removal_request,
            &settings,
            &manifests,
            &users,
            &libraries,
            &packages,
        )
        .unwrap();
        assert_eq!(removal.kind(), RemovalKind::UserOnly);
        assert!(
            !removal
                .user_states()
                .state(0, "com.android.launcher3")
                .unwrap()
                .installed
        );
        assert!(users.state(0, "com.android.launcher3").unwrap().installed);
        assert!(settings.package("com.android.launcher3").is_some());
    }
}
