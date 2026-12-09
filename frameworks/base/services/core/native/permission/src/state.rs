// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/pm/permission/Permission.java
// Copyright (C) 2006 The Android Open Source Project

//! Permission definitions and per-user UID grant state.
//!
//! The data layout follows Android 14's `PermissionRegistry`, `DevicePermissionState`,
//! `UserPermissionState`, and `UidPermissionState`, without retaining their Java object graph.

use native_permission_persistence::{RuntimePermissionRecord, RuntimePermissionsDocument};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

/// Android UID range allocated to each user.
pub const PER_USER_RANGE: u32 = 100_000;
/// Android permission check success value.
pub const PERMISSION_GRANTED: i32 = 0;
/// Android permission check denial value.
pub const PERMISSION_DENIED: i32 = -1;

/// Base protection-level mask from `PermissionInfo`.
pub const PROTECTION_MASK_BASE: u32 = 0x0f;
/// Normal permission base protection.
pub const PROTECTION_NORMAL: u32 = 0;
/// Runtime/dangerous permission base protection.
pub const PROTECTION_DANGEROUS: u32 = 1;
/// Signature permission base protection.
pub const PROTECTION_SIGNATURE: u32 = 2;
/// Internal permission base protection.
pub const PROTECTION_INTERNAL: u32 = 4;
/// Permission may be granted to instant applications.
pub const PROTECTION_FLAG_INSTANT: u32 = 0x1000;
/// Permission gates a corresponding AppOp.
pub const PROTECTION_FLAG_APPOP: u32 = 0x40;
/// Development permission whose explicit grant is mutable like API-34 install state.
pub const PROTECTION_FLAG_DEVELOPMENT: u32 = 0x20;
/// Signature permission whose grant is managed by the Role controller.
pub const PROTECTION_FLAG_ROLE: u32 = 0x0400_0000;
/// Manifest permission was removed and is retained only for compatibility.
pub const PERMISSION_INFO_FLAG_REMOVED: u32 = 1 << 1;
/// Runtime permission is hard restricted by platform policy.
pub const PERMISSION_INFO_FLAG_HARD_RESTRICTED: u32 = 1 << 2;
/// Runtime permission is soft restricted by platform policy.
pub const PERMISSION_INFO_FLAG_SOFT_RESTRICTED: u32 = 1 << 3;
/// Grant state was fixed by the system and cannot be revoked by PermissionController.
pub const FLAG_PERMISSION_SYSTEM_FIXED: u32 = 1 << 4;
/// Permission was granted by Android's default-permission policy.
pub const FLAG_PERMISSION_GRANTED_BY_DEFAULT: u32 = 1 << 5;
/// PermissionController one-time persistence may update this user-decision bit.
pub const FLAG_PERMISSION_USER_SET: u32 = 1 << 0;
/// PermissionController one-time persistence may update this fixed user-decision bit.
pub const FLAG_PERMISSION_USER_FIXED: u32 = 1 << 1;
/// PermissionController persists the current device-policy fixed bit.
pub const FLAG_PERMISSION_POLICY_FIXED: u32 = 1 << 2;
/// Compatibility-revoked grant marker.
pub const FLAG_PERMISSION_REVOKED_COMPAT: u32 = 1 << 3;
/// Legacy permission review marker.
pub const FLAG_PERMISSION_REVIEW_REQUIRED: u32 = 1 << 6;
/// Permission is revoked once an application explicitly requests it.
pub const FLAG_PERMISSION_REVOKE_WHEN_REQUESTED: u32 = 1 << 7;
/// PermissionController classified a granted permission as user-sensitive.
pub const FLAG_PERMISSION_USER_SENSITIVE_WHEN_GRANTED: u32 = 1 << 8;
/// PermissionController classified a denied permission as user-sensitive.
pub const FLAG_PERMISSION_USER_SENSITIVE_WHEN_DENIED: u32 = 1 << 9;
/// Installer-controlled restricted-permission exemption.
pub const FLAG_PERMISSION_RESTRICTION_INSTALLER_EXEMPT: u32 = 1 << 11;
/// System-controlled restricted-permission exemption.
pub const FLAG_PERMISSION_RESTRICTION_SYSTEM_EXEMPT: u32 = 1 << 12;
/// Upgrade-time restricted-permission exemption.
pub const FLAG_PERMISSION_RESTRICTION_UPGRADE_EXEMPT: u32 = 1 << 13;
/// Restricted-permission policy must be applied to this grant.
pub const FLAG_PERMISSION_APPLY_RESTRICTION: u32 = 1 << 14;
/// Permission grant is owned by one or more held roles.
pub const FLAG_PERMISSION_GRANTED_BY_ROLE: u32 = 1 << 15;
/// One-time grant marker.
pub const FLAG_PERMISSION_ONE_TIME: u32 = 1 << 16;
/// Auto-revoke marker cleared by explicit PermissionController persistence.
pub const FLAG_PERMISSION_AUTO_REVOKED: u32 = 1 << 17;
/// Selected location accuracy marker.
pub const FLAG_PERMISSION_SELECTED_LOCATION_ACCURACY: u32 = 1 << 19;

/// Complete API-34 public/system permission flag mask.
pub const MASK_PERMISSION_FLAGS_ALL: u32 = FLAG_PERMISSION_USER_SET
    | FLAG_PERMISSION_USER_FIXED
    | FLAG_PERMISSION_POLICY_FIXED
    | FLAG_PERMISSION_REVOKED_COMPAT
    | FLAG_PERMISSION_SYSTEM_FIXED
    | FLAG_PERMISSION_GRANTED_BY_DEFAULT
    | FLAG_PERMISSION_REVIEW_REQUIRED
    | FLAG_PERMISSION_REVOKE_WHEN_REQUESTED
    | FLAG_PERMISSION_USER_SENSITIVE_WHEN_GRANTED
    | FLAG_PERMISSION_USER_SENSITIVE_WHEN_DENIED
    | FLAG_PERMISSION_RESTRICTION_INSTALLER_EXEMPT
    | FLAG_PERMISSION_RESTRICTION_SYSTEM_EXEMPT
    | FLAG_PERMISSION_RESTRICTION_UPGRADE_EXEMPT
    | FLAG_PERMISSION_APPLY_RESTRICTION
    | FLAG_PERMISSION_GRANTED_BY_ROLE
    | FLAG_PERMISSION_ONE_TIME
    | FLAG_PERMISSION_AUTO_REVOKED;

const ONE_TIME_CONTROLLER_FLAG_MASK: u32 = FLAG_PERMISSION_USER_SET
    | FLAG_PERMISSION_USER_FIXED
    | FLAG_PERMISSION_POLICY_FIXED
    | FLAG_PERMISSION_REVOKED_COMPAT
    | FLAG_PERMISSION_REVIEW_REQUIRED
    | FLAG_PERMISSION_ONE_TIME
    | FLAG_PERMISSION_AUTO_REVOKED
    | FLAG_PERMISSION_SELECTED_LOCATION_ACCURACY;

/// Flag bits changed by Android 14 RoleController's `Permissions` helper.
pub const ROLE_CONTROLLER_FLAG_MASK: u32 = FLAG_PERMISSION_USER_SET
    | FLAG_PERMISSION_USER_FIXED
    | FLAG_PERMISSION_REVIEW_REQUIRED
    | FLAG_PERMISSION_GRANTED_BY_ROLE;

/// API-34 mask of installer, system, and upgrade exemptions from permission restrictions.
pub const FLAGS_PERMISSION_RESTRICTION_ANY_EXEMPT: u32 =
    FLAG_PERMISSION_RESTRICTION_INSTALLER_EXEMPT
        | FLAG_PERMISSION_RESTRICTION_SYSTEM_EXEMPT
        | FLAG_PERMISSION_RESTRICTION_UPGRADE_EXEMPT;

// `HealthConnectManager.isHealthPermission()` first resolves this installed group through
// PackageManager, then considers only declarations owned by that group's package.  The name
// prefix is an additional API-34 predicate, never the source of membership by itself.
const HEALTH_PERMISSION_GROUP: &str = "android.permission-group.HEALTH";
const HEALTH_PERMISSION_PREFIX: &str = "android.permission.health.";

/// API-34's static `PermissionMapping.PLATFORM_PERMISSIONS` projection.
///
/// The Health mapping remains declaration-driven: Permission's reconciled Health definitions
/// carry the installed Health group, exactly as PermissionController adds that dynamic mapping
/// after `HealthConnectManager` has resolved it.
fn api34_runtime_backup_platform_group(permission: &str) -> Option<&'static str> {
    match permission {
        "android.permission.READ_CONTACTS"
        | "android.permission.WRITE_CONTACTS"
        | "android.permission.GET_ACCOUNTS" => Some("android.permission-group.CONTACTS"),
        "android.permission.READ_CALENDAR" | "android.permission.WRITE_CALENDAR" => {
            Some("android.permission-group.CALENDAR")
        }
        "android.permission.SEND_SMS"
        | "android.permission.RECEIVE_SMS"
        | "android.permission.READ_SMS"
        | "android.permission.RECEIVE_MMS"
        | "android.permission.RECEIVE_WAP_PUSH"
        | "android.permission.READ_CELL_BROADCASTS" => Some("android.permission-group.SMS"),
        "android.permission.READ_EXTERNAL_STORAGE"
        | "android.permission.WRITE_EXTERNAL_STORAGE" => Some("android.permission-group.STORAGE"),
        "android.permission.READ_MEDIA_AUDIO" => Some("android.permission-group.READ_MEDIA_AURAL"),
        "android.permission.READ_MEDIA_IMAGES"
        | "android.permission.READ_MEDIA_VIDEO"
        | "android.permission.ACCESS_MEDIA_LOCATION"
        | "android.permission.READ_MEDIA_VISUAL_USER_SELECTED" => {
            Some("android.permission-group.READ_MEDIA_VISUAL")
        }
        "android.permission.ACCESS_FINE_LOCATION"
        | "android.permission.ACCESS_COARSE_LOCATION"
        | "android.permission.ACCESS_BACKGROUND_LOCATION" => {
            Some("android.permission-group.LOCATION")
        }
        "android.permission.BLUETOOTH_ADVERTISE"
        | "android.permission.BLUETOOTH_CONNECT"
        | "android.permission.BLUETOOTH_SCAN"
        | "android.permission.UWB_RANGING"
        | "android.permission.NEARBY_WIFI_DEVICES" => {
            Some("android.permission-group.NEARBY_DEVICES")
        }
        "android.permission.READ_CALL_LOG"
        | "android.permission.WRITE_CALL_LOG"
        | "android.permission.PROCESS_OUTGOING_CALLS" => Some("android.permission-group.CALL_LOG"),
        "android.permission.READ_PHONE_STATE"
        | "android.permission.READ_PHONE_NUMBERS"
        | "android.permission.CALL_PHONE"
        | "android.permission.ADD_VOICEMAIL"
        | "android.permission.USE_SIP"
        | "android.permission.ANSWER_PHONE_CALLS"
        | "android.permission.ACCEPT_HANDOVER" => Some("android.permission-group.PHONE"),
        "android.permission.RECORD_AUDIO" | "android.permission.RECORD_BACKGROUND_AUDIO" => {
            Some("android.permission-group.MICROPHONE")
        }
        "android.permission.ACTIVITY_RECOGNITION" => {
            Some("android.permission-group.ACTIVITY_RECOGNITION")
        }
        "android.permission.CAMERA" | "android.permission.BACKGROUND_CAMERA" => {
            Some("android.permission-group.CAMERA")
        }
        "android.permission.BODY_SENSORS" | "android.permission.BODY_SENSORS_BACKGROUND" => {
            Some("android.permission-group.SENSORS")
        }
        "android.permission.POST_NOTIFICATIONS" => Some("android.permission-group.NOTIFICATIONS"),
        _ => None,
    }
}

fn runtime_backup_permission_visible(
    definition: &PermissionDefinition,
    flags: u32,
    target_sdk_version: i32,
) -> bool {
    if !definition.is_reconciled() || !definition.is_runtime() || definition.is_removed() {
        return false;
    }
    if definition.is_hard_restricted() && flags & FLAGS_PERMISSION_RESTRICTION_ANY_EXEMPT == 0 {
        return false;
    }
    if definition.is_soft_restricted()
        && matches!(
            definition.name(),
            "android.permission.READ_EXTERNAL_STORAGE"
                | "android.permission.WRITE_EXTERNAL_STORAGE"
        )
        && flags & FLAGS_PERMISSION_RESTRICTION_ANY_EXEMPT == 0
        && target_sdk_version < 29
    {
        return false;
    }
    true
}

/// One ordered `SystemConfig` split-permission compatibility rule.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SplitPermissionInfo {
    split_permission: String,
    new_permissions: Vec<String>,
    target_sdk: i32,
}

impl SplitPermissionInfo {
    /// Creates one rule after `SystemConfig` XML validation.
    pub fn new(
        split_permission: impl Into<String>,
        new_permissions: Vec<String>,
        target_sdk: i32,
    ) -> Self {
        Self {
            split_permission: split_permission.into(),
            new_permissions,
            target_sdk,
        }
    }

    /// Legacy permission whose request triggers expansion.
    pub fn split_permission(&self) -> &str {
        &self.split_permission
    }

    /// Permissions added in declared order.
    pub fn new_permissions(&self) -> &[String] {
        &self.new_permissions
    }

    /// Expansion applies when the package target SDK is strictly below this value.
    pub fn target_sdk(&self) -> i32 {
        self.target_sdk
    }
}

/// Permission definition source.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PermissionType {
    /// Declared in an APK manifest.
    Manifest,
    /// Declared by platform system configuration.
    Config,
    /// Added under an owned permission tree at runtime.
    Dynamic,
}

/// One installed permission-group identity used during PermissionController grouping.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PermissionGroupDefinition {
    name: Arc<str>,
    package_name: String,
}

impl PermissionGroupDefinition {
    /// Creates one reconciled group definition.
    pub fn new(name: impl Into<String>, package_name: impl Into<String>) -> Self {
        let name: String = name.into();
        Self {
            name: name.into(),
            package_name: package_name.into(),
        }
    }

    /// Fully-qualified group name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Package owning the installed group.
    pub fn package_name(&self) -> &str {
        &self.package_name
    }
}

