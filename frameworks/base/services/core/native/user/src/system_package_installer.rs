// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Mechanical `UserSystemPackageInstaller` policy for User-owned Package creation contracts.
//!
//! Package remains the authority that creates package user state.  This module owns only the
//! API-34 SystemConfig/user-type decision that is passed to Package as
//! `userTypeInstallablePackages`.

use super::types::{UserTypeDetails, FLAG_SYSTEM};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

pub const PACKAGE_WHITELIST_MODE_PROP: &str = "persist.debug.user.package_whitelist_mode";
pub const USER_TYPE_PACKAGE_WHITELIST_MODE_DISABLE: i32 = 0x00;
pub const USER_TYPE_PACKAGE_WHITELIST_MODE_ENFORCE: i32 = 0x01;
pub const USER_TYPE_PACKAGE_WHITELIST_MODE_LOG: i32 = 0x02;
pub const USER_TYPE_PACKAGE_WHITELIST_MODE_IMPLICIT_WHITELIST: i32 = 0x04;
pub const USER_TYPE_PACKAGE_WHITELIST_MODE_IMPLICIT_WHITELIST_SYSTEM: i32 = 0x08;
pub const USER_TYPE_PACKAGE_WHITELIST_MODE_IGNORE_OTA: i32 = 0x10;
pub const USER_TYPE_PACKAGE_WHITELIST_MODE_DEVICE_DEFAULT: i32 = -1;

pub const UNINSTALL_REASON_UNKNOWN: i32 = 0;
pub const UNINSTALL_REASON_USER_TYPE: i32 = 1;

/// The SystemConfig package-to-user-type declarations consumed exactly once during construction.
/// Keys are manifest package names; values may contain concrete user-type names or `FULL`,
/// `SYSTEM`, and `PROFILE` base-type aliases.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SystemConfigUserTypePackages {
    pub allowlisted: BTreeMap<String, BTreeSet<String>>,
    pub denylisted: BTreeMap<String, BTreeSet<String>>,
}

/// Package facts supplied by the Package owner while it holds its authoritative package snapshot.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SystemPackage {
    /// Parsed package name used by Package state and returned to `createNewUser`.
    pub package_name: String,
    /// Manifest package name used by SystemConfig allowlist entries.
    pub manifest_package_name: String,
    /// Static overlays are allowlisted by their overlay target's manifest package name.
    pub static_overlay_target: Option<String>,
    pub is_system: bool,
    pub is_apex: bool,
}

/// Per-user Package state needed by the first-boot/OTA reconciliation path.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExistingSystemPackageState {
    pub package: SystemPackage,
    pub installed: bool,
    pub uninstall_reason: i32,
    pub hidden_until_installed: bool,
}

/// One User fact paired with Package's existing per-user package state.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SystemPackageUser {
    pub user_id: i32,
    pub user_type: String,
}

/// A single Package-owned installed/uninstall-reason mutation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SystemPackageInstallChange {
    pub user_id: i32,
    pub package_name: String,
    pub installed: bool,
    pub uninstall_reason: i32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum UserSystemPackageInstallerError {
    TooManyUserTypes(usize),
    UpgradeMissingPreExistingPackages,
    MissingPackageState { user_id: i32, package_name: String },
    PackageQuery(String),
}

impl fmt::Display for UserSystemPackageInstallerError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PackageQuery(error) => formatter.write_str(error),
            Self::TooManyUserTypes(count) => write!(
                formatter,
                "device contains {count} user types; UserSystemPackageInstaller supports at most 64"
            ),
            Self::UpgradeMissingPreExistingPackages => formatter.write_str(
                "an OTA user-package reconciliation requires the pre-existing package set",
            ),
            Self::MissingPackageState {
                user_id,
                package_name,
            } => write!(
                formatter,
                "Package snapshot omitted per-user state for {package_name} on user {user_id}"
            ),
        }
    }
}

impl std::error::Error for UserSystemPackageInstallerError {}

/// User's exact API-34 package allowlist policy.  It has no Package mutation methods: callers
/// pass its result over the existing Package-before-User creation boundary.
#[derive(Clone, Debug)]
pub struct UserSystemPackageInstaller {
    user_types: Vec<String>,
    system_user_types: BTreeSet<String>,
    package_user_type_masks: BTreeMap<String, u64>,
}

