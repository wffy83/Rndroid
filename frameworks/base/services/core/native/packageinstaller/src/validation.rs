// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PackageInstallerSession's API-34 commit validation on its sole owner Handler.
//!
//! This module intentionally has no worker, registry, or mutable session copy. It consumes the
//! immutable session-set handoff while `SessionRecord::work_in_flight` keeps every D05 lease live,
//! and returns facts only through `NativePackageInstallerAuthority::complete_validation`.

use super::state::{
    CommitValidation, PackageInstallerEnvironment, PackageInstallerPackageSnapshot,
    PackageInstallerPackageSnapshotReceipt, SessionInstallWork, SessionSetWork, INSTALL_APEX,
    INSTALL_FAILED_INTERNAL_ERROR, INSTALL_FAILED_PACKAGE_CHANGED, INVALID_SESSION_ID,
    MODE_INHERIT_EXISTING,
};
use super::storage::{
    PackageInstallerStorage, PackageInstallerValidationFile, PackageInstallerValidationStorageError,
};
use std::collections::BTreeSet;
use std::fmt;

const INSTALL_FAILED_INVALID_APK: i32 = -2;
const SYSTEM_UID: i32 = 1_000;

/// Typed fail-closed result from PackageInstallerSession validation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PackageInstallerSessionValidationError {
    InvalidSessionSet(String),
    ValidationStage {
        session_id: i32,
        source: PackageInstallerValidationStorageError,
    },
    InvalidStageContents {
        session_id: i32,
        message: String,
    },
    /// PI's current APK-lite bridge returns only package name. API 34 also requires split name,
    /// version/version-major, targetSdk, manifest flags and verified signer/lineage facts.
    ApkLiteFactsUnavailable {
        session_id: i32,
    },
    /// Package has not yet supplied the generation-bound installed PackageLite/signing facts.
    InstalledValidationFactsUnavailable {
        session_id: i32,
        message: String,
    },
    /// API-34 inherit mode requires an installed application for this exact user.
    MissingExistingPackage {
        session_id: i32,
        package_name: String,
    },
    /// The Package facts did not belong to, or outlived, the snapshot acquired for validation.
    PackageSnapshotChanged {
        session_id: i32,
        message: String,
    },
    /// APEX validation requires the APEX container manifest/package facts before apexd staging.
    ApexLiteFactsUnavailable {
        session_id: i32,
    },
    /// Reserved for the ordered point after semantic validation. A successful implementation
    /// must read Package, Permission, DPM and PlatformCompat live rather than accepting a copied
    /// decision from Package's install transaction.
    LiveUserActionFactsUnavailable {
        session_id: i32,
        owner: &'static str,
    },
}

impl PackageInstallerSessionValidationError {
    pub fn install_error_code(&self) -> i32 {
        match self {
            Self::InvalidStageContents { .. } => INSTALL_FAILED_INVALID_APK,
            Self::MissingExistingPackage { .. } => INSTALL_FAILED_INVALID_APK,
            Self::ValidationStage {
                source:
                    PackageInstallerValidationStorageError::InvalidName
                    | PackageInstallerValidationStorageError::NotFound,
                ..
            } => INSTALL_FAILED_INVALID_APK,
            Self::ValidationStage {
                source: PackageInstallerValidationStorageError::StaleCapability,
                ..
            } => INSTALL_FAILED_PACKAGE_CHANGED,
            Self::InvalidSessionSet(_)
            | Self::ValidationStage { .. }
            | Self::ApkLiteFactsUnavailable { .. }
            | Self::InstalledValidationFactsUnavailable { .. }
            | Self::ApexLiteFactsUnavailable { .. }
            | Self::LiveUserActionFactsUnavailable { .. } => INSTALL_FAILED_INTERNAL_ERROR,
            Self::PackageSnapshotChanged { .. } => INSTALL_FAILED_PACKAGE_CHANGED,
        }
    }

    pub(crate) fn into_legacy_failure(self) -> (i32, String) {
        (self.install_error_code(), self.to_string())
    }
}