/// One reconciled Permission definition.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PermissionDefinition {
    name: Arc<str>,
    package_name: String,
    permission_type: PermissionType,
    protection_level: u32,
    flags: u32,
    group: Option<String>,
    background_permission: Option<String>,
    non_localized_label: Option<String>,
    non_localized_description: Option<String>,
    icon: u32,
    uid: u32,
    gids: Vec<i32>,
    gids_per_user: bool,
    reconciled: bool,
}

impl PermissionDefinition {
    /// Creates one owner definition.
    pub fn new(
        name: impl Into<String>,
        package_name: impl Into<String>,
        permission_type: PermissionType,
        protection_level: u32,
        flags: u32,
        uid: u32,
    ) -> Self {
        let name: String = name.into();
        Self {
            name: name.into(),
            package_name: package_name.into(),
            permission_type,
            protection_level,
            flags,
            group: None,
            background_permission: None,
            non_localized_label: None,
            non_localized_description: None,
            icon: 0,
            uid,
            gids: Vec::new(),
            gids_per_user: false,
            reconciled: true,
        }
    }

    /// Adds the supplementary GIDs supplied by this permission.
    pub fn with_gids(mut self, gids: Vec<i32>, per_user: bool) -> Self {
        self.gids = gids;
        self.gids_per_user = per_user;
        self
    }

    /// Retains fields stored outside PermissionInfo by API-34 Permission.createOrUpdate.
    /// The Permission owner must authorize the manifest/owner association before calling this.
    pub fn with_retained_definition_state(mut self, existing: &Self) -> Self {
        self.permission_type = existing.permission_type;
        self.gids = existing.gids.clone();
        self.gids_per_user = existing.gids_per_user;
        self
    }

    /// Adds the manifest permission group consumed by PermissionController policy.
    pub fn with_group(mut self, group: Option<String>) -> Self {
        self.group = group;
        self
    }

    /// Adds the platform-only permission which extends this permission into background access.
    pub fn with_background_permission(mut self, background_permission: Option<String>) -> Self {
        self.background_permission = background_permission;
        self
    }

    /// Adds dynamic/manifest display text retained by Native Framework queries.
    pub fn with_non_localized_text(
        mut self,
        label: Option<String>,
        description: Option<String>,
    ) -> Self {
        self.non_localized_label = label;
        self.non_localized_description = description;
        self
    }

    /// Fully-qualified permission name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Package owning the definition.
    pub fn package_name(&self) -> &str {
        &self.package_name
    }

    /// Definition source.
    pub fn permission_type(&self) -> PermissionType {
        self.permission_type
    }

    /// Complete `PermissionInfo.protectionLevel` bits.
    pub fn protection_level(&self) -> u32 {
        self.protection_level
    }

    /// Complete `PermissionInfo.flags` bits.
    pub fn flags(&self) -> u32 {
        self.flags
    }

    /// Manifest permission group before PermissionController's canonical platform mapping.
    pub fn group(&self) -> Option<&str> {
        self.group.as_deref()
    }

    /// Permission adding background access to this foreground permission.
    pub fn background_permission(&self) -> Option<&str> {
        self.background_permission.as_deref()
    }

    /// Manifest-supplied non-localized permission label, when present.
    pub fn non_localized_label(&self) -> Option<&str> {
        self.non_localized_label.as_deref()
    }

    /// Resource icon retained for LegacyPermission's dynamic-definition persistence.
    pub fn icon(&self) -> u32 {
        self.icon
    }

    /// Retains the original PermissionInfo icon without resolving resources in Permission.
    pub fn with_icon(mut self, icon: u32) -> Self {
        self.icon = icon;
        self
    }

    /// Manifest-supplied non-localized permission description, when present.
    pub fn non_localized_description(&self) -> Option<&str> {
        self.non_localized_description.as_deref()
    }

    /// Whether this compatibility-only definition is hidden from runtime permission groups.
    pub fn is_removed(&self) -> bool {
        self.flags & PERMISSION_INFO_FLAG_REMOVED != 0
    }

    /// Whether platform policy requires a restricted-permission exemption.
    pub fn is_hard_restricted(&self) -> bool {
        self.flags & PERMISSION_INFO_FLAG_HARD_RESTRICTED != 0
    }

    /// Whether platform policy applies a weaker soft-restricted grant.
    pub fn is_soft_restricted(&self) -> bool {
        self.flags & PERMISSION_INFO_FLAG_SOFT_RESTRICTED != 0
    }

    /// AppId owning the definition.
    pub fn uid(&self) -> u32 {
        self.uid
    }

    /// Whether the definition is runtime/dangerous.
    pub fn is_runtime(&self) -> bool {
        self.protection_level & PROTECTION_MASK_BASE == PROTECTION_DANGEROUS
    }

    /// Whether an instant application may hold this permission.
    pub fn is_instant(&self) -> bool {
        self.protection_level & PROTECTION_FLAG_INSTANT != 0
    }

    /// Whether the permission maps to AppOps policy.
    pub fn is_app_op(&self) -> bool {
        self.protection_level & PROTECTION_FLAG_APPOP != 0
    }

    /// Whether this signature permission is explicitly grantable for development tooling.
    pub fn is_development(&self) -> bool {
        self.protection_level & PROTECTION_FLAG_DEVELOPMENT != 0
    }

    /// Whether this non-runtime permission is granted and revoked by RoleController.
    pub fn is_role(&self) -> bool {
        self.protection_level & PROTECTION_FLAG_ROLE != 0
    }

    /// Whether granting or revoking the definition changes supplementary process GIDs.
    pub fn has_gids(&self) -> bool {
        !self.gids.is_empty()
    }

    /// Whether a currently installed manifest still reconciles this definition.
    pub fn is_reconciled(&self) -> bool {
        self.reconciled
    }

    /// Applies API 34 `Permission.setPermissionInfo(null)` while retaining the owner identity,
    /// definition type, appId, and GID fields stored outside `PermissionInfo` in AOSP.
    pub fn mark_unreconciled(&mut self) {
        self.flags = 0;
        self.group = None;
        self.background_permission = None;
        self.non_localized_label = None;
        self.non_localized_description = None;
        self.reconciled = false;
    }

    fn compute_gids(&self, user_id: u32) -> Vec<i32> {
        if self.gids_per_user {
            self.gids
                .iter()
                .map(|gid| {
                    if *gid < 0 {
                        *gid
                    } else {
                        (user_id * PER_USER_RANGE) as i32 + (*gid % PER_USER_RANGE as i32)
                    }
                })
                .collect()
        } else {
            self.gids.clone()
        }
    }
}

fn insert_definition_order<K: AsRef<str>>(order: &mut Vec<K>, name: K) {
    if order.iter().any(|entry| entry.as_ref() == name.as_ref()) { return; }
    let hash = |value: &str| value.encode_utf16().fold(0_i32,
        |current, unit| current.wrapping_mul(31).wrapping_add(i32::from(unit)));
    let name_hash = hash(name.as_ref());
    let index = order.partition_point(|entry| hash(entry.as_ref()) <= name_hash);
    order.insert(index, name);
}

/// Definition and app-op request registry.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PermissionRegistry {
    // Transaction snapshots share unchanged collections and declaration objects. Each owner
    // mutation detaches its collection/entry; app-op updates do not copy the definition table.
    // Each declaration shares its immutable name with the lookup and order indexes.
    permissions: Arc<BTreeMap<Arc<str>, Arc<PermissionDefinition>>>,
    permission_order: Arc<Vec<Arc<str>>>,
    permission_groups: Arc<BTreeMap<Arc<str>, Arc<PermissionGroupDefinition>>>,
    permission_trees: Arc<BTreeMap<Arc<str>, Arc<PermissionDefinition>>>,
    permission_tree_order: Arc<Vec<Arc<str>>>,
    app_op_packages: Arc<BTreeMap<String, BTreeSet<String>>>,
}

/// Immutable view of Permission's definition table for one policy pass.
pub struct PermissionDefinitionSnapshot(Arc<BTreeMap<Arc<str>, Arc<PermissionDefinition>>>);

impl PermissionDefinitionSnapshot {
    pub(crate) fn get(&self, name: &str) -> Option<&PermissionDefinition> {
        self.0.get(name).map(AsRef::as_ref)
    }
}

impl PermissionRegistry {
    /// Adds or replaces one permission definition by name.
    pub fn add_permission(&mut self, mut permission: PermissionDefinition) {
        if let Some((name, _)) = self.permissions.get_key_value(permission.name()) {
            permission.name = Arc::clone(name);
        } else {
            insert_definition_order(Arc::make_mut(&mut self.permission_order), Arc::clone(&permission.name));
        }
        Arc::make_mut(&mut self.permissions).insert(Arc::clone(&permission.name), Arc::new(permission));
    }

    /// Returns one definition.
    pub fn permission(&self, name: &str) -> Option<&PermissionDefinition> {
        self.permissions.get(name).map(AsRef::as_ref)
    }

    pub(crate) fn definition_snapshot(&self) -> PermissionDefinitionSnapshot {
        PermissionDefinitionSnapshot(Arc::clone(&self.permissions))
    }

    /// Returns one mutable definition for package lifecycle reconciliation.
    pub fn permission_mut(&mut self, name: &str) -> Option<&mut PermissionDefinition> {
        if !self.permissions.contains_key(name) { return None; }
        Arc::make_mut(&mut self.permissions).get_mut(name).map(Arc::make_mut)
    }

    /// All installed definitions in original ArrayMap hash/collision insertion order.
    pub fn permissions(&self) -> impl Iterator<Item = &PermissionDefinition> {
        self.permission_order.iter().map(|name| self.permissions[name].as_ref())
    }

    /// All installed permission groups in stable name order.
    pub fn permission_groups(&self) -> impl Iterator<Item = &PermissionGroupDefinition> {
        self.permission_groups.values().map(AsRef::as_ref)
    }

    /// All installed trees in original ArrayMap hash/collision insertion order.
    pub fn permission_trees(&self) -> impl Iterator<Item = &PermissionDefinition> {
        self.permission_tree_order.iter().map(|name| self.permission_trees[name].as_ref())
    }

    /// Returns one mutable permission-tree definition.
    pub fn permission_tree_mut(&mut self, name: &str) -> Option<&mut PermissionDefinition> {
        if !self.permission_trees.contains_key(name) { return None; }
        Arc::make_mut(&mut self.permission_trees).get_mut(name).map(Arc::make_mut)
    }

    /// Removes one definition.
    pub fn remove_permission(&mut self, name: &str) -> Option<PermissionDefinition> {
        Arc::make_mut(&mut self.permission_order).retain(|entry| entry.as_ref() != name);
        Arc::make_mut(&mut self.permissions).remove(name).map(|permission|
            Arc::try_unwrap(permission).unwrap_or_else(|shared| (*shared).clone()))
    }

    /// Adds or replaces one installed permission-group definition.
    pub fn add_permission_group(&mut self, mut group: PermissionGroupDefinition) {
        if let Some((name, _)) = self.permission_groups.get_key_value(group.name()) {
            group.name = Arc::clone(name);
        }
        Arc::make_mut(&mut self.permission_groups).insert(Arc::clone(&group.name), Arc::new(group));
    }

    /// Returns one installed permission-group definition.
    pub fn permission_group(&self, name: &str) -> Option<&PermissionGroupDefinition> {
        self.permission_groups.get(name).map(AsRef::as_ref)
    }

    /// Removes one permission-group definition.
    pub fn remove_permission_group(&mut self, name: &str) -> Option<PermissionGroupDefinition> {
        Arc::make_mut(&mut self.permission_groups).remove(name).map(|group|
            Arc::try_unwrap(group).unwrap_or_else(|shared| (*shared).clone()))
    }

    /// Adds or replaces one permission-tree definition.
    pub fn add_permission_tree(&mut self, mut permission: PermissionDefinition) {
        if let Some((name, _)) = self.permission_trees.get_key_value(permission.name()) {
            permission.name = Arc::clone(name);
        } else {
            insert_definition_order(Arc::make_mut(&mut self.permission_tree_order), Arc::clone(&permission.name));
        }
        Arc::make_mut(&mut self.permission_trees).insert(Arc::clone(&permission.name), Arc::new(permission));
    }

    /// Returns the longest tree prefix owning `permission_name`.
    pub fn find_permission_tree(&self, permission_name: &str) -> Option<&PermissionDefinition> {
        self.permission_trees
            .values()
            .filter(|tree| {
                permission_name
                    .strip_prefix(tree.name())
                    .map_or(false, |suffix| suffix.starts_with('.'))
            })
            .max_by_key(|tree| tree.name().len())
            .map(AsRef::as_ref)
    }

    /// Removes a permission tree by its exact name.
    pub fn remove_permission_tree(&mut self, name: &str) -> Option<PermissionDefinition> {
        Arc::make_mut(&mut self.permission_tree_order).retain(|entry| entry.as_ref() != name);
        Arc::make_mut(&mut self.permission_trees).remove(name).map(|permission|
            Arc::try_unwrap(permission).unwrap_or_else(|shared| (*shared).clone()))
    }

    /// Removes all app-op request edges owned by one package.
    pub fn remove_app_op_package_from_all(&mut self, package_name: &str) {
        Arc::make_mut(&mut self.app_op_packages).retain(|_, packages| {
            packages.remove(package_name);
            !packages.is_empty()
        });
    }

    /// Complete app-op permission request graph in deterministic order.
    pub fn all_app_op_packages(&self) -> &BTreeMap<String, BTreeSet<String>> {
        &self.app_op_packages
    }

    /// Records that a package requests an app-op permission.
    pub fn add_app_op_package(&mut self, permission_name: &str, package_name: &str) {
        Arc::make_mut(&mut self.app_op_packages)
            .entry(permission_name.to_owned())
            .or_default()
            .insert(package_name.to_owned());
    }

    /// Removes an app-op request edge and prunes an empty set.
    pub fn remove_app_op_package(&mut self, permission_name: &str, package_name: &str) {
        if !self.app_op_packages.contains_key(permission_name) { return; }
        let remove_entry =
            Arc::make_mut(&mut self.app_op_packages)
                .get_mut(permission_name)
                .map_or(false, |packages| {
                    packages.remove(package_name);
                    packages.is_empty()
                });
        if remove_entry {
            Arc::make_mut(&mut self.app_op_packages).remove(permission_name);
        }
    }

    /// Packages requesting one app-op permission.
    pub fn app_op_packages(&self, permission_name: &str) -> Option<&BTreeSet<String>> {
        self.app_op_packages.get(permission_name)
    }
}

