// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/SystemConfig.java
// Copyright (C) 2022 The Android Open Source Project

//! Native translation of Android 14's process-shared `com.android.server.SystemConfig` owner.
//!
//! The owner performs no IPC and creates no thread. It reconstructs the singleton boot snapshot
//! consumed by Package, Permission, User, and later system-server owners.

#![allow(missing_docs)]

#[cfg(not(native_services_image))]
extern crate self as native_system_config;

mod features;
mod libraries;
mod permissions;
mod sources;
mod exception;

pub use features::{FeatureEnvironment, FeatureEnvironmentError, FeatureRegistry};
#[cfg(not(native_services_image))]
pub use features::{FeatureDeviceLoadError, FeatureFileWarning, FeatureLoad, FeatureParseError};
pub use libraries::{SharedLibraryConfig};
#[cfg(not(native_services_image))]
pub use libraries::{
    BuiltInLibrary,
    SharedLibraryConfigError,
    SharedLibraryConfigLoad,
    SharedLibraryConfigWarning,
    SharedLibraryDeviceLoadError,
};
#[cfg(target_os = "android")]
pub use permissions::AndroidIdResolver;
pub use permissions::{
    ConfigSplitPermission,
    IdResolver,
    PermissionAllowlist,
    PermissionConfig,
    PrivilegedPermissionPartition,
};
#[cfg(not(native_services_image))]
pub use permissions::{ConfigPermission};
use sources::ConfigPartition;
pub use sources::{
    append_active_apex_sources, partition_sources, ConfigSource, PartitionRoots, SourceEnvironment,
    SourcePolicy,
};

#[cfg(target_os = "android")]
use once_cell::sync::OnceCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::io::{self, BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use xml::attribute::OwnedAttribute;
use xml::reader::{EventReader, XmlEvent};

const DEFAULT_SPLIT_TARGET_SDK: i32 = 10_001;

fn java_string_hash(value: &str) -> i32 {
    value.encode_utf16().fold(0_i32, |hash, unit| {
        hash.wrapping_mul(31).wrapping_add(i32::from(unit))
    })
}

#[inline(never)]
fn in_array_set_order(entries: &[String]) -> Vec<&str> {
    let mut entries: Vec<_> = entries.iter().map(String::as_str).collect();
    entries.sort_by_key(|entry| java_string_hash(entry));
    entries
}

/// One non-fatal directory, open, or XML parse diagnostic retained for dump/log publication.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SystemConfigWarning {
    path: PathBuf,
    message: String,
}

impl SystemConfigWarning {
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

/// The one-time `<install-in-user-type>` projection consumed by User during its construction.
///
/// The keys are manifest package names.  Values retain the raw Android user-type names from
/// `SystemConfig`; resolving `FULL`, `SYSTEM`, and `PROFILE` aliases remains User's existing
/// `UserSystemPackageInstaller` responsibility.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PackageToUserTypeInstallConfig {
    whitelist: BTreeMap<String, BTreeSet<String>>,
    blacklist: BTreeMap<String, BTreeSet<String>>,
}

/// One component identity parsed by Android's `ComponentName.unflattenFromString` rules.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct SystemConfigComponentName {
    package_name: String,
    class_name: String,
}

impl SystemConfigComponentName {
    /// The XML `package` and `class` attributes are already separate; unlike flattened input,
    /// neither empty attribute is rejected by the API-34 ComponentName constructor.
    pub fn new(package_name: String, class_name: String) -> Self {
        Self { package_name, class_name }
    }

    /// Parses the first slash and expands a dot-prefixed class exactly as API-34 ComponentName.
    pub fn unflatten(value: &str) -> Option<Self> {
        let separator = value.find('/')?;
        if separator + 1 >= value.len() {
            return None;
        }
        let package_name = &value[..separator];
        let declared_class = &value[separator + 1..];
        let class_name = if declared_class.starts_with('.') {
            format!("{package_name}{declared_class}")
        } else {
            declared_class.to_owned()
        };
        Some(Self {
            package_name: package_name.to_owned(),
            class_name,
        })
    }

    /// Component package name.
    pub fn package_name(&self) -> &str {
        &self.package_name
    }

    /// Fully-expanded component class name.
    pub fn class_name(&self) -> &str {
        &self.class_name
    }

    /// Full component spelling used for diagnostics and exact owner comparisons.
    pub fn flatten(&self) -> String {
        format!("{}/{}", self.package_name, self.class_name)
    }
}

impl PackageToUserTypeInstallConfig {
    /// Android's `mPackageToUserTypeWhitelist` snapshot.
    pub fn package_to_user_type_whitelist(&self) -> &BTreeMap<String, BTreeSet<String>> {
        &self.whitelist
    }

    /// Android's `mPackageToUserTypeBlacklist` snapshot.
    pub fn package_to_user_type_blacklist(&self) -> &BTreeMap<String, BTreeSet<String>> {
        &self.blacklist
    }
}

/// The one-shot SystemConfig-to-User handoff could not acquire its already-initialized snapshot.
#[derive(Debug)]
pub enum PackageToUserTypeInstallConfigError {
    Poisoned,
}

impl fmt::Display for PackageToUserTypeInstallConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Poisoned => formatter.write_str(
                "SystemConfig package-to-user-type snapshot lock was poisoned during User construction",
            ),
        }
    }
}

impl std::error::Error for PackageToUserTypeInstallConfigError {}

/// The shared SystemConfig owner snapshot.
#[derive(Debug)]
pub struct SystemConfig {
    features: FeatureRegistry,
    shared_libraries: SharedLibraryConfig,
    permissions: PermissionConfig,
    permission_allowlist: PermissionAllowlist,
    allowed_associations: BTreeMap<String, BTreeSet<String>>,
    allow_in_power_save_except_idle: BTreeSet<String>,
    allow_in_power_save_except_idle_insertion: Vec<String>,
    allow_in_power_save: BTreeSet<String>,
    allow_in_power_save_insertion: Vec<String>,
    allow_in_data_usage_save: BTreeSet<String>,
    allow_in_data_usage_save_insertion: Vec<String>,
    bg_restriction_exemption: BTreeSet<String>,
    linked_apps: BTreeSet<String>,
    disabled_until_used_preinstalled_carrier_apps: BTreeSet<String>,
    disabled_until_used_preinstalled_carrier_apps_insertion: Vec<String>,
    default_vr_components: Vec<SystemConfigComponentName>,
    backup_transport_allowlist: BTreeSet<SystemConfigComponentName>,
    named_actors: BTreeMap<String, BTreeMap<String, String>>,
    overlay_config_signature_package: Option<String>,
    app_data_isolation_allowlist: BTreeSet<String>,
    hidden_api_allowlist: BTreeSet<String>,
    staged_installer_allowlist: BTreeSet<String>,
    modules_installer_package_name: Option<String>,
    user_type_package_install: Arc<Mutex<PackageToUserTypeInstallConfig>>,
    warnings: Vec<SystemConfigWarning>,
}