impl fmt::Display for PackageInstallerSessionValidationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSessionSet(message) => {
                write!(formatter, "invalid PackageInstaller validation set: {message}")
            }
            Self::ValidationStage { session_id, source } => {
                write!(formatter, "session {session_id} validation stage: {source}")
            }
            Self::InvalidStageContents {
                session_id,
                message,
            } => write!(formatter, "session {session_id} has invalid stage contents: {message}"),
            Self::ApkLiteFactsUnavailable { session_id } => write!(
                formatter,
                "session {session_id} requires PackageInstaller-owned APK-lite split/version/targetSdk/signing facts"
            ),
            Self::InstalledValidationFactsUnavailable {
                session_id,
                message,
            } => write!(
                formatter,
                "session {session_id} requires Package installed-validation facts: {message}"
            ),
            Self::MissingExistingPackage {
                session_id,
                package_name,
            } => write!(
                formatter,
                "session {session_id} is missing existing base package {package_name:?}"
            ),
            Self::PackageSnapshotChanged {
                session_id,
                message,
            } => write!(
                formatter,
                "session {session_id} Package snapshot changed during inherit validation: {message}"
            ),
            Self::ApexLiteFactsUnavailable { session_id } => write!(
                formatter,
                "session {session_id} requires PackageInstaller-owned APEX-lite container facts"
            ),
            Self::LiveUserActionFactsUnavailable { session_id, owner } => write!(
                formatter,
                "session {session_id} requires the live {owner} user-action fact endpoint"
            ),
        }
    }
}

impl std::error::Error for PackageInstallerSessionValidationError {}

/// Runs synchronously on PackageInstaller's existing Handler. It deliberately cannot return a
/// successful validation until the typed parser/APEX inputs above are attached; doing so would
/// skip signing, split and target-SDK checks and manufacture install readiness.
pub(crate) fn validate_session_set(
    environment: &dyn PackageInstallerEnvironment,
    storage: &dyn PackageInstallerStorage,
    sessions: &SessionSetWork,
) -> Result<CommitValidation, PackageInstallerSessionValidationError> {
    validate_atomic_shape(sessions)?;
    let package_snapshot = sessions
        .sessions
        .iter()
        .any(|session| !session.params.multiPackage && session.params.mode == MODE_INHERIT_EXISTING)
        .then(|| {
            // Commit validation runs on PackageInstaller's owner Handler after the inbound
            // transaction has returned. It is an internal PMS operation, so API-34 Package
            // queries use SYSTEM_UID rather than a stale Binder/work-source identity.
            environment
                .fresh_package_snapshot(SYSTEM_UID)
                .map_err(|message| {
                    PackageInstallerSessionValidationError::InstalledValidationFactsUnavailable {
                        session_id: sessions.root_session_id,
                        message,
                    }
                })
        })
        .transpose()?;
    for session in sessions
        .sessions
        .iter()
        .filter(|session| !session.params.multiPackage)
    {
        if session.params.mode == MODE_INHERIT_EXISTING {
            validate_installed_package_facts(
                environment,
                package_snapshot.as_deref().ok_or_else(|| {
                    PackageInstallerSessionValidationError::InvalidSessionSet(
                        "inherit validation has no Package snapshot".to_owned(),
                    )
                })?,
                session,
            )?;
        }
        validate_leaf_stage(storage, session)?;
    }

    // Keep this final ordered gate live even while the preceding APK/APEX-lite gates stop all
    // current sessions.  Once PI's descriptor-bound parser inputs are complete, committing an
    // install without the live Package/Permission/DPM/PlatformCompat facts would otherwise turn
    // a missing authority into a manufactured silent-install decision.
    Err(
        PackageInstallerSessionValidationError::LiveUserActionFactsUnavailable {
            session_id: sessions.root_session_id,
            owner: "Package/Permission/DevicePolicy/PlatformCompat",
        },
    )
}

