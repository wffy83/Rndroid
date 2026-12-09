// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 Settings.Config ContentProvider boundary shared by legacy shell and native clients.
//!
//! This object owns no Config state. It validates the original Binder identity and attribution,
//! delegates live Permission/Package decisions, and calls the one `NativeSettingsProvider`.

#[cfg(test)]
use native_async_task_executor::Executor;
use native_content_types::{
    ContentArguments, ContentAttribution, ContentCall, ContentCallResult, ContentError,
    ContentFileDescriptor, ContentMutation, ContentMutationResult,
    ContentQuery, ContentQueryResult, ContentUri, ContentValue, MutationKind,
};
use native_settings_provider::{
    is_public_device_config_namespace, DeviceConfigProperties, DeviceConfigResetMode,
    DeviceConfigSyncDisabledMode, DeviceConfigSystemPackageAuthority, DeviceConfigValueSnapshot,
    NativeSettingsProvider, SettingValue, SettingsReadError, SettingsRecordSnapshot,
    SettingsResetMode, SettingsTable, SettingsWriteRequest,
};
#[cfg(test)]
use native_settings_provider::{
    DeviceConfigMonitorCallback, DeviceConfigMonitorRegistration, DeviceConfigSetAllResult,
};
use std::collections::BTreeMap;
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

const READ_DEVICE_CONFIG: &str = "android.permission.READ_DEVICE_CONFIG";
const WRITE_DEVICE_CONFIG: &str = "android.permission.WRITE_DEVICE_CONFIG";
const WRITE_ALLOWLISTED_DEVICE_CONFIG: &str = "android.permission.WRITE_ALLOWLISTED_DEVICE_CONFIG";
const READ_WRITE_SYNC_DISABLED_MODE_CONFIG: &str =
    "android.permission.READ_WRITE_SYNC_DISABLED_MODE_CONFIG";
const MONITOR_DEVICE_CONFIG_ACCESS: &str = "android.permission.MONITOR_DEVICE_CONFIG_ACCESS";
const WRITE_SECURE_SETTINGS: &str = "android.permission.WRITE_SECURE_SETTINGS";
const WRITE_SETTINGS: &str = "android.permission.WRITE_SETTINGS";
const MODIFY_SETTINGS_OVERRIDEABLE_BY_RESTORE: &str =
    "android.permission.MODIFY_SETTINGS_OVERRIDEABLE_BY_RESTORE";

const SETTINGS_AUTHORITY: &str = "settings";
const CALL_GET_SYSTEM: &str = "GET_system";
const CALL_GET_GLOBAL: &str = "GET_global";
const CALL_GET_SECURE: &str = "GET_secure";
const CALL_GET_CONFIG: &str = "GET_config";
const CALL_LIST_CONFIG: &str = "LIST_config";
const CALL_PUT_SYSTEM: &str = "PUT_system";
const CALL_PUT_GLOBAL: &str = "PUT_global";
const CALL_PUT_SECURE: &str = "PUT_secure";
const CALL_PUT_CONFIG: &str = "PUT_config";
const CALL_DELETE_SYSTEM: &str = "DELETE_system";
const CALL_DELETE_GLOBAL: &str = "DELETE_global";
const CALL_DELETE_SECURE: &str = "DELETE_secure";
const CALL_DELETE_CONFIG: &str = "DELETE_config";
const ARG_USER: &str = "_user";
const ARG_VALUE: &str = "value";
const ARG_TRACK_GENERATION: &str = "_track_generation";
const ARG_GENERATION_INDEX: &str = "_generation_index";
const ARG_GENERATION: &str = "_generation";
const ARG_PREFIX: &str = "_prefix";
const ARG_TAG: &str = "_tag";
const ARG_MAKE_DEFAULT: &str = "_make_default";
const ARG_OVERRIDEABLE_BY_RESTORE: &str = "_overrideable_by_restore";
const RESULT_ROWS_DELETED: &str = "rows_deleted";
const COLUMN_ID: &str = "_id";
const COLUMN_NAME: &str = "name";
const COLUMN_VALUE: &str = "value";
const COLUMN_PRESERVED: &str = "is_preserved_in_restore";

const PER_USER_RANGE: u32 = 100_000;
const ROOT_APP_ID: u32 = 0;
const SYSTEM_APP_ID: u32 = 1_000;
const SHELL_APP_ID: u32 = 2_000;
const ROOT_PACKAGE: &str = "root";
const SHELL_PACKAGE: &str = "com.android.shell";

#[derive(Clone, Copy)]
enum SettingsShellCall {
    Get,
    Put,
    Delete,
}

/// Original Binder caller and ContentProvider attribution package.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct DeviceConfigCaller<'a> {
    pub(super) pid: i32,
    pub(super) uid: u32,
    pub(super) package_name: &'a str,
}

/// Live permission checks supplied by the shared AMS/Permission authority.
pub trait DeviceConfigPermissionAuthority: Send + Sync + 'static {
    /// Mirrors `Context.checkPermission(permission, pid, uid)` against the live permission owner.
    fn check_permission(&self, permission: &str, pid: i32, uid: u32) -> Result<bool, String>;
}

/// Live package/UID and system-package facts supplied by Package authority.
pub trait DeviceConfigPackageAuthority: DeviceConfigSystemPackageAuthority {
    /// SettingsState's original once-per-boot system-package cache, populated during onCreate.
    fn cache_system_packages(&self) -> Result<(), String>;
    /// Returns whether the installed package is a current member of the exact Android UID.
    fn package_belongs_to_uid(&self, package_name: &str, uid: u32) -> Result<bool, String>;
    /// Returns SettingsState's system-package classification for one concrete Android user.
    fn is_system_package_for_user(&self, package_name: &str, user_id: i32) -> Result<bool, String>;
}

/// AMS remains authoritative for API-34 `handleIncomingUser` cross-user policy.
pub trait SettingsIncomingUserAuthority: Send + Sync + 'static {
    /// Resolves one concrete Settings user with AMS's API-34 incoming-user policy.
    fn handle_incoming_settings_user(
        &self,
        calling_pid: i32,
        calling_uid: u32,
        requested_user_id: i32,
    ) -> Result<i32, String>;
}

/// API-generated write allowlists evaluated by the Settings image from its frozen generated data.
/// This trait is owner-internal; it is never an Integration dependency callback.
pub trait DeviceConfigWriteAllowlistAuthority: Send + Sync + 'static {
    /// Mirrors `WritableNamespacePrefixes.ALLOWLIST`'s `flag.startsWith(prefix)` decision.
    fn has_writable_namespace_prefix(&self, composite_flag: &str) -> Result<bool, String>;
    /// Mirrors `DeviceConfig.getAdbWritableFlags().contains(flag)`.
    fn is_adb_writable_flag(&self, composite_flag: &str) -> Result<bool, String>;
}

/// Security or owner failure at the real Config provider boundary.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum DeviceConfigProviderError {
    Original(native_handler_runtime::CallbackFailure),
    InvalidAttribution,
    PermissionDenied(&'static str),
    Dependency {
        operation: &'static str,
        detail: String,
    },
    Authority(String),
}

impl fmt::Display for DeviceConfigProviderError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Original(original) => fmt::Display::fmt(original, formatter),
            Self::InvalidAttribution => {
                formatter.write_str("calling package does not belong to the original Binder UID")
            }
            Self::PermissionDenied(permission) => {
                write!(formatter, "permission denied: {permission}")
            }
            Self::Dependency { operation, detail } => {
                write!(formatter, "{operation} dependency failed: {detail}")
            }
            Self::Authority(detail) => write!(formatter, "Settings authority failed: {detail}"),
        }
    }
}

impl From<SettingsReadError> for DeviceConfigProviderError {
    fn from(error: SettingsReadError) -> Self {
        match error {
            SettingsReadError::Original(original) => Self::Original(original),
            #[cfg(target_os = "android")]
            error @ SettingsReadError::Io { .. } => Self::Original(error.into_callback_failure()),
            error => Self::Authority(error.to_string()),
        }
    }
}

/// In-process API-34 `Settings.Config` provider path.
#[derive(Clone)]
pub(super) struct NativeDeviceConfigContentProvider {
    alive: Arc<AtomicBool>,
    endpoint_id: Option<u64>,
    authority: NativeSettingsProvider,
    permissions: Arc<dyn DeviceConfigPermissionAuthority>,
    packages: Arc<dyn DeviceConfigPackageAuthority>,
    write_allowlist: Arc<dyn DeviceConfigWriteAllowlistAuthority>,
    publications: Arc<dyn SettingsMutationPublicationAuthority>,
    debuggable: bool,
}

impl NativeDeviceConfigContentProvider {
    pub(super) fn get(
        &self,
        caller: &DeviceConfigCaller<'_>,
        namespace: &str,
        name: &str,
    ) -> Result<SettingValue, DeviceConfigProviderError> {
        self.require_alive()?;
        self.enforce_read(caller, Some(namespace))?;
        self.authority
            .device_config_read(namespace, name)
            .map_err(Into::into)
    }

    /// Reads one Config value and namespace generation at the same authority cut.
    pub(super) fn get_snapshot(
        &self,
        caller: &DeviceConfigCaller<'_>,
        namespace: &str,
        name: &str,
    ) -> Result<DeviceConfigValueSnapshot, DeviceConfigProviderError> {
        self.require_alive()?;
        self.enforce_read(caller, Some(namespace))?;
        self.authority
            .device_config_read_snapshot(namespace, name)
            .map_err(Into::into)
    }

    pub(super) fn list_namespace(
        &self,
        caller: &DeviceConfigCaller<'_>,
        namespace: &str,
    ) -> Result<DeviceConfigProperties, DeviceConfigProviderError> {
        self.require_alive()?;
        self.enforce_read(caller, Some(namespace))?;
        let properties = self
            .authority
            .device_config_get_properties(namespace, &[])
            .map_err(DeviceConfigProviderError::from)?;
        self.authority
            .report_device_config_access(caller.package_name, namespace)
            .map_err(DeviceConfigProviderError::from)?;
        Ok(properties)
    }

    pub(super) fn list_all(
        &self,
        caller: &DeviceConfigCaller<'_>,
    ) -> Result<BTreeMap<String, Option<String>>, DeviceConfigProviderError> {
        self.require_alive()?;
        self.enforce_read(caller, None)?;
        self.authority.device_config_list_all().map_err(Into::into)
    }

    pub(super) fn put(
        &self,
        caller: &DeviceConfigCaller<'_>,
        namespace: &str,
        name: &str,
        value: Option<&str>,
        make_default: bool,
    ) -> Result<bool, DeviceConfigProviderError> {
        self.require_alive()?;
        self.enforce_write(caller, &[format!("{namespace}/{name}")])?;
        let changed = self.authority
            .device_config_put_string(namespace, name, value, make_default, caller.package_name)?;
        if changed {
            let generation = self.authority.device_config_read_snapshot(namespace, name)?.generation();
            self.publish_change(format!("{namespace}/{name}"), generation)?;
        }
        Ok(changed)
    }