impl SystemConfig {
    /// Creates an empty owner for an Android SDK level.
    pub fn new(current_sdk: i32) -> Self {
        Self {
            features: FeatureRegistry::default(),
            shared_libraries: SharedLibraryConfig::new(current_sdk),
            permissions: PermissionConfig::default(),
            permission_allowlist: PermissionAllowlist::default(),
            allowed_associations: BTreeMap::new(),
            allow_in_power_save_except_idle: BTreeSet::new(),
            allow_in_power_save_except_idle_insertion: Vec::new(),
            allow_in_power_save: BTreeSet::new(),
            allow_in_power_save_insertion: Vec::new(),
            allow_in_data_usage_save: BTreeSet::new(),
            allow_in_data_usage_save_insertion: Vec::new(),
            bg_restriction_exemption: BTreeSet::new(),
            linked_apps: BTreeSet::new(),
            disabled_until_used_preinstalled_carrier_apps: BTreeSet::new(),
            disabled_until_used_preinstalled_carrier_apps_insertion: Vec::new(),
            default_vr_components: Vec::new(),
            backup_transport_allowlist: BTreeSet::new(),
            named_actors: BTreeMap::new(),
            overlay_config_signature_package: None,
            app_data_isolation_allowlist: BTreeSet::new(),
            hidden_api_allowlist: BTreeSet::new(),
            staged_installer_allowlist: BTreeSet::new(),
            modules_installer_package_name: None,
            user_type_package_install: Arc::new(Mutex::new(
                PackageToUserTypeInstallConfig::default(),
            )),
            warnings: Vec::new(),
        }
    }

    pub fn features(&self) -> &FeatureRegistry {
        &self.features
    }

    pub fn shared_libraries(&self) -> &SharedLibraryConfig {
        &self.shared_libraries
    }

    pub fn permissions(&self) -> &PermissionConfig {
        &self.permissions
    }

    /// Explicit privileged/OEM package permission decisions, isolated by image/APEX owner.
    pub fn permission_allowlist(&self) -> &PermissionAllowlist {
        &self.permission_allowlist
    }

    /// Package association restrictions declared by `<allow-association>`.
    pub fn allowed_associations(&self) -> &BTreeMap<String, BTreeSet<String>> {
        &self.allowed_associations
    }

    /// Packages from API-34 `<allow-in-power-save-except-idle>` declarations.
    pub fn allow_in_power_save_except_idle(&self) -> &BTreeSet<String> {
        &self.allow_in_power_save_except_idle
    }

    /// Original declaration insertion sequence for DeviceIdle's ArrayMap collision ordering.
    /// Its owner applies Java String hash ordering after package resolution.
    pub fn allow_in_power_save_except_idle_insertion(&self) -> &[String] {
        &self.allow_in_power_save_except_idle_insertion
    }

    /// Packages from API-34 `<allow-in-power-save>` declarations.
    pub fn allow_in_power_save(&self) -> &BTreeSet<String> {
        &self.allow_in_power_save
    }

    /// Original declaration insertion sequence for DeviceIdle's full-idle allowlist.
    pub fn allow_in_power_save_insertion(&self) -> &[String] {
        &self.allow_in_power_save_insertion
    }

    /// `ArraySet.valueAt(i)` order for NetworkPolicy's per-user default exemptions: signed
    /// Java String hashes ascend, and equal-hash entries retain their original insertion order.
    pub fn allow_in_data_usage_save_value_at_order(&self) -> Vec<&str> {
        in_array_set_order(&self.allow_in_data_usage_save_insertion)
    }

    /// API-34 background restriction exemptions, with the original partition admission gate.
    pub fn bg_restriction_exemption(&self) -> &BTreeSet<String> {
        &self.bg_restriction_exemption
    }

    /// Tests exact membership in API-34's immutable `<app-link>` package set.
    ///
    /// DomainVerification consumes this one-way projection while retaining Package and domain
    /// collection ownership.  The set is deliberately not exposed or copied into its consumer.
    pub fn is_linked_system_app(&self, package_name: &str) -> bool {
        self.linked_apps.contains(package_name)
    }

    /// API-34 carrier applications declared for the boot-time disable-until-privileged pass.
    pub fn disabled_until_used_preinstalled_carrier_apps(&self) -> &BTreeSet<String> {
        &self.disabled_until_used_preinstalled_carrier_apps
    }

    /// The ArraySet iteration order that the original SystemConfigService copies to its List.
    pub fn disabled_until_used_preinstalled_carrier_apps_in_array_set_order(&self) -> Vec<&str> {
        in_array_set_order(&self.disabled_until_used_preinstalled_carrier_apps_insertion)
    }

    /// API-34 ArraySet iteration order used by SystemConfigService's VR component List.
    pub fn default_vr_components(&self) -> &[SystemConfigComponentName] {
        &self.default_vr_components
    }

    /// Exact immutable API-34 backup-transport component allowlist from this owner generation.
    pub fn backup_transport_allowlist(&self) -> &BTreeSet<SystemConfigComponentName> {
        &self.backup_transport_allowlist
    }

    /// Tests exact component membership without cloning the process-shared owner collection.
    pub fn is_backup_transport_allowlisted(&self, package_name: &str, class_name: &str) -> bool {
        self.backup_transport_allowlist
            .contains(&SystemConfigComponentName {
                package_name: package_name.to_owned(),
                class_name: class_name.to_owned(),
            })
    }

    /// API-34's boot-stable `namespace -> actor name -> package name` registry.
    ///
    /// URI parsing and actor authorization remain Overlay owner semantics. Consumers must pass the
    /// exact namespace and single actor path segment already extracted from the overlay URI.
    pub fn named_actors(&self) -> &BTreeMap<String, BTreeMap<String, String>> {
        &self.named_actors
    }

    /// Looks up an exact namespace/name pair without copying the process-shared registry.
    pub fn named_actor_package(&self, namespace: &str, actor_name: &str) -> Option<&str> {
        self.named_actors
            .get(namespace)
            .and_then(|actors| actors.get(actor_name))
            .map(String::as_str)
    }

    /// Package exposed by API-34's `<overlay-config-signature>` getter.
    ///
    /// Java retains an empty attribute internally but its getter exposes it as `null`; represent
    /// that observable state directly as `None`.
    pub fn overlay_config_signature_package(&self) -> Option<&str> {
        self.overlay_config_signature_package
            .as_deref()
            .filter(|package_name| !package_name.is_empty())
    }

    /// Whether SystemConfig allows the package to access hidden APIs.
    pub(crate) fn allows_hidden_apis(&self, package: &str) -> bool {
        self.hidden_api_allowlist.contains(package)
    }

    /// Exact boot-stable `<app-data-isolation-whitelisted-app>` package set.
    pub fn app_data_isolation_allowlist(&self) -> &BTreeSet<String> {
        &self.app_data_isolation_allowlist
    }

    /// Tests exact membership in API-34's boot-stable staged-installer allowlist.
    pub fn is_staged_installer_allowed(&self, package_name: &str) -> bool {
        self.staged_installer_allowlist.contains(package_name)
    }

    /// Atomically performs Android 14's paired
    /// `getAndClearPackageToUserTypeWhitelist` and
    /// `getAndClearPackageToUserTypeBlacklist` handoff.
    ///
    /// User calls this once while constructing `UserSystemPackageInstaller`.  Subsequent calls
    /// receive two empty maps, exactly as each Java getter does after replacing its backing map.
    /// The returned projection exposes no mutation API; User copies these raw SystemConfig facts
    /// into its owner-local constructor input before resolving user-type aliases.
    pub fn take_package_to_user_type_install_config(
        &self,
    ) -> Result<PackageToUserTypeInstallConfig, PackageToUserTypeInstallConfigError> {
        let mut snapshot = self
            .user_type_package_install
            .lock()
            .map_err(|_| PackageToUserTypeInstallConfigError::Poisoned)?;
        Ok(std::mem::take(&mut *snapshot))
    }