fn validate_installed_package_facts(
    environment: &dyn PackageInstallerEnvironment,
    snapshot: &dyn PackageInstallerPackageSnapshot,
    session: &SessionInstallWork,
) -> Result<(), PackageInstallerSessionValidationError> {
    let package_name = session.params.appPackageName.as_deref().ok_or_else(|| {
        PackageInstallerSessionValidationError::MissingExistingPackage {
            session_id: session.session_id,
            package_name: String::new(),
        }
    })?;
    let receipt = snapshot.receipt();
    let facts = snapshot
        .installed_package_validation(package_name, session.user_id)
        .map_err(|message| {
            PackageInstallerSessionValidationError::InstalledValidationFactsUnavailable {
                session_id: session.session_id,
                message,
            }
        })?
        .ok_or_else(
            || PackageInstallerSessionValidationError::MissingExistingPackage {
                session_id: session.session_id,
                package_name: package_name.to_owned(),
            },
        )?;
    if facts.snapshot() != receipt {
        return Err(
            PackageInstallerSessionValidationError::PackageSnapshotChanged {
                session_id: session.session_id,
                message: format!(
                    "facts generation {} does not match acquired generation {}",
                    facts.snapshot().generation(),
                    receipt.generation()
                ),
            },
        );
    }
    let installed = facts.package_lite();
    if installed.package_name != package_name {
        return Err(
            PackageInstallerSessionValidationError::PackageSnapshotChanged {
                session_id: session.session_id,
                message: format!(
                    "requested package {package_name:?} resolved to {:?}",
                    installed.package_name
                ),
            },
        );
    }
    ensure_snapshot_current(environment, session.session_id, receipt)?;
    // Retain the exact shared-parser SigningDetails shape at this ordered point. Staged signer
    // comparison and D05 inherited-source parsing/materialization remain blocked until Package's
    // real adapter supplies all facts above.
    let _ = facts.signing_details();
    Ok(())
}

fn ensure_snapshot_current(
    environment: &dyn PackageInstallerEnvironment,
    session_id: i32,
    receipt: PackageInstallerPackageSnapshotReceipt,
) -> Result<(), PackageInstallerSessionValidationError> {
    environment
        .ensure_package_snapshot_current(receipt)
        .map_err(
            |message| PackageInstallerSessionValidationError::PackageSnapshotChanged {
                session_id,
                message,
            },
        )
}

fn validate_atomic_shape(
    sessions: &SessionSetWork,
) -> Result<(), PackageInstallerSessionValidationError> {
    let Some(root) = sessions.sessions.first() else {
        return Err(PackageInstallerSessionValidationError::InvalidSessionSet(
            "empty set".to_owned(),
        ));
    };
    if root.session_id != sessions.root_session_id || root.parent_session_id != INVALID_SESSION_ID {
        return Err(PackageInstallerSessionValidationError::InvalidSessionSet(
            "root identity changed".to_owned(),
        ));
    }
    let mut ids = BTreeSet::new();
    if !ids.insert(root.session_id) {
        return Err(PackageInstallerSessionValidationError::InvalidSessionSet(
            "duplicate root".to_owned(),
        ));
    }
    if root.params.multiPackage {
        if root.stage.is_some() || root.stage_lease.is_some() || root.child_session_ids.is_empty() {
            return Err(PackageInstallerSessionValidationError::InvalidSessionSet(
                "multi-package root has a stage or no children".to_owned(),
            ));
        }
        if sessions.sessions.len() != root.child_session_ids.len() + 1 {
            return Err(PackageInstallerSessionValidationError::InvalidSessionSet(
                "multi-package child count changed".to_owned(),
            ));
        }
        for (child, expected_id) in sessions.sessions[1..]
            .iter()
            .zip(root.child_session_ids.iter())
        {
            if child.session_id != *expected_id
                || child.parent_session_id != root.session_id
                || child.params.multiPackage
                || !ids.insert(child.session_id)
            {
                return Err(PackageInstallerSessionValidationError::InvalidSessionSet(
                    "multi-package child identity or order changed".to_owned(),
                ));
            }
        }
    } else if sessions.sessions.len() != 1
        || !root.child_session_ids.is_empty()
        || root.stage.is_none()
        || root.stage_lease.is_none()
    {
        return Err(PackageInstallerSessionValidationError::InvalidSessionSet(
            "single-package root shape changed".to_owned(),
        ));
    }
    Ok(())
}