impl UserSystemPackageInstaller {
    /// Constructs the original user-type/SystemConfig policy without querying Package state.
    pub fn new(
        user_types: &BTreeMap<String, UserTypeDetails>,
        config: SystemConfigUserTypePackages,
    ) -> Result<Self, UserSystemPackageInstallerError> {
        if user_types.len() > u64::BITS as usize {
            return Err(UserSystemPackageInstallerError::TooManyUserTypes(
                user_types.len(),
            ));
        }
        let sorted_user_types: Vec<String> = user_types.keys().cloned().collect();
        let mut full_mask = 0_u64;
        let mut system_mask = 0_u64;
        let mut profile_mask = 0_u64;
        let mut system_user_types = BTreeSet::new();
        for (index, user_type) in sorted_user_types.iter().enumerate() {
            let details = &user_types[user_type];
            let bit = 1_u64 << index;
            if details.is_full() {
                full_mask |= bit;
            }
            if details.base_flags & FLAG_SYSTEM != 0 {
                system_mask |= bit;
                system_user_types.insert(user_type.clone());
            }
            if details.is_profile() {
                profile_mask |= bit;
            }
        }
        let base_masks = BTreeMap::from([
            ("FULL", full_mask),
            ("SYSTEM", system_mask),
            ("PROFILE", profile_mask),
        ]);

        let user_type_mask = |user_type: &str| {
            sorted_user_types
                .binary_search_by(|candidate| candidate.as_str().cmp(user_type))
                .ok()
                .map(|index| 1_u64 << index)
                .unwrap_or_default()
        };
        let types_mask = |names: &BTreeSet<String>| {
            names.iter().fold(0_u64, |mask, name| {
                mask | base_masks
                    .get(name.as_str())
                    .copied()
                    .unwrap_or_else(|| user_type_mask(name))
            })
        };

        let mut package_user_type_masks = BTreeMap::new();
        for (package_name, user_type_names) in config.allowlisted {
            let mask = types_mask(&user_type_names);
            if mask != 0 {
                package_user_type_masks.insert(package_name, mask);
            }
        }
        for (package_name, user_type_names) in config.denylisted {
            let denied_mask = types_mask(&user_type_names);
            if denied_mask == 0 {
                continue;
            }
            package_user_type_masks
                .entry(package_name)
                .and_modify(|mask| *mask &= !denied_mask)
                .or_insert(0);
        }
        // `android` is mandatory regardless of SystemConfig declarations.
        package_user_type_masks.insert("android".into(), u64::MAX);

        Ok(Self {
            user_types: sorted_user_types,
            system_user_types,
            package_user_type_masks,
        })
    }

    /// Resolves `persist.debug.user.package_whitelist_mode` exactly once at the construction
    /// boundary.  A caller must pass the resolved value below rather than carry a live system
    /// property read into Package's creation transaction.
    pub fn resolve_whitelist_mode(runtime_value: i32, device_default: i32) -> i32 {
        if runtime_value == USER_TYPE_PACKAGE_WHITELIST_MODE_DEVICE_DEFAULT {
            device_default
        } else {
            runtime_value
        }
    }

    /// `getInstallablePackagesForUserType`: `None` has the exact nullable-Package meaning of
    /// installing all system packages.  A non-null set contains Package package names, not
    /// manifest names, and includes APEX packages independently of the allowlist.
    /// Query the current Package owner only after the enforce-mode short circuit; never retain
    /// the returned records in this user-type policy.
    pub fn installable_packages_for_user_type(
        &self,
        user_type: &str,
        whitelist_mode: i32,
        system_packages: impl FnOnce() -> Result<Vec<SystemPackage>, String>,
    ) -> Result<Option<BTreeSet<String>>, String> {
        if !is_enforce_mode(whitelist_mode) {
            return Ok(None);
        }
        let user_type_mask = self.user_type_mask(user_type);
        let implicitly_whitelist = is_implicit_whitelist_mode(whitelist_mode)
            || (is_implicit_whitelist_system_mode(whitelist_mode)
                && self.system_user_types.contains(user_type));
        let mut installable = BTreeSet::new();
        for package in system_packages()?
            .into_iter()
            .filter(|package| package.is_system)
        {
            let allowlist_key = package
                .static_overlay_target
                .as_deref()
                .unwrap_or(&package.manifest_package_name);
            let explicitly_allowed = self
                .package_user_type_masks
                .get(allowlist_key)
                .map(|mask| mask & user_type_mask != 0)
                .unwrap_or(false);
            let implicitly_allowed =
                implicitly_whitelist && !self.package_user_type_masks.contains_key(allowlist_key);
            if implicitly_allowed || explicitly_allowed || package.is_apex {
                installable.insert(package.package_name.clone());
            }
        }
        Ok(Some(installable))
    }