    pub fn warnings(&self) -> &[SystemConfigWarning] {
        &self.warnings
    }

    /// Parses one document with the caller-supplied AOSP partition policy.
    ///
    /// Mutations completed before a recoverable XML error remain published, matching the Java
    /// singleton. Duplicate permission definitions are fatal and must abort owner construction.
    pub fn parse_document<R, F>(
        &mut self,
        reader: R,
        policy: SourcePolicy,
        low_ram: bool,
        resolver: &impl IdResolver,
        file_exists: F,
    ) -> Result<(), SystemConfigParseError>
    where
        R: Read,
        F: FnMut(&Path) -> bool,
    {
        self.parse_document_from_source(
            reader,
            policy,
            &ConfigPartition::System,
            low_ram,
            resolver,
            Path::new("<memory>"),
            file_exists,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn parse_document_from_source<R, F>(
        &mut self,
        reader: R,
        policy: SourcePolicy,
        partition: &ConfigPartition,
        low_ram: bool,
        resolver: &impl IdResolver,
        source_path: &Path,
        mut file_exists: F,
    ) -> Result<(), SystemConfigParseError>
    where
        R: Read,
        F: FnMut(&Path) -> bool,
    {
        let mut depth = 0_usize;
        let mut saw_root = false;
        let mut permission: Option<(usize, String)> = None;
        let mut split: Option<PendingSplit> = None;
        let mut permission_allowlist: Option<PendingPermissionAllowlist> = None;
        let mut user_type_package_install: Option<PendingUserTypePackageInstall> = None;

        for event in EventReader::new(reader) {
            match event.map_err(SystemConfigParseError::Xml)? {
                XmlEvent::StartElement {
                    name, attributes, ..
                } => {
                    depth += 1;
                    if depth == 1 {
                        if saw_root
                            || (name.local_name != "permissions" && name.local_name != "config")
                        {
                            return Err(SystemConfigParseError::UnexpectedRoot(name.local_name));
                        }
                        saw_root = true;
                        continue;
                    }
                    if depth == 2 {
                        match name.local_name.as_str() {
                            "group" if policy.allow_all => {
                                if let Some(name) = attribute(&attributes, "gid") {
                                    self.permissions
                                        .push_global_gid(resolver.gid_for_name(name));
                                }
                            }
                            "permission" if policy.permissions => {
                                if let Some(name) = attribute(&attributes, "name") {
                                    let name = name.to_owned();
                                    let per_user = attribute(&attributes, "perUser")
                                        .map(|value| value.eq_ignore_ascii_case("true"))
                                        .unwrap_or(false);
                                    self.permissions
                                        .insert_permission(name.clone(), per_user)
                                        .map_err(|name| SystemConfigParseError::DuplicatePermission(name).thrown())?;
                                    permission = Some((depth, name));
                                }
                            }
                            "assign-permission" if policy.permissions => {
                                if let (Some(permission_name), Some(uid_name)) = (
                                    attribute(&attributes, "name"),
                                    attribute(&attributes, "uid"),
                                ) {
                                    let uid = resolver.uid_for_name(uid_name);
                                    if uid >= 0 {
                                        self.permissions.assign_permission(
                                            uid as u32,
                                            permission_name.to_owned(),
                                        );
                                    }
                                }
                            }
                            "split-permission" if policy.permissions => {
                                if let Some(name) = attribute(&attributes, "name") {
                                    let target_sdk = match attribute(&attributes, "targetSdk") {
                                        Some(value) if !value.is_empty() => {
                                            value.parse::<i32>().ok()
                                        }
                                        _ => Some(DEFAULT_SPLIT_TARGET_SDK),
                                    };
                                    if let Some(target_sdk) = target_sdk {
                                        split = Some(PendingSplit {
                                            depth,
                                            name: name.to_owned(),
                                            target_sdk,
                                            new_permissions: Vec::new(),
                                        });
                                    }
                                }
                            }
                            "privapp-permissions" if policy.privapp_permissions => {
                                if let Some(package_name) = attribute(&attributes, "package")
                                    .filter(|name| !name.is_empty())
                                {
                                    let owner = match partition {
                                        ConfigPartition::System => {
                                            PendingPermissionAllowlistOwner::Privileged(
                                                PrivilegedPermissionPartition::System,
                                            )
                                        }
                                        ConfigPartition::Vendor => {
                                            PendingPermissionAllowlistOwner::Privileged(
                                                PrivilegedPermissionPartition::Vendor,
                                            )
                                        }
                                        ConfigPartition::Product => {
                                            PendingPermissionAllowlistOwner::Privileged(
                                                PrivilegedPermissionPartition::Product,
                                            )
                                        }
                                        ConfigPartition::SystemExt => {
                                            PendingPermissionAllowlistOwner::Privileged(
                                                PrivilegedPermissionPartition::SystemExt,
                                            )
                                        }
                                        ConfigPartition::Apex(module_name) => {
                                            PendingPermissionAllowlistOwner::Apex(
                                                module_name.clone(),
                                            )
                                        }
                                        ConfigPartition::Oem => continue,
                                    };
                                    ensure_permission_allowlist_package(
                                        &mut self.permission_allowlist,
                                        &owner,
                                        package_name,
                                    );
                                    permission_allowlist = Some(PendingPermissionAllowlist {
                                        depth,
                                        package_name: package_name.to_owned(),
                                        owner,
                                    });
                                }
                            }
                            "oem-permissions" if policy.oem_permissions => {
                                if let Some(package_name) = attribute(&attributes, "package")
                                    .filter(|name| !name.is_empty())
                                {
                                    let owner = PendingPermissionAllowlistOwner::Oem;
                                    ensure_permission_allowlist_package(
                                        &mut self.permission_allowlist,
                                        &owner,
                                        package_name,
                                    );
                                    permission_allowlist = Some(PendingPermissionAllowlist {
                                        depth,
                                        package_name: package_name.to_owned(),
                                        owner,
                                    });
                                }
                            }
                            "allow-association" if policy.associations => {
                                if let (Some(target), Some(allowed)) = (
                                    attribute(&attributes, "target"),
                                    attribute(&attributes, "allowed"),
                                ) {
                                    self.allowed_associations
                                        .entry(target.to_owned())
                                        .or_default()
                                        .insert(allowed.to_owned());
                                }
                            }
                            "allow-in-power-save-except-idle"
                                if policy.override_app_restrictions =>
                            {
                                match attribute(&attributes, "package") {
                                    Some(package_name) => {
                                        if self.allow_in_power_save_except_idle
                                            .insert(package_name.to_owned()) {
                                            self.allow_in_power_save_except_idle_insertion
                                                .push(package_name.to_owned());
                                        }
                                    }
                                    None => self.push_xml_warning(
                                        source_path,
                                        "<allow-in-power-save-except-idle> without package",
                                    ),
                                }
                            }
                            "allow-in-power-save-except-idle" => self.push_xml_warning(
                                source_path,
                                "<allow-in-power-save-except-idle> not allowed in this partition",
                            ),
                            "allow-in-power-save" if policy.override_app_restrictions => {
                                match attribute(&attributes, "package") {
                                    Some(package_name) => {
                                        if self.allow_in_power_save.insert(package_name.to_owned()) {
                                            self.allow_in_power_save_insertion
                                                .push(package_name.to_owned());
                                        }
                                    }
                                    None => self.push_xml_warning(
                                        source_path,
                                        "<allow-in-power-save> without package",
                                    ),
                                }
                            }
                            "allow-in-power-save" => self.push_xml_warning(
                                source_path,
                                "<allow-in-power-save> not allowed in this partition",
                            ),
                            "allow-in-data-usage-save" if policy.override_app_restrictions => {
                                match attribute(&attributes, "package") {
                                    Some(package_name) => {
                                        if self.allow_in_data_usage_save.insert(package_name.to_owned()) {
                                            self.allow_in_data_usage_save_insertion
                                                .push(package_name.to_owned());
                                        }
                                    }
                                    None => self.push_xml_warning(
                                        source_path,
                                        "<allow-in-data-usage-save> without package",
                                    ),
                                }
                            }
                            "allow-in-data-usage-save" => self.push_xml_warning(
                                source_path,
                                "<allow-in-data-usage-save> not allowed in this partition",
                            ),
                            "bg-restriction-exemption" if policy.override_app_restrictions => {
                                match attribute(&attributes, "package") {
                                    Some(package) => { self.bg_restriction_exemption.insert(package.to_owned()); }
                                    None => self.push_xml_warning(source_path,
                                        "<bg-restriction-exemption> without package"),
                                }
                            }
                            "bg-restriction-exemption" => self.push_xml_warning(source_path,
                                "<bg-restriction-exemption> not allowed in this partition"),
                            // `mLinkedApps` is only an application-configuration declaration.
                            // Keep the exact API-34 partition gate and missing-attribute
                            // diagnostic; an empty package attribute is a valid ArraySet entry
                            // in the Java owner and therefore remains distinguishable here.
                            "app-link" if policy.app_configs => {
                                match attribute(&attributes, "package") {
                                    Some(package_name) => {
                                        self.linked_apps.insert(package_name.to_owned());
                                    }
                                    None => self.push_xml_warning(
                                        source_path,
                                        "<app-link> without package",
                                    ),
                                }
                            }
                            "app-link" => self.push_xml_warning(
                                source_path,
                                "<app-link> not allowed in this partition",
                            ),
                            "disabled-until-used-preinstalled-carrier-app"
                                if policy.app_configs =>
                            {
                                match attribute(&attributes, "package") {
                                    Some(package_name) => {
                                        if self.disabled_until_used_preinstalled_carrier_apps
                                            .insert(package_name.to_owned()) {
                                            self.disabled_until_used_preinstalled_carrier_apps_insertion
                                                .push(package_name.to_owned());
                                        }
                                    }
                                    None => self.push_xml_warning(
                                        source_path,
                                        "<disabled-until-used-preinstalled-carrier-app> without package",
                                    ),
                                }
                            }
                            "disabled-until-used-preinstalled-carrier-app" => self
                                .push_xml_warning(
                                    source_path,
                                    "<disabled-until-used-preinstalled-carrier-app> not allowed in this partition",
                                ),
                            "default-enabled-vr-app" if policy.app_configs => {
                                match (attribute(&attributes, "package"), attribute(&attributes, "class")) {
                                    (None, _) => self.push_xml_warning(source_path,
                                        "<default-enabled-vr-app> without package"),
                                    (_, None) => self.push_xml_warning(source_path,
                                        "<default-enabled-vr-app> without class"),
                                    (Some(package_name), Some(class_name)) => {
                                        let component = SystemConfigComponentName::new(
                                            package_name.to_owned(), class_name.to_owned());
                                        if !self.default_vr_components.contains(&component) {
                                            // ArraySet stores signed ComponentName.hashCode()
                                            // order and appends new hash collisions after peers.
                                            let hash = java_string_hash(component.package_name())
                                                .wrapping_add(java_string_hash(component.class_name()));
                                            let position = self.default_vr_components.partition_point(|existing| {
                                                java_string_hash(existing.package_name())
                                                    .wrapping_add(java_string_hash(existing.class_name())) <= hash
                                            });
                                            self.default_vr_components.insert(position, component);
                                        }
                                    }
                                }
                            }
                            "default-enabled-vr-app" => self.push_xml_warning(source_path,
                                "<default-enabled-vr-app> not allowed in this partition"),
                            "hidden-api-whitelisted-app" if policy.hidden_api_allowlist => {
                                if let Some(package) = attribute(&attributes, "package") {
                                    self.hidden_api_allowlist.insert(package.to_owned());
                                } else {
                                    self.push_xml_warning(source_path,
                                        "<hidden-api-whitelisted-app> without package");
                                }
                            }
                            "hidden-api-whitelisted-app" => self.push_xml_warning(source_path,
                                "<hidden-api-whitelisted-app> not allowed in this partition"),
                            // API 34 accepts this tag from every SystemConfig directory, including
                            // active APEX permission directories, without a partition flag gate.
                            "app-data-isolation-whitelisted-app" => {
                                match attribute(&attributes, "package") {
                                    Some(package_name) => {
                                        self.app_data_isolation_allowlist
                                            .insert(package_name.to_owned());
                                    }
                                    None => self.push_xml_warning(
                                        source_path,
                                        "<app-data-isolation-whitelisted-app> without package",
                                    ),
                                }
                            }
                            // Named actors are likewise accepted without a partition flag gate.
                            // Invalid declarations only diagnose, while the two Java
                            // IllegalStateException branches abort SystemConfig construction.
                            "named-actor" => {
                                let namespace = attribute(&attributes, "namespace");
                                let actor_name = attribute(&attributes, "name");
                                let package_name = attribute(&attributes, "package");
                                if namespace.map_or(true, str::is_empty) {
                                    self.push_xml_warning(
                                        source_path,
                                        "<named-actor> without namespace",
                                    );
                                } else if actor_name.map_or(true, str::is_empty) {
                                    self.push_xml_warning(
                                        source_path,
                                        "<named-actor> without actor name",
                                    );
                                } else if package_name.map_or(true, str::is_empty) {
                                    self.push_xml_warning(
                                        source_path,
                                        "<named-actor> without package name",
                                    );
                                } else {
                                    let namespace = namespace.expect("validated above");
                                    let actor_name = actor_name.expect("validated above");
                                    let package_name = package_name.expect("validated above");
                                    if namespace.eq_ignore_ascii_case("android") {
                                        return Err(
                                            SystemConfigParseError::AndroidNamespaceNamedActor {
                                                actor_name: actor_name.to_owned(),
                                                package_name: package_name.to_owned(),
                                            }.thrown(),
                                        );
                                    }
                                    let actors =
                                        self.named_actors.entry(namespace.to_owned()).or_default();
                                    if let Some(existing_package) = actors.get(actor_name) {
                                        return Err(SystemConfigParseError::DuplicateNamedActor {
                                            namespace: namespace.to_owned(),
                                            actor_name: actor_name.to_owned(),
                                            existing_package: existing_package.clone(),
                                            package_name: package_name.to_owned(),
                                        }.thrown());
                                    }
                                    actors.insert(actor_name.to_owned(), package_name.to_owned());
                                }
                            }
                            "overlay-config-signature" if policy.allow_all => {
                                match attribute(&attributes, "package") {
                                    None => self.push_xml_warning(
                                        source_path,
                                        "<overlay-config-signature> without package",
                                    ),
                                    Some(package_name) => {
                                        if self
                                            .overlay_config_signature_package
                                            .as_deref()
                                            .map_or(false, |existing| !existing.is_empty())
                                        {
                                            return Err(SystemConfigParseError::DuplicateOverlayConfigSignature {
                                                existing_package: self
                                                    .overlay_config_signature_package
                                                    .clone()
                                                    .expect("non-empty value checked above"),
                                                package_name: package_name.to_owned(),
                                            }.thrown());
                                        }
                                        self.overlay_config_signature_package =
                                            Some(package_name.to_owned());
                                    }
                                }
                            }
                            "overlay-config-signature" => self.push_xml_warning(
                                source_path,
                                "<overlay-config-signature> not allowed in this partition",
                            ),
                            "backup-transport-whitelisted-service" if policy.features => {
                                match attribute(&attributes, "service") {
                                    None => self.push_xml_warning(
                                        source_path,
                                        "<backup-transport-whitelisted-service> without service",
                                    ),
                                    Some(service) => {
                                        if let Some(component) =
                                            SystemConfigComponentName::unflatten(service)
                                        {
                                            self.backup_transport_allowlist.insert(component);
                                        } else {
                                            self.push_xml_warning(
                                                source_path,
                                                format!(
                                                    "<backup-transport-whitelisted-service> with invalid service name {service:?}"
                                                ),
                                            );
                                        }
                                    }
                                }
                            }
                            "backup-transport-whitelisted-service" => self.push_xml_warning(
                                source_path,
                                "<backup-transport-whitelisted-service> not allowed in this partition",
                            ),
                            "whitelisted-staged-installer" if policy.app_configs => {
                                let package_name = attribute(&attributes, "package");
                                if let Some(package_name) = package_name {
                                    self.staged_installer_allowlist
                                        .insert(package_name.to_owned());
                                } else {
                                    self.push_xml_warning(
                                        source_path,
                                        "<whitelisted-staged-installer> without package",
                                    );
                                }
                                let is_modules_installer = attribute(
                                    &attributes,
                                    "isModulesInstaller",
                                )
                                .map(|value| value.eq_ignore_ascii_case("true"))
                                .unwrap_or(false);
                                if is_modules_installer {
                                    if self.modules_installer_package_name.is_some() {
                                        return Err(
                                            SystemConfigParseError::MultipleModulesInstallers.thrown(),
                                        );
                                    }
                                    self.modules_installer_package_name =
                                        package_name.map(str::to_owned);
                                }
                            }
                            "whitelisted-staged-installer" => self.push_xml_warning(
                                source_path,
                                "<whitelisted-staged-installer> not allowed in this partition",
                            ),
                            // API 34 explicitly accepts this tag from every SystemConfig
                            // directory, unlike the policy-gated declarations around it.
                            "install-in-user-type" => {
                                if let Some(package_name) = attribute(&attributes, "package")
                                    .filter(|package_name| !package_name.is_empty())
                                {
                                    user_type_package_install =
                                        Some(PendingUserTypePackageInstall {
                                            depth,
                                            package_name: package_name.to_owned(),
                                        });
                                } else {
                                    self.push_xml_warning(
                                        source_path,
                                        "package is required for <install-in-user-type>",
                                    );
                                }
                            }
                            element if policy.features => {
                                self.features.parse_element(element, &attributes, low_ram);
                                if policy.libraries {
                                    self.shared_libraries.parse_element(
                                        element,
                                        &attributes,
                                        &mut file_exists,
                                    );
                                }
                            }
                            element if policy.libraries => {
                                self.shared_libraries.parse_element(
                                    element,
                                    &attributes,
                                    &mut file_exists,
                                );
                            }
                            _ => {}
                        }
                    } else if let Some((outer_depth, permission_name)) = permission.as_ref() {
                        if depth == outer_depth + 1 && name.local_name == "group" {
                            if let Some(gid_name) = attribute(&attributes, "gid") {
                                if let Some(entry) =
                                    self.permissions.permission_mut(permission_name.as_str())
                                {
                                    entry.push_gid(resolver.gid_for_name(gid_name));
                                }
                            }
                        }
                    }
                    if let Some(pending) = user_type_package_install.as_ref() {
                        if depth == pending.depth + 1 {
                            self.parse_user_type_package_install_child(
                                source_path,
                                &pending.package_name,
                                &name.local_name,
                                &attributes,
                            );
                        }
                    }
                    if let Some(pending) = permission_allowlist.as_ref() {
                        if depth == pending.depth + 1 {
                            let allowed = match name.local_name.as_str() {
                                "permission" => Some(true),
                                "deny-permission" => Some(false),
                                _ => None,
                            };
                            if let (Some(allowed), Some(permission_name)) = (
                                allowed,
                                attribute(&attributes, "name").filter(|name| !name.is_empty()),
                            ) {
                                set_permission_allowlist_state(
                                    &mut self.permission_allowlist,
                                    &pending.owner,
                                    &pending.package_name,
                                    permission_name.to_owned(),
                                    allowed,
                                );
                            }
                        }
                    }
                    if let Some(pending) = split.as_mut() {
                        if depth == pending.depth + 1 && name.local_name == "new-permission" {
                            if let Some(new_name) = attribute(&attributes, "name") {
                                if !new_name.is_empty() {
                                    pending.new_permissions.push(new_name.to_owned());
                                }
                            }
                        }
                    }
                }
                XmlEvent::EndElement { .. } => {
                    if permission
                        .as_ref()
                        .map(|(outer_depth, _)| *outer_depth == depth)
                        .unwrap_or(false)
                    {
                        permission = None;
                    }
                    if split
                        .as_ref()
                        .map(|pending| pending.depth == depth)
                        .unwrap_or(false)
                    {
                        let pending = split.take().expect("split checked above");
                        if !pending.new_permissions.is_empty() {
                            self.permissions
                                .push_split_permission(ConfigSplitPermission::new(
                                    pending.name,
                                    pending.new_permissions,
                                    pending.target_sdk,
                                ));
                        }
                    }
                    if permission_allowlist
                        .as_ref()
                        .map(|pending| pending.depth == depth)
                        .unwrap_or(false)
                    {
                        permission_allowlist = None;
                    }
                    if user_type_package_install
                        .as_ref()
                        .map(|pending| pending.depth == depth)
                        .unwrap_or(false)
                    {
                        user_type_package_install = None;
                    }
                    depth = depth
                        .checked_sub(1)
                        .ok_or(SystemConfigParseError::DepthUnderflow)?;
                }
                _ => {}
            }
        }
        if !saw_root {
            return Err(SystemConfigParseError::MissingRoot);
        }
        Ok(())
    }

    fn parse_user_type_package_install_child(
        &mut self,
        source_path: &Path,
        package_name: &str,
        element: &str,
        attributes: &[OwnedAttribute],
    ) {
        let is_whitelist = match element {
            "install-in" => true,
            "do-not-install-in" => false,
            _ => {
                self.push_xml_warning(source_path, "unrecognized tag in <install-in-user-type>");
                return;
            }
        };
        let Some(user_type) = attribute(attributes, "user-type").filter(|value| !value.is_empty())
        else {
            self.push_xml_warning(
                source_path,
                "user-type is required for <install-in-user-type>",
            );
            return;
        };
        let mut snapshot = self
            .user_type_package_install
            .lock()
            .expect("SystemConfig parsing cannot retain a poisoned User snapshot");
        if is_whitelist {
            snapshot
                .whitelist
                .entry(package_name.to_owned())
                .or_default()
                .insert(user_type.to_owned());
        } else {
            snapshot
                .blacklist
                .entry(package_name.to_owned())
                .or_default()
                .insert(user_type.to_owned());
        }
    }

    fn push_xml_warning(&mut self, source_path: &Path, message: impl Into<String>) {
        self.warnings.push(SystemConfigWarning {
            path: source_path.to_owned(),
            message: message.into(),
        });
    }

    /// Reads all supplied source directories with one shared mutable owner snapshot.
    pub fn read_sources(
        current_sdk: i32,
        sources: &[ConfigSource],
        environment: &FeatureEnvironment,
        resolver: &impl IdResolver,
    ) -> Result<Self, SystemConfigLoadError> {
        let mut config = Self::new(current_sdk);
        for source in sources {
            let files = match configuration_files(source.path()) {
                Ok(files) => files,
                Err(error) => {
                    config.warnings.push(SystemConfigWarning {
                        path: source.path().to_owned(),
                        message: error.to_string(),
                    });
                    continue;
                }
            };
            for path in files {
                let result = fs::File::open(&path)
                    .map_err(SystemConfigFileError::Io)
                    .and_then(|file| {
                        config
                            .parse_document_from_source(
                                BufReader::new(file),
                                source.policy(),
                                source.partition(),
                                environment.low_ram,
                                resolver,
                                &path,
                                Path::exists,
                            )
                            .map_err(SystemConfigFileError::Parse)
                    });
                match result {
                    Ok(()) => {}
                    Err(SystemConfigFileError::Io(error)) => {
                        push_warning(&mut config.warnings, path, error.to_string());
                        // Java returns directly when FileReader construction fails, before the
                        // per-file runtime feature synthesis below.
                        continue;
                    }
                    Err(SystemConfigFileError::Parse(error)) if error.is_fatal() => {
                        return Err(SystemConfigLoadError::FatalConfiguration {
                            path,
                            error: Box::new(error),
                        });
                    }
                    Err(error) => push_warning(&mut config.warnings, path, error.to_string()),
                }
                // Java applies runtime feature synthesis and every retained unavailability after
                // each file, including after a caught XML/I/O parser failure.
                config.features.apply_runtime_environment(environment);
                config.features.apply_unavailable();
            }
        }
        Ok(config)
    }

    #[cfg(target_os = "android")]
    fn read_public_native_libraries(&mut self, roots: &PartitionRoots) {
        self.read_public_native_library_file(&roots.vendor.join("etc/public.libraries.txt"));
        for directory in [&roots.system, &roots.system_ext, &roots.product] {
            let directory = directory.join("etc");
            let entries = match fs::read_dir(&directory) {
                Ok(entries) => entries,
                Err(error) => {
                    self.warnings.push(SystemConfigWarning {
                        path: directory,
                        message: error.to_string(),
                    });
                    continue;
                }
            };
            for entry in entries {
                let path = match entry {
                    Ok(entry) => entry.path(),
                    Err(error) => {
                        self.warnings.push(SystemConfigWarning {
                            path: directory.clone(),
                            message: error.to_string(),
                        });
                        continue;
                    }
                };
                let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                    continue;
                };
                if name.starts_with("public.libraries-") && name.ends_with(".txt") {
                    self.read_public_native_library_file(&path);
                }
            }
        }
    }

    #[cfg(target_os = "android")]
    fn read_public_native_library_file(&mut self, path: &Path) {
        if let Err(error) = fs::File::open(path)
            .and_then(|file| self.shared_libraries.parse_public_native_libraries(file))
        {
            self.warnings.push(SystemConfigWarning {
                path: path.to_owned(),
                message: error.to_string(),
            });
        }
    }
}

#[derive(Debug)]
struct PendingSplit {
    depth: usize,
    name: String,
    target_sdk: i32,
    new_permissions: Vec<String>,
}

#[derive(Clone, Debug)]
enum PendingPermissionAllowlistOwner {
    Oem,
    Privileged(PrivilegedPermissionPartition),
    Apex(String),
}

#[derive(Debug)]
struct PendingPermissionAllowlist {
    depth: usize,
    package_name: String,
    owner: PendingPermissionAllowlistOwner,
}

#[derive(Debug)]
struct PendingUserTypePackageInstall {
    depth: usize,
    package_name: String,
}

fn ensure_permission_allowlist_package(
    allowlist: &mut PermissionAllowlist,
    owner: &PendingPermissionAllowlistOwner,
    package_name: &str,
) {
    match owner {
        PendingPermissionAllowlistOwner::Oem => allowlist.ensure_oem_package(package_name),
        PendingPermissionAllowlistOwner::Privileged(partition) => {
            allowlist.ensure_privileged_package(*partition, package_name)
        }
        PendingPermissionAllowlistOwner::Apex(module_name) => {
            allowlist.ensure_apex_package(module_name, package_name)
        }
    }
}

fn set_permission_allowlist_state(
    allowlist: &mut PermissionAllowlist,
    owner: &PendingPermissionAllowlistOwner,
    package_name: &str,
    permission_name: String,
    allowed: bool,
) {
    match owner {
        PendingPermissionAllowlistOwner::Oem => {
            allowlist.set_oem_state(package_name, permission_name, allowed)
        }
        PendingPermissionAllowlistOwner::Privileged(partition) => {
            allowlist.set_privileged_state(*partition, package_name, permission_name, allowed)
        }
        PendingPermissionAllowlistOwner::Apex(module_name) => {
            allowlist.set_apex_state(module_name, package_name, permission_name, allowed)
        }
    }
}

/// One XML document failure, including Java's construction-fatal configuration branches.
#[derive(Debug)]
pub enum SystemConfigParseError {
    Thrown { reason: Box<SystemConfigParseError>, exception: exception::ConfigException },
    Xml(xml::reader::Error),
    MissingRoot,
    UnexpectedRoot(String),
    DepthUnderflow,
    DuplicatePermission(String),
    AndroidNamespaceNamedActor {
        actor_name: String,
        package_name: String,
    },
    DuplicateNamedActor {
        namespace: String,
        actor_name: String,
        existing_package: String,
        package_name: String,
    },
    DuplicateOverlayConfigSignature {
        existing_package: String,
        package_name: String,
    },
    MultipleModulesInstallers,
}

impl SystemConfigParseError {
    fn thrown(self) -> Self {
        assert!(self.is_fatal(), "only original unchecked configuration branches");
        let exception = exception::ConfigException::new(&self.to_string());
        Self::Thrown { reason: Box::new(self), exception }
    }

