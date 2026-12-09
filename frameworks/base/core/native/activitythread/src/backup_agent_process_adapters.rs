// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityThread.java
// Copyright (C) 2006 The Android Open Source Project

//! Production ActivityThread adapters for the app-facing BackupAgent Binder boundary.
//!
//! The adapters intentionally add no state or execution context. BackupAgent calls stay on the
//! inbound Binder thread, use that thread's existing libbinder identity token, and use
//! ActivityThread's process-fatal path when application agent code fails.

#[cfg(native_framework_libcore)]
use crate::native_binder_process_owner as native_binder_process;

use super::fatal;
use crate::native_backup_agent_framework::{BackupAgentCallingIdentity, BackupAgentProcessFailure};
use native_binder_process::BinderCallingIdentity;

/// Runs BackupAgent application code with the inbound system-server identity cleared.
#[derive(Debug, Default)]
pub struct ActivityThreadBackupAgentCallingIdentity;

impl BackupAgentCallingIdentity for ActivityThreadBackupAgentCallingIdentity {
    fn call_with_application_identity(
        &self,
        call: &mut dyn FnMut() -> Result<(), String>,
    ) -> Result<(), String> {
        // Drop restores the exact token on every ordinary success/error return, matching the
        // finally boundary in API-34 BackupAgent.BackupServiceBinder.
        let _identity = BinderCallingIdentity::clear();
        call()
    }
}

/// Routes an uncaught application BackupAgent failure through ActivityThread's fatal boundary.
#[derive(Debug, Default)]
pub struct ActivityThreadBackupAgentProcessFailure;

impl BackupAgentProcessFailure for ActivityThreadBackupAgentProcessFailure {
    fn terminate_after_agent_failure(
        &self,
        package_name: &str,
        detail: &str,
    ) -> Result<(), String> {
        // `fatal` never returns: it logs, kills this application process, and uses RuntimeInit's
        // status-10 exit fallback. AMS observes Binder death and retains cleanup/restart authority.
        fatal(
            "BackupAgent",
            format_args!("application agent {package_name} failed: {detail}"),
        )
    }
}
