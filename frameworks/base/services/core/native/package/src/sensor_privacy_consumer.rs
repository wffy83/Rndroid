// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PackageManagerInternal.getPackageUid, shared by its real in-process consumers.
//! This is Computer's internal query, not the public getPackageUid wrapper.
use super::PackageSnapshotAuthority;

impl PackageSnapshotAuthority {
    /// The exact PackageManagerInternal query consumed by SensorPrivacy's observe permission.
    /// Keeps the one live snapshot, original system filter identity and -1 absence result;
    /// does not consult UserManager.exists, update public query flags or enforce cross-user.
    pub fn internal_system_package_uid(&self, package_name: &str) -> binder::Result<i32> {
        self.internal_package_uid(package_name, 0x0010_0000, 0)
    }

    /// ComputerEngine.getPackageUidInternal with the LocalService's SYSTEM_UID identity.
    /// MATCH_KNOWN_PACKAGES includes MATCH_ANY_USER: the fallback consults settings even
    /// without a currently parsed/installed package. It does not search other users.
    pub fn internal_package_uid(
        &self,
        package_name: &str,
        flags: i64,
        user: i32,
    ) -> binder::Result<i32> {
        let computer = self
            .computer_snapshots
            .unfiltered(self)
            .map_err(|e| super::remote_error(&e))?;
        computer.package_uid_internal(Some(package_name), flags, user, 1000)
    }
}