/// Rejection while creating AppOps' one-shot API-34 Health permission projection.
///
/// `HealthConnectManager` tolerates a missing group in its client-side static cache by making
/// Health permissions inactive.  The system-server construction path must not silently replace
/// an expected recovered authority with an unmarked empty catalog input, so its corresponding
/// projection reports the incomplete definition state to Integration instead.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AppOpsHealthPermissionProjectionError {
    /// The installed Permission registry has no Health permission-group definition.
    MissingHealthPermissionGroup,
    /// The installed group has no package owner, so its PackageInfo source is indeterminate.
    InvalidHealthPermissionGroupOwner,
    /// The group's declaring package has no eligible static Health permission declarations.
    MissingHealthPermissionDefinitions {
        /// Declaring package named by the recovered Health permission group.
        group_owner: String,
    },
}

impl fmt::Display for AppOpsHealthPermissionProjectionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingHealthPermissionGroup => formatter.write_str(
                "API-34 Health permission group is missing from the restored Permission registry",
            ),
            Self::InvalidHealthPermissionGroupOwner => formatter.write_str(
                "API-34 Health permission group has no declaring package",
            ),
            Self::MissingHealthPermissionDefinitions { group_owner } => write!(
                formatter,
                "API-34 Health permission group owner {group_owner:?} has no eligible manifest definitions"
            ),
        }
    }
}

impl std::error::Error for AppOpsHealthPermissionProjectionError {}

/// Grant and flags for one permission under one UID.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PermissionGrantState {
    granted: bool,
    flags: u32,
}

/// Pre-removal state returned while deleting a permission definition globally.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RemovedPermissionState {
    /// Android user owning the removed UID state.
    pub user_id: u32,
    /// AppId owning the removed UID state.
    pub app_id: u32,
    /// Whether the definition was granted before removal.
    pub granted: bool,
    /// Complete API-34 permission flags before removal.
    pub flags: u32,
}

impl PermissionGrantState {
    /// Whether the permission is currently granted.
    pub fn is_granted(&self) -> bool {
        self.granted
    }

    /// `PackageManager.FLAG_PERMISSION_*` bits.
    pub fn flags(&self) -> u32 {
        self.flags
    }

    fn is_default(&self) -> bool {
        !self.granted && self.flags == 0
    }
}

/// All permission state shared by packages under one appId.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct UidPermissionState {
    missing: bool,
    permissions: Vec<(Arc<str>, PermissionGrantState)>,
    // Original UID permission iteration order is observable in instant-app SNET events.
    // Both indexes share the same name bytes. The grant state is stored in name
    // order, while this index preserves signed String-hash and collision order.
    permission_order: Vec<Arc<str>>,
}

impl UidPermissionState {
    /// Whether persistence lacked this UID after a rollback/newer-format mismatch.
    pub fn is_missing(&self) -> bool {
        self.missing
    }

    /// Updates the missing-state marker.
    pub fn set_missing(&mut self, missing: bool) {
        self.missing = missing;
    }

    /// Returns one permission's state.
    pub fn permission_state(&self, name: &str) -> Option<&PermissionGrantState> {
        self.permission_index(name).ok().map(|index| &self.permissions[index].1)
    }

    /// Returns all permission states in deterministic name order.
    pub fn permission_states(&self) -> impl Iterator<Item = (&str, &PermissionGrantState)> {
        self.permissions.iter().map(|(name, state)| (name.as_ref(), state))
    }

    /// Returns all permission names in deterministic name order.
    pub fn permission_names(&self) -> impl Iterator<Item = &str> {
        self.permission_states().map(|(name, _)| name)
    }

    /// Granted names in UidPermissionState.getGrantedPermissions / ArraySet iteration order.
    pub fn granted_permissions_in_order(&self) -> impl Iterator<Item = &str> {
        self.permission_states_in_order().filter_map(|(name, state)| state.granted.then_some(name))
    }

    /// Original UID order for the Settings persistence projection, including denied states.
    pub fn permission_states_in_order(&self) -> impl Iterator<Item = (&str, &PermissionGrantState)> {
        self.permission_order.iter().map(|name| {
            (name.as_ref(), self.permission_state(name).expect("indexed permission state"))
        })
    }

    fn permission_index(&self, name: &str) -> Result<usize, usize> {
        self.permissions.binary_search_by(|(candidate, _)| candidate.as_ref().cmp(name))
    }

    fn insert_permission(&mut self, index: usize, name: &str, state: PermissionGrantState) {
        let name = Arc::<str>::from(name);
        insert_definition_order(&mut self.permission_order, name.clone());
        self.permissions.insert(index, (name, state));
    }

    fn permission_or_default(&mut self, name: &str) -> &mut PermissionGrantState {
        let index = match self.permission_index(name) {
            Ok(index) => index,
            Err(index) => {
                self.insert_permission(index, name, PermissionGrantState { granted: false, flags: 0 });
                index
            }
        };
        &mut self.permissions[index].1
    }

    fn remove_permission_state(&mut self, name: &str) -> Option<PermissionGrantState> {
        let index = self.permission_index(name).ok()?;
        Some(self.remove_permission_at(index))
    }

    fn remove_permission_at(&mut self, index: usize) -> PermissionGrantState {
        let (name, state) = self.permissions.remove(index);
        self.permission_order.retain(|indexed| !Arc::ptr_eq(indexed, &name));
        state
    }

    /// Replaces one known permission state.
    pub fn put_permission(&mut self, name: &str, granted: bool, flags: u32) {
        let state = PermissionGrantState { granted, flags };
        match self.permission_index(name) {
            Ok(index) => {
                let entry = &mut self.permissions[index];
                self.permission_order.retain(|indexed| !Arc::ptr_eq(indexed, &entry.0));
                insert_definition_order(&mut self.permission_order, entry.0.clone());
                entry.1 = state;
            }
            Err(index) => self.insert_permission(index, name, state),
        }
    }

    /// Grants a known permission, creating its otherwise-default state.
    pub fn grant(&mut self, name: &str) -> bool {
        let state = self.permission_or_default(name);
        if state.granted {
            false
        } else {
            state.granted = true;
            true
        }
    }

    /// Revokes a permission and prunes its all-default state.
    pub fn revoke(&mut self, name: &str) -> bool {
        let Ok(index) = self.permission_index(name) else {
            return false;
        };
        let state = &mut self.permissions[index].1;
        if !state.granted {
            return false;
        }
        state.granted = false;
        if state.is_default() {
            self.remove_permission_at(index);
        }
        true
    }

    /// Replaces masked flags and prunes an all-default state.
    pub fn update_flags(&mut self, name: &str, mask: u32, values: u32) -> bool {
        if mask == 0 {
            return false;
        }
        let state = self.permission_or_default(name);
        let old_flags = state.flags;
        state.flags = (state.flags & !mask) | (values & mask);
        let changed = state.flags != old_flags;
        if changed && state.is_default() {
            self.remove_permission_state(name);
        }
        changed
    }

    /// Replaces masked flags on every existing permission state.
    pub fn update_flags_for_all(&mut self, mask: u32, values: u32) -> bool {
        if mask == 0 {
            return false;
        }
        let mut changed = false;
        self.permissions.retain_mut(|(_, state)| {
            let old_flags = state.flags;
            state.flags = (state.flags & !mask) | (values & mask);
            let permission_changed = state.flags != old_flags;
            changed |= permission_changed;
            !(permission_changed && state.is_default())
        });
        let permissions = &self.permissions;
        self.permission_order.retain(|name| {
            permissions.binary_search_by(|(candidate, _)| candidate.cmp(name)).is_ok()
        });
        changed
    }

    /// Removes one permission state regardless of grant/flags.
    pub fn remove_permission(&mut self, name: &str) -> bool {
        self.remove_permission_state(name).is_some()
    }
}

/// Per-user appId state and Package-owned fixed-grant markers.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct UserPermissionState {
    install_permissions_fixed: Arc<BTreeSet<String>>,
    uid_states: Arc<BTreeMap<u32, Arc<UidPermissionState>>>,
}

/// Immutable Permission-owner fact consumed by the Native PermissionController.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PermissionControllerPermissionState {
    definition: PermissionDefinition,
    group_declaring_package: Option<String>,
    granted: bool,
    flags: u32,
}

/// Live Permission-owned fact consumed by the API-34 runtime-permission backup path.
///
/// This is intentionally narrower than [`PermissionControllerPermissionState`]: BackupHelper
/// receives the group which `AppPermissionGroup.create()` actually builds, the linked background
/// subgroup marker, and the raw Permission grant/flags. AppOps mapping and modes remain AppOps
/// facts and are joined only by the PermissionController caller.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RuntimePermissionBackupPermissionState {
    name: String,
    group_name: String,
    background: bool,
    granted: bool,
    flags: u32,
}

impl RuntimePermissionBackupPermissionState {
    /// Runtime permission name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Resolved API-34 PermissionController group, including the per-permission fallback.
    pub fn group_name(&self) -> &str {
        &self.group_name
    }

    /// Whether the permission is in the group's linked background subgroup.
    pub fn is_background(&self) -> bool {
        self.background
    }

    /// Raw Permission grant, before AppOps evaluation.
    pub fn is_granted(&self) -> bool {
        self.granted
    }

    /// Raw `PackageManager.FLAG_PERMISSION_*` state.
    pub fn flags(&self) -> u32 {
        self.flags
    }
}

impl PermissionControllerPermissionState {
    /// Reconciled permission definition.
    pub fn definition(&self) -> &PermissionDefinition {
        &self.definition
    }

    /// Owner of the installed declared group, or `None` when that group is absent.
    pub fn group_declaring_package(&self) -> Option<&str> {
        self.group_declaring_package.as_deref()
    }

    /// Current grant state for the package appId.
    pub fn is_granted(&self) -> bool {
        self.granted
    }

    /// Current `PackageManager.FLAG_PERMISSION_*` bits.
    pub fn flags(&self) -> u32 {
        self.flags
    }
}

/// One optimistic Permission grant/flag write requested by PermissionController.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PermissionStateMutation {
    name: String,
    expected_granted: bool,
    expected_flags: u32,
    granted: bool,
    write_grant: bool,
    flag_mask: u32,
    flag_values: u32,
}

impl PermissionStateMutation {
    /// Creates one write with exact snapshot preconditions and masked flag values.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        name: impl Into<String>,
        expected_granted: bool,
        expected_flags: u32,
        granted: bool,
        write_grant: bool,
        flag_mask: u32,
        flag_values: u32,
    ) -> Self {
        Self {
            name: name.into(),
            expected_granted,
            expected_flags,
            granted,
            write_grant,
            flag_mask,
            flag_values,
        }
    }

    /// Permission name.
    pub fn name(&self) -> &str {
        &self.name
    }
}

/// Permission-owner rejection of a stale or invalid controller transaction.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PermissionMutationError {
    /// A transaction named one permission more than once.
    DuplicatePermission(String),
    /// The reconciled registry has no installed runtime definition.
    UnknownRuntimePermission(String),
    /// Current state no longer matches the controller snapshot.
    StaleState {
        /// Permission whose state changed.
        name: String,
        /// Grant observed by the controller.
        expected_granted: bool,
        /// Current owner grant.
        actual_granted: bool,
        /// Flags observed by the controller.
        expected_flags: u32,
        /// Current owner flags.
        actual_flags: u32,
    },
    /// One-time controller transaction attempted to touch unrelated flag bits.
    InvalidFlagMask {
        /// Permission naming the invalid write.
        name: String,
        /// Rejected mask.
        mask: u32,
    },
    /// A system-fixed grant change was requested despite the immutable flag.
    SystemFixedGrant(String),
}

impl fmt::Display for PermissionMutationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicatePermission(name) => {
                write!(formatter, "duplicate permission mutation {name:?}")
            }
            Self::UnknownRuntimePermission(name) => {
                write!(formatter, "unknown runtime permission {name:?}")
            }
            Self::StaleState {
                name,
                expected_granted,
                actual_granted,
                expected_flags,
                actual_flags,
            } => write!(
                formatter,
                "stale permission {name:?}: grant {expected_granted}->{actual_granted}, flags {expected_flags:#x}->{actual_flags:#x}"
            ),
            Self::InvalidFlagMask { name, mask } => {
                write!(formatter, "invalid one-time flag mask {mask:#x} for {name:?}")
            }
            Self::SystemFixedGrant(name) => {
                write!(formatter, "cannot change system-fixed permission {name:?}")
            }
        }
    }
}

impl std::error::Error for PermissionMutationError {}

/// One synchronous mutation invoked by Android 14 RoleController.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RolePermissionOperation {
    /// Grant a runtime/dangerous or role-protection permission.
    Grant {
        /// Installed package target SDK.
        target_sdk_version: i32,
        /// Whether the package is installed as an instant application for this user.
        instant_app: bool,
        /// Whether this exact package requests the permission.
        requested: bool,
    },
    /// Revoke a runtime/dangerous or role-protection permission.
    Revoke {
        /// Installed package target SDK.
        target_sdk_version: i32,
        /// Whether this exact package requests the permission.
        requested: bool,
        /// Whether Binder's calling appId is Android's system appId.
        caller_is_system: bool,
    },
    /// Apply RoleController's masked permission-flag update.
    UpdateFlags {
        /// Whether this exact package requests the permission.
        requested: bool,
        /// `FLAG_PERMISSION_*` bits to replace.
        mask: u32,
        /// New values under `mask`.
        values: u32,
    },
    /// Add or remove the system restricted-permission exemption.
    SetSystemRestrictionExempt {
        /// Installed package target SDK.
        target_sdk_version: i32,
        /// Whether this exact package requests the permission.
        requested: bool,
        /// New system-exemption state.
        exempt: bool,
    },
}

/// Permission-owner rejection of one RoleController operation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RolePermissionMutationError {
    /// The reconciled registry has no definition with this name.
    UnknownPermission(String),
    /// The definition is neither runtime/dangerous nor role-protection.
    NonChangeablePermission(String),
    /// The package neither requests nor already holds state for this permission.
    PermissionNotRequested(String),
    /// A non-instant permission was requested for an instant package.
    NonInstantPermission(String),
    /// A non-system controller attempted to revoke a system-fixed grant.
    SystemFixedRevoke(String),
    /// RoleController attempted to mutate flags outside its Android 14 surface.
    InvalidFlagMask {
        /// Permission naming the invalid write.
        name: String,
        /// Rejected mask.
        mask: u32,
    },
}

