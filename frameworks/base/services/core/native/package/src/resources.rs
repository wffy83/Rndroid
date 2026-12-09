// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Package projections of the shared immutable framework resource generation.

use super::apps_filter::AppsFilterConfig;
pub use native_framework::native_framework_resources::{
    FrameworkConfigError, FrameworkResources, FrameworkRoleResources,
};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Package's view of the shared RRO-resolved framework resource generation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FrameworkPackageConfig {
    resources: Arc<FrameworkResources>,
}

impl FrameworkPackageConfig {
    /// Wraps facts read through the shared system Resources owner without a private manager view.
    pub fn from_system_resources(resources: FrameworkResources) -> Self {
        Self {
            resources: Arc::new(resources),
        }
    }
    /// Reads Package facts from the same Resources-owned assets used by other boot consumers.
    pub fn from_assets(
        assets: &native_framework::native_framework_resources::FrameworkAssets,
    ) -> Result<Self, FrameworkConfigError> {
        FrameworkResources::from_assets(assets).map(|resources| Self {
            resources: Arc::new(resources),
        })
    }
    /// Loads the one shared framework resource generation from already-authorized idmaps.
    pub fn load(
        framework_res_apk: impl AsRef<Path>,
        idmap_paths: &[PathBuf],
    ) -> Result<Self, FrameworkConfigError> {
        FrameworkResources::load(framework_res_apk, idmap_paths).map(|resources| Self {
            resources: Arc::new(resources),
        })
    }

    /// Clones the Resources-owned live projection for another in-process Resources consumer.
    ///
    /// This returns the exact immutable asset graph already loaded for Package. It performs no
    /// resource reload and exposes no idmap path, generation counter, readiness bit, or derived
    /// value cache.
    pub fn live_resources(&self) -> Arc<FrameworkResources> {
        Arc::clone(&self.resources)
    }

    /// Clones the narrow Resources-owned projection used by API-34 legacy role migration.
    pub fn role_legacy_resources(&self) -> FrameworkRoleResources {
        self.resources.role_legacy_resources()
    }

    pub(crate) fn use_round_icon(&self) -> bool {
        self.resources.use_round_icon()
    }

    /// Package name returned by `IPackageManagerNative.getModuleMetadataPackageName`.
    pub fn module_metadata_package_name(&self) -> &str {
        self.resources.module_metadata_package_name()
    }

    /// Seeds AppsFilter with Resources-owned values; other owner facts retain their defaults.
    pub fn apps_filter_config(&self) -> AppsFilterConfig {
        AppsFilterConfig {
            force_system_packages_queryable: self.resources.force_system_packages_queryable(),
            force_queryable_packages: self.resources.force_queryable_packages().clone(),
            ..AppsFilterConfig::default()
        }
    }

    /// RRO-resolved framework boolean for diagnostic/conformance checks.
    pub fn force_system_packages_queryable(&self) -> bool {
        self.resources.force_system_packages_queryable()
    }

    /// RRO-resolved AppExitInfo retention capacity from the same immutable resource snapshot.
    pub fn app_exit_info_history_capacity(&self) -> Result<usize, FrameworkConfigError> {
        self.resources.app_exit_info_history_capacity()
    }

    /// RRO-resolved explicit package exceptions.
    pub fn force_queryable_packages(&self) -> &BTreeSet<String> {
        self.resources.force_queryable_packages()
    }

    /// RRO-resolved packages disabled unless the hardware SKU matches.
    pub fn sku_disabled_apks(&self) -> Result<&[String], FrameworkConfigError> {
        self.resources.sku_disabled_apks()
    }

    /// RRO-resolved accepted hardware SKU values for the PackageManager boot pass.
    pub fn matching_skus(&self) -> Result<&[String], FrameworkConfigError> {
        self.resources.matching_skus()
    }

    /// RRO-resolved `config_servicesExtensionPackage` used by PMS KnownPackages.
    pub fn services_extension_package(&self) -> &str {
        self.resources.services_extension_package()
    }

    /// RRO-resolved `config_defaultTextClassifierPackage` used by PMS KnownPackages.
    pub fn default_text_classifier_package(&self) -> &str {
        self.resources.default_text_classifier_package()
    }

    /// RRO-resolved `config_deviceConfiguratorPackageName`.
    pub fn device_configurator_package(&self) -> &str {
        self.resources.device_configurator_package()
    }

    /// RRO-resolved `config_defaultAppPredictionService` flattened component string.
    pub fn default_app_prediction_service(&self) -> &str {
        self.resources.default_app_prediction_service()
    }

    /// RRO-resolved `config_incidentReportApproverPackage`.
    pub fn incident_report_approver_package(&self) -> &str {
        self.resources.incident_report_approver_package()
    }

    /// RRO-resolved `config_retailDemoPackage`.
    pub fn retail_demo_package(&self) -> &str {
        self.resources.retail_demo_package()
    }

    /// RRO-resolved `config_retailDemoPackageSignature` SHA-256 digest spelling.
    pub fn retail_demo_package_signature(&self) -> &str {
        self.resources.retail_demo_package_signature()
    }

    /// RRO-resolved `config_recentsComponentName` flattened component string.
    pub fn recents_component_name(&self) -> &str {
        self.resources.recents_component_name()
    }

    /// Original PMS resolver configuration from the same framework resource graph.
    pub fn custom_resolver_activity(&self) -> &str {
        self.resources.custom_resolver_activity()
    }

    /// RRO-resolved `config_systemUIServiceComponent` flattened component string.
    pub fn system_ui_service_component(&self) -> &str {
        self.resources.system_ui_service_component()
    }

    /// RRO-resolved indicator-exemption resources in `PermissionManager.EXEMPTED_ROLES` order.
    pub fn indicator_exempted_package_resource_values(&self) -> [&str; 6] {
        self.resources.indicator_exempted_package_resource_values()
    }
}