    pub fn exception(&self) -> Option<&native_future_task_abi::Completion> {
        match self { Self::Thrown { exception, .. } => Some(&exception.0), _ => None }
    }

    fn is_fatal(&self) -> bool {
        matches!(
            self,
            Self::Thrown { .. } | Self::DuplicatePermission(_)
                | Self::AndroidNamespaceNamedActor { .. }
                | Self::DuplicateNamedActor { .. }
                | Self::DuplicateOverlayConfigSignature { .. }
                | Self::MultipleModulesInstallers
        )
    }
}

impl fmt::Display for SystemConfigParseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Thrown { reason, .. } => reason.fmt(formatter),
            Self::Xml(error) => write!(formatter, "SystemConfig XML: {error}"),
            Self::MissingRoot => formatter.write_str("SystemConfig XML has no root element"),
            Self::UnexpectedRoot(root) => {
                write!(formatter, "unexpected SystemConfig root {root:?}")
            }
            Self::DepthUnderflow => formatter.write_str("SystemConfig XML depth underflow"),
            Self::DuplicatePermission(name) => {
                write!(formatter, "Duplicate permission definition for {name}")
            }
            Self::AndroidNamespaceNamedActor {
                actor_name,
                package_name,
            } => write!(
                formatter,
                "Defining {actor_name} as {package_name} for the android namespace is not allowed"
            ),
            Self::DuplicateNamedActor {
                namespace,
                actor_name,
                existing_package,
                package_name,
            } => write!(
                formatter,
                "Duplicate actor definition for {namespace}/{actor_name}; defined as both {existing_package} and {package_name}"
            ),
            Self::DuplicateOverlayConfigSignature {
                existing_package,
                package_name,
            } => write!(
                formatter,
                "Reference signature package defined as both {existing_package} and {package_name}"
            ),
            Self::MultipleModulesInstallers => formatter.write_str("Multiple modules installers"),
        }
    }
}