    pub(super) fn delete(
        &self,
        caller: &DeviceConfigCaller<'_>,
        namespace: &str,
        name: &str,
    ) -> Result<(bool, u64), DeviceConfigProviderError> {
        self.require_alive()?;
        self.enforce_write(caller, &[format!("{namespace}/{name}")])?;
        let changed = self.authority.device_config_delete_string(namespace, name, caller.package_name)?;
        let generation = self.authority.device_config_read_snapshot(namespace, name)?.generation();
        if changed {
            self.publish_change(format!("{namespace}/{name}"), generation)?;
        }
        Ok((changed, generation))
    }

    fn publish_change(&self, name: String, generation: u64) -> Result<(), DeviceConfigProviderError> {
        self.publications.publish_settings_mutation(&self.authority, SettingsMutationEffect {
            table: SettingsPublicationTable::Config,
            user_id: 0,
            name,
            generation,
        }).map_err(|detail| DeviceConfigProviderError::Dependency {
            operation: "Config mutation publication",
            detail,
        })
    }

    #[cfg(test)]
    fn set_all(
        &self,
        caller: &DeviceConfigCaller<'_>,
        namespace: &str,
        values: &BTreeMap<String, Option<String>>,
    ) -> Result<DeviceConfigSetAllResult, DeviceConfigProviderError> {
        self.require_alive()?;
        let flags = values
            .keys()
            .map(|name| format!("{namespace}/{name}"))
            .collect::<Vec<_>>();
        self.enforce_write(caller, &flags)?;
        self.authority
            .device_config_set_all(namespace, values, caller.package_name)
            .map_err(Into::into)
    }

    pub(super) fn reset(
        &self,
        caller: &DeviceConfigCaller<'_>,
        mode: DeviceConfigResetMode,
        namespace: Option<&str>,
    ) -> Result<usize, DeviceConfigProviderError> {
        self.require_alive()?;
        self.enforce_attribution(caller)?;
        let app_id = caller.uid % PER_USER_RANGE;
        if app_id != SYSTEM_APP_ID
            && !(self.debuggable && (app_id == ROOT_APP_ID || app_id == SHELL_APP_ID))
        {
            return Err(DeviceConfigProviderError::PermissionDenied(
                "only system, or shell/root on a debuggable build, may reset DeviceConfig",
            ));
        }
        let flags = match namespace {
            Some(namespace) => self
                .list_namespace(caller, namespace)?
                .values()
                .keys()
                .map(|name| format!("{namespace}/{name}"))
                .collect::<Vec<_>>(),
            None => self.list_all(caller)?.into_keys().collect(),
        };
        self.enforce_write(caller, &flags)?;
        let changes = self.authority.device_config_reset(mode, namespace, caller.uid, self.packages.as_ref())?;
        let count = changes.len();
        for (name, generation) in changes {
            self.publish_change(name, generation)?;
        }
        Ok(count)
    }

    pub(super) fn set_sync_disabled_mode(
        &self,
        caller: &DeviceConfigCaller<'_>,
        mode: DeviceConfigSyncDisabledMode,
    ) -> Result<(), DeviceConfigProviderError> {
        self.require_alive()?;
        self.enforce_sync_permission(caller)?;
        self.authority
            .device_config_set_sync_disabled_mode(mode)
            .map_err(Into::into)
    }

    pub(super) fn get_sync_disabled_mode(
        &self,
        caller: &DeviceConfigCaller<'_>,
    ) -> Result<DeviceConfigSyncDisabledMode, DeviceConfigProviderError> {
        self.require_alive()?;
        self.enforce_sync_permission(caller)?;
        self.authority
            .device_config_sync_disabled_mode()
            .map_err(Into::into)
    }

    #[cfg(test)]
    fn register_monitor(
        &self,
        caller: &DeviceConfigCaller<'_>,
        executor: Arc<dyn Executor>,
        callback: Arc<dyn DeviceConfigMonitorCallback>,
    ) -> Result<DeviceConfigMonitorRegistration, DeviceConfigProviderError> {
        self.require_alive()?;
        self.enforce_attribution(caller)?;
        if !self.has_permission(caller, MONITOR_DEVICE_CONFIG_ACCESS)? {
            return Err(DeviceConfigProviderError::PermissionDenied(
                MONITOR_DEVICE_CONFIG_ACCESS,
            ));
        }
        self.authority
            .register_device_config_monitor(executor, callback)
            .map_err(Into::into)
    }

    #[cfg(test)]
    fn clear_monitor(
        &self,
        caller: &DeviceConfigCaller<'_>,
    ) -> Result<(), DeviceConfigProviderError> {
        self.require_alive()?;
        self.enforce_attribution(caller)?;
        if !self.has_permission(caller, MONITOR_DEVICE_CONFIG_ACCESS)? {
            return Err(DeviceConfigProviderError::PermissionDenied(
                MONITOR_DEVICE_CONFIG_ACCESS,
            ));
        }
        self.authority
            .clear_device_config_monitor()
            .map_err(Into::into)
    }

    fn require_alive(&self) -> Result<(), DeviceConfigProviderError> {
        if !self.alive.load(Ordering::Acquire) {
            return Err(DeviceConfigProviderError::Authority(
                "SettingsProvider endpoint is detached".to_owned(),
            ));
        }
        if let Some(endpoint_id) = self.endpoint_id {
            self.authority
                .require_initialized_provider_endpoint(endpoint_id)
                .map_err(DeviceConfigProviderError::from)?;
        }
        Ok(())
    }

    /// Allows raw device_config after registry initialization, without waiting for the AMS ack.
    pub(super) fn require_published_for_external_call(&self) -> Result<(), String> {
        self.require_alive().map_err(|error| error.to_string())
    }

    fn enforce_attribution(
        &self,
        caller: &DeviceConfigCaller<'_>,
    ) -> Result<(), DeviceConfigProviderError> {
        let matches = match caller.uid % PER_USER_RANGE {
            ROOT_APP_ID => caller.package_name == ROOT_PACKAGE,
            SHELL_APP_ID => caller.package_name == SHELL_PACKAGE,
            _ => self
                .packages
                .package_belongs_to_uid(caller.package_name, caller.uid)
                .map_err(|detail| DeviceConfigProviderError::Dependency {
                    operation: "package attribution",
                    detail,
                })?,
        };
        if matches {
            Ok(())
        } else {
            Err(DeviceConfigProviderError::InvalidAttribution)
        }
    }

    fn has_permission(
        &self,
        caller: &DeviceConfigCaller<'_>,
        permission: &str,
    ) -> Result<bool, DeviceConfigProviderError> {
        let app_id = caller.uid % PER_USER_RANGE;
        if app_id == ROOT_APP_ID || app_id == SYSTEM_APP_ID {
            return Ok(true);
        }
        self.permissions
            .check_permission(permission, caller.pid, caller.uid)
            .map_err(|detail| DeviceConfigProviderError::Dependency {
                operation: "permission check",
                detail,
            })
    }

    fn enforce_read(
        &self,
        caller: &DeviceConfigCaller<'_>,
        namespace: Option<&str>,
    ) -> Result<(), DeviceConfigProviderError> {
        self.enforce_attribution(caller)?;
        if self.has_permission(caller, READ_DEVICE_CONFIG)?
            || namespace.map_or(false, is_public_device_config_namespace)
        {
            Ok(())
        } else {
            Err(DeviceConfigProviderError::PermissionDenied(
                READ_DEVICE_CONFIG,
            ))
        }
    }

    fn enforce_write(
        &self,
        caller: &DeviceConfigCaller<'_>,
        flags: &[String],
    ) -> Result<(), DeviceConfigProviderError> {
        self.enforce_attribution(caller)?;
        if caller.uid == ROOT_APP_ID || self.has_permission(caller, WRITE_DEVICE_CONFIG)? {
            return Ok(());
        }
        if !self.has_permission(caller, WRITE_ALLOWLISTED_DEVICE_CONFIG)? {
            return Err(DeviceConfigProviderError::PermissionDenied(
                "WRITE_DEVICE_CONFIG or WRITE_ALLOWLISTED_DEVICE_CONFIG",
            ));
        }
        for flag in flags {
            let namespace_allowed = self
                .write_allowlist
                .has_writable_namespace_prefix(flag)
                .map_err(|detail| DeviceConfigProviderError::Dependency {
                    operation: "writable namespace allowlist",
                    detail,
                })?;
            let flag_allowed =
                self.write_allowlist
                    .is_adb_writable_flag(flag)
                    .map_err(|detail| DeviceConfigProviderError::Dependency {
                        operation: "writable flag allowlist",
                        detail,
                    })?;
            if !namespace_allowed && !flag_allowed {
                return Err(DeviceConfigProviderError::PermissionDenied(
                    "flag is absent from DeviceConfig write allowlists",
                ));
            }
        }
        Ok(())
    }

    fn enforce_sync_permission(
        &self,
        caller: &DeviceConfigCaller<'_>,
    ) -> Result<(), DeviceConfigProviderError> {
        self.enforce_attribution(caller)?;
        if self.has_permission(caller, WRITE_DEVICE_CONFIG)?
            || self.has_permission(caller, READ_WRITE_SYNC_DISABLED_MODE_CONFIG)?
        {
            Ok(())
        } else {
            Err(DeviceConfigProviderError::PermissionDenied(
                "WRITE_DEVICE_CONFIG or READ_WRITE_SYNC_DISABLED_MODE_CONFIG",
            ))
        }
    }
}

/// API-34 Global/Secure reset ContentProvider boundary sharing the same Settings authority.
#[derive(Clone)]
struct NativeSettingsResetContentProvider {
    alive: Arc<AtomicBool>,
    authority: NativeSettingsProvider,
    permissions: Arc<dyn DeviceConfigPermissionAuthority>,
    packages: Arc<dyn DeviceConfigPackageAuthority>,
    incoming_users: Arc<dyn SettingsIncomingUserAuthority>,
    debuggable: bool,
}

impl NativeSettingsResetContentProvider {
    fn new(
        alive: Arc<AtomicBool>,
        authority: NativeSettingsProvider,
        permissions: Arc<dyn DeviceConfigPermissionAuthority>,
        packages: Arc<dyn DeviceConfigPackageAuthority>,
        incoming_users: Arc<dyn SettingsIncomingUserAuthority>,
        debuggable: bool,
    ) -> Self {
        Self {
            alive,
            authority,
            permissions,
            packages,
            incoming_users,
            debuggable,
        }
    }

    fn reset_global(
        &self,
        caller: &DeviceConfigCaller<'_>,
        requested_user_id: i32,
        mode: SettingsResetMode,
        tag: Option<&str>,
    ) -> Result<usize, DeviceConfigProviderError> {
        self.require_alive()?;
        self.enforce_reset(caller, mode)?;
        self.resolve_incoming_user(caller, requested_user_id)?;
        self.authority
            .reset_global_settings_for_system_user(
                mode,
                caller.package_name,
                tag,
                self.packages.as_ref(),
            )
            .map_err(Into::into)
    }

