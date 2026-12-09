// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PermissionController's C SDK entry to the one PackageItemInfo policy owner.

extern "C" {
    fn native_package_item_info_force_safe_labels();
}

/// Applies the original process-wide, irreversible safe-label policy switch.
pub fn force_safe_labels() {
    unsafe { native_package_item_info_force_safe_labels() };
}
