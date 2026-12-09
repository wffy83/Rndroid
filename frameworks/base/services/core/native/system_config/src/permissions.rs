// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};

/// Image/APEX namespace which owns one privileged-app permission allowlist.
///
/// Android keeps these maps separate so a vendor XML cannot authorize a system/product app (and
/// vice versa).  The selected namespace is a Package partition fact, not a caller preference.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PrivilegedPermissionPartition {
    System,
    Vendor,
    Product,
    SystemExt,
}

type PackagePermissionStates = BTreeMap<String, BTreeMap<String, bool>>;

/// API-34 `PermissionAllowlist`: explicit allow/deny state from SystemConfig XML.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PermissionAllowlist {
    oem: PackagePermissionStates,
    privileged: PackagePermissionStates,
    vendor_privileged: PackagePermissionStates,
    product_privileged: PackagePermissionStates,
    system_ext_privileged: PackagePermissionStates,
    apex_privileged: BTreeMap<String, PackagePermissionStates>,
}

impl PermissionAllowlist {
    /// Returns the explicit OEM grant/deny state, or `None` when the XML had no decision.
    pub fn oem_state(&self, package_name: &str, permission_name: &str) -> Option<bool> {
        permission_state(&self.oem, package_name, permission_name)
    }

    /// Returns the explicit non-APEX privileged-app grant/deny state in its owning partition.
    pub fn privileged_state(
        &self,
        partition: PrivilegedPermissionPartition,
        package_name: &str,
        permission_name: &str,
    ) -> Option<bool> {
        let allowlist = match partition {
            PrivilegedPermissionPartition::System => &self.privileged,
            PrivilegedPermissionPartition::Vendor => &self.vendor_privileged,
            PrivilegedPermissionPartition::Product => &self.product_privileged,
            PrivilegedPermissionPartition::SystemExt => &self.system_ext_privileged,
        };
        permission_state(allowlist, package_name, permission_name)
    }

    /// Returns the explicit grant/deny state bundled by one active APEX module.
    pub fn apex_privileged_state(
        &self,
        module_name: &str,
        package_name: &str,
        permission_name: &str,
    ) -> Option<bool> {
        self.apex_privileged
            .get(module_name)
            .and_then(|allowlist| permission_state(allowlist, package_name, permission_name))
    }

    pub(crate) fn ensure_privileged_package(
        &mut self,
        partition: PrivilegedPermissionPartition,
        package_name: &str,
    ) {
        self.privileged_map_mut(partition)
            .entry(package_name.to_owned())
            .or_default();
    }

    pub(crate) fn set_privileged_state(
        &mut self,
        partition: PrivilegedPermissionPartition,
        package_name: &str,
        permission_name: String,
        allowed: bool,
    ) {
        self.privileged_map_mut(partition)
            .entry(package_name.to_owned())
            .or_default()
            .insert(permission_name, allowed);
    }

    pub(crate) fn ensure_apex_package(&mut self, module_name: &str, package_name: &str) {
        self.apex_privileged
            .entry(module_name.to_owned())
            .or_default()
            .entry(package_name.to_owned())
            .or_default();
    }

    pub(crate) fn set_apex_state(
        &mut self,
        module_name: &str,
        package_name: &str,
        permission_name: String,
        allowed: bool,
    ) {
        self.apex_privileged
            .entry(module_name.to_owned())
            .or_default()
            .entry(package_name.to_owned())
            .or_default()
            .insert(permission_name, allowed);
    }

    pub(crate) fn ensure_oem_package(&mut self, package_name: &str) {
        self.oem.entry(package_name.to_owned()).or_default();
    }

    pub(crate) fn set_oem_state(
        &mut self,
        package_name: &str,
        permission_name: String,
        allowed: bool,
    ) {
        self.oem
            .entry(package_name.to_owned())
            .or_default()
            .insert(permission_name, allowed);
    }

    fn privileged_map_mut(
        &mut self,
        partition: PrivilegedPermissionPartition,
    ) -> &mut PackagePermissionStates {
        match partition {
            PrivilegedPermissionPartition::System => &mut self.privileged,
            PrivilegedPermissionPartition::Vendor => &mut self.vendor_privileged,
            PrivilegedPermissionPartition::Product => &mut self.product_privileged,
            PrivilegedPermissionPartition::SystemExt => &mut self.system_ext_privileged,
        }
    }
}

fn permission_state(
    allowlist: &PackagePermissionStates,
    package_name: &str,
    permission_name: &str,
) -> Option<bool> {
    allowlist
        .get(package_name)
        .and_then(|permissions| permissions.get(permission_name))
        .copied()
}