    fn reset_secure(
        &self,
        caller: &DeviceConfigCaller<'_>,
        requested_user_id: i32,
        mode: SettingsResetMode,
        tag: Option<&str>,
    ) -> Result<usize, DeviceConfigProviderError> {
        self.require_alive()?;
        self.enforce_reset(caller, mode)?;
        let user_id = self.resolve_incoming_user(caller, requested_user_id)?;
        self.authority
            .reset_secure_settings_for_user(
                user_id,
                mode,
                caller.package_name,
                tag,
                self.packages.as_ref(),
            )
            .map_err(Into::into)
    }

    fn require_alive(&self) -> Result<(), DeviceConfigProviderError> {
        if self.alive.load(Ordering::Acquire) {
            Ok(())
        } else {
            Err(DeviceConfigProviderError::Authority(
                "SettingsProvider endpoint is detached".to_owned(),
            ))
        }
    }

    fn enforce_reset(
        &self,
        caller: &DeviceConfigCaller<'_>,
        mode: SettingsResetMode,
    ) -> Result<(), DeviceConfigProviderError> {
        self.enforce_attribution(caller)?;
        let app_id = caller.uid % PER_USER_RANGE;
        if mode != SettingsResetMode::PackageDefaults
            && app_id != SYSTEM_APP_ID
            && !(self.debuggable && (app_id == ROOT_APP_ID || app_id == SHELL_APP_ID))
        {
            return Err(DeviceConfigProviderError::PermissionDenied(
                "only system, or shell/root on a debuggable build, may use this reset mode",
            ));
        }
        if !self.has_permission(caller, WRITE_SECURE_SETTINGS)? {
            return Err(DeviceConfigProviderError::PermissionDenied(
                WRITE_SECURE_SETTINGS,
            ));
        }
        Ok(())
    }

    fn resolve_incoming_user(
        &self,
        caller: &DeviceConfigCaller<'_>,
        requested_user_id: i32,
    ) -> Result<i32, DeviceConfigProviderError> {
        let calling_user_id = (caller.uid / PER_USER_RANGE) as i32;
        let user_id = if requested_user_id == calling_user_id {
            requested_user_id
        } else {
            self.incoming_users
                .handle_incoming_settings_user(caller.pid, caller.uid, requested_user_id)
                .map_err(|detail| DeviceConfigProviderError::Dependency {
                    operation: "ActivityManager.handleIncomingUser",
                    detail,
                })?
        };
        if user_id < 0 {
            return Err(DeviceConfigProviderError::Dependency {
                operation: "ActivityManager.handleIncomingUser",
                detail: format!("returned non-concrete user {user_id}"),
            });
        }
        Ok(user_id)
    }

    fn enforce_attribution(
        &self,
        caller: &DeviceConfigCaller<'_>,
    ) -> Result<(), DeviceConfigProviderError> {
        let matches = match caller.uid % PER_USER_RANGE {
            ROOT_APP_ID => caller.package_name == ROOT_PACKAGE,
            SHELL_APP_ID => caller.package_name == SHELL_PACKAGE,
            _ => self
                .packages
                .package_belongs_to_uid(caller.package_name, caller.uid)
                .map_err(|detail| DeviceConfigProviderError::Dependency {
                    operation: "package attribution",
                    detail,
                })?,
        };
        matches
            .then_some(())
            .ok_or(DeviceConfigProviderError::InvalidAttribution)
    }

    fn has_permission(
        &self,
        caller: &DeviceConfigCaller<'_>,
        permission: &str,
    ) -> Result<bool, DeviceConfigProviderError> {
        let app_id = caller.uid % PER_USER_RANGE;
        if app_id == ROOT_APP_ID || app_id == SYSTEM_APP_ID {
            return Ok(true);
        }
        self.permissions
            .check_permission(permission, caller.pid, caller.uid)
            .map_err(|detail| DeviceConfigProviderError::Dependency {
                operation: "permission check",
                detail,
            })
    }
}

/// Mutation kind passed to the API-34 restricted-system-settings policy owner.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SettingsMutationOperation {
    /// A provider insert or fast-path put.
    Insert,
    /// A provider update.
    Update,
    /// A provider deletion.
    Delete,
}

/// Public Settings table carried to the shared Content/Backup publication effect.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SettingsPublicationTable {
    /// Per-user Settings.System.
    System,
    /// System-user Settings.Global.
    Global,
    /// Per-user Settings.Secure.
    Secure,
    /// System-user Settings.Config.
    Config,
}

/// Exact observer/Backup publication requested after the authority generation was incremented.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SettingsMutationEffect {
    /// Mutated public table; SSAID is never published through ContentProvider.
    pub table: SettingsPublicationTable,
    /// Concrete owner user for System/Secure, or the requesting user for Global.
    pub user_id: i32,
    /// Mutated name.
    pub name: String,
    /// New authority generation visible to an observer.
    pub generation: u64,
}

/// Settings-owned API-34 policy used by the mutation path.
///
/// The image implementation owns moved/readable/critical/restricted/clone rules and calls only
/// primitive Package, Permission, User, AppOps and PlatformCompat projections.
pub trait SettingsMutationPolicyAuthority: Send + Sync + 'static {
    /// Applies the moved-System/Secure/Global routing sets owned by the framework Settings API.
    fn resolve_table_for_name(
        &self,
        requested_table: SettingsTable,
        name: &str,
    ) -> Result<SettingsTable, String> {
        Ok(self.moved_table_for_name(name)?.unwrap_or(requested_table))
    }

    /// The same original ordered moved-key sets, without requiring a live data
    /// table. getType also applies them to the original removed legacy table names.
    fn moved_table_for_name(&self, name: &str) -> Result<Option<SettingsTable>, String>;

    /// Enforces the API-34 readable-settings allowlist for this original Binder caller.
    fn enforce_setting_readable(
        &self,
        table: SettingsTable,
        user_id: i32,
        name: &str,
        calling_pid: i32,
        calling_uid: u32,
        calling_package: &str,
    ) -> Result<(), String>;

    /// Performs `Settings.checkAndNoteWriteSettingsOperation`, including AppOps attribution.
    fn check_and_note_write_settings(
        &self,
        calling_pid: i32,
        calling_uid: u32,
        calling_package: &str,
        attribution_tag: Option<&str>,
    ) -> Result<bool, String>;

    /// Applies UserManager's live restriction for a proposed value.
    fn is_setting_restricted_for_user(
        &self,
        name: &str,
        user_id: i32,
        value: Option<&str>,
        calling_uid: u32,
    ) -> Result<bool, String>;

    /// Applies restricted-System-settings targetSdk/system-app policy.
    fn enforce_restricted_system_mutation(
        &self,
        operation: SettingsMutationOperation,
        name: &str,
        user_id: i32,
        calling_uid: u32,
        calling_package: &str,
    ) -> Result<(), String>;

    /// Resolves clone-to/from-parent ownership from the live User restriction snapshot.
    fn resolve_owning_user(
        &self,
        authority: &NativeSettingsProvider,
        table: SettingsTable,
        user_id: i32,
        name: &str,
    ) -> Result<i32, String>;

    /// Whether SettingsProvider must synchronously persist this critical name before publication.
    fn is_critical_setting(&self, table: SettingsTable, name: &str) -> Result<bool, String>;
}

/// Settings-owned Handler publication policy for ContentService and Backup effects.
pub trait SettingsMutationPublicationAuthority: Send + Sync + 'static {
    /// Queues API-34 notifications after generation increment. Global dispatch clears identity and
    /// fans out to running users; System/Secure dispatch retains Handler/profile-clone ordering.
    fn publish_settings_mutation(
        &self,
        authority: &NativeSettingsProvider,
        effect: SettingsMutationEffect,
    ) -> Result<(), String>;
}

/// Required live dependencies of the one Settings ContentProvider endpoint.
pub struct NativeSettingsContentDependencies {
    /// AMS/Permission permission checks.
    pub permissions: Arc<dyn DeviceConfigPermissionAuthority>,
    /// Package attribution and system-package facts.
    pub packages: Arc<dyn DeviceConfigPackageAuthority>,
    /// AMS cross-user resolution.
    pub incoming_users: Arc<dyn SettingsIncomingUserAuthority>,
    /// Settings-owned policy composed over primitive AppOps/User/Package projections.
    pub mutation_policy: Arc<dyn SettingsMutationPolicyAuthority>,
    /// Settings-owned main-Handler publication policy composed over raw downstream effects.
    pub publications: Arc<dyn SettingsMutationPublicationAuthority>,
    /// Settings-owned generated DeviceConfig writable-prefix facts.
    pub write_allowlist: Arc<dyn DeviceConfigWriteAllowlistAuthority>,
}

/// Full System/Global/Secure endpoint behind generated `INativeContentProvider` transport.
///
/// The endpoint owns no Binder thread and retains the original attribution for every external
/// policy call. Its `NativeSettingsProvider` clone shares the sole persistence authority with the
/// Config fast path.
pub struct NativeSettingsContentProvider {
    endpoint_id: u64,
    alive: Arc<AtomicBool>,
    authority: NativeSettingsProvider,
    config: NativeDeviceConfigContentProvider,
    reset: NativeSettingsResetContentProvider,
    permissions: Arc<dyn DeviceConfigPermissionAuthority>,
    packages: Arc<dyn DeviceConfigPackageAuthority>,
    incoming_users: Arc<dyn SettingsIncomingUserAuthority>,
    mutation_policy: Arc<dyn SettingsMutationPolicyAuthority>,
    publications: Arc<dyn SettingsMutationPublicationAuthority>,
}

impl NativeSettingsContentProvider {
    /// Constructs one provider endpoint from the already-created Settings authority and live
    /// external policy/effect adapters. A zero Binder-object identity is rejected.
    pub(super) fn new(
        endpoint_id: u64,
        authority: NativeSettingsProvider,
        dependencies: NativeSettingsContentDependencies,
        debuggable: bool,
    ) -> Result<Self, ContentError> {
        if endpoint_id == 0 {
            return Err(ContentError::Operation(
                "Settings provider Binder identity must be nonzero".to_owned(),
            ));
        }
        let alive = Arc::new(AtomicBool::new(true));
        let config = NativeDeviceConfigContentProvider {
            alive: alive.clone(),
            endpoint_id: Some(endpoint_id),
            authority: authority.clone(),
            permissions: dependencies.permissions.clone(),
            packages: dependencies.packages.clone(),
            write_allowlist: dependencies.write_allowlist,
            publications: dependencies.publications.clone(),
            debuggable,
        };
        let reset = NativeSettingsResetContentProvider::new(
            alive.clone(),
            authority.clone(),
            dependencies.permissions.clone(),
            dependencies.packages.clone(),
            dependencies.incoming_users.clone(),
            debuggable,
        );
        Ok(Self {
            endpoint_id,
            alive,
            authority,
            config,
            reset,
            permissions: dependencies.permissions,
            packages: dependencies.packages,
            incoming_users: dependencies.incoming_users,
            mutation_policy: dependencies.mutation_policy,
            publications: dependencies.publications,
        })
    }