    /// Plans API-34's first-boot/OTA package installation reconciliation.  Package owns applying
    /// these mutations atomically; User only calculates the exact user-type result and never
    /// mutates Package state itself.
    #[allow(clippy::too_many_arguments)] // Keep owner facts separate from the live Package query.
    pub fn plan_install_whitelisted_system_packages(
        &self,
        whitelist_mode: i32,
        is_first_boot: bool,
        is_upgrade: bool,
        pre_existing_packages: Option<&BTreeSet<String>>,
        users: &[SystemPackageUser],
        package_states: &BTreeMap<(i32, String), ExistingSystemPackageState>,
        mut system_packages: impl FnMut() -> Result<Vec<SystemPackage>, String>,
    ) -> Result<Option<Vec<SystemPackageInstallChange>>, UserSystemPackageInstallerError> {
        let is_considered_upgrade = is_upgrade && !is_ignore_ota_mode(whitelist_mode);
        if !is_considered_upgrade && !is_first_boot {
            return Ok(None);
        }
        if is_first_boot && !is_enforce_mode(whitelist_mode) {
            return Ok(None);
        }
        let pre_existing_packages = if is_considered_upgrade {
            Some(
                pre_existing_packages
                    .ok_or(UserSystemPackageInstallerError::UpgradeMissingPreExistingPackages)?,
            )
        } else {
            None
        };

        let mut changes = Vec::new();
        for user in users {
            let allowlist =
                self.installable_packages_for_user_type(&user.user_type, whitelist_mode,
                    &mut system_packages).map_err(UserSystemPackageInstallerError::PackageQuery)?;
            // The original second forEachPackageState follows the per-user allowlist query;
            // do not retain a constructor snapshot or reuse the preceding enumeration.
            for package in system_packages().map_err(UserSystemPackageInstallerError::PackageQuery)?
                .into_iter()
                .filter(|package| package.is_system)
            {
                let state = package_states
                    .get(&(user.user_id, package.package_name.clone()))
                    .ok_or_else(|| UserSystemPackageInstallerError::MissingPackageState {
                        user_id: user.user_id,
                        package_name: package.package_name.clone(),
                    })?;
                let install = allowlist
                    .as_ref()
                    .map(|allowlist| allowlist.contains(&package.package_name))
                    .unwrap_or(true)
                    && !state.hidden_until_installed;
                if state.installed == install
                    || !should_change_installation_state(
                        state,
                        install,
                        is_first_boot,
                        is_considered_upgrade,
                        pre_existing_packages,
                    )
                {
                    continue;
                }
                changes.push(SystemPackageInstallChange {
                    user_id: user.user_id,
                    package_name: package.package_name.clone(),
                    installed: install,
                    uninstall_reason: if install {
                        UNINSTALL_REASON_UNKNOWN
                    } else {
                        UNINSTALL_REASON_USER_TYPE
                    },
                });
            }
        }
        Ok(Some(changes))
    }

    pub fn user_types(&self) -> &[String] {
        &self.user_types
    }

    fn user_type_mask(&self, user_type: &str) -> u64 {
        self.user_types
            .binary_search_by(|candidate| candidate.as_str().cmp(user_type))
            .ok()
            .map(|index| 1_u64 << index)
            .unwrap_or_default()
    }
}

fn is_enforce_mode(mode: i32) -> bool {
    mode & USER_TYPE_PACKAGE_WHITELIST_MODE_ENFORCE != 0
}

fn is_implicit_whitelist_mode(mode: i32) -> bool {
    mode & USER_TYPE_PACKAGE_WHITELIST_MODE_IMPLICIT_WHITELIST != 0
}

fn is_implicit_whitelist_system_mode(mode: i32) -> bool {
    mode & USER_TYPE_PACKAGE_WHITELIST_MODE_IMPLICIT_WHITELIST_SYSTEM != 0
}

fn is_ignore_ota_mode(mode: i32) -> bool {
    mode & USER_TYPE_PACKAGE_WHITELIST_MODE_IGNORE_OTA != 0
}

fn should_change_installation_state(
    state: &ExistingSystemPackageState,
    install: bool,
    is_first_boot: bool,
    is_upgrade: bool,
    pre_existing_packages: Option<&BTreeSet<String>>,
) -> bool {
    if install {
        state.uninstall_reason == UNINSTALL_REASON_USER_TYPE
    } else {
        is_first_boot
            || (is_upgrade
                && pre_existing_packages
                    .map(|packages| !packages.contains(&state.package.package_name))
                    .unwrap_or(false))
    }
}
