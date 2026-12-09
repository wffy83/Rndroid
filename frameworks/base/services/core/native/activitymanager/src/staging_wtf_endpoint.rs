// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! StagingManager's narrow local adapter to the sole AMS system-server WTF authority.

use native_activity_manager_runtime::ActivityManagerSystemServerWtfAuthority;
use native_staging_manager::StagingManagerWtfReporter;
use std::sync::Arc;

/// StagingManager's local view of the sole AMS system-server WTF authority.
pub struct NativeActivityManagerStagingWtfEndpoint {
    authority: Arc<ActivityManagerSystemServerWtfAuthority>,
}

impl NativeActivityManagerStagingWtfEndpoint {
    /// Binds StagingManager diagnostics to the already-constructed AMS WTF authority.
    pub fn new(authority: Arc<ActivityManagerSystemServerWtfAuthority>) -> Arc<Self> {
        Arc::new(Self { authority })
    }
}

impl StagingManagerWtfReporter for NativeActivityManagerStagingWtfEndpoint {
    fn report_system_server_wtf(&self, tag: &str, message: &str) -> Result<(), String> {
        // This unintegrated legacy adapter is not the shared Log/RuntimeInit product ingress.
        // Keep the existing module type-correct until its consumer is migrated to that ingress.
        self.authority.report_system_server_wtf(
            tag, message, &std::backtrace::Backtrace::force_capture().to_string(),
        );
        Ok(())
    }
}