    /// Marks the local publication dead before AMS removes the provider record.
    pub(super) fn detach(&self) {
        self.alive.store(false, Ordering::Release);
        let _ = self.authority.detach_provider_publication(self.endpoint_id);
    }

    pub(super) fn device_config_provider(&self) -> NativeDeviceConfigContentProvider {
        self.config.clone()
    }

    pub(super) fn ensure_dump_ready(&self) -> Result<(), String> {
        self.authority
            .ensure_settings_dump_ready()
            .map_err(|error| error.to_string())
    }

    /// Allows raw settings after registry initialization, without waiting for the AMS ack.
    pub(super) fn require_published_for_external_call(&self) -> Result<(), String> {
        self.require_alive().map_err(|error| error.to_string())
    }

    pub(super) fn dump_text(&self, output_fd: i32) -> Result<(), String> {
        self.require_alive().map_err(|error| error.to_string())?;
        self.authority
            .dump_settings_text(output_fd)
            .map_err(|error| error.to_string())
    }

    pub(super) fn dump_proto(&self, output_fd: i32) -> Result<(), String> {
        self.require_alive().map_err(|error| error.to_string())?;
        self.authority
            .dump_settings_proto(output_fd)
            .map_err(|error| error.to_string())
    }

    pub(super) fn shell_get(
        &self,
        attribution: &ContentAttribution,
        user_id: i32,
        table: SettingsTable,
        name: &str,
    ) -> Result<Option<String>, ContentError> {
        let result = self.call(
            attribution,
            &ContentCall {
                authority: SETTINGS_AUTHORITY.to_owned(),
                method: shell_call_method(table, SettingsShellCall::Get).to_owned(),
                argument: Some(name.to_owned()),
                extras: Some(ContentArguments(BTreeMap::from([(
                    ARG_USER.to_owned(),
                    ContentValue::Integer(i64::from(user_id)),
                )]))),
            },
        )?;
        let value = result
            .and_then(|result| result.values)
            .and_then(|arguments| arguments.0.get(ARG_VALUE).cloned());
        match value {
            None | Some(ContentValue::Null) => Ok(None),
            Some(ContentValue::String(value)) => Ok(Some(value)),
            Some(_) => Err(ContentError::Operation(
                "Settings get returned a non-string value".to_owned(),
            )),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn shell_put(
        &self,
        attribution: &ContentAttribution,
        user_id: i32,
        table: SettingsTable,
        name: &str,
        value: &str,
        tag: Option<&str>,
        make_default: bool,
    ) -> Result<(), ContentError> {
        let mut extras = BTreeMap::from([
            (
                ARG_USER.to_owned(),
                ContentValue::Integer(i64::from(user_id)),
            ),
            (ARG_VALUE.to_owned(), ContentValue::String(value.to_owned())),
        ]);
        if let Some(tag) = tag {
            extras.insert(ARG_TAG.to_owned(), ContentValue::String(tag.to_owned()));
        }
        if make_default {
            extras.insert(ARG_MAKE_DEFAULT.to_owned(), ContentValue::Boolean(true));
        }
        self.call(
            attribution,
            &ContentCall {
                authority: SETTINGS_AUTHORITY.to_owned(),
                method: shell_call_method(table, SettingsShellCall::Put).to_owned(),
                argument: Some(name.to_owned()),
                extras: Some(ContentArguments(extras)),
            },
        )?;
        Ok(())
    }

    pub(super) fn shell_delete(
        &self,
        attribution: &ContentAttribution,
        user_id: i32,
        table: SettingsTable,
        name: &str,
    ) -> Result<i32, ContentError> {
        let result = self.call(
            attribution,
            &ContentCall {
                authority: SETTINGS_AUTHORITY.to_owned(),
                method: shell_call_method(table, SettingsShellCall::Delete).to_owned(),
                argument: Some(name.to_owned()),
                extras: Some(ContentArguments(BTreeMap::from([(
                    ARG_USER.to_owned(),
                    ContentValue::Integer(i64::from(user_id)),
                )]))),
            },
        )?;
        match result
            .and_then(|result| result.values)
            .and_then(|arguments| arguments.0.get(RESULT_ROWS_DELETED).cloned())
        {
            Some(ContentValue::Integer(rows)) => i32::try_from(rows).map_err(|_| {
                ContentError::Operation("Settings delete row count exceeded i32".to_owned())
            }),
            _ => Err(ContentError::Operation(
                "Settings delete returned no row count".to_owned(),
            )),
        }
    }

    pub(super) fn shell_list(
        &self,
        attribution: &ContentAttribution,
        user_id: i32,
        table: SettingsTable,
    ) -> Result<Vec<String>, ContentError> {
        let result = self
            .query(
                attribution,
                &ContentQuery {
                    uri: ContentUri::parse(format!(
                        "content://{user_id}@settings/{}",
                        table_name(table)
                    ))?,
                    projection: Some(vec![COLUMN_NAME.to_owned(), COLUMN_VALUE.to_owned()]),
                    arguments: None,
                },
            )?
            .ok_or_else(|| ContentError::Operation("Settings list returned no rows".to_owned()))?;
        let mut lines = result
            .rows
            .into_iter()
            .map(|row| match row.as_slice() {
                [ContentValue::String(name), ContentValue::String(value)] => {
                    Ok(format!("{name}={value}"))
                }
                [ContentValue::String(name), ContentValue::Null] => Ok(format!("{name}=null")),
                _ => Err(ContentError::Operation(
                    "Settings list returned malformed name/value columns".to_owned(),
                )),
            })
            .collect::<Result<Vec<_>, _>>()?;
        lines.sort();
        Ok(lines)
    }

    pub(super) fn shell_reset(
        &self,
        attribution: &ContentAttribution,
        user_id: i32,
        table: SettingsTable,
        mode: SettingsResetMode,
        tag: Option<&str>,
    ) -> Result<(), ContentError> {
        self.require_alive()?;
        self.enforce_attribution(attribution)?;
        let caller = device_config_caller(attribution);
        match table {
            SettingsTable::Global => self.reset.reset_global(&caller, user_id, mode, tag),
            SettingsTable::Secure => self.reset.reset_secure(&caller, user_id, mode, tag),
            SettingsTable::System | SettingsTable::Ssaid => {
                return Err(ContentError::Operation(
                    "Invalid table; no reset performed".to_owned(),
                ))
            }
        }
        .map_err(device_config_error)?;
        Ok(())
    }

    fn require_alive(&self) -> Result<(), ContentError> {
        if !self.alive.load(Ordering::Acquire) {
            return Err(ContentError::ProviderDead);
        }
        self.authority
            .require_initialized_provider_endpoint(self.endpoint_id)
            .map_err(settings_error)
    }

    fn enforce_attribution(&self, attribution: &ContentAttribution) -> Result<(), ContentError> {
        attribution.validate()?;
        let app_id = attribution.calling_uid % PER_USER_RANGE;
        let valid = match app_id {
            ROOT_APP_ID => attribution.calling_package == ROOT_PACKAGE,
            SHELL_APP_ID => attribution.calling_package == SHELL_PACKAGE,
            _ => self
                .packages
                .package_belongs_to_uid(&attribution.calling_package, attribution.calling_uid)
                .map_err(|detail| dependency_error("package attribution", detail))?,
        };
        if valid {
            Ok(())
        } else {
            Err(ContentError::InvalidAttribution)
        }
    }

    fn has_permission(
        &self,
        attribution: &ContentAttribution,
        permission: &str,
    ) -> Result<bool, ContentError> {
        let app_id = attribution.calling_uid % PER_USER_RANGE;
        if app_id == ROOT_APP_ID || app_id == SYSTEM_APP_ID {
            return Ok(true);
        }
        self.permissions
            .check_permission(permission, attribution.calling_pid, attribution.calling_uid)
            .map_err(|detail| dependency_error("permission check", detail))
    }

    fn resolve_user(
        &self,
        attribution: &ContentAttribution,
        requested_user_id: i32,
    ) -> Result<i32, ContentError> {
        let calling_user_id = (attribution.calling_uid / PER_USER_RANGE) as i32;
        let user_id = if requested_user_id == calling_user_id {
            requested_user_id
        } else {
            self.incoming_users
                .handle_incoming_settings_user(
                    attribution.calling_pid,
                    attribution.calling_uid,
                    requested_user_id,
                )
                .map_err(|detail| dependency_error("ActivityManager.handleIncomingUser", detail))?
        };
        if user_id < 0 {
            Err(ContentError::InvalidUser(user_id))
        } else {
            Ok(user_id)
        }
    }

    fn route_uri(
        &self,
        attribution: &ContentAttribution,
        uri: &ContentUri,
        arguments: Option<&ContentArguments>,
        support_all: bool,
    ) -> Result<SettingsRoute, ContentError> {
        if uri.authority() != SETTINGS_AUTHORITY {
            return Err(ContentError::InvalidUri(format!(
                "SettingsProvider does not own authority {:?}",
                uri.authority()
            )));
        }
        let segments = uri.path_segments();
        if !(segments.len() == 1 || segments.len() == 2) {
            return Err(ContentError::InvalidUri(format!(
                "unsupported Settings URI {}",
                uri.encoded()
            )));
        }
        let requested_table = parse_table(&segments[0])?;
        let argument_name = settings_name_argument(arguments)?;
        let name = match (segments.get(1), argument_name) {
            (Some(_), Some(_)) => {
                return Err(ContentError::Operation(
                    "Settings name cannot be supplied in both URI and arguments".to_owned(),
                ))
            }
            (Some(name), None) => Some(name.clone()),
            (None, Some(name)) => Some(name),
            (None, None) if support_all => None,
            (None, None) => {
                return Err(ContentError::Operation(
                    "Settings mutation requires one exact name".to_owned(),
                ))
            }
        };
        let requested_user = uri.user_id_or((attribution.calling_uid / PER_USER_RANGE) as i32);
        let user_id = self.resolve_user(attribution, requested_user)?;
        let table = if let Some(name) = name.as_deref() {
            self.mutation_policy
                .resolve_table_for_name(requested_table, name)
                .map_err(|detail| dependency_error("moved-settings routing", detail))?
        } else {
            requested_table
        };
        Ok(SettingsRoute {
            table,
            user_id,
            name,
        })
    }

    fn read_record(
        &self,
        attribution: &ContentAttribution,
        table: SettingsTable,
        user_id: i32,
        name: &str,
    ) -> Result<Option<SettingsRecordSnapshot>, ContentError> {
        self.mutation_policy
            .enforce_setting_readable(
                table,
                user_id,
                name,
                attribution.calling_pid,
                attribution.calling_uid,
                &attribution.calling_package,
            )
            .map_err(ContentError::PermissionDenied)?;
        let owner_user = self
            .mutation_policy
            .resolve_owning_user(&self.authority, table, user_id, name)
            .map_err(|detail| dependency_error("settings owner-user routing", detail))?;
        self.authority
            .settings_record(table, owner_user, name)
            .map_err(settings_error)
    }

    // These are the distinct API-34 mutation carriers; keeping them explicit preserves their
    // validation and forwarding order at this private provider boundary.
    #[allow(clippy::too_many_arguments)]
    fn mutate_setting(
        &self,
        attribution: &ContentAttribution,
        table: SettingsTable,
        user_id: i32,
        name: &str,
        value: Option<&str>,
        tag: Option<&str>,
        make_default: bool,
        overrideable_by_restore: bool,
        operation: SettingsMutationOperation,
    ) -> Result<ContentMutationResult, ContentError> {
        if overrideable_by_restore
            && !self.has_permission(attribution, MODIFY_SETTINGS_OVERRIDEABLE_BY_RESTORE)?
        {
            return Err(ContentError::PermissionDenied(
                MODIFY_SETTINGS_OVERRIDEABLE_BY_RESTORE.to_owned(),
            ));
        }
        match table {
            SettingsTable::Global | SettingsTable::Secure => {
                if !self.has_permission(attribution, WRITE_SECURE_SETTINGS)? {
                    return Err(ContentError::PermissionDenied(
                        WRITE_SECURE_SETTINGS.to_owned(),
                    ));
                }
            }
            SettingsTable::System => {
                if !self.has_permission(attribution, WRITE_SECURE_SETTINGS)? {
                    let allowed = self
                        .mutation_policy
                        .check_and_note_write_settings(
                            attribution.calling_pid,
                            attribution.calling_uid,
                            &attribution.calling_package,
                            attribution.attribution_tag.as_deref(),
                        )
                        .map_err(|detail| dependency_error("WRITE_SETTINGS AppOp", detail))?;
                    if !allowed {
                        return Err(ContentError::PermissionDenied(format!(
                            "{} was not granted {WRITE_SETTINGS}",
                            attribution.calling_package
                        )));
                    }
                }
            }
            SettingsTable::Ssaid => {
                return Err(ContentError::PermissionDenied(
                    "SSAID is not a public Settings URI table".to_owned(),
                ))
            }
        }
        if self
            .mutation_policy
            .is_setting_restricted_for_user(name, user_id, value, attribution.calling_uid)
            .map_err(|detail| dependency_error("UserManager setting restriction", detail))?
        {
            return Ok(ContentMutationResult {
                affected_rows: 0,
                inserted_uri: None,
                generation: current_generation(&self.authority, table, user_id, name)?,
            });
        }
        if table == SettingsTable::System {
            self.mutation_policy
                .enforce_restricted_system_mutation(
                    operation,
                    name,
                    user_id,
                    attribution.calling_uid,
                    &attribution.calling_package,
                )
                .map_err(ContentError::PermissionDenied)?;
        }
        let owner_user = self
            .mutation_policy
            .resolve_owning_user(&self.authority, table, user_id, name)
            .map_err(|detail| dependency_error("settings owner-user routing", detail))?;
        if owner_user != user_id && table != SettingsTable::Global {
            return Ok(ContentMutationResult {
                affected_rows: 0,
                inserted_uri: None,
                generation: current_generation(&self.authority, table, owner_user, name)?,
            });
        }
        let before = self
            .authority
            .settings_record(table, owner_user, name)
            .map_err(settings_error)?;
        if operation == SettingsMutationOperation::Update && before.is_none() {
            return Ok(ContentMutationResult {
                affected_rows: 0,
                inserted_uri: None,
                generation: 0,
            });
        }
        let critical = self
            .mutation_policy
            .is_critical_setting(table, name)
            .map_err(|detail| dependency_error("critical-settings set", detail))?;
        let publication = if operation == SettingsMutationOperation::Delete {
            self.authority
                .delete_setting(table, owner_user, name, critical)
                .map_err(settings_error)?
        } else {
            let calling_package_is_system = self
                .packages
                .is_system_package_for_user(&attribution.calling_package, owner_user)
                .map_err(|detail| dependency_error("system-package classification", detail))?;
            self.authority
                .write_setting(SettingsWriteRequest {
                    table,
                    user_id: owner_user,
                    name,
                    value,
                    tag,
                    make_default,
                    package_name: &attribution.calling_package,
                    calling_package_is_system,
                    force_non_system_package: false,
                    overrideable_by_restore,
                    critical,
                })
                .map_err(settings_error)?
        };
        if publication.changed {
            self.publications
                .publish_settings_mutation(
                    &self.authority,
                    SettingsMutationEffect {
                        table: publication_table(table),
                        user_id,
                        name: name.to_owned(),
                        generation: publication.generation,
                    },
                )
                .map_err(|detail| dependency_error("settings mutation publication", detail))?;
        }
        Ok(ContentMutationResult {
            affected_rows: i32::from(publication.changed),
            inserted_uri: None,
            generation: publication.generation,
        })
    }

    fn call_table(
        &self,
        attribution: &ContentAttribution,
        call: &ContentCall,
        table: SettingsTable,
        operation: SettingsMutationOperation,
    ) -> Result<Option<ContentCallResult>, ContentError> {
        let name = call
            .argument
            .as_deref()
            .ok_or_else(|| ContentError::Operation("Settings call requires a name".to_owned()))?;
        let requested_user = argument_i32(call.extras.as_ref(), ARG_USER)?
            .unwrap_or((attribution.calling_uid / PER_USER_RANGE) as i32);
        let user_id = self.resolve_user(attribution, requested_user)?;
        let table = self
            .mutation_policy
            .resolve_table_for_name(table, name)
            .map_err(|detail| dependency_error("moved-settings routing", detail))?;
        if matches!(
            call.method.as_str(),
            CALL_GET_SYSTEM | CALL_GET_GLOBAL | CALL_GET_SECURE
        ) {
            let record = self.read_record(attribution, table, user_id, name)?;
            let tracking = call.extras.as_ref()
                .map_or(false, |extras| extras.0.contains_key(ARG_TRACK_GENERATION));
            let tracked = if tracking {
                self.authority.settings_generation_data(table, user_id, name, record.is_some())
                    .map_err(settings_error)?
            } else { None };
            let generation = self
                .authority
                .settings_name_generation(table, user_id, name)
                .map_err(settings_error)?;
            let mut values = BTreeMap::new();
            if let Some(tracked) = tracked {
                values.insert(ARG_TRACK_GENERATION.to_owned(), ContentValue::MemoryIntArray(tracked.array));
                values.insert(ARG_GENERATION_INDEX.to_owned(), ContentValue::Integer(i64::from(tracked.index)));
                values.insert(ARG_GENERATION.to_owned(), ContentValue::Integer(i64::from(tracked.generation)));
            }
            values.insert(
                ARG_VALUE.to_owned(),
                record
                    .and_then(|record| record.value)
                    .map_or(ContentValue::Null, ContentValue::String),
            );
            return Ok(Some(ContentCallResult {
                values: Some(ContentArguments(values)),
                generation,
            }));
        }
        let value = argument_nullable_string(call.extras.as_ref(), ARG_VALUE)?;
        let tag = if table == SettingsTable::System {
            None
        } else {
            argument_string(call.extras.as_ref(), ARG_TAG)?
        };
        let make_default = if table == SettingsTable::System {
            false
        } else {
            argument_bool(call.extras.as_ref(), ARG_MAKE_DEFAULT)?.unwrap_or(false)
        };
        let overrideable =
            argument_bool(call.extras.as_ref(), ARG_OVERRIDEABLE_BY_RESTORE)?.unwrap_or(false);
        let mutation = self.mutate_setting(
            attribution,
            table,
            user_id,
            name,
            value.as_deref(),
            tag.as_deref(),
            make_default,
            overrideable,
            operation,
        )?;
        if operation != SettingsMutationOperation::Delete {
            return Ok(None);
        }
        Ok(Some(ContentCallResult {
            values: Some(ContentArguments(BTreeMap::from([(
                RESULT_ROWS_DELETED.to_owned(),
                ContentValue::Integer(i64::from(mutation.affected_rows)),
            )]))),
            generation: mutation.generation,
        }))
    }
}

impl NativeSettingsContentProvider {
    /// Stable identity of this Settings business endpoint, shared by its published transport.
    pub fn endpoint_id(&self) -> u64 {
        self.endpoint_id
    }

    /// Reads this same endpoint's current liveness without changing provider state.
    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::Acquire)
    }

