// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native Framework/system-app client for BackgroundInstallControlService.
//!
//! The client is handed the one Binder by its real Context/ServiceManager owner.  It does not
//! create a second BIC service, cache a local membership copy, perform a fallback lookup, or
//! replay calls after Binder death.  A dead remote endpoint remains the ordinary Binder error.

#![allow(missing_docs)]

use binder::Strong;
use native_background_install_control_aidl::aidl::com::android::server::pm::nativebackgroundinstall::INativeBackgroundInstallControl::INativeBackgroundInstallControl;

#[derive(Clone)]
pub struct NativeBackgroundInstallControlClient {
    service: Strong<dyn INativeBackgroundInstallControl>,
}

impl NativeBackgroundInstallControlClient {
    /// Creates a client from the actual `background_install_control` endpoint.
    pub fn new(service: Strong<dyn INativeBackgroundInstallControl>) -> Self {
        Self { service }
    }

    /// Returns API-34 BIC membership after its live Package visibility/installed filtering.
    ///
    /// Native callers needing PackageInfo fields must query the real Package owner with their own
    /// flags and identity, then join by package name.  That preserves Package's authority instead
    /// of copying PackageInfo/visibility policy into BIC.
    pub fn background_installed_package_names(
        &self,
        flags: i64,
        user_id: i32,
    ) -> binder::Result<Vec<String>> {
        self.service
            .r#getBackgroundInstalledPackageNames(flags, user_id)
    }
}