fn validate_leaf_stage(
    storage: &dyn PackageInstallerStorage,
    session: &SessionInstallWork,
) -> Result<(), PackageInstallerSessionValidationError> {
    let lease = session.stage_lease.as_ref().ok_or_else(|| {
        PackageInstallerSessionValidationError::InvalidSessionSet(format!(
            "leaf {} has no stage lease",
            session.session_id
        ))
    })?;
    let mut files = storage
        .enumerate_validation_files(lease)
        .map_err(
            |source| PackageInstallerSessionValidationError::ValidationStage {
                session_id: session.session_id,
                source,
            },
        )?;
    revalidate_stage_files(storage, session.session_id, lease, &mut files)?;

    // `sAddedApkFilter` excludes sidecars and removal markers, but deliberately does not check
    // for an `.apk`/`.apex` suffix.  API 34 derives the canonical name only after parsing the
    // descriptor-bound manifest/container facts.
    let added_count = files
        .iter()
        .filter(|file| super::apk_lite::is_added_apk_candidate(file.name()))
        .count();
    if session.params.installFlags & INSTALL_APEX != 0 {
        if added_count != 1 {
            return Err(
                PackageInstallerSessionValidationError::InvalidStageContents {
                    session_id: session.session_id,
                    message: "APEX session must contain exactly one added package file".to_owned(),
                },
            );
        }
        return Err(
            PackageInstallerSessionValidationError::ApexLiteFactsUnavailable {
                session_id: session.session_id,
            },
        );
    }

    if added_count == 0 {
        let has_removed_split = files
            .iter()
            .any(|file| super::apk_lite::is_removed_split_marker(file.name()));
        let has_app_metadata = files
            .iter()
            .any(|file| super::apk_lite::is_staged_app_metadata(file.name()));
        if !has_removed_split || has_app_metadata {
            return Err(
                PackageInstallerSessionValidationError::InvalidStageContents {
                    session_id: session.session_id,
                    message: "APK session contains no added package or removable split".to_owned(),
                },
            );
        }
        if session.params.mode != MODE_INHERIT_EXISTING {
            return Err(
                PackageInstallerSessionValidationError::InvalidStageContents {
                    session_id: session.session_id,
                    message: "full APK session contains no added base package".to_owned(),
                },
            );
        }
    }
    Err(
        PackageInstallerSessionValidationError::ApkLiteFactsUnavailable {
            session_id: session.session_id,
        },
    )
}

/// Reopens every enumeration result through D05 immediately before PI consumes its name or
/// descriptor.  A stage lease alone cannot prove that a directory entry survived a rename or
/// replacement between enumeration and parser use.
fn revalidate_stage_files(
    storage: &dyn PackageInstallerStorage,
    session_id: i32,
    lease: &super::state::StageLease,
    files: &mut [PackageInstallerValidationFile],
) -> Result<(), PackageInstallerSessionValidationError> {
    for file in files {
        let name = file.name().to_owned();
        let identity = file.identity();
        if file.lease() != lease {
            return Err(PackageInstallerSessionValidationError::InvalidSessionSet(
                format!(
                    "D05 returned a validation file with a foreign lease for session {session_id}"
                ),
            ));
        }
        storage.revalidate_validation_file(file).map_err(|source| {
            PackageInstallerSessionValidationError::ValidationStage { session_id, source }
        })?;
        if file.lease() != lease || file.name() != name || file.identity() != identity {
            return Err(PackageInstallerSessionValidationError::InvalidSessionSet(
                format!(
                    "D05 changed a validation file binding while revalidating session {session_id}"
                ),
            ));
        }
    }
    Ok(())
}