    /// Original getType's Arguments(uri,null,null,true), getValidTableOrThrow and
    /// computeTableForSetting. The real Uri SDK supplies decoded segments and exact
    /// spelling; no data read, caller permission lookup or legacy query is added.
    #[cfg(target_os = "android")]
    pub fn get_type(&self, spelling: &[u16], segments: &[Vec<u16>]) -> Result<Vec<u16>, ContentError> {
        if !(segments.len() == 1 || segments.len() == 2) {
            let mut message: Vec<u16> = concat!("Supported SQL:\n",
                "  uri content://some_table/some_property with null where and where args\n",
                "  uri content://some_table with query name=? and single name as arg\n",
                "  uri content://some_table with query name=some_name and null args\n",
                "  but got - uri:").encode_utf16().collect();
            message.extend_from_slice(spelling);
            message.extend(", where:null whereArgs:null".encode_utf16());
            return Err(ContentError::Original(native_throwable_sdk::illegal_argument_message(Some(&message))));
        }
        // DatabaseHelper.mValidTables: three live and five removed legacy tables.
        // getType must not route these through the Native live-data table enum.
        let Some(mut table) = ["system", "secure", "global", "bluetooth_devices",
            "bookmarks", "favorites", "old_favorites", "android_metadata"]
            .into_iter().find(|table| table.encode_utf16().eq(segments[0].iter().copied())) else {
                let mut message: Vec<u16> = "Bad root path: ".encode_utf16().collect();
                message.extend_from_slice(&segments[0]);
                return Err(ContentError::Original(native_throwable_sdk::illegal_argument_message(Some(&message))));
            };
        let name = segments.get(1);
        if let Some(name) = name.and_then(|name| String::from_utf16(name).ok()) {
            // Moved names are original ASCII settings keys. Nonrepresentable
            // unknown names do not match those sets and retain the valid root.
            if let Some(moved) = self.mutation_policy.moved_table_for_name(&name)
                .map_err(|detail| dependency_error("moved-settings routing", detail))? {
                table = table_name(moved);
            }
        }
        Ok(format!("vnd.android.cursor.{}/{table}", if name.map_or(true, Vec::is_empty) { "dir" } else { "item" })
            .encode_utf16().collect())
    }

    /// Queries the Settings authority with the original routing and projection order.
    pub fn query(
        &self,
        attribution: &ContentAttribution,
        query: &ContentQuery,
    ) -> Result<Option<ContentQueryResult>, ContentError> {
        self.query_with_projection(attribution, query, || normalize_projection(query.projection.as_ref()))
    }

    /// Original public query's nullable String[] is normalized only after Arguments
    /// has validated the URI/where/whereArgs. This does not widen the Native row DTO.
    #[cfg(target_os = "android")]
    pub fn query_image(&self, attribution: &ContentAttribution, query: &ContentQuery,
        projection: Option<&[Option<Vec<u16>>]>) -> Result<Option<ContentQueryResult>, ContentError> {
        self.query_with_projection(attribution, query, || normalize_image_projection(projection))
    }

