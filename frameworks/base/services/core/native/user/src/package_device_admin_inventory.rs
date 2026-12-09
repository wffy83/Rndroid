// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Narrow User-owned inventory contract for Package's device-admin deletion preflight.
//!
//! The concrete implementation remains in the User service crate because only that authority
//! can decide whether its publication phase is ready.  Consumers receive no registry, listener,
//! lifecycle, or mutable User capability.

#![allow(missing_docs)]

#[cfg(not(native_services_image))]
extern crate self as native_user_package_device_admin_inventory;

/// Exact API-34 `UserManagerInternal.getUserIds()` projection used by
/// `PackageManagerService.isPackageDeviceAdmin(package, USER_ALL)`.
///
/// Each call must read User's current `mUserIds`-equivalent projection.  It excludes partial and
/// pre-created records, deliberately does not add `mRemovingUserIds`/`excludeDying`, and returns
/// strictly ascending, duplicate-free Android user IDs.  An unavailable authority, a failed
/// registry read, or an invalid projection is an error; callers must fail closed rather than
/// interpreting it as an empty inventory.
pub trait UserPackageDeviceAdminInventory: Send + Sync + 'static {
    fn get_user_ids(&self) -> Result<Vec<i32>, String>;
}
