// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Mechanical adapter from the process-wide Build snapshot to AMS WTF diagnostics.

use crate::native_activity_manager_runtime::SystemServerWtfBuildFacts;
use native_framework::native_runtime_abi::BootRuntimeAbiFacts;
use std::sync::Arc;

/// ActivityManager view of the exact Build snapshot already captured before ActivityThread.
pub struct NativeBuildActivityManagerWtfFacts {
    facts: Arc<BootRuntimeAbiFacts>,
}

impl NativeBuildActivityManagerWtfFacts {
    /// Creates AMS's read-only view over the already-captured process Build facts.
    pub fn new(facts: Arc<BootRuntimeAbiFacts>) -> Arc<Self> {
        Arc::new(Self { facts })
    }
}

impl SystemServerWtfBuildFacts for NativeBuildActivityManagerWtfFacts {
    fn build_fingerprint(&self) -> String {
        self.facts.build_fingerprint().to_owned()
    }

    fn is_user(&self) -> Result<bool, String> {
        native_framework::native_build_time::is_user().map_err(|error| error.to_string())
    }
}