impl fmt::Display for RolePermissionMutationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownPermission(name) => write!(formatter, "unknown permission {name:?}"),
            Self::NonChangeablePermission(name) => {
                write!(
                    formatter,
                    "permission {name:?} is not runtime or role-managed"
                )
            }
            Self::PermissionNotRequested(name) => {
                write!(formatter, "package has not requested permission {name:?}")
            }
            Self::NonInstantPermission(name) => {
                write!(formatter, "cannot grant non-instant permission {name:?}")
            }
            Self::SystemFixedRevoke(name) => {
                write!(
                    formatter,
                    "non-system controller cannot revoke system-fixed {name:?}"
                )
            }
            Self::InvalidFlagMask { name, mask } => {
                write!(
                    formatter,
                    "invalid RoleController flag mask {mask:#x} for {name:?}"
                )
            }
        }
    }
}

impl std::error::Error for RolePermissionMutationError {}

impl UserPermissionState {
    /// Returns one appId state.
    pub fn uid_state(&self, app_id: u32) -> Option<&UidPermissionState> {
        self.uid_states.get(&app_id).map(Arc::as_ref)
    }

    /// Returns one mutable appId state, creating it when needed.
    pub fn uid_state_mut(&mut self, app_id: u32) -> &mut UidPermissionState {
        let states = Arc::make_mut(&mut self.uid_states);
        Arc::make_mut(states.entry(app_id).or_default())
    }

    /// Removes one appId after its final package/shared-user member is gone.
    pub fn remove_uid_state(&mut self, app_id: u32) -> bool {
        Arc::make_mut(&mut self.uid_states).remove(&app_id).is_some()
    }

    /// Replaces one appId state during the API-34 shared-UID migration transaction.
    ///
    /// This is intentionally not exposed as a general registry mutation: Package supplies the
    /// reconciled old/new appIds, while Permission remains the sole owner of the state being
    /// cloned or merged.
    pub fn replace_uid_state(&mut self, app_id: u32, state: UidPermissionState) {
        Arc::make_mut(&mut self.uid_states).insert(app_id, Arc::new(state));
    }

    /// Whether initial install permission reconciliation has been fixed for a package.
    pub fn are_install_permissions_fixed(&self, package_name: &str) -> bool {
        self.install_permissions_fixed.contains(package_name)
    }

    /// Updates one Package-owned fixed marker mirrored by Permission reconciliation.
    pub fn set_install_permissions_fixed(&mut self, package_name: &str, fixed: bool) {
        if self.are_install_permissions_fixed(package_name) == fixed {
            return;
        }
        let install_permissions_fixed = Arc::make_mut(&mut self.install_permissions_fixed);
        if fixed {
            install_permissions_fixed.insert(package_name.to_owned());
        } else {
            install_permissions_fixed.remove(package_name);
        }
    }
}

/// Package identity facts required to attach persisted names to appIds.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PermissionPackageIdentity {
    package_name: String,
    app_id: u32,
    shared_user_name: Option<String>,
}

impl PermissionPackageIdentity {
    /// Creates one non-shared package identity.
    pub fn package(package_name: impl Into<String>, app_id: u32) -> Result<Self, StateError> {
        Self::new(package_name, app_id, None)
    }

    /// Creates one package identity attached to a named shared user.
    pub fn shared(
        package_name: impl Into<String>,
        app_id: u32,
        shared_user_name: impl Into<String>,
    ) -> Result<Self, StateError> {
        Self::new(package_name, app_id, Some(shared_user_name.into()))
    }

    fn new(
        package_name: impl Into<String>,
        app_id: u32,
        shared_user_name: Option<String>,
    ) -> Result<Self, StateError> {
        if app_id >= PER_USER_RANGE {
            return Err(StateError::InvalidAppId(app_id));
        }
        Ok(Self {
            package_name: package_name.into(),
            app_id,
            shared_user_name,
        })
    }

    /// Package name from Package settings.
    pub fn package_name(&self) -> &str {
        &self.package_name
    }

    /// AppId shared by every package in the same shared-user identity.
    pub fn app_id(&self) -> u32 {
        self.app_id
    }

    /// Named shared user, or `None` for a package-owned UID state.
    pub fn shared_user_name(&self) -> Option<&str> {
        self.shared_user_name.as_deref()
    }
}

/// Complete Permission owner state needed by synchronous permission checks.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PermissionStore {
    registry: PermissionRegistry,
    split_permissions: Arc<[SplitPermissionInfo]>,
    // Permission transactions detach the changed user and appId before updating grants.
    users: Arc<BTreeMap<u32, UserPermissionState>>,
    system_permissions: Arc<BTreeMap<u32, BTreeSet<String>>>,
    global_gids: Arc<[i32]>,
}

impl PermissionStore {
    /// Creates an owner with system-config permission/GID inputs.
    pub fn new(
        registry: PermissionRegistry,
        system_permissions: BTreeMap<u32, BTreeSet<String>>,
        global_gids: Vec<i32>,
    ) -> Self {
        Self {
            registry,
            system_permissions: Arc::new(system_permissions),
            global_gids: global_gids.into(),
            ..Self::default()
        }
    }

    /// Constructs the boot-time Permission owner inputs from the one shared SystemConfig owner.
    pub fn from_system_config(config: &crate::native_system_config::PermissionConfig) -> Self {
        let mut registry = PermissionRegistry::default();
        for permission in config.permissions() {
            let mut definition = PermissionDefinition::new(
                permission.name(),
                "android",
                PermissionType::Config,
                PROTECTION_SIGNATURE,
                0,
                0,
            )
            .with_gids(permission.gids().to_vec(), permission.per_user());
            // PMS constructs TYPE_CONFIG before any manifest owner has been reconciled.
            definition.mark_unreconciled();
            registry.add_permission(definition);
        }
        let mut store = Self::new(
            registry,
            config.system_permissions().clone(),
            config.global_gids().to_vec(),
        );
        store.set_split_permissions(
            config
                .split_permissions()
                .iter()
                .map(|split| {
                    SplitPermissionInfo::new(
                        split.split_permission(),
                        split.new_permissions().to_vec(),
                        split.target_sdk(),
                    )
                })
                .collect(),
        );
        store
    }

    /// Definition registry.
    pub fn registry(&self) -> &PermissionRegistry {
        &self.registry
    }

    /// Mutable definition registry for boot/package reconciliation.
    pub fn registry_mut(&mut self) -> &mut PermissionRegistry {
        &mut self.registry
    }

    /// Replaces the ordered split-permission rules published by the shared `SystemConfig` owner.
    pub fn set_split_permissions(&mut self, split_permissions: Vec<SplitPermissionInfo>) {
        self.split_permissions = split_permissions.into();
    }

    /// Ordered Android compatibility rules returned by `PermissionManager.getSplitPermissions`.
    pub fn split_permissions(&self) -> &[SplitPermissionInfo] {
        &self.split_permissions
    }

    /// Captures the exact API-34 Health permissions mapped to
    /// `OP_READ_WRITE_HEALTH_DATA`.
    ///
    /// This reproduces the relevant `HealthConnectManager.getHealthPermissions()` lookup: the
    /// installed Health group determines its declaring package, then PackageInfo contributes
    /// that package's static manifest declarations whose `permissionGroup` exactly matches the
    /// group. `isHealthPermission()` additionally requires the documented health prefix. Dynamic
    /// and SystemConfig definitions are not PackageInfo manifest declarations and cannot enter
    /// this projection.
    ///
    /// The caller receives an owned snapshot for AppOps construction; Permission retains no
    /// cache and AppOps must not infer membership from a string prefix.
    pub fn api34_appops_health_permissions(
        &self,
    ) -> Result<BTreeSet<String>, AppOpsHealthPermissionProjectionError> {
        let group = self
            .registry
            .permission_group(HEALTH_PERMISSION_GROUP)
            .ok_or(AppOpsHealthPermissionProjectionError::MissingHealthPermissionGroup)?;
        let group_owner = group.package_name();
        if group_owner.is_empty() {
            return Err(AppOpsHealthPermissionProjectionError::InvalidHealthPermissionGroupOwner);
        }

        let permissions = self
            .registry
            .permissions()
            .filter(|permission| permission.permission_type() == PermissionType::Manifest)
            .filter(|permission| permission.package_name() == group_owner)
            .filter(|permission| permission.group() == Some(HEALTH_PERMISSION_GROUP))
            .filter(|permission| permission.name().starts_with(HEALTH_PERMISSION_PREFIX))
            .map(|permission| permission.name().to_owned())
            .collect::<BTreeSet<_>>();
        if permissions.is_empty() {
            return Err(
                AppOpsHealthPermissionProjectionError::MissingHealthPermissionDefinitions {
                    group_owner: group_owner.to_owned(),
                },
            );
        }
        Ok(permissions)
    }

    /// Returns installed foreground/background relationships used by Android 14 RoleController.
    ///
    /// `Permissions.createForegroundBackgroundPermissionMappings()` only retains permissions from
    /// installed groups and drops a referenced background permission that does not itself exist.
    pub fn role_permission_relations(&self) -> Vec<(String, String)> {
        let grouped_permissions = self
            .registry
            .permissions
            .values()
            .filter(|definition| {
                definition.group().map_or(false, |group| {
                    self.registry.permission_group(group).is_some()
                })
            })
            .map(|definition| definition.name().to_owned())
            .collect::<BTreeSet<_>>();
        self.registry
            .permissions
            .values()
            .filter(|definition| grouped_permissions.contains(definition.name()))
            .filter_map(|definition| {
                let background = definition.background_permission()?;
                grouped_permissions
                    .contains(background)
                    .then(|| (definition.name().to_owned(), background.to_owned()))
            })
            .collect()
    }

    /// Returns one user's state.
    pub fn user_state(&self, user_id: u32) -> Option<&UserPermissionState> {
        self.users.get(&user_id)
    }

    /// Returns one mutable user's state, creating it when needed.
    pub fn user_state_mut(&mut self, user_id: u32) -> &mut UserPermissionState {
        Arc::make_mut(&mut self.users).entry(user_id).or_default()
    }