impl std::error::Error for SystemConfigParseError {}

/// Fatal construction failure for the shared owner.
#[derive(Debug)]
pub enum SystemConfigLoadError {
    FeatureEnvironment(FeatureEnvironmentError),
    Property(String, String),
    FatalConfiguration {
        path: PathBuf,
        error: Box<SystemConfigParseError>,
    },
}

impl fmt::Display for SystemConfigLoadError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FeatureEnvironment(error) => error.fmt(formatter),
            Self::Property(name, error) => write!(formatter, "property {name}: {error}"),
            Self::FatalConfiguration { path, error } => {
                write!(formatter, "{error} while reading {}", path.display())
            }
        }
    }
}

impl std::error::Error for SystemConfigLoadError {}

impl SystemConfigLoadError {
    /// The same producer exception, without a new stack capture or path-suffixed message.
    pub fn exception(&self) -> Option<&native_future_task_abi::Completion> {
        match self { Self::FatalConfiguration { error, .. } => error.exception(), _ => None }
    }
}

#[derive(Debug)]
enum SystemConfigFileError {
    Io(io::Error),
    Parse(SystemConfigParseError),
}

impl fmt::Display for SystemConfigFileError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => error.fmt(formatter),
            Self::Parse(error) => error.fmt(formatter),
        }
    }
}