    fn query_with_projection(&self, attribution: &ContentAttribution, query: &ContentQuery,
        normalize: impl FnOnce() -> Result<Vec<String>, ContentError>)
        -> Result<Option<ContentQueryResult>, ContentError> {
        self.require_alive()?;
        self.enforce_attribution(attribution)?;
        let route = self.route_uri(attribution, &query.uri, query.arguments.as_ref(), true)?;
        let columns = normalize()?;
        let records = if let Some(name) = route.name.as_deref() {
            self.read_record(attribution, route.table, route.user_id, name)?
                .into_iter()
                .collect()
        } else {
            self.authority
                .settings_records(route.table, route.user_id)
                .map_err(settings_error)?
                .into_iter()
                .filter_map(|record| {
                    match self.mutation_policy.enforce_setting_readable(
                        route.table,
                        route.user_id,
                        &record.name,
                        attribution.calling_pid,
                        attribution.calling_uid,
                        &attribution.calling_package,
                    ) {
                        Ok(()) => Some(Ok(record)),
                        Err(_) => None,
                    }
                })
                .collect::<Result<Vec<_>, ContentError>>()?
        };
        let generation = self
            .authority
            .settings_generation(route.table, route.user_id)
            .map_err(settings_error)?;
        let rows = records
            .iter()
            .map(|record| project_record(record, &columns))
            .collect();
        Ok(Some(ContentQueryResult {
            columns,
            rows,
            generation,
        }))
    }

    /// Dispatches the original Settings call methods on this provider's business authority.
    pub fn call(
        &self,
        attribution: &ContentAttribution,
        call: &ContentCall,
    ) -> Result<Option<ContentCallResult>, ContentError> {
        self.require_alive()?;
        self.enforce_attribution(attribution)?;
        if call.authority != SETTINGS_AUTHORITY {
            return Err(ContentError::InvalidUri(format!(
                "SettingsProvider does not own authority {:?}",
                call.authority
            )));
        }
        match call.method.as_str() {
            #[cfg(target_os = "android")]
            "REGISTER_MONITOR_CALLBACK_config" | "UNREGISTER_MONITOR_CALLBACK_config" => {
                // call() evaluates getRequestingUserId(args) before switching, even though
                // the monitor itself is the provider's one process-wide (not user) field.
                let _requesting_user = monitor_requesting_user(call.extras.as_ref(), attribution.calling_uid)?;
                let callback = if call.method == "REGISTER_MONITOR_CALLBACK_config" {
                    let extras = call.extras.as_ref().ok_or_else(|| ContentError::Original(
                        native_throwable_sdk::null_pointer_failure()))?;
                    match extras.0.get("_monitor_callback_key") {
                        None | Some(ContentValue::Null) => return Ok(None),
                        Some(ContentValue::RemoteCallback(binder)) =>
                            Some(native_remote_callback_client::RemoteCallback::from_binder(binder.clone())),
                        Some(ContentValue::MemoryIntArray(_)) => return Err(ContentError::Original(
                            native_throwable_sdk::class_cast_message(Some(&
                                "android.util.MemoryIntArray cannot be cast to android.os.RemoteCallback"
                                    .encode_utf16().collect::<Vec<_>>())))),
                        Some(value) => {
                            native_bundle_object_client::projected_call_is_parcelable("_monitor_callback_key",
                                monitor_value_kind(value))
                                .map_err(ContentError::Original)?;
                            return Ok(None);
                        },
                    }
                } else { None };
                // setMonitorCallback(null) returned above, BEFORE the original permission.
                if !self.has_permission(attribution, MONITOR_DEVICE_CONFIG_ACCESS)? {
                    return Err(ContentError::Original(native_throwable_sdk::security_message(Some(&
                        "Permission denial: registering for config access requires: android.permission.MONITOR_DEVICE_CONFIG_ACCESS"
                            .encode_utf16().collect::<Vec<_>>()))));
                }
                match callback {
                    Some(callback) => self.authority.set_device_config_monitor_callback(callback),
                    None => self.authority.clear_device_config_monitor(),
                }.map_err(settings_error)?;
                Ok(None)
            }
            CALL_GET_SYSTEM => self.call_table(
                attribution,
                call,
                SettingsTable::System,
                SettingsMutationOperation::Insert,
            ),
            CALL_GET_GLOBAL => self.call_table(
                attribution,
                call,
                SettingsTable::Global,
                SettingsMutationOperation::Insert,
            ),
            CALL_GET_SECURE => self.call_table(
                attribution,
                call,
                SettingsTable::Secure,
                SettingsMutationOperation::Insert,
            ),
            CALL_PUT_SYSTEM => self.call_table(
                attribution,
                call,
                SettingsTable::System,
                SettingsMutationOperation::Insert,
            ),
            CALL_PUT_GLOBAL => self.call_table(
                attribution,
                call,
                SettingsTable::Global,
                SettingsMutationOperation::Insert,
            ),
            CALL_PUT_SECURE => self.call_table(
                attribution,
                call,
                SettingsTable::Secure,
                SettingsMutationOperation::Insert,
            ),
            CALL_DELETE_SYSTEM => self.call_table(
                attribution,
                call,
                SettingsTable::System,
                SettingsMutationOperation::Delete,
            ),
            CALL_DELETE_GLOBAL => self.call_table(
                attribution,
                call,
                SettingsTable::Global,
                SettingsMutationOperation::Delete,
            ),
            CALL_DELETE_SECURE => self.call_table(
                attribution,
                call,
                SettingsTable::Secure,
                SettingsMutationOperation::Delete,
            ),
            CALL_GET_CONFIG => {
                let name = call.argument.as_deref().ok_or_else(|| {
                    ContentError::Operation("Config get requires namespace/name".to_owned())
                })?;
                let (namespace, name) = split_config_name(name)?;
                let caller = device_config_caller(attribution);
                let snapshot = self
                    .config
                    .get_snapshot(&caller, namespace, name)
                    .map_err(device_config_error)?;
                let generation = snapshot.generation();
                Ok(Some(ContentCallResult {
                    values: Some(ContentArguments(BTreeMap::from([(
                        ARG_VALUE.to_owned(),
                        setting_value(snapshot.into_value()),
                    )]))),
                    generation,
                }))
            }
            CALL_LIST_CONFIG => {
                let prefix = argument_string(call.extras.as_ref(), ARG_PREFIX)?;
                // Original split("/")[0] precedes permission and startsWith filtering.
                // Java removes trailing empty segments, except for the empty input itself.
                // Do not translate its unimplemented all-separator array failure into an
                // empty map, a permission denial, or a new namespace validation rule.
                let namespace = match prefix.as_deref() {
                    Some(prefix) if !prefix.is_empty() && prefix.bytes().all(|unit| unit == b'/') =>
                        return Err(ContentError::Operation(
                            "Native Config prefix split ArrayIndexOutOfBoundsException producer remains unimplemented".to_owned())),
                    Some(prefix) => prefix.split('/').next(),
                    None => None,
                };
                let caller = device_config_caller(attribution);
                self.config.require_alive().map_err(device_config_error)?;
                if let Err(error) = self.config.enforce_read(&caller, namespace) {
                    match error {
                        DeviceConfigProviderError::PermissionDenied(_) => {
                            let message = "Permission denial: reading from settings requires:android.permission.READ_DEVICE_CONFIG";
                            #[cfg(target_os = "android")]
                            return Err(ContentError::Original(native_throwable_sdk::security_message(
                                Some(&message.encode_utf16().collect::<Vec<_>>()))));
                            #[cfg(not(target_os = "android"))]
                            return Err(ContentError::PermissionDenied(message.to_owned()));
                        }
                        error => return Err(device_config_error(error)),
                    }
                }
                let flags = self.authority.device_config_list_all().map_err(settings_error)?;
                let mut values: BTreeMap<String, ContentValue> = flags.into_iter()
                    .filter(|(name, _)| prefix.as_deref().map_or(true, |prefix| name.starts_with(prefix)))
                    .map(|(name, value)| (name, value.map_or(ContentValue::Null, ContentValue::String)))
                    .collect();
                let mut generation = 0;
                if call.extras.as_ref().map_or(false, |extras| extras.0.contains_key(ARG_TRACK_GENERATION)) {
                    let prefix = prefix.as_deref().ok_or_else(|| ContentError::Operation(
                        "Native Config null-prefix generation tracking remains unimplemented".to_owned()))?;
                    if let Some(tracked) = self.authority.config_generation_data(prefix)
                        .map_err(settings_error)? {
                        generation = tracked.generation as u64;
                        values.insert(ARG_TRACK_GENERATION.to_owned(), ContentValue::MemoryIntArray(tracked.array));
                        values.insert(ARG_GENERATION_INDEX.to_owned(), ContentValue::Integer(i64::from(tracked.index)));
                        values.insert(ARG_GENERATION.to_owned(), ContentValue::Integer(i64::from(tracked.generation)));
                    }
                }
                // The original monitor notification follows result/generation packaging.
                if let Some(prefix) = prefix.as_deref() {
                    let namespace = prefix.replace('/', "");
                    self.authority.report_device_config_access(caller.package_name, &namespace)
                        .map_err(settings_error)?;
                }
                Ok(Some(ContentCallResult {
                    values: Some(ContentArguments(values)),
                    generation,
                }))
            }
            CALL_PUT_CONFIG => {
                let name = call.argument.as_deref().ok_or_else(|| {
                    ContentError::Operation("Config put requires namespace/name".to_owned())
                })?;
                let (namespace, name) = split_config_name(name)?;
                let value = argument_nullable_string(call.extras.as_ref(), ARG_VALUE)?;
                let make_default =
                    argument_bool(call.extras.as_ref(), ARG_MAKE_DEFAULT)?.unwrap_or(false);
                let caller = device_config_caller(attribution);
                self.config
                    .put(&caller, namespace, name, value.as_deref(), make_default)
                    .map_err(device_config_error)?;
                Ok(None)
            }
            CALL_DELETE_CONFIG => {
                let name = call.argument.as_deref().ok_or_else(|| {
                    ContentError::Operation("Config delete requires namespace/name".to_owned())
                })?;
                let (namespace, name) = split_config_name(name)?;
                let caller = device_config_caller(attribution);
                let (deleted, generation) = self
                    .config
                    .delete(&caller, namespace, name)
                    .map_err(device_config_error)?;
                Ok(Some(ContentCallResult {
                    values: Some(ContentArguments(BTreeMap::from([(
                        RESULT_ROWS_DELETED.to_owned(),
                        ContentValue::Integer(i64::from(deleted)),
                    )]))),
                    generation,
                }))
            }
            _ => Err(ContentError::Operation(format!(
                "unsupported API-34 Settings call method {:?}",
                call.method
            ))),
        }
    }