    /// Creates an empty user state during UserManager lifecycle publication.
    pub fn create_user(&mut self, user_id: u32) -> bool {
        match Arc::make_mut(&mut self.users).entry(user_id) {
            std::collections::btree_map::Entry::Occupied(_) => false,
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(UserPermissionState::default());
                true
            }
        }
    }

    /// Returns one appId's exact grant and flags, defaulting to denied/zero.
    pub fn permission_state(
        &self,
        user_id: u32,
        app_id: u32,
        permission_name: &str,
    ) -> (bool, u32) {
        self.users
            .get(&user_id)
            .and_then(|user| user.uid_state(app_id))
            .and_then(|uid| uid.permission_state(permission_name))
            .map(|state| (state.is_granted(), state.flags()))
            .unwrap_or((false, 0))
    }

    /// Grants one reconciled permission. Unknown definitions fail closed.
    pub fn grant_permission(
        &mut self,
        user_id: u32,
        app_id: u32,
        permission_name: &str,
    ) -> Result<bool, StateError> {
        if self.registry.permission(permission_name).is_none() {
            return Err(StateError::UnknownPermission(permission_name.to_owned()));
        }
        Ok(self
            .user_state_mut(user_id)
            .uid_state_mut(app_id)
            .grant(permission_name))
    }

    /// Revokes one reconciled permission. Unknown definitions fail closed.
    pub fn revoke_permission(
        &mut self,
        user_id: u32,
        app_id: u32,
        permission_name: &str,
    ) -> Result<bool, StateError> {
        if self.registry.permission(permission_name).is_none() {
            return Err(StateError::UnknownPermission(permission_name.to_owned()));
        }
        Ok(self
            .user_state_mut(user_id)
            .uid_state_mut(app_id)
            .revoke(permission_name))
    }

    /// Replaces public/system flags on one reconciled permission.
    pub fn update_permission_flags(
        &mut self,
        user_id: u32,
        app_id: u32,
        permission_name: &str,
        mask: u32,
        values: u32,
    ) -> Result<bool, StateError> {
        if self.registry.permission(permission_name).is_none() {
            return Err(StateError::UnknownPermission(permission_name.to_owned()));
        }
        if mask & !MASK_PERMISSION_FLAGS_ALL != 0 || values & !mask != 0 {
            return Err(StateError::InvalidPermissionFlags { mask, values });
        }
        Ok(self
            .user_state_mut(user_id)
            .uid_state_mut(app_id)
            .update_flags(permission_name, mask, values))
    }

    /// Replaces flags for all existing appId states belonging to one user.
    pub fn update_permission_flags_for_all(
        &mut self,
        user_id: u32,
        mask: u32,
        values: u32,
    ) -> Result<bool, StateError> {
        if mask & !MASK_PERMISSION_FLAGS_ALL != 0 || values & !mask != 0 {
            return Err(StateError::InvalidPermissionFlags { mask, values });
        }
        if mask == 0 {
            return Ok(false);
        }
        let Some(user) = Arc::make_mut(&mut self.users).get_mut(&user_id) else {
            return Ok(false);
        };
        Ok(Arc::make_mut(&mut user.uid_states).values_mut().fold(false, |changed, state| {
            Arc::make_mut(state).update_flags_for_all(mask, values) || changed
        }))
    }

    /// Removes the final state for an appId after Package confirms no shared-user survivor.
    pub fn remove_app_id(&mut self, user_id: u32, app_id: u32) -> bool {
        Arc::make_mut(&mut self.users)
            .get_mut(&user_id)
            .is_some_and(|user| user.remove_uid_state(app_id))
    }

    /// Removes a deleted definition's state from every user/appId and returns affected identities.
    pub fn remove_permission_from_all_users(&mut self, permission_name: &str) -> Vec<(u32, u32)> {
        self.remove_permission_from_all_users_with_state(permission_name)
            .into_iter()
            .map(|removed| (removed.user_id, removed.app_id))
            .collect()
    }

    /// Removes a deleted definition's state while retaining the pre-removal grant/flags facts.
    ///
    /// Package removal needs these facts to distinguish an actual runtime-permission revocation
    /// from removal of a denied/flag-only record. Only the former produces API-34's permission
    /// listener and UID-kill callbacks.
    pub fn remove_permission_from_all_users_with_state(
        &mut self,
        permission_name: &str,
    ) -> Vec<RemovedPermissionState> {
        let mut changed = Vec::new();
        for (user_id, user) in Arc::make_mut(&mut self.users) {
            for (app_id, uid) in Arc::make_mut(&mut user.uid_states) {
                let Ok(index) = uid.permission_index(permission_name) else {
                    continue;
                };
                let state = Arc::make_mut(uid).remove_permission_at(index);
                changed.push(RemovedPermissionState {
                    user_id: *user_id,
                    app_id: *app_id,
                    granted: state.granted,
                    flags: state.flags,
                });
            }
        }
        changed
    }

    /// Resets all runtime permission grants and flags for one appId.
    pub fn reset_runtime_permissions(&mut self, user_id: u32, app_id: u32) -> bool {
        let runtime = self
            .registry
            .permissions()
            .filter(|permission| permission.is_runtime())
            .map(|permission| permission.name().to_owned())
            .collect::<Vec<_>>();
        let Some(uid) = Arc::make_mut(&mut self.users)
            .get_mut(&user_id)
            .and_then(|user| Arc::make_mut(&mut user.uid_states).get_mut(&app_id))
        else {
            return false;
        };
        let before = Arc::clone(uid);
        let uid = Arc::make_mut(uid);
        for permission in runtime {
            uid.revoke(&permission);
            uid.update_flags(&permission, MASK_PERMISSION_FLAGS_ALL, 0);
        }
        *uid != *before
    }

    /// Returns the Permission-owned portion of API-34 `AppPermissions` construction for the
    /// runtime-permission backup/restore path.
    ///
    /// Package supplies the current requested-permission order and target SDK to the caller, but
    /// this method receives those facts only for the duration of the query.  It owns no Package
    /// cache and intentionally does not look up AppOps mappings or modes.
    pub fn runtime_permission_backup_snapshot(
        &self,
        user_id: u32,
        app_id: u32,
        target_sdk_version: i32,
        requested_permissions: &[String],
    ) -> Vec<RuntimePermissionBackupPermissionState> {
        #[derive(Clone)]
        struct Candidate {
            name: String,
            group_name: String,
            background_permission: Option<String>,
            granted: bool,
            flags: u32,
        }

        let uid_state = self
            .users
            .get(&user_id)
            .and_then(|user| user.uid_state(app_id));
        let mut seen = BTreeSet::new();
        let mut candidates = Vec::new();
        for name in requested_permissions {
            if !seen.insert(name.clone()) {
                continue;
            }
            let Some(definition) = self.registry.permission(name) else {
                continue;
            };
            let state = uid_state.and_then(|state| state.permission_state(name));
            let granted = state.map_or(false, PermissionGrantState::is_granted);
            let flags = state.map_or(0, PermissionGrantState::flags);
            if !runtime_backup_permission_visible(definition, flags, target_sdk_version) {
                continue;
            }

            let requested_group =
                api34_runtime_backup_platform_group(name).or_else(|| definition.group());
            let (group_name, group_owner) = requested_group
                .and_then(|group| {
                    self.registry
                        .permission_group(group)
                        .map(|group_definition| {
                            (
                                group_definition.name().to_owned(),
                                group_definition.package_name(),
                            )
                        })
                })
                .map(|(group, owner)| (group, owner.to_owned()))
                .unwrap_or_else(|| {
                    // `AppPermissionGroup.create()` falls back to the PermissionInfo itself when
                    // the mapped/declared group is no longer installed.
                    (
                        definition.name().to_owned(),
                        definition.package_name().to_owned(),
                    )
                });
            if target_sdk_version <= 22 && group_owner != "android" {
                continue;
            }
            candidates.push(Candidate {
                name: name.clone(),
                group_name,
                background_permission: definition.background_permission().map(str::to_owned),
                granted,
                flags,
            });
        }

        let candidate_groups = candidates
            .iter()
            .map(|candidate| (candidate.name.as_str(), candidate.group_name.as_str()))
            .collect::<BTreeMap<_, _>>();
        let background_names = candidates
            .iter()
            .filter_map(|candidate| {
                let background = candidate.background_permission.as_deref()?;
                (candidate_groups.get(background) == Some(&candidate.group_name.as_str()))
                    .then(|| background.to_owned())
            })
            .collect::<BTreeSet<_>>();
        let foreground_groups = candidates
            .iter()
            .filter(|candidate| !background_names.contains(&candidate.name))
            .map(|candidate| candidate.group_name.clone())
            .collect::<BTreeSet<_>>();

        candidates
            .into_iter()
            // An AppPermissionGroup whose foreground portion became empty returns null, so a
            // lone linked background member is not exposed to BackupHelper.
            .filter(|candidate| foreground_groups.contains(&candidate.group_name))
            .map(|candidate| RuntimePermissionBackupPermissionState {
                background: background_names.contains(&candidate.name),
                name: candidate.name,
                group_name: candidate.group_name,
                granted: candidate.granted,
                flags: candidate.flags,
            })
            .collect()
    }

    /// Snapshots reconciled definitions and one appId's grant state in request order.
    ///
    /// Unknown permission names are omitted like `getPermissionInfo` failures while building an
    /// Android `AppPermissionGroup`.
    pub fn permission_controller_snapshot(
        &self,
        user_id: u32,
        app_id: u32,
        permission_names: &[String],
    ) -> Vec<PermissionControllerPermissionState> {
        let uid_state = self
            .users
            .get(&user_id)
            .and_then(|user| user.uid_state(app_id));
        let mut seen = BTreeSet::new();
        permission_names
            .iter()
            .filter(|name| seen.insert((*name).clone()))
            .filter_map(|name| {
                let definition = self.registry.permission(name)?.clone();
                let group_declaring_package = definition.group().and_then(|group| {
                    self.registry
                        .permission_group(group)
                        .map(|definition| definition.package_name().to_owned())
                });
                let state = uid_state.and_then(|state| state.permission_state(name));
                Some(PermissionControllerPermissionState {
                    definition,
                    group_declaring_package,
                    granted: state.map_or(false, PermissionGrantState::is_granted),
                    flags: state.map_or(0, PermissionGrantState::flags),
                })
            })
            .collect()
    }

    /// Validates one sequential RoleController operation without publishing owner state.
    pub fn role_permission_operation_would_change(
        &self,
        user_id: u32,
        app_id: u32,
        permission_name: &str,
        operation: RolePermissionOperation,
    ) -> Result<bool, RolePermissionMutationError> {
        let (before, next) =
            self.role_mutated_uid_state(user_id, app_id, permission_name, operation)?;
        Ok(before != next)
    }

    /// Publishes one RoleController operation after persistence has accepted its user write.
    ///
    /// Each call is intentionally independent. Android's Role `Permissions` helper performs
    /// sequential PackageManager calls and therefore earlier successful changes remain visible if
    /// a later operation fails.
    pub fn apply_role_permission_operation(
        &mut self,
        user_id: u32,
        app_id: u32,
        permission_name: &str,
        operation: RolePermissionOperation,
    ) -> Result<bool, RolePermissionMutationError> {
        let (before, next) =
            self.role_mutated_uid_state(user_id, app_id, permission_name, operation)?;
        let changed = before != next;
        if changed {
            *self.user_state_mut(user_id).uid_state_mut(app_id) = next;
        }
        Ok(changed)
    }

    fn role_mutated_uid_state(
        &self,
        user_id: u32,
        app_id: u32,
        permission_name: &str,
        operation: RolePermissionOperation,
    ) -> Result<(UidPermissionState, UidPermissionState), RolePermissionMutationError> {
        let definition = self.registry.permission(permission_name).ok_or_else(|| {
            RolePermissionMutationError::UnknownPermission(permission_name.to_owned())
        })?;
        let current = self
            .users
            .get(&user_id)
            .and_then(|user| user.uid_state(app_id));
        let has_state = current
            .and_then(|state| state.permission_state(permission_name))
            .is_some();
        let before = current.cloned().unwrap_or_default();
        let mut next = before.clone();
        match operation {
            RolePermissionOperation::Grant {
                target_sdk_version,
                instant_app,
                requested,
            } => {
                ensure_role_changeable(definition, permission_name)?;
                ensure_requested(requested || has_state, permission_name)?;
                if definition.is_runtime() && target_sdk_version < 23 {
                    return Ok((before.clone(), before));
                }
                let flags = before
                    .permission_state(permission_name)
                    .map_or(0, PermissionGrantState::flags);
                if flags & FLAG_PERMISSION_SYSTEM_FIXED != 0
                    || definition.is_hard_restricted()
                        && flags & FLAGS_PERMISSION_RESTRICTION_ANY_EXEMPT == 0
                {
                    return Ok((before.clone(), before));
                }
                if definition.is_runtime() && instant_app && !definition.is_instant() {
                    return Err(RolePermissionMutationError::NonInstantPermission(
                        permission_name.to_owned(),
                    ));
                }
                next.grant(permission_name);
            }
            RolePermissionOperation::Revoke {
                target_sdk_version,
                requested,
                caller_is_system,
            } => {
                ensure_role_changeable(definition, permission_name)?;
                ensure_requested(requested || has_state, permission_name)?;
                if definition.is_runtime() && target_sdk_version < 23 {
                    return Ok((before.clone(), before));
                }
                let flags = before
                    .permission_state(permission_name)
                    .map_or(0, PermissionGrantState::flags);
                if flags & FLAG_PERMISSION_SYSTEM_FIXED != 0 && !caller_is_system {
                    return Err(RolePermissionMutationError::SystemFixedRevoke(
                        permission_name.to_owned(),
                    ));
                }
                next.revoke(permission_name);
            }
            RolePermissionOperation::UpdateFlags {
                requested,
                mask,
                values,
            } => {
                ensure_requested(requested || has_state, permission_name)?;
                if mask & !ROLE_CONTROLLER_FLAG_MASK != 0 || values & !mask != 0 {
                    return Err(RolePermissionMutationError::InvalidFlagMask {
                        name: permission_name.to_owned(),
                        mask,
                    });
                }
                next.update_flags(permission_name, mask, values);
            }
            RolePermissionOperation::SetSystemRestrictionExempt {
                target_sdk_version,
                requested,
                exempt,
            } => {
                ensure_requested(requested, permission_name)?;
                if !definition.is_hard_restricted() && !definition.is_soft_restricted() {
                    return Ok((before.clone(), before));
                }
                let old_flags = before
                    .permission_state(permission_name)
                    .map_or(0, PermissionGrantState::flags);
                let mut mask = FLAG_PERMISSION_RESTRICTION_SYSTEM_EXEMPT;
                let mut values = if exempt {
                    FLAG_PERMISSION_RESTRICTION_SYSTEM_EXEMPT
                } else {
                    0
                };
                if exempt
                    && definition.is_runtime()
                    && target_sdk_version < 23
                    && old_flags & FLAGS_PERMISSION_RESTRICTION_ANY_EXEMPT == 0
                {
                    mask |= FLAG_PERMISSION_REVIEW_REQUIRED;
                    values |= FLAG_PERMISSION_REVIEW_REQUIRED;
                }
                let flags_after_exemption = (old_flags & !mask) | (values & mask);
                let granted = before
                    .permission_state(permission_name)
                    .map_or(false, PermissionGrantState::is_granted);
                if !exempt
                    && granted
                    && flags_after_exemption & FLAGS_PERMISSION_RESTRICTION_ANY_EXEMPT == 0
                    && old_flags & FLAG_PERMISSION_POLICY_FIXED != 0
                {
                    mask |= FLAG_PERMISSION_POLICY_FIXED;
                }
                next.update_flags(permission_name, mask, values);
            }
        }
        Ok((before, next))
    }

    /// Applies one foreground/background PermissionController persist batch atomically.
    ///
    /// The expected grant and flags make a stale cross-process plan fail closed. AppOps and other
    /// owner effects are deliberately outside this state lock.
    pub fn apply_permission_controller_mutations(
        &mut self,
        user_id: u32,
        app_id: u32,
        mutations: &[PermissionStateMutation],
    ) -> Result<bool, PermissionMutationError> {
        let (before, next) =
            self.permission_controller_mutated_uid_state(user_id, app_id, mutations)?;
        let changed = next != before;
        if changed {
            *self.user_state_mut(user_id).uid_state_mut(app_id) = next;
        }
        Ok(changed)
    }

    /// Validates a complete controller batch and reports whether it would change owner state.
    ///
    /// A Binder facade uses this while holding the Permission write lock, schedules the existing
    /// `android.bg` persistence event, and only then calls `apply_permission_controller_mutations`
    /// under the same lock. Thus a closed queue cannot leave an accepted in-memory-only mutation.
    pub fn permission_controller_mutations_would_change(
        &self,
        user_id: u32,
        app_id: u32,
        mutations: &[PermissionStateMutation],
    ) -> Result<bool, PermissionMutationError> {
        let (before, next) =
            self.permission_controller_mutated_uid_state(user_id, app_id, mutations)?;
        Ok(next != before)
    }

    fn permission_controller_mutated_uid_state(
        &self,
        user_id: u32,
        app_id: u32,
        mutations: &[PermissionStateMutation],
    ) -> Result<(UidPermissionState, UidPermissionState), PermissionMutationError> {
        let current = self
            .users
            .get(&user_id)
            .and_then(|user| user.uid_state(app_id));
        let mut seen = BTreeSet::new();
        for mutation in mutations {
            if !seen.insert(mutation.name.clone()) {
                return Err(PermissionMutationError::DuplicatePermission(
                    mutation.name.clone(),
                ));
            }
            if self
                .registry
                .permission(&mutation.name)
                .map_or(true, |permission| !permission.is_runtime())
            {
                return Err(PermissionMutationError::UnknownRuntimePermission(
                    mutation.name.clone(),
                ));
            }
            if mutation.flag_mask & !ONE_TIME_CONTROLLER_FLAG_MASK != 0
                || mutation.flag_values & !mutation.flag_mask != 0
            {
                return Err(PermissionMutationError::InvalidFlagMask {
                    name: mutation.name.clone(),
                    mask: mutation.flag_mask,
                });
            }
            let state = current.and_then(|state| state.permission_state(&mutation.name));
            let actual_granted = state.map_or(false, PermissionGrantState::is_granted);
            let actual_flags = state.map_or(0, PermissionGrantState::flags);
            if actual_granted != mutation.expected_granted
                || actual_flags != mutation.expected_flags
            {
                return Err(PermissionMutationError::StaleState {
                    name: mutation.name.clone(),
                    expected_granted: mutation.expected_granted,
                    actual_granted,
                    expected_flags: mutation.expected_flags,
                    actual_flags,
                });
            }
            if mutation.write_grant
                && mutation.granted != actual_granted
                && actual_flags & FLAG_PERMISSION_SYSTEM_FIXED != 0
            {
                return Err(PermissionMutationError::SystemFixedGrant(
                    mutation.name.clone(),
                ));
            }
        }

        let before = current.cloned().unwrap_or_default();
        let mut next = before.clone();
        for mutation in mutations {
            if mutation.write_grant {
                if mutation.granted {
                    next.grant(&mutation.name);
                } else {
                    next.revoke(&mutation.name);
                }
            }
            next.update_flags(&mutation.name, mutation.flag_mask, mutation.flag_values);
        }
        Ok((before, next))
    }

    /// Removes all Permission-owned state for one deleted user.
    pub fn remove_user(&mut self, user_id: u32) {
        Arc::make_mut(&mut self.users).remove(&user_id);
    }

    /// Captures the document staged by AOSP `Settings.RuntimePermissionPersistence`.
    ///
    /// Empty non-shared package state is persisted only after install permissions are fixed;
    /// shared-user identities are always emitted, including an empty grant set.
    pub fn runtime_document(
        &self,
        user_id: u32,
        packages: &[PermissionPackageIdentity],
    ) -> Result<RuntimePermissionsDocument, StateError> {
        // Version/fingerprint are Package Settings authority. This grant-only carrier uses
        // neutral metadata which Package overwrites from its live persistence state before a
        // physical write; Permission never stores or compares those fields.
        let mut document = RuntimePermissionsDocument::new(0, None);
        let user_state = self.users.get(&user_id);
        let mut shared_user_app_ids = BTreeMap::<String, u32>::new();

        for package in packages {
            if let Some(shared_user_name) = package.shared_user_name() {
                if let Some(expected_app_id) = shared_user_app_ids.get(shared_user_name) {
                    if *expected_app_id != package.app_id() {
                        return Err(StateError::SharedUserAppIdMismatch {
                            name: shared_user_name.to_owned(),
                            expected: *expected_app_id,
                            actual: package.app_id(),
                        });
                    }
                    continue;
                }
                shared_user_app_ids.insert(shared_user_name.to_owned(), package.app_id());
                document.set_shared_user_permissions(
                    shared_user_name,
                    persisted_records(user_state, package.app_id()),
                );
            } else {
                let records = persisted_records(user_state, package.app_id());
                let install_permissions_fixed = user_state.map_or(false, |state| {
                    state.are_install_permissions_fixed(package.package_name())
                });
                if !records.is_empty() || install_permissions_fixed {
                    document.set_package_permissions(package.package_name(), records);
                }
            }
        }
        Ok(document)
    }

    /// Loads one persisted document using explicit Package/shared-user identities.
    ///
    /// Unknown persisted permissions are skipped like AOSP's registry reconciliation. Missing
    /// package/shared-user records are marked only for post-R formats.
    pub fn load_runtime_document(
        &mut self,
        user_id: u32,
        document: &RuntimePermissionsDocument,
        packages: &[PermissionPackageIdentity],
        upgrade_from_pre_r: bool,
    ) {
        let registry = &self.registry;
        let user_state = Arc::make_mut(&mut self.users).entry(user_id).or_default();
        let mut loaded_shared_users = BTreeSet::new();

        for package in packages {
            user_state.set_install_permissions_fixed(&package.package_name, false);
            let records = if let Some(shared_user_name) = &package.shared_user_name {
                if !loaded_shared_users.insert(shared_user_name.clone()) {
                    continue;
                }
                document.shared_user_permissions().get(shared_user_name)
            } else {
                document.package_permissions().get(&package.package_name)
            };
            user_state.set_install_permissions_fixed(
                &package.package_name,
                records.is_some() && package.shared_user_name.is_none(),
            );
            let uid_state = user_state.uid_state_mut(package.app_id);
            *uid_state = UidPermissionState::default();
            match records {
                Some(records) => {
                    load_records(registry, uid_state, records);
                }
                None if !upgrade_from_pre_r => uid_state.set_missing(true),
                None => {}
            }
        }
    }

    /// Checks one installed appId, including fuller-permission and instant-app rules.
    pub fn check_app_id_permission(
        &self,
        user_id: u32,
        app_id: u32,
        instant_app: bool,
        permission_name: &str,
    ) -> i32 {
        let Some(uid_state) = self
            .users
            .get(&user_id)
            .and_then(|user| user.uid_state(app_id))
        else {
            return PERMISSION_DENIED;
        };
        if self.single_permission_granted(uid_state, instant_app, permission_name)
            || fuller_permission(permission_name).map_or(false, |fuller| {
                self.single_permission_granted(uid_state, instant_app, fuller)
            })
        {
            PERMISSION_GRANTED
        } else {
            PERMISSION_DENIED
        }
    }

    /// Checks a full UID, falling back to SystemConfig grants when it has no package/appId state.
    pub fn check_uid_permission(
        &self,
        uid: u32,
        package_app_id: Option<u32>,
        instant_app: bool,
        permission_name: &str,
    ) -> i32 {
        let user_id = uid / PER_USER_RANGE;
        if let Some(app_id) = package_app_id {
            return self.check_app_id_permission(user_id, app_id, instant_app, permission_name);
        }
        if self.system_permission_granted(uid, permission_name)
            || fuller_permission(permission_name)
                .map_or(false, |fuller| self.system_permission_granted(uid, fuller))
        {
            PERMISSION_GRANTED
        } else {
            PERMISSION_DENIED
        }
    }

    /// Computes global and permission-supplied Linux supplementary groups for one UID.
    pub fn gids_for_uid(&self, uid: u32) -> Vec<i32> {
        let user_id = uid / PER_USER_RANGE;
        let app_id = uid % PER_USER_RANGE;
        let mut gids = self.global_gids.to_vec();
        if let Some(uid_state) = self
            .users
            .get(&user_id)
            .and_then(|user| user.uid_state(app_id))
        {
            for (name, state) in uid_state.permission_states() {
                if state.is_granted() {
                    if let Some(permission) = self.registry.permission(name) {
                        gids.extend(permission.compute_gids(user_id));
                    }
                }
            }
        }
        gids
    }

    /// Computes the Linux GIDs contributed by one permission for an Android user.
    ///
    /// ProcessList uses this after `getGidsForUid` to remove process-local denied-permission
    /// groups with the same one-occurrence semantics as `ArrayUtils.removeInt`.
    pub fn gids_for_permission(&self, permission_name: &str, user_id: u32) -> Vec<i32> {
        self.registry
            .permission(permission_name)
            .map(|permission| permission.compute_gids(user_id))
            .unwrap_or_default()
    }

    fn single_permission_granted(
        &self,
        uid_state: &UidPermissionState,
        instant_app: bool,
        permission_name: &str,
    ) -> bool {
        if !uid_state
            .permission_state(permission_name)
            .map_or(false, PermissionGrantState::is_granted)
        {
            return false;
        }
        !instant_app
            || self
                .registry
                .permission(permission_name)
                .map_or(false, PermissionDefinition::is_instant)
    }

    fn system_permission_granted(&self, uid: u32, permission_name: &str) -> bool {
        self.system_permissions
            .get(&uid)
            .map_or(false, |permissions| permissions.contains(permission_name))
    }
}

