// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! RoleService's narrow process-local projection of the AppOps owner.
//!
//! Android 14 RoleService uses `AppOpsManager.checkPackage` only to prove that a caller-supplied
//! package belongs to the supplied UID.  AppOps retains the authority, visibility policy, special
//! UID handling, and Binder-caller semantics; Role receives no mode mutation or generic AppOps
//! surface.

use super::{AppOpsBinderAuthority, AppOpsBinderCaller};
use std::sync::Arc;

const MODE_ALLOWED: i32 = 0;

/// The sole AppOps operation exposed to the in-process RoleService owner.
#[derive(Clone)]
pub struct RoleServiceAppOpsSource {
    authority: Arc<AppOpsBinderAuthority>,
}

impl RoleServiceAppOpsSource {
    /// Creates the Role projection from AppOps' already-restored production authority.
    pub fn new(authority: Arc<AppOpsBinderAuthority>) -> Self {
        Self { authority }
    }

    /// Applies API-34 `AppOpsManager.checkPackage` with the original Role Binder caller.
    pub fn package_belongs_to_uid(
        &self,
        calling_uid: u32,
        calling_pid: i32,
        service_pid: i32,
        package_uid: u32,
        package_name: &str,
    ) -> Result<bool, String> {
        self.authority
            .check_package(
                AppOpsBinderCaller {
                    uid: calling_uid,
                    pid: calling_pid,
                    service_pid,
                },
                package_uid,
                package_name,
            )
            .map(|mode| mode == MODE_ALLOWED)
            .map_err(|error| error.to_string())
    }
}