    /// Applies insert, update or delete through the original Settings mutation authority.
    pub fn mutate(
        &self,
        attribution: &ContentAttribution,
        mutation: &ContentMutation,
    ) -> Result<ContentMutationResult, ContentError> {
        self.require_alive()?;
        self.enforce_attribution(attribution)?;
        let route = self.route_uri(
            attribution,
            &mutation.uri,
            mutation.arguments.as_ref(),
            mutation.kind == MutationKind::Insert,
        )?;
        let values_name = content_string(&mutation.values, COLUMN_NAME)?;
        let target_name = match mutation.kind {
            MutationKind::Insert => values_name.ok_or_else(|| {
                ContentError::Operation("Settings insert requires string name".to_owned())
            })?,
            MutationKind::Update => {
                if values_name.is_none() {
                    return Ok(ContentMutationResult {
                        affected_rows: 0,
                        inserted_uri: None,
                        generation: 0,
                    });
                }
                route.name.clone().expect("mutation route has exact name")
            }
            MutationKind::Delete => route.name.clone().expect("mutation route has exact name"),
        };
        let value = content_nullable_string(&mutation.values, COLUMN_VALUE)?;
        let operation = match mutation.kind {
            MutationKind::Insert => SettingsMutationOperation::Insert,
            MutationKind::Update => SettingsMutationOperation::Update,
            MutationKind::Delete => SettingsMutationOperation::Delete,
        };
        let table = if mutation.kind == MutationKind::Insert {
            let requested_table = parse_table(&mutation.uri.path_segments()[0])?;
            self.mutation_policy
                .resolve_table_for_name(requested_table, &target_name)
                .map_err(|detail| dependency_error("moved-settings routing", detail))?
        } else {
            route.table
        };
        let mut result = self.mutate_setting(
            attribution,
            table,
            route.user_id,
            &target_name,
            value.as_deref(),
            None,
            false,
            false,
            operation,
        )?;
        if mutation.kind == MutationKind::Insert && result.affected_rows != 0 {
            result.inserted_uri = Some(ContentUri::parse(format!(
                "content://settings/{}/{target_name}",
                table_name(table)
            ))?);
        }
        Ok(result)
    }

    /// Reports the existing unconnected Settings ringtone descriptor branch after liveness.
    pub fn open_file(
        &self,
        _attribution: &ContentAttribution,
        uri: &ContentUri,
        _mode: &str,
    ) -> Result<Option<Box<dyn ContentFileDescriptor>>, ContentError> {
        self.require_alive()?;
        Err(ContentError::Operation(format!(
            "Settings ringtone cache descriptor adapter is not connected for {}",
            uri.encoded()
        )))
    }
}

#[derive(Debug)]
struct SettingsRoute {
    table: SettingsTable,
    user_id: i32,
    name: Option<String>,
}

fn parse_table(value: &str) -> Result<SettingsTable, ContentError> {
    match value {
        "system" => Ok(SettingsTable::System),
        "global" => Ok(SettingsTable::Global),
        "secure" => Ok(SettingsTable::Secure),
        _ => Err(ContentError::InvalidUri(format!(
            "invalid Settings table {value:?}"
        ))),
    }
}

fn table_name(table: SettingsTable) -> &'static str {
    match table {
        SettingsTable::System => "system",
        SettingsTable::Global => "global",
        SettingsTable::Secure => "secure",
        SettingsTable::Ssaid => "ssaid",
    }
}

fn shell_call_method(table: SettingsTable, operation: SettingsShellCall) -> &'static str {
    match (table, operation) {
        (SettingsTable::System, SettingsShellCall::Get) => CALL_GET_SYSTEM,
        (SettingsTable::Global, SettingsShellCall::Get) => CALL_GET_GLOBAL,
        (SettingsTable::Secure, SettingsShellCall::Get) => CALL_GET_SECURE,
        (SettingsTable::System, SettingsShellCall::Put) => CALL_PUT_SYSTEM,
        (SettingsTable::Global, SettingsShellCall::Put) => CALL_PUT_GLOBAL,
        (SettingsTable::Secure, SettingsShellCall::Put) => CALL_PUT_SECURE,
        (SettingsTable::System, SettingsShellCall::Delete) => CALL_DELETE_SYSTEM,
        (SettingsTable::Global, SettingsShellCall::Delete) => CALL_DELETE_GLOBAL,
        (SettingsTable::Secure, SettingsShellCall::Delete) => CALL_DELETE_SECURE,
        (SettingsTable::Ssaid, _) => unreachable!("SSAID has no settings shell namespace"),
    }
}

fn publication_table(table: SettingsTable) -> SettingsPublicationTable {
    match table {
        SettingsTable::System => SettingsPublicationTable::System,
        SettingsTable::Global => SettingsPublicationTable::Global,
        SettingsTable::Secure => SettingsPublicationTable::Secure,
        SettingsTable::Ssaid => unreachable!("SSAID is not a public ContentProvider table"),
    }
}

fn settings_name_argument(
    arguments: Option<&ContentArguments>,
) -> Result<Option<String>, ContentError> {
    let Some(arguments) = arguments else {
        return Ok(None);
    };
    if arguments.0.is_empty() {
        return Ok(None);
    }
    const SELECTION: &str = "android:query-arg-sql-selection";
    const SELECTION_ARGS: &str = "android:query-arg-sql-selection-args";
    if arguments.0.len() != 2 {
        return Err(ContentError::Operation(
            "Settings supports only an exact name selection".to_owned(),
        ));
    }
    match (arguments.0.get(SELECTION), arguments.0.get(SELECTION_ARGS)) {
        (Some(ContentValue::String(selection)),
            Some(ContentValue::StringArray(values))) if selection == "name=?"
                && values.len() == 1 => {
            let name = values[0].as_ref().ok_or_else(|| ContentError::Operation(
                "Settings exact name selection has a null argument".to_owned()))?;
            String::from_utf16(name).map(Some).map_err(|_| ContentError::Operation(
                "Settings exact name selection has malformed UTF-16".to_owned()))
        }
        _ => Err(ContentError::Operation(
            "Settings supports only name=? with one String[] argument".to_owned(),
        )),
    }
}

fn normalize_projection(projection: Option<&Vec<String>>) -> Result<Vec<String>, ContentError> {
    let columns = projection.cloned().unwrap_or_else(|| {
        [COLUMN_ID, COLUMN_NAME, COLUMN_VALUE, COLUMN_PRESERVED]
            .into_iter()
            .map(str::to_owned)
            .collect()
    });
    if let Some(invalid) = columns.iter().find(|column| {
        !matches!(
            column.as_str(),
            COLUMN_ID | COLUMN_NAME | COLUMN_VALUE | COLUMN_PRESERVED
        )
    }) {
        return Err(ContentError::Operation(format!(
            "invalid Settings projection column {invalid:?}"
        )));
    }
    Ok(columns)
}

#[cfg(target_os = "android")]
fn normalize_image_projection(projection: Option<&[Option<Vec<u16>>]>) -> Result<Vec<String>, ContentError> {
    let Some(projection) = projection else { return normalize_projection(None); };
    projection.iter().map(|column| {
        if let Some(column) = column {
            if let Some(name) = [COLUMN_ID, COLUMN_NAME, COLUMN_VALUE, COLUMN_PRESERVED]
                .into_iter().find(|name| name.encode_utf16().eq(column.iter().copied())) {
                return Ok(name.to_owned());
            }
        }
        let mut message: Vec<u16> = "Invalid column: ".encode_utf16().collect();
        match column { Some(column) => message.extend_from_slice(column),
            None => message.extend("null".encode_utf16()) };
        Err(ContentError::Original(native_throwable_sdk::illegal_argument_message(Some(&message))))
    }).collect()
}

fn project_record(record: &SettingsRecordSnapshot, columns: &[String]) -> Vec<ContentValue> {
    columns
        .iter()
        .map(|column| match column.as_str() {
            COLUMN_ID => ContentValue::String(record.id.clone()),
            COLUMN_NAME => ContentValue::String(record.name.clone()),
            COLUMN_VALUE => record
                .value
                .clone()
                .map_or(ContentValue::Null, ContentValue::String),
            COLUMN_PRESERVED => ContentValue::String(record.preserve_in_restore.to_string()),
            _ => unreachable!("projection was normalized"),
        })
        .collect()
}

fn current_generation(
    authority: &NativeSettingsProvider,
    table: SettingsTable,
    user_id: i32,
    _name: &str,
) -> Result<u64, ContentError> {
    authority
        .settings_name_generation(table, user_id, _name)
        .map_err(settings_error)
}

fn argument_value<'a>(
    arguments: Option<&'a ContentArguments>,
    key: &str,
) -> Option<&'a ContentValue> {
    arguments.and_then(|arguments| arguments.0.get(key))
}

#[cfg(target_os = "android")]
fn monitor_value_kind(value: &ContentValue) -> u32 {
    match value {
        ContentValue::Null => 0, ContentValue::String(_) => 1,
        ContentValue::Integer(_) => 2, ContentValue::Float(_) => 3,
        ContentValue::Boolean(_) => 4, ContentValue::Blob(_) => 5,
        ContentValue::StringArray(_) => 6, ContentValue::MemoryIntArray(_) => 7,
        ContentValue::ParcelableList(_) => 8, ContentValue::RemoteCallback(_) => 9,
        ContentValue::Binder(_) => 10, ContentValue::IntArray(_) => 11,
        ContentValue::Parcelable(_) => 12,
    }
}
#[cfg(target_os = "android")]
fn monitor_requesting_user(arguments: Option<&ContentArguments>, uid: u32) -> Result<i32, ContentError> {
    let default = (uid / PER_USER_RANGE) as i32;
    match argument_value(arguments, ARG_USER) {
        None | Some(ContentValue::Null) => Ok(default),
        // The Content call DTO admits the original caller's putInt in this argument.
        Some(ContentValue::Integer(value)) if i32::try_from(*value).is_ok() => Ok(*value as i32),
        Some(value) => native_bundle_object_client::projected_call_get_int_default(ARG_USER,
            monitor_value_kind(value), default).map_err(ContentError::Original),
    }
}

fn argument_string(
    arguments: Option<&ContentArguments>,
    key: &str,
) -> Result<Option<String>, ContentError> {
    match argument_value(arguments, key) {
        None | Some(ContentValue::Null) => Ok(None),
        Some(ContentValue::String(value)) => Ok(Some(value.clone())),
        Some(_) => Err(ContentError::Operation(format!(
            "Settings argument {key:?} must be a string"
        ))),
    }
}

fn argument_nullable_string(
    arguments: Option<&ContentArguments>,
    key: &str,
) -> Result<Option<String>, ContentError> {
    argument_string(arguments, key)
}

fn argument_bool(
    arguments: Option<&ContentArguments>,
    key: &str,
) -> Result<Option<bool>, ContentError> {
    match argument_value(arguments, key) {
        None => Ok(None),
        Some(ContentValue::Boolean(value)) => Ok(Some(*value)),
        Some(_) => Err(ContentError::Operation(format!(
            "Settings argument {key:?} must be a boolean"
        ))),
    }
}