fn ensure_role_changeable(
    definition: &PermissionDefinition,
    permission_name: &str,
) -> Result<(), RolePermissionMutationError> {
    if definition.is_runtime() || definition.is_role() {
        Ok(())
    } else {
        Err(RolePermissionMutationError::NonChangeablePermission(
            permission_name.to_owned(),
        ))
    }
}

fn ensure_requested(
    requested: bool,
    permission_name: &str,
) -> Result<(), RolePermissionMutationError> {
    if requested {
        Ok(())
    } else {
        Err(RolePermissionMutationError::PermissionNotRequested(
            permission_name.to_owned(),
        ))
    }
}

fn load_records(
    registry: &PermissionRegistry,
    uid_state: &mut UidPermissionState,
    records: &[RuntimePermissionRecord],
) {
    for record in records {
        if let Some(name) = record.name().filter(|name| registry.permission(name).is_some()) {
            uid_state.put_permission(name, record.is_granted(), record.flags());
        }
    }
}

fn persisted_records(
    user_state: Option<&UserPermissionState>,
    app_id: u32,
) -> Vec<RuntimePermissionRecord> {
    user_state
        .and_then(|state| state.uid_state(app_id))
        .map(|uid_state| {
            uid_state
                .permission_states_in_order()
                .map(|(name, state)| {
                    RuntimePermissionRecord::new(name, state.is_granted(), state.flags())
                })
                .collect()
        })
        .unwrap_or_default()
}

fn fuller_permission(permission_name: &str) -> Option<&'static str> {
    match permission_name {
        "android.permission.ACCESS_COARSE_LOCATION" => {
            Some("android.permission.ACCESS_FINE_LOCATION")
        }
        "android.permission.INTERACT_ACROSS_USERS" => {
            Some("android.permission.INTERACT_ACROSS_USERS_FULL")
        }
        _ => None,
    }
}

/// Invalid package identity supplied during Package/Permission reconciliation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StateError {
    /// AppIds must not contain a userId component.
    InvalidAppId(u32),
    /// A mutation named a permission absent from the reconciled registry.
    UnknownPermission(String),
    /// A caller supplied bits outside API-34's permission flag surface.
    InvalidPermissionFlags {
        /// Requested replacement mask.
        mask: u32,
        /// Requested values.
        values: u32,
    },
    /// Packages naming one shared user must agree on its appId.
    SharedUserAppIdMismatch {
        /// Shared-user name.
        name: String,
        /// First appId observed.
        expected: u32,
        /// Conflicting appId.
        actual: u32,
    },
}

impl fmt::Display for StateError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StateError::InvalidAppId(app_id) => write!(formatter, "invalid appId {app_id}"),
            StateError::UnknownPermission(name) => write!(formatter, "unknown permission {name:?}"),
            StateError::InvalidPermissionFlags { mask, values } => write!(
                formatter,
                "invalid permission flag update mask={mask:#x} values={values:#x}"
            ),
            StateError::SharedUserAppIdMismatch {
                name,
                expected,
                actual,
            } => write!(
                formatter,
                "shared user {name:?} has conflicting appIds {expected} and {actual}"
            ),
        }
    }
}

impl std::error::Error for StateError {}

#[cfg(test)]
mod tests {
    use super::*;

    struct NumericSystemConfigIds;

    impl crate::native_system_config::IdResolver for NumericSystemConfigIds {
        fn uid_for_name(&self, name: &str) -> i32 {
            name.parse().unwrap_or(-1)
        }

        fn gid_for_name(&self, name: &str) -> i32 {
            name.parse().unwrap_or(-1)
        }
    }

    const CAMERA: &str = "android.permission.CAMERA";
    const COARSE: &str = "android.permission.ACCESS_COARSE_LOCATION";
    const FINE: &str = "android.permission.ACCESS_FINE_LOCATION";

    fn registry() -> PermissionRegistry {
        let mut registry = PermissionRegistry::default();
        registry.add_permission(PermissionDefinition::new(
            CAMERA,
            "android",
            PermissionType::Manifest,
            PROTECTION_DANGEROUS,
            0,
            1000,
        ));
        registry.add_permission(
            PermissionDefinition::new(
                FINE,
                "android",
                PermissionType::Manifest,
                PROTECTION_DANGEROUS | PROTECTION_FLAG_INSTANT,
                0,
                1000,
            )
            .with_gids(vec![3002, 3003], true),
        );
        registry.add_permission(PermissionDefinition::new(
            COARSE,
            "android",
            PermissionType::Manifest,
            PROTECTION_DANGEROUS,
            0,
            1000,
        ));
        registry
    }

    #[test]
    fn uid_state_grant_revoke_and_masked_flags_prune_defaults() {
        let mut state = UidPermissionState::default();
        assert!(state.grant(CAMERA));
        assert!(!state.grant(CAMERA));
        assert!(state.update_flags(CAMERA, 0xff, 0x31));
        assert!(state.revoke(CAMERA));
        assert!(state.permission_state(CAMERA).is_some());
        assert!(state.update_flags(CAMERA, 0xff, 0));
        assert!(state.permission_state(CAMERA).is_none());
        assert_eq!(state.granted_permissions_in_order().count(), 0);
        // Aa and BB have the same Android String hash. Grant preserves the first insertion;
        // putPermissionState removes/reinserts, so equal-hash order changes on replacement.
        state.grant("BB");
        state.grant("Aa");
        state.grant("z");
        state.grant("BB");
        assert_eq!(state.granted_permissions_in_order().collect::<Vec<_>>(), ["z", "BB", "Aa"]);
        state.put_permission("BB", true, 0);
        assert_eq!(state.granted_permissions_in_order().collect::<Vec<_>>(), ["z", "Aa", "BB"]);
        assert!(state.revoke("Aa"));
        state.grant("Aa");
        assert_eq!(state.granted_permissions_in_order().collect::<Vec<_>>(), ["z", "BB", "Aa"]);
        state.put_permission("BB", false, 1);
        assert!(state.update_flags_for_all(1, 0));
        assert!(!state.permission_states_in_order().any(|(name, _)| name == "BB"));
        state.put_permission("default", false, 0);
        assert!(!state.update_flags_for_all(1, 0));
        assert!(state.permission_state("default").is_some());
        let mut user = UserPermissionState::default();
        user.replace_uid_state(10_123, state.clone());
        let records = persisted_records(Some(&user), 10_123);
        let mut definitions = PermissionRegistry::default();
        for name in state.permission_names() {
            definitions.add_permission(PermissionDefinition::new(name, "android",
                PermissionType::Manifest, PROTECTION_NORMAL, 0, 1000));
        }
        let mut restored = UidPermissionState::default();
        load_records(&definitions, &mut restored, &records);
        assert_eq!(restored, state);

        let snapshot = user.clone();
        assert!(user.uid_state_mut(10_123).revoke("z"));
        assert!(user.uid_state(10_123).unwrap().permission_state("z").is_none());
        assert_eq!(snapshot.uid_state(10_123), Some(&state));
    }