/// Android's `Process.getUidForName` / `getGidForName` lookup boundary.
pub trait IdResolver {
    /// Returns `-1` for an unknown name, including an empty string.
    fn uid_for_name(&self, name: &str) -> i32;
    /// Returns `-1` for an unknown name, including an empty string.
    fn gid_for_name(&self, name: &str) -> i32;
}

/// Production resolver backed by the same bionic passwd/group database used by `Process` JNI.
#[cfg(target_os = "android")]
#[derive(Clone, Copy, Debug, Default)]
pub struct AndroidIdResolver;

#[cfg(target_os = "android")]
impl IdResolver for AndroidIdResolver {
    fn uid_for_name(&self, name: &str) -> i32 {
        unsafe {
            // SAFETY: the bridge only reads exactly `len` bytes during the call.
            native_system_config_uid_for_name(name.as_ptr().cast(), name.len())
        }
    }

    fn gid_for_name(&self, name: &str) -> i32 {
        unsafe {
            // SAFETY: the bridge only reads exactly `len` bytes during the call.
            native_system_config_gid_for_name(name.as_ptr().cast(), name.len())
        }
    }
}

#[cfg(target_os = "android")]
extern "C" {
    fn native_system_config_uid_for_name(value: *const std::ffi::c_char, len: usize) -> i32;
    fn native_system_config_gid_for_name(value: *const std::ffi::c_char, len: usize) -> i32;
}

/// One `<permission>` entry from SystemConfig.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConfigPermission {
    name: String,
    gids: Vec<i32>,
    per_user: bool,
}

impl ConfigPermission {
    pub(crate) fn new(name: String, per_user: bool) -> Self {
        Self {
            name,
            gids: Vec::new(),
            per_user,
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Raw values include `-1` when Android's name resolver does not know a declared GID.
    pub fn gids(&self) -> &[i32] {
        &self.gids
    }

    pub fn per_user(&self) -> bool {
        self.per_user
    }

    pub(crate) fn push_gid(&mut self, gid: i32) {
        self.gids.push(gid);
    }
}

/// One ordered `<split-permission>` compatibility rule.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConfigSplitPermission {
    split_permission: String,
    new_permissions: Vec<String>,
    target_sdk: i32,
}

impl ConfigSplitPermission {
    pub(crate) fn new(
        split_permission: String,
        new_permissions: Vec<String>,
        target_sdk: i32,
    ) -> Self {
        Self {
            split_permission,
            new_permissions,
            target_sdk,
        }
    }

    pub fn split_permission(&self) -> &str {
        &self.split_permission
    }

    pub fn new_permissions(&self) -> &[String] {
        &self.new_permissions
    }

    pub fn target_sdk(&self) -> i32 {
        self.target_sdk
    }
}

/// Permission/GID projection owned by the shared Android SystemConfig instance.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PermissionConfig {
    global_gids: Vec<i32>,
    system_permissions: BTreeMap<u32, BTreeSet<String>>,
    permissions: BTreeMap<String, ConfigPermission>,
    permission_order: Vec<String>,
    split_permissions: Vec<ConfigSplitPermission>,
}

impl PermissionConfig {
    /// Global GIDs in declaration order, including duplicates and unknown `-1` values.
    pub fn global_gids(&self) -> &[i32] {
        &self.global_gids
    }

    /// Built-in UID permission grants.
    pub fn system_permissions(&self) -> &BTreeMap<u32, BTreeSet<String>> {
        &self.system_permissions
    }

    /// Config permission definitions in Android ArrayMap insertion order.
    pub fn permissions(&self) -> impl Iterator<Item = &ConfigPermission> {
        self.permission_order
            .iter()
            .filter_map(|name| self.permissions.get(name))
    }

    pub fn permission(&self, name: &str) -> Option<&ConfigPermission> {
        self.permissions.get(name)
    }

    /// Split rules in file/declaration order.
    pub fn split_permissions(&self) -> &[ConfigSplitPermission] {
        &self.split_permissions
    }

    pub(crate) fn push_global_gid(&mut self, gid: i32) {
        self.global_gids.push(gid);
    }

    pub(crate) fn insert_permission(&mut self, name: String, per_user: bool) -> Result<(), String> {
        if self.permissions.contains_key(&name) {
            return Err(name);
        }
        self.permission_order.push(name.clone());
        self.permissions
            .insert(name.clone(), ConfigPermission::new(name, per_user));
        Ok(())
    }

    pub(crate) fn permission_mut(&mut self, name: &str) -> Option<&mut ConfigPermission> {
        self.permissions.get_mut(name)
    }

    pub(crate) fn assign_permission(&mut self, uid: u32, permission: String) {
        self.system_permissions
            .entry(uid)
            .or_default()
            .insert(permission);
    }

    pub(crate) fn push_split_permission(&mut self, split: ConfigSplitPermission) {
        self.split_permissions.push(split);
    }
}