/// Returns readable XML files in filesystem enumeration order, moving only the exact
/// `etc/permissions/platform.xml` file to the end as Java SystemConfig does.
pub(crate) fn configuration_files(directory: &Path) -> Result<Vec<PathBuf>, io::Error> {
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut files = Vec::new();
    let mut platform = None;
    for entry in entries {
        let path = entry?.path();
        if !path.is_file() {
            continue;
        }
        if path
            .to_string_lossy()
            .ends_with("etc/permissions/platform.xml")
        {
            platform = Some(path);
            continue;
        }
        if path.extension().and_then(|extension| extension.to_str()) == Some("xml") {
            files.push(path);
        }
    }
    if let Some(platform) = platform {
        files.push(platform);
    }
    Ok(files)
}

fn attribute<'a>(attributes: &'a [OwnedAttribute], name: &str) -> Option<&'a str> {
    attributes
        .iter()
        .find(|attribute| attribute.name.local_name == name)
        .map(|attribute| attribute.value.as_str())
}

fn push_warning(warnings: &mut Vec<SystemConfigWarning>, path: PathBuf, message: String) {
    warnings.push(SystemConfigWarning { path, message });
}

#[cfg(target_os = "android")]
static SYSTEM_CONFIG: OnceCell<Arc<SystemConfig>> = OnceCell::new();

