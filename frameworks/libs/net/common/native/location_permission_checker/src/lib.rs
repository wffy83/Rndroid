// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 `LocationPermissionChecker` constructor in its original frameworks/libs/net owner.
//! The later location-mode/permission result is reached only when a caller's capabilities carry
//! location-sensitive data; no CS-local AppOps or permission cache is substituted for it.

use native_context_sdk::{
    Error as NativeAppOpsConstructionError, Context as NativeApplicationContext,
    AppOpsManager as NativeContextAppOpsManager,
};

/// The original Context and its one cached AppOpsManager result. A nullable result remains
/// nullable, as the Java constructor stores whatever `getSystemService` returned.
#[allow(dead_code)] // Permission methods are paired with reached sensitive-capability consumers.
pub struct LocationPermissionChecker {
    context: NativeApplicationContext,
    app_ops_manager: Option<NativeContextAppOpsManager>,
}

impl LocationPermissionChecker {
    /// API-34 satisfies the original `SDK_INT >= R` guard before obtaining AppOps from this
    /// Context. Constructor failure is not converted into a permission-denied result.
    pub fn new(context: NativeApplicationContext) -> Result<Self, NativeAppOpsConstructionError> {
        let app_ops_manager = context.appops_manager()?;
        Ok(Self {
            context,
            app_ops_manager,
        })
    }
}