    #[test]
    fn fuller_permission_and_instant_gate_match_permission_manager_order() {
        let mut store = PermissionStore::new(registry(), BTreeMap::new(), Vec::new());
        store.user_state_mut(0).uid_state_mut(10_123).grant(FINE);
        assert_eq!(
            store.check_app_id_permission(0, 10_123, false, COARSE),
            PERMISSION_GRANTED
        );
        assert_eq!(
            store.check_app_id_permission(0, 10_123, true, COARSE),
            PERMISSION_GRANTED
        );
        store.user_state_mut(0).uid_state_mut(10_123).grant(CAMERA);
        assert_eq!(
            store.check_app_id_permission(0, 10_123, true, CAMERA),
            PERMISSION_DENIED
        );
    }

    #[test]
    fn permission_definition_retains_controller_group_background_and_restriction_facts() {
        let definition = PermissionDefinition::new(
            FINE,
            "android",
            PermissionType::Manifest,
            PROTECTION_DANGEROUS | PROTECTION_FLAG_INSTANT,
            PERMISSION_INFO_FLAG_HARD_RESTRICTED,
            1000,
        )
        .with_group(Some("android.permission-group.UNDEFINED".to_owned()))
        .with_background_permission(Some(
            "android.permission.ACCESS_BACKGROUND_LOCATION".to_owned(),
        ));
        assert_eq!(
            definition.group(),
            Some("android.permission-group.UNDEFINED")
        );
        assert_eq!(
            definition.background_permission(),
            Some("android.permission.ACCESS_BACKGROUND_LOCATION")
        );
        assert!(definition.is_hard_restricted());
        assert!(!definition.is_soft_restricted());
        assert!(!definition.is_removed());
    }

    #[test]
    fn role_permission_relations_keep_only_grouped_permissions_with_existing_backgrounds() {
        const GROUP: &str = "android.permission-group.LOCATION";
        const BACKGROUND: &str = "android.permission.ACCESS_BACKGROUND_LOCATION";
        const ORPHAN_FOREGROUND: &str = "android.permission.ORPHAN_FOREGROUND";
        const UNGROUPED_FOREGROUND: &str = "android.permission.UNGROUPED_FOREGROUND";
        let mut registry = PermissionRegistry::default();
        registry.add_permission_group(PermissionGroupDefinition::new(GROUP, "android"));
        registry.add_permission(
            PermissionDefinition::new(
                FINE,
                "android",
                PermissionType::Manifest,
                PROTECTION_DANGEROUS,
                0,
                1000,
            )
            .with_group(Some(GROUP.to_owned()))
            .with_background_permission(Some(BACKGROUND.to_owned())),
        );
        registry.add_permission(
            PermissionDefinition::new(
                BACKGROUND,
                "android",
                PermissionType::Manifest,
                PROTECTION_DANGEROUS,
                0,
                1000,
            )
            .with_group(Some(GROUP.to_owned())),
        );
        registry.add_permission(
            PermissionDefinition::new(
                ORPHAN_FOREGROUND,
                "android",
                PermissionType::Manifest,
                PROTECTION_DANGEROUS,
                0,
                1000,
            )
            .with_group(Some(GROUP.to_owned()))
            .with_background_permission(Some("android.permission.MISSING".to_owned())),
        );
        registry.add_permission(
            PermissionDefinition::new(
                UNGROUPED_FOREGROUND,
                "android",
                PermissionType::Manifest,
                PROTECTION_DANGEROUS,
                0,
                1000,
            )
            .with_background_permission(Some(BACKGROUND.to_owned())),
        );
        let store = PermissionStore::new(registry, BTreeMap::new(), Vec::new());
        assert_eq!(
            store.role_permission_relations(),
            vec![(FINE.to_owned(), BACKGROUND.to_owned())]
        );
    }

    #[test]
    fn permission_registry_retains_installed_group_owner_identity() {
        let mut registry = PermissionRegistry::default();
        registry.add_permission_group(PermissionGroupDefinition::new(
            "com.example.permission-group.CUSTOM",
            "com.example.owner",
        ));
        assert_eq!(
            registry
                .permission_group("com.example.permission-group.CUSTOM")
                .unwrap()
                .package_name(),
            "com.example.owner"
        );
        assert!(registry
            .remove_permission_group("com.example.permission-group.CUSTOM")
            .is_some());
        assert!(registry
            .permission_group("com.example.permission-group.CUSTOM")
            .is_none());
    }

    #[test]
    fn api34_appops_health_projection_uses_exact_group_owner_manifest_definitions() {
        const HEALTH_OWNER: &str = "com.android.healthconnect.controller";
        // API-34 `HealthPermissionsManifest.xml` declarations whose group is HEALTH. Keep this
        // fixture here to verify the complete catalog input without making this list a second
        // runtime authority; production derives it from the recovered Permission registry.
        const API34_HEALTH_PERMISSIONS: &[&str] = &[
            "android.permission.health.READ_ACTIVE_CALORIES_BURNED",
            "android.permission.health.READ_DISTANCE",
            "android.permission.health.READ_ELEVATION_GAINED",
            "android.permission.health.READ_EXERCISE",
            "android.permission.health.READ_FLOORS_CLIMBED",
            "android.permission.health.READ_STEPS",
            "android.permission.health.READ_TOTAL_CALORIES_BURNED",
            "android.permission.health.READ_VO2_MAX",
            "android.permission.health.READ_WHEELCHAIR_PUSHES",
            "android.permission.health.READ_POWER",
            "android.permission.health.READ_SPEED",
            "android.permission.health.READ_BASAL_METABOLIC_RATE",
            "android.permission.health.READ_BODY_FAT",
            "android.permission.health.READ_BODY_WATER_MASS",
            "android.permission.health.READ_BONE_MASS",
            "android.permission.health.READ_HEIGHT",
            "android.permission.health.READ_LEAN_BODY_MASS",
            "android.permission.health.READ_WEIGHT",
            "android.permission.health.READ_CERVICAL_MUCUS",
            "android.permission.health.READ_INTERMENSTRUAL_BLEEDING",
            "android.permission.health.READ_MENSTRUATION",
            "android.permission.health.READ_OVULATION_TEST",
            "android.permission.health.READ_SEXUAL_ACTIVITY",
            "android.permission.health.READ_HYDRATION",
            "android.permission.health.READ_NUTRITION",
            "android.permission.health.READ_SLEEP",
            "android.permission.health.READ_BASAL_BODY_TEMPERATURE",
            "android.permission.health.READ_BLOOD_GLUCOSE",
            "android.permission.health.READ_BLOOD_PRESSURE",
            "android.permission.health.READ_BODY_TEMPERATURE",
            "android.permission.health.READ_HEART_RATE",
            "android.permission.health.READ_HEART_RATE_VARIABILITY",
            "android.permission.health.READ_OXYGEN_SATURATION",
            "android.permission.health.READ_RESPIRATORY_RATE",
            "android.permission.health.READ_RESTING_HEART_RATE",
            "android.permission.health.WRITE_ACTIVE_CALORIES_BURNED",
            "android.permission.health.WRITE_DISTANCE",
            "android.permission.health.WRITE_ELEVATION_GAINED",
            "android.permission.health.WRITE_EXERCISE",
            "android.permission.health.WRITE_EXERCISE_ROUTE",
            "android.permission.health.WRITE_FLOORS_CLIMBED",
            "android.permission.health.WRITE_STEPS",
            "android.permission.health.WRITE_TOTAL_CALORIES_BURNED",
            "android.permission.health.WRITE_VO2_MAX",
            "android.permission.health.WRITE_WHEELCHAIR_PUSHES",
            "android.permission.health.WRITE_POWER",
            "android.permission.health.WRITE_SPEED",
            "android.permission.health.WRITE_BASAL_METABOLIC_RATE",
            "android.permission.health.WRITE_BODY_FAT",
            "android.permission.health.WRITE_BODY_WATER_MASS",
            "android.permission.health.WRITE_BONE_MASS",
            "android.permission.health.WRITE_HEIGHT",
            "android.permission.health.WRITE_LEAN_BODY_MASS",
            "android.permission.health.WRITE_WEIGHT",
            "android.permission.health.WRITE_CERVICAL_MUCUS",
            "android.permission.health.WRITE_INTERMENSTRUAL_BLEEDING",
            "android.permission.health.WRITE_MENSTRUATION",
            "android.permission.health.WRITE_OVULATION_TEST",
            "android.permission.health.WRITE_SEXUAL_ACTIVITY",
            "android.permission.health.WRITE_HYDRATION",
            "android.permission.health.WRITE_NUTRITION",
            "android.permission.health.WRITE_SLEEP",
            "android.permission.health.WRITE_BASAL_BODY_TEMPERATURE",
            "android.permission.health.WRITE_BLOOD_GLUCOSE",
            "android.permission.health.WRITE_BLOOD_PRESSURE",
            "android.permission.health.WRITE_BODY_TEMPERATURE",
            "android.permission.health.WRITE_HEART_RATE",
            "android.permission.health.WRITE_HEART_RATE_VARIABILITY",
            "android.permission.health.WRITE_OXYGEN_SATURATION",
            "android.permission.health.WRITE_RESPIRATORY_RATE",
            "android.permission.health.WRITE_RESTING_HEART_RATE",
        ];

        let mut registry = PermissionRegistry::default();
        registry.add_permission_group(PermissionGroupDefinition::new(
            HEALTH_PERMISSION_GROUP,
            HEALTH_OWNER,
        ));
        for name in API34_HEALTH_PERMISSIONS {
            registry.add_permission(
                PermissionDefinition::new(
                    *name,
                    HEALTH_OWNER,
                    PermissionType::Manifest,
                    PROTECTION_DANGEROUS,
                    0,
                    10_123,
                )
                .with_group(Some(HEALTH_PERMISSION_GROUP.to_owned())),
            );
        }
        // API-34 declares this signature permission in the Health package, but without the
        // HEALTH group, so `HealthConnectManager` does not map it to AppOps.
        registry.add_permission(PermissionDefinition::new(
            "android.permission.health.READ_EXERCISE_ROUTE",
            HEALTH_OWNER,
            PermissionType::Manifest,
            PROTECTION_SIGNATURE,
            0,
            10_123,
        ));
        // Membership is not a prefix convention: these cannot enter the PackageInfo-derived
        // set even though they use the same group or name shape.
        registry.add_permission(
            PermissionDefinition::new(
                "android.permission.NOT_A_HEALTH_PERMISSION",
                HEALTH_OWNER,
                PermissionType::Manifest,
                PROTECTION_DANGEROUS,
                0,
                10_123,
            )
            .with_group(Some(HEALTH_PERMISSION_GROUP.to_owned())),
        );
        registry.add_permission(
            PermissionDefinition::new(
                "android.permission.health.FOREIGN_OWNER",
                "com.example.foreign",
                PermissionType::Manifest,
                PROTECTION_DANGEROUS,
                0,
                10_124,
            )
            .with_group(Some(HEALTH_PERMISSION_GROUP.to_owned())),
        );
        registry.add_permission(
            PermissionDefinition::new(
                "android.permission.health.DYNAMIC",
                HEALTH_OWNER,
                PermissionType::Dynamic,
                PROTECTION_DANGEROUS,
                0,
                10_123,
            )
            .with_group(Some(HEALTH_PERMISSION_GROUP.to_owned())),
        );

        let store = PermissionStore::new(registry, BTreeMap::new(), Vec::new());
        let expected = API34_HEALTH_PERMISSIONS
            .iter()
            .map(|name| (*name).to_owned())
            .collect::<BTreeSet<_>>();
        assert_eq!(expected.len(), 71);
        assert_eq!(store.api34_appops_health_permissions(), Ok(expected));
    }

    #[test]
    fn api34_appops_health_projection_rejects_incomplete_definition_authority() {
        let missing_group =
            PermissionStore::new(PermissionRegistry::default(), BTreeMap::new(), Vec::new());
        assert_eq!(
            missing_group.api34_appops_health_permissions(),
            Err(AppOpsHealthPermissionProjectionError::MissingHealthPermissionGroup)
        );

        let mut empty_registry = PermissionRegistry::default();
        empty_registry.add_permission_group(PermissionGroupDefinition::new(
            HEALTH_PERMISSION_GROUP,
            "com.android.healthconnect.controller",
        ));
        let missing_definitions = PermissionStore::new(empty_registry, BTreeMap::new(), Vec::new());
        assert_eq!(
            missing_definitions.api34_appops_health_permissions(),
            Err(
                AppOpsHealthPermissionProjectionError::MissingHealthPermissionDefinitions {
                    group_owner: "com.android.healthconnect.controller".to_owned(),
                }
            )
        );

        let mut invalid_owner_registry = PermissionRegistry::default();
        invalid_owner_registry
            .add_permission_group(PermissionGroupDefinition::new(HEALTH_PERMISSION_GROUP, ""));
        let invalid_owner =
            PermissionStore::new(invalid_owner_registry, BTreeMap::new(), Vec::new());
        assert_eq!(
            invalid_owner.api34_appops_health_permissions(),
            Err(AppOpsHealthPermissionProjectionError::InvalidHealthPermissionGroupOwner)
        );
    }

    #[test]
    fn controller_snapshot_preserves_request_order_and_resolves_group_owner() {
        let group_name = "com.example.permission-group.CUSTOM";
        let mut registry = registry();
        registry.add_permission_group(PermissionGroupDefinition::new(
            group_name,
            "com.example.group-owner",
        ));
        registry.add_permission(
            PermissionDefinition::new(
                CAMERA,
                "android",
                PermissionType::Manifest,
                PROTECTION_DANGEROUS,
                0,
                1000,
            )
            .with_group(Some(group_name.to_owned())),
        );
        let mut store = PermissionStore::new(registry, BTreeMap::new(), Vec::new());
        store
            .user_state_mut(0)
            .uid_state_mut(10_123)
            .put_permission(CAMERA, true, FLAG_PERMISSION_ONE_TIME);

        let snapshot = store.permission_controller_snapshot(
            0,
            10_123,
            &[
                CAMERA.to_owned(),
                "missing.permission".to_owned(),
                CAMERA.to_owned(),
                FINE.to_owned(),
            ],
        );
        assert_eq!(snapshot.len(), 2);
        assert_eq!(snapshot[0].definition().name(), CAMERA);
        assert_eq!(
            snapshot[0].group_declaring_package(),
            Some("com.example.group-owner")
        );
        assert!(snapshot[0].is_granted());
        assert_eq!(snapshot[0].flags(), FLAG_PERMISSION_ONE_TIME);
        assert_eq!(snapshot[1].definition().name(), FINE);
        assert_eq!(snapshot[1].group_declaring_package(), None);
        assert!(!snapshot[1].is_granted());
        assert_eq!(snapshot[1].flags(), 0);
    }