/// Returns an `Arc` clone of the one process-shared Android SystemConfig instance.
///
/// Every successful call refers to the allocation retained by `SYSTEM_CONFIG`; this is the
/// owner-sharing boundary for Package, Permission, User, and later system-server consumers.
#[cfg(target_os = "android")]
pub fn android_system_config() -> Result<Arc<SystemConfig>, SystemConfigLoadError> {
    SYSTEM_CONFIG
        .get_or_try_init(read_android_system_config)
        .map(Arc::clone)
}

#[cfg(target_os = "android")]
fn read_android_system_config() -> Result<Arc<SystemConfig>, SystemConfigLoadError> {
    let environment =
        FeatureEnvironment::detect().map_err(SystemConfigLoadError::FeatureEnvironment)?;
    let current_sdk = device_property_i32("ro.build.version.sdk", 34)?;
    let roots = PartitionRoots::default();
    let source_environment = SourceEnvironment {
        device_initial_sdk: environment.device_initial_sdk,
        vendor_sku: environment.vendor_sku.clone(),
        hardware_sku: environment.hardware_sku.clone(),
        system_process: unsafe {
            // SAFETY: getuid has no arguments and no failure mode.
            getuid()
        } == 1000,
    };
    let mut sources = partition_sources(&roots, &source_environment);
    if let Err(error) =
        append_active_apex_sources(&mut sources, &roots.apex, source_environment.system_process)
    {
        // FileUtils.listFilesOrEmpty returns an empty list on this branch in AOSP.
        let mut config =
            SystemConfig::read_sources(current_sdk, &sources, &environment, &AndroidIdResolver)?;
        config.warnings.push(SystemConfigWarning {
            path: roots.apex.clone(),
            message: error.to_string(),
        });
        config.read_public_native_libraries(&roots);
        return Ok(Arc::new(config));
    }
    let mut config =
        SystemConfig::read_sources(current_sdk, &sources, &environment, &AndroidIdResolver)?;
    config.read_public_native_libraries(&roots);
    Ok(Arc::new(config))
}

#[cfg(target_os = "android")]
fn device_property(name: &str) -> Result<Option<String>, SystemConfigLoadError> {
    rustutils::system_properties::read(name)
        .map_err(|error| SystemConfigLoadError::Property(name.to_owned(), error.to_string()))
}

#[cfg(target_os = "android")]
fn device_property_i32(name: &str, default: i32) -> Result<i32, SystemConfigLoadError> {
    Ok(device_property(name)?
        .and_then(|value| value.parse().ok())
        .unwrap_or(default))
}

