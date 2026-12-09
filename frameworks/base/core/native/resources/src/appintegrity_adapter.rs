// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/res/Resources.java
// Copyright (C) 2006 The Android Open Source Project

//! Resources-owned projection for App Integrity's configured rule-provider sequence.
//!
//! This retains Package's exact `Arc<FrameworkResources>` handoff. It neither reloads assets nor
//! performs App Integrity's Package-owned system-app filtering or regex matching.

#[cfg(native_services_image)]
use native_framework::native_framework_resources;
#[cfg(not(native_services_image))]
extern crate self as native_framework_resources_appintegrity_adapter;
#[cfg(not(native_services_image))]
extern crate native_app_integrity;

use crate::native_app_integrity::AppIntegrityConfigurationEffects;
use native_framework_resources::FrameworkResources;
use std::sync::Arc;

/// Live view of API-34 `config_integrityRuleProviderPackages`.
pub struct NativeFrameworkResourcesAppIntegrityConfigurationSource {
    resources: Arc<FrameworkResources>,
}

impl NativeFrameworkResourcesAppIntegrityConfigurationSource {
    /// Retains Package's one framework/idmap generation without copying authority state.
    pub fn new(resources: Arc<FrameworkResources>) -> Self {
        Self { resources }
    }
}

impl AppIntegrityConfigurationEffects
    for NativeFrameworkResourcesAppIntegrityConfigurationSource
{
    fn configured_rule_providers(&self) -> Result<Vec<String>, String> {
        // The currentness probe is intentionally on every read. The immutable array belongs to
        // this generation, but a replaced APK/idmap must not silently remain App Integrity policy.
        self.resources
            .ensure_current()
            .map_err(|error| format!("validate App Integrity framework resources: {error}"))?;
        Ok(self.resources.integrity_rule_provider_packages().to_vec())
    }
}