    #[test]
    fn controller_mutation_batch_commits_grants_and_flags_atomically() {
        let mut store = PermissionStore::new(registry(), BTreeMap::new(), Vec::new());
        let old_flags = FLAG_PERMISSION_ONE_TIME | FLAG_PERMISSION_USER_SET;
        let uid_state = store.user_state_mut(0).uid_state_mut(10_123);
        uid_state.put_permission(CAMERA, true, old_flags);
        uid_state.put_permission(FINE, true, FLAG_PERMISSION_ONE_TIME);

        let mutations = [
            PermissionStateMutation::new(
                CAMERA,
                true,
                old_flags,
                false,
                true,
                FLAG_PERMISSION_ONE_TIME | FLAG_PERMISSION_USER_SET,
                0,
            ),
            PermissionStateMutation::new(
                FINE,
                true,
                FLAG_PERMISSION_ONE_TIME,
                true,
                false,
                FLAG_PERMISSION_ONE_TIME,
                0,
            ),
        ];
        assert_eq!(
            store.apply_permission_controller_mutations(0, 10_123, &mutations),
            Ok(true)
        );
        let state = store.user_state(0).unwrap().uid_state(10_123).unwrap();
        assert!(state.permission_state(CAMERA).is_none());
        assert!(state.permission_state(FINE).unwrap().is_granted());
        assert_eq!(state.permission_state(FINE).unwrap().flags(), 0);
    }

    #[test]
    fn controller_mutation_rejections_leave_the_entire_batch_unchanged() {
        let mut store = PermissionStore::new(registry(), BTreeMap::new(), Vec::new());
        let fixed_flags =
            FLAG_PERMISSION_SYSTEM_FIXED | FLAG_PERMISSION_ONE_TIME | FLAG_PERMISSION_USER_SET;
        let uid_state = store.user_state_mut(0).uid_state_mut(10_123);
        uid_state.put_permission(CAMERA, true, FLAG_PERMISSION_ONE_TIME);
        uid_state.put_permission(FINE, true, fixed_flags);

        let stale = [
            PermissionStateMutation::new(
                CAMERA,
                true,
                FLAG_PERMISSION_ONE_TIME,
                false,
                true,
                FLAG_PERMISSION_ONE_TIME,
                0,
            ),
            PermissionStateMutation::new(
                FINE,
                false,
                fixed_flags,
                false,
                true,
                FLAG_PERMISSION_ONE_TIME,
                0,
            ),
        ];
        assert!(matches!(
            store.apply_permission_controller_mutations(0, 10_123, &stale),
            Err(PermissionMutationError::StaleState { name, .. }) if name == FINE
        ));
        assert!(store
            .user_state(0)
            .unwrap()
            .uid_state(10_123)
            .unwrap()
            .permission_state(CAMERA)
            .unwrap()
            .is_granted());

        let system_fixed = [PermissionStateMutation::new(
            FINE,
            true,
            fixed_flags,
            false,
            true,
            FLAG_PERMISSION_ONE_TIME,
            0,
        )];
        assert_eq!(
            store.apply_permission_controller_mutations(0, 10_123, &system_fixed),
            Err(PermissionMutationError::SystemFixedGrant(FINE.to_owned()))
        );

        let invalid_mask = [PermissionStateMutation::new(
            CAMERA,
            true,
            FLAG_PERMISSION_ONE_TIME,
            false,
            true,
            FLAG_PERMISSION_SYSTEM_FIXED,
            0,
        )];
        assert!(matches!(
            store.apply_permission_controller_mutations(0, 10_123, &invalid_mask),
            Err(PermissionMutationError::InvalidFlagMask { name, .. }) if name == CAMERA
        ));

        let flag_cleanup = [PermissionStateMutation::new(
            FINE,
            true,
            fixed_flags,
            false,
            false,
            FLAG_PERMISSION_ONE_TIME | FLAG_PERMISSION_USER_SET,
            0,
        )];
        assert_eq!(
            store.apply_permission_controller_mutations(0, 10_123, &flag_cleanup),
            Ok(true)
        );
        let fixed = store
            .user_state(0)
            .unwrap()
            .uid_state(10_123)
            .unwrap()
            .permission_state(FINE)
            .unwrap();
        assert!(fixed.is_granted());
        assert_eq!(fixed.flags(), FLAG_PERMISSION_SYSTEM_FIXED);
    }

    #[test]
    fn role_mutations_remain_sequential_and_enforce_android_grant_gates() {
        let mut restricted_registry = registry();
        restricted_registry.add_permission(PermissionDefinition::new(
            "android.permission.RESTRICTED",
            "android",
            PermissionType::Manifest,
            PROTECTION_DANGEROUS,
            PERMISSION_INFO_FLAG_HARD_RESTRICTED,
            1000,
        ));
        let mut store = PermissionStore::new(restricted_registry, BTreeMap::new(), Vec::new());
        store.set_split_permissions(vec![SplitPermissionInfo::new(
            "android.permission.OLD",
            vec!["android.permission.RESTRICTED".to_owned()],
            31,
        )]);
        assert_eq!(store.split_permissions()[0].target_sdk(), 31);

        let grant = RolePermissionOperation::Grant {
            target_sdk_version: 34,
            instant_app: false,
            requested: true,
        };
        assert!(!store
            .apply_role_permission_operation(0, 10_123, "android.permission.RESTRICTED", grant)
            .unwrap());
        assert!(store
            .apply_role_permission_operation(
                0,
                10_123,
                "android.permission.RESTRICTED",
                RolePermissionOperation::SetSystemRestrictionExempt {
                    target_sdk_version: 34,
                    requested: true,
                    exempt: true,
                },
            )
            .unwrap());
        assert!(store
            .apply_role_permission_operation(0, 10_123, "android.permission.RESTRICTED", grant)
            .unwrap());
        assert!(store
            .apply_role_permission_operation(
                0,
                10_123,
                "android.permission.RESTRICTED",
                RolePermissionOperation::UpdateFlags {
                    requested: true,
                    mask: FLAG_PERMISSION_GRANTED_BY_ROLE,
                    values: FLAG_PERMISSION_GRANTED_BY_ROLE,
                },
            )
            .unwrap());
        let state = store
            .user_state(0)
            .unwrap()
            .uid_state(10_123)
            .unwrap()
            .permission_state("android.permission.RESTRICTED")
            .unwrap();
        assert!(state.is_granted());
        assert_ne!(state.flags() & FLAG_PERMISSION_GRANTED_BY_ROLE, 0);
        assert_ne!(state.flags() & FLAG_PERMISSION_RESTRICTION_SYSTEM_EXEMPT, 0);
    }

    #[test]
    fn role_runtime_mutation_keeps_legacy_and_instant_app_semantics() {
        let mut store = PermissionStore::new(registry(), BTreeMap::new(), Vec::new());
        assert!(!store
            .apply_role_permission_operation(
                0,
                10_123,
                CAMERA,
                RolePermissionOperation::Grant {
                    target_sdk_version: 22,
                    instant_app: false,
                    requested: true,
                },
            )
            .unwrap());
        assert_eq!(
            store.apply_role_permission_operation(
                0,
                10_123,
                CAMERA,
                RolePermissionOperation::Grant {
                    target_sdk_version: 34,
                    instant_app: true,
                    requested: true,
                },
            ),
            Err(RolePermissionMutationError::NonInstantPermission(
                CAMERA.to_owned()
            ))
        );
    }

    #[test]
    fn system_uid_fallback_uses_fuller_permission_mapping() {
        let mut system_permissions = BTreeMap::new();
        system_permissions.insert(2000, BTreeSet::from([FINE.to_owned()]));
        let store = PermissionStore::new(registry(), system_permissions, Vec::new());
        assert_eq!(
            store.check_uid_permission(2000, None, false, COARSE),
            PERMISSION_GRANTED
        );
        assert_eq!(
            store.check_uid_permission(2000, None, false, CAMERA),
            PERMISSION_DENIED
        );
    }

    #[test]
    fn document_reconciliation_maps_shared_users_skips_unknown_and_marks_missing() {
        let mut document = RuntimePermissionsDocument::new(10, Some("fingerprint".to_owned()));
        document.set_package_permissions(
            "plain",
            vec![
                RuntimePermissionRecord::new(CAMERA, true, 0x20),
                RuntimePermissionRecord::new("unknown", true, 0),
            ],
        );
        document.set_shared_user_permissions(
            "shared",
            vec![RuntimePermissionRecord::new(FINE, true, 0)],
        );
        let packages = vec![
            PermissionPackageIdentity::package("plain", 10_001).unwrap(),
            PermissionPackageIdentity::package("missing", 10_002).unwrap(),
            PermissionPackageIdentity::shared("one", 10_003, "shared").unwrap(),
            PermissionPackageIdentity::shared("two", 10_003, "shared").unwrap(),
        ];
        let mut store = PermissionStore::new(registry(), BTreeMap::new(), Vec::new());
        store.load_runtime_document(0, &document, &packages, false);

        let user = store.user_state(0).unwrap();
        assert!(user.are_install_permissions_fixed("plain"));
        assert!(!user.are_install_permissions_fixed("missing"));
        assert!(user.uid_state(10_002).unwrap().is_missing());
        assert!(user
            .uid_state(10_001)
            .unwrap()
            .permission_state("unknown")
            .is_none());
        assert_eq!(
            store.check_app_id_permission(0, 10_003, false, FINE),
            PERMISSION_GRANTED
        );
    }

    #[test]
    fn persistence_snapshot_omits_unfixed_empty_packages_and_emits_shared_user_once() {
        let packages = vec![
            PermissionPackageIdentity::package("fixed", 10_001).unwrap(),
            PermissionPackageIdentity::package("unfixed", 10_002).unwrap(),
            PermissionPackageIdentity::shared("shared.one", 10_003, "shared").unwrap(),
            PermissionPackageIdentity::shared("shared.two", 10_003, "shared").unwrap(),
        ];
        let mut store = PermissionStore::new(registry(), BTreeMap::new(), Vec::new());
        store
            .user_state_mut(0)
            .set_install_permissions_fixed("fixed", true);
        store
            .user_state_mut(0)
            .uid_state_mut(10_003)
            .put_permission(CAMERA, true, 0x20);

        let document = store.runtime_document(0, &packages).unwrap();
        assert_eq!(document.version(), 0);
        assert_eq!(document.fingerprint(), None);
        assert!(document.package_permissions().contains_key("fixed"));
        assert!(!document.package_permissions().contains_key("unfixed"));
        assert_eq!(document.shared_user_permissions().len(), 1);
        assert_eq!(
            document.shared_user_permissions()["shared"][0].name(),
            Some(CAMERA)
        );
    }

    #[test]
    fn persistence_snapshot_rejects_inconsistent_shared_user_app_ids() {
        let packages = vec![
            PermissionPackageIdentity::shared("one", 10_001, "shared").unwrap(),
            PermissionPackageIdentity::shared("two", 10_002, "shared").unwrap(),
        ];
        let store = PermissionStore::new(registry(), BTreeMap::new(), Vec::new());
        assert!(matches!(
            store.runtime_document(0, &packages),
            Err(StateError::SharedUserAppIdMismatch { .. })
        ));
    }

    #[test]
    fn per_user_permission_gids_follow_android_uid_composition_without_deduplication() {
        let mut store = PermissionStore::new(registry(), BTreeMap::new(), vec![1007]);
        store.user_state_mut(10).uid_state_mut(10_123).grant(FINE);
        assert_eq!(
            store.gids_for_uid(10 * PER_USER_RANGE + 10_123),
            vec![1007, 1_003_002, 1_003_003]
        );
    }

    #[test]
    fn shared_system_config_constructs_permission_boot_inputs_without_unsigned_gid_loss() {
        let mut config = crate::native_system_config::SystemConfig::new(34);
        config
            .parse_document(
                br#"<permissions>
                    <group gid="1007"/>
                    <permission name="config.permission" perUser="true">
                        <group gid="3003"/><group gid="unknown"/>
                    </permission>
                    <assign-permission name="config.permission" uid="1000"/>
                    <split-permission name="old" targetSdk="30">
                        <new-permission name="config.permission"/>
                    </split-permission>
                </permissions>"#
                    .as_slice(),
                crate::native_system_config::SourcePolicy::all(),
                false,
                &NumericSystemConfigIds,
                |_| true,
            )
            .unwrap();
        let mut store = PermissionStore::from_system_config(config.permissions());
        let definition = store.registry().permission("config.permission").unwrap();
        assert_eq!(definition.permission_type(), PermissionType::Config);
        assert!(!definition.is_reconciled());
        assert_eq!(definition.protection_level(), PROTECTION_SIGNATURE);
        assert_eq!(
            store.check_uid_permission(1000, None, false, "config.permission"),
            PERMISSION_GRANTED
        );
        store
            .user_state_mut(10)
            .uid_state_mut(10_123)
            .grant("config.permission");
        assert_eq!(
            store.gids_for_uid(10 * PER_USER_RANGE + 10_123),
            vec![1007, 1_003_003, -1]
        );
        assert_eq!(store.split_permissions()[0].split_permission(), "old");
    }

    #[test]
    fn permission_tree_requires_dot_boundary_and_uses_longest_owner() {
        let mut registry = PermissionRegistry::default();
        registry.add_permission_tree(PermissionDefinition::new(
            "com.example",
            "first",
            PermissionType::Manifest,
            PROTECTION_SIGNATURE,
            0,
            10_001,
        ));
        registry.add_permission_tree(PermissionDefinition::new(
            "com.example.deep",
            "second",
            PermissionType::Manifest,
            PROTECTION_SIGNATURE,
            0,
            10_002,
        ));
        assert_eq!(
            registry
                .find_permission_tree("com.example.deep.child")
                .unwrap()
                .package_name(),
            "second"
        );
        assert!(registry
            .find_permission_tree("com.exampled.child")
            .is_none());
    }
}