fn argument_i32(
    arguments: Option<&ContentArguments>,
    key: &str,
) -> Result<Option<i32>, ContentError> {
    match argument_value(arguments, key) {
        None => Ok(None),
        Some(ContentValue::Integer(value)) => i32::try_from(*value)
            .map(Some)
            .map_err(|_| ContentError::InvalidUser(*value as i32)),
        Some(_) => Err(ContentError::Operation(format!(
            "Settings argument {key:?} must be an integer"
        ))),
    }
}

fn content_string(
    values: &BTreeMap<String, ContentValue>,
    key: &str,
) -> Result<Option<String>, ContentError> {
    match values.get(key) {
        None | Some(ContentValue::Null) => Ok(None),
        Some(ContentValue::String(value)) => Ok(Some(value.clone())),
        Some(_) => Err(ContentError::Operation(format!(
            "Settings value {key:?} must be a string"
        ))),
    }
}

fn content_nullable_string(
    values: &BTreeMap<String, ContentValue>,
    key: &str,
) -> Result<Option<String>, ContentError> {
    content_string(values, key)
}

fn split_config_name(value: &str) -> Result<(&str, &str), ContentError> {
    let (namespace, name) = value
        .split_once('/')
        .ok_or_else(|| ContentError::Operation("Config name must be namespace/name".to_owned()))?;
    if namespace.is_empty() || name.is_empty() {
        return Err(ContentError::Operation(
            "Config name must be namespace/name".to_owned(),
        ));
    }
    Ok((namespace, name))
}

fn device_config_caller(attribution: &ContentAttribution) -> DeviceConfigCaller<'_> {
    DeviceConfigCaller {
        pid: attribution.calling_pid,
        uid: attribution.calling_uid,
        package_name: &attribution.calling_package,
    }
}

fn setting_value(value: SettingValue) -> ContentValue {
    match value {
        SettingValue::Absent | SettingValue::Present(None) => ContentValue::Null,
        SettingValue::Present(Some(value)) => ContentValue::String(value),
    }
}

fn dependency_error(operation: &str, detail: String) -> ContentError {
    ContentError::Operation(format!("{operation} dependency failed: {detail}"))
}

fn settings_error(error: SettingsReadError) -> ContentError {
    match error {
        SettingsReadError::Original(original) => ContentError::Original(original),
        #[cfg(target_os = "android")]
        error @ SettingsReadError::Io { .. } => ContentError::Original(error.into_callback_failure()),
        SettingsReadError::Generation(error) =>
            ContentError::Original(native_handler_runtime::CallbackFailure::new(error)),
        error => ContentError::Operation(format!("Settings authority failed: {error}")),
    }
}

fn device_config_error(error: DeviceConfigProviderError) -> ContentError {
    match error {
        DeviceConfigProviderError::Original(original) => ContentError::Original(original),
        DeviceConfigProviderError::InvalidAttribution => ContentError::InvalidAttribution,
        DeviceConfigProviderError::PermissionDenied(permission) => {
            ContentError::PermissionDenied(permission.to_owned())
        }
        error => ContentError::Operation(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use native_async_task_executor::{ExecutorError, ExecutorTask};
    use std::collections::{BTreeMap, BTreeSet};
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn name_value_query_fallback_uses_original_sql_selection_bundle() {
        let args = ContentArguments::sql_query(Some("name=?"),
            Some(&[Some("device_provisioned".encode_utf16().collect())]), None)
            .expect("selection bundle");
        assert_eq!(settings_name_argument(Some(&args)).unwrap().as_deref(),
            Some("device_provisioned"));
        assert!(settings_name_argument(Some(&ContentArguments(BTreeMap::from([(
            "name".to_owned(), ContentValue::String("device_provisioned".to_owned()),
        )])))).is_err());
    }

    struct Permissions {
        grants: BTreeSet<(String, u32)>,
        fail: bool,
    }

    impl DeviceConfigPermissionAuthority for Permissions {
        fn check_permission(&self, permission: &str, _pid: i32, uid: u32) -> Result<bool, String> {
            if self.fail {
                Err("permission authority unavailable".to_owned())
            } else {
                Ok(self.grants.contains(&(permission.to_owned(), uid)))
            }
        }
    }

    struct Packages;

    impl DeviceConfigSystemPackageAuthority for Packages {
        fn is_system_package(&self, package_name: &str) -> Result<bool, String> {
            Ok(package_name == "android")
        }
    }

    impl DeviceConfigPackageAuthority for Packages {
        fn cache_system_packages(&self) -> Result<(), String> { Ok(()) }
        fn package_belongs_to_uid(&self, package_name: &str, uid: u32) -> Result<bool, String> {
            Ok((package_name == "com.example" && uid == 10_123)
                || (package_name == "android" && uid == SYSTEM_APP_ID))
        }

        fn is_system_package_for_user(
            &self,
            package_name: &str,
            _user_id: i32,
        ) -> Result<bool, String> {
            Ok(package_name == "android")
        }
    }

    struct Allowlist;

    impl DeviceConfigWriteAllowlistAuthority for Allowlist {
        fn has_writable_namespace_prefix(&self, composite_flag: &str) -> Result<bool, String> {
            Ok(composite_flag.starts_with("runtime"))
        }

        fn is_adb_writable_flag(&self, composite_flag: &str) -> Result<bool, String> {
            Ok(composite_flag == "privacy/explicit")
        }
    }

    struct InlineExecutor;

    impl Executor for InlineExecutor {
        fn execute(&self, task: ExecutorTask) -> Result<(), ExecutorError> {
            task();
            Ok(())
        }
    }

    struct IncomingUsers;

    impl SettingsIncomingUserAuthority for IncomingUsers {
        fn handle_incoming_settings_user(
            &self,
            _calling_pid: i32,
            _calling_uid: u32,
            requested_user_id: i32,
        ) -> Result<i32, String> {
            Ok(requested_user_id)
        }
    }

    struct GateTestPublications;
    impl SettingsMutationPublicationAuthority for GateTestPublications {
        fn publish_settings_mutation(
            &self,
            _authority: &NativeSettingsProvider,
            _effect: SettingsMutationEffect,
        ) -> Result<(), String> {
            unreachable!("permission gate tests do not publish mutations")
        }
    }

    fn provider(
        grants: &[(&str, u32)],
        permission_failure: bool,
    ) -> NativeDeviceConfigContentProvider {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "native-device-config-provider-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir_all(&root).unwrap();
        let authority = NativeSettingsProvider::open_for_data_root(&root).unwrap();
        let _ = fs::remove_dir_all(root);
        NativeDeviceConfigContentProvider {
            alive: Arc::new(AtomicBool::new(true)),
            endpoint_id: None,
            authority,
            permissions: Arc::new(Permissions {
                grants: grants
                    .iter()
                    .map(|(permission, uid)| ((*permission).to_owned(), *uid))
                    .collect(),
                fail: permission_failure,
            }),
            packages: Arc::new(Packages),
            write_allowlist: Arc::new(Allowlist),
            publications: Arc::new(GateTestPublications),
            debuggable: true,
        }
    }

    fn reset_provider(
        grants: &[(&str, u32)],
        debuggable: bool,
    ) -> NativeSettingsResetContentProvider {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "native-settings-reset-provider-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir_all(&root).unwrap();
        let authority = NativeSettingsProvider::open_for_data_root(&root).unwrap();
        let _ = fs::remove_dir_all(root);
        NativeSettingsResetContentProvider::new(
            Arc::new(AtomicBool::new(true)),
            authority,
            Arc::new(Permissions {
                grants: grants
                    .iter()
                    .map(|(permission, uid)| ((*permission).to_owned(), *uid))
                    .collect(),
                fail: false,
            }),
            Arc::new(Packages),
            Arc::new(IncomingUsers),
            debuggable,
        )
    }

    #[test]
    fn read_checks_attribution_then_permission_then_public_namespace() {
        let provider = provider(&[], false);
        let caller = DeviceConfigCaller {
            pid: 7,
            uid: 10_123,
            package_name: "com.example",
        };
        assert!(provider.enforce_read(&caller, Some("runtime")).is_ok());
        assert_eq!(
            provider.enforce_read(&caller, Some("privacy")),
            Err(DeviceConfigProviderError::PermissionDenied(
                READ_DEVICE_CONFIG
            ))
        );
        let spoofed = DeviceConfigCaller {
            package_name: "spoofed",
            ..caller.clone()
        };
        assert_eq!(
            provider.enforce_read(&spoofed, Some("runtime")),
            Err(DeviceConfigProviderError::InvalidAttribution)
        );

        let unavailable = provider(&[], true);
        assert!(matches!(
            unavailable.enforce_read(&caller, Some("runtime")),
            Err(DeviceConfigProviderError::Dependency { .. })
        ));
    }

    #[test]
    fn write_and_sync_gates_use_full_allowlisted_and_alternate_permissions() {
        let uid = 10_123;
        let caller = DeviceConfigCaller {
            pid: 8,
            uid,
            package_name: "com.example",
        };
        let allowlisted = provider(&[(WRITE_ALLOWLISTED_DEVICE_CONFIG, uid)], false);
        assert!(allowlisted
            .enforce_write(&caller, &["runtime/flag".to_owned()])
            .is_ok());
        assert!(allowlisted
            .enforce_write(&caller, &["privacy/explicit".to_owned()])
            .is_ok());
        assert!(matches!(
            allowlisted.enforce_write(&caller, &["privacy/private".to_owned()]),
            Err(DeviceConfigProviderError::PermissionDenied(_))
        ));

        let sync = provider(&[(READ_WRITE_SYNC_DISABLED_MODE_CONFIG, uid)], false);
        assert!(sync.enforce_sync_permission(&caller).is_ok());
        let denied = provider(&[], false);
        assert!(matches!(
            denied.enforce_sync_permission(&caller),
            Err(DeviceConfigProviderError::PermissionDenied(_))
        ));
    }

    #[test]
    fn monitor_and_settings_reset_enforce_their_distinct_permissions_and_mode_gate() {
        let uid = 10_123;
        let caller = DeviceConfigCaller {
            pid: 9,
            uid,
            package_name: "com.example",
        };
        let denied_monitor = provider(&[], false);
        assert!(matches!(
            denied_monitor.register_monitor(
                &caller,
                Arc::new(InlineExecutor),
                Arc::new(|_event| {})
            ),
            Err(DeviceConfigProviderError::PermissionDenied(
                MONITOR_DEVICE_CONFIG_ACCESS
            ))
        ));
        let allowed_monitor = provider(&[(MONITOR_DEVICE_CONFIG_ACCESS, uid)], false);
        let _registration = allowed_monitor
            .register_monitor(&caller, Arc::new(InlineExecutor), Arc::new(|_event| {}))
            .unwrap();

        let reset = reset_provider(&[(WRITE_SECURE_SETTINGS, uid)], false);
        assert!(reset
            .enforce_reset(&caller, SettingsResetMode::PackageDefaults)
            .is_ok());
        assert!(matches!(
            reset.enforce_reset(&caller, SettingsResetMode::TrustedDefaults),
            Err(DeviceConfigProviderError::PermissionDenied(_))
        ));
        assert_eq!(reset.resolve_incoming_user(&caller, 12).unwrap(), 12);
    }
}