#[cfg(target_os = "android")]
extern "C" {
    fn getuid() -> u32;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[derive(Default)]
    struct Resolver {
        uids: BTreeMap<String, i32>,
        gids: BTreeMap<String, i32>,
    }

    impl IdResolver for Resolver {
        fn uid_for_name(&self, name: &str) -> i32 {
            name.parse()
                .unwrap_or_else(|_| *self.uids.get(name).unwrap_or(&-1))
        }

        fn gid_for_name(&self, name: &str) -> i32 {
            name.parse()
                .unwrap_or_else(|_| *self.gids.get(name).unwrap_or(&-1))
        }
    }

    fn resolver() -> Resolver {
        Resolver {
            uids: BTreeMap::from([("system".to_owned(), 1000)]),
            gids: BTreeMap::from([("shell".to_owned(), 2000), ("net".to_owned(), 3003)]),
        }
    }

    #[test]
    fn parses_permission_gid_assignment_and_ordered_split_semantics() {
        let mut config = SystemConfig::new(34);
        config
            .parse_document(
                br#"<permissions>
                    <group gid="shell"/>
                    <group gid="unknown"/>
                    <permission name="android.permission.NET" perUser="TRUE">
                        <group gid="net"/><group gid="unknown"/>
                    </permission>
                    <assign-permission name="android.permission.NET" uid="system"/>
                    <assign-permission name="ignored" uid="unknown"/>
                    <split-permission name="old" targetSdk="30">
                        <new-permission name="new.one"/>
                        <new-permission name="new.one"/>
                    </split-permission>
                    <split-permission name="future"><new-permission name="new.two"/></split-permission>
                    <split-permission name="bad" targetSdk="x"><new-permission name="no"/></split-permission>
                </permissions>"#
                    .as_slice(),
                SourcePolicy::ALL,
                false,
                &resolver(),
                |_| true,
            )
            .unwrap();
        assert_eq!(config.permissions().global_gids(), [2000, -1]);
        let permission = config
            .permissions()
            .permission("android.permission.NET")
            .unwrap();
        assert_eq!(permission.gids(), [3003, -1]);
        assert!(permission.per_user());
        assert!(config.permissions().system_permissions()[&1000].contains("android.permission.NET"));
        assert_eq!(config.permissions().split_permissions().len(), 2);
        assert_eq!(
            config.permissions().split_permissions()[0].new_permissions(),
            ["new.one", "new.one"]
        );
        assert_eq!(
            config.permissions().split_permissions()[1].target_sdk(),
            10_001
        );
    }

    #[test]
    fn partition_policy_rejects_disallowed_permission_and_global_gid_tags() {
        let mut config = SystemConfig::new(34);
        config
            .parse_document(
                b"<permissions><group gid=\"shell\"/><permission name=\"p\"><group gid=\"net\"/></permission><feature name=\"f\"/><library name=\"l\" file=\"/l\"/></permissions>".as_slice(),
                SourcePolicy::selected(true, true, false, false, false, false),
                false,
                &resolver(),
                |_| true,
            )
            .unwrap();
        assert!(config.permissions().global_gids().is_empty());
        assert!(config.permissions().permission("p").is_none());
        assert!(config.features().has("f", 0));
        assert!(config.shared_libraries().library("l").is_some());
    }

    #[test]
    fn parses_backup_transport_components_with_component_name_semantics() {
        let mut config = SystemConfig::new(34);
        config
            .parse_document(
                br#"<permissions>
                    <backup-transport-whitelisted-service service="com.example/.Short"/>
                    <backup-transport-whitelisted-service service="com.example/com.example.Full"/>
                    <backup-transport-whitelisted-service service="com.example/.Short"/>
                    <backup-transport-whitelisted-service service="/.AcceptedByComponentName"/>
                    <backup-transport-whitelisted-service service="invalid"/>
                    <backup-transport-whitelisted-service service="com.example/"/>
                    <backup-transport-whitelisted-service/>
                </permissions>"#
                    .as_slice(),
                SourcePolicy::ALL,
                false,
                &resolver(),
                |_| true,
            )
            .unwrap();

        assert_eq!(config.backup_transport_allowlist().len(), 3);
        assert!(config.is_backup_transport_allowlisted("com.example", "com.example.Short"));
        assert!(config.is_backup_transport_allowlisted("com.example", "com.example.Full"));
        assert!(config.is_backup_transport_allowlisted("", ".AcceptedByComponentName"));
        assert_eq!(config.warnings().len(), 3);
        assert!(config
            .warnings()
            .iter()
            .any(|warning| warning.message().contains("without service")));
        assert_eq!(
            SystemConfigComponentName::unflatten("pkg/.Service")
                .unwrap()
                .flatten(),
            "pkg/pkg.Service"
        );
    }

    #[test]
    fn backup_transport_tag_obeys_allow_features_partition_gate() {
        let mut config = SystemConfig::new(34);
        config
            .parse_document(
                br#"<permissions>
                    <backup-transport-whitelisted-service service="com.example/.Transport"/>
                </permissions>"#
                    .as_slice(),
                SourcePolicy::selected(false, true, true, false, true, false),
                false,
                &resolver(),
                |_| true,
            )
            .unwrap();
        assert!(config.backup_transport_allowlist().is_empty());
        assert_eq!(config.warnings().len(), 1);
        assert!(config.warnings()[0]
            .message()
            .contains("not allowed in this partition"));
    }

    #[test]
    fn duplicate_config_permission_is_fatal_after_first_definition() {
        let mut config = SystemConfig::new(34);
        let error = config
            .parse_document(
                b"<permissions><permission name=\"p\"/><permission name=\"p\"/></permissions>"
                    .as_slice(),
                SourcePolicy::ALL,
                false,
                &resolver(),
                |_| true,
            )
            .unwrap_err();
        assert!(error.is_fatal());
        assert_eq!(error.to_string(), "Duplicate permission definition for p");
        assert!(!error.exception().unwrap().is_normal());
        assert!(config.permissions().permission("p").is_some());
        // Same existing fatal-construction regression, covering the other original throw sites.
        for (xml, message) in [
            ("<named-actor namespace=\"Android\" name=\"actor\" package=\"pkg\"/>",
                "Defining actor as pkg for the android namespace is not allowed"),
            ("<named-actor namespace=\"ns\" name=\"actor\" package=\"one\"/><named-actor namespace=\"ns\" name=\"actor\" package=\"two\"/>",
                "Duplicate actor definition for ns/actor; defined as both one and two"),
            ("<overlay-config-signature package=\"one\"/><overlay-config-signature package=\"two\"/>",
                "Reference signature package defined as both one and two"),
            ("<whitelisted-staged-installer package=\"one\" isModulesInstaller=\"true\"/><whitelisted-staged-installer package=\"two\" isModulesInstaller=\"true\"/>",
                "Multiple modules installers"),
        ] {
            let document = format!("<permissions>{xml}</permissions>");
            let error = SystemConfig::new(34).parse_document(document.as_bytes(),
                SourcePolicy::ALL, false, &resolver(), |_| true).unwrap_err();
            assert!(error.is_fatal());
            assert_eq!(error.to_string(), message);
            let original = error.exception().unwrap();
            let retained = original.clone();
            let first = original.clone_failure();
            let second = retained.clone_failure();
            assert_eq!(first.error.payload, second.error.payload);
            assert!(first.readout.operations.runtime_exception);
            unsafe {
                first.error.destroy.unwrap()(first.error.payload);
                second.error.destroy.unwrap()(second.error.payload);
            }
        }
    }

    #[test]
    fn only_exact_permissions_platform_path_is_deferred() {
        assert!(Path::new("/system/etc/permissions/platform.xml")
            .to_string_lossy()
            .ends_with("etc/permissions/platform.xml"));
        assert!(!Path::new("/system/etc/sysconfig/platform.xml")
            .to_string_lossy()
            .ends_with("etc/permissions/platform.xml"));
        assert!(!Path::new("/vendor/etc/permissions/sku_x/platform.xml")
            .to_string_lossy()
            .ends_with("etc/permissions/platform.xml"));
    }

    #[cfg(target_os = "android")]
    #[test]
    fn live_system_process_snapshot_has_reference_core_entries() {
        if unsafe { getuid() } != 1000 {
            return;
        }
        let config = android_system_config().unwrap();
        let same_config = android_system_config().unwrap();
        assert!(Arc::ptr_eq(&config, &same_config));
        assert!(config.features().has("android.software.app_enumeration", 0));
        assert!(config
            .permissions()
            .permission("android.permission.BLUETOOTH_ADMIN")
            .is_some());
        assert!(!config.permissions().split_permissions().is_empty());
    }
}
