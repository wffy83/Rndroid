// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Zero-state production adapters for PackageInstaller's cross-owner dependencies.
//!
//! These adapters retain only live owner endpoints. They do not cache Package, Permission, User,
//! DevicePolicy, verifier, staging, or install state, and every operation re-enters the owner that
//! is authoritative for the requested fact or effect.

use super::binder_service::{
    PackageChecksumRequest, PackageChecksumStartError, PackageInstallerEffects,
    PackageInstallerNoKillInstallObserverRegistration, StagedSessionRestoreBatch,
    StagedSessionRestoreBatchResult,
};
use super::state::{
    DataLoaderPreparationResult, DataLoaderReleaseReason, InstallCompletion,
    PackageInstallerEnvironment, PackageInstallerInstallVolumeCallerContext,
    PackageInstallerPackageSnapshot, PackageInstallerCallbackComputer, PackageInstallerPrivateVolume,
    PackageInstallerPackageSnapshotReceipt, PackageSessionCommitBroadcastProjection,
    PackageSessionCommitEvent, SessionInstallWork, SessionSetWork, StageLease,
};
use super::streaming::{
    IncrementalInstallFinalizationCapability, PackageInstallerStreamingAdapter,
};
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::NativeChecksum::NativeChecksum;
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::NativeApkChecksum::NativeApkChecksum;
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::NativeInstallConstraints::NativeInstallConstraints;
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::NativeInstallResult::NativeInstallResult;
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::NativePreapprovalDetails::NativePreapprovalDetails;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

const ROOT_UID: i32 = 0;
const SYSTEM_UID: i32 = 1_000;
const SHELL_UID: i32 = 2_000;
const PERMISSION_USE_SYSTEM_DATA_LOADERS: &str = "android.permission.USE_SYSTEM_DATA_LOADERS";
const INSTALL_SKIP_SIZE_CHECK_FOR_MAX_INT_PROPERTY: &str =
    "debug.pm.install_skip_size_check_for_maxint";
const BUILD_DEBUGGABLE_PROPERTY: &str = "ro.debuggable";
const SESSION_ID_RANDOM_BOUND: u32 = i32::MAX as u32 - 1;

/// Package-owned live facts consumed by PackageInstaller's Binder authorization paths.
pub trait PackageInstallerPackageEnvironmentSource: Send + Sync {
    fn ensure_ready(&self) -> Result<(), String>;
    fn fresh_snapshot(&self) -> Result<Arc<dyn PackageInstallerPackageSnapshot>, String>;
    fn callback_computer(&self) -> Result<Arc<dyn PackageInstallerCallbackComputer>,
        native_framework::native_handler_runtime::CallbackFailure> {
        Err(native_framework::native_handler_runtime::CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Unsupported, "Package callback Computer source is not paired")))
    }
    /// Returns one Package generation bound to the original inbound Binder caller. The caller
    /// must be captured before any local clearCallingIdentity scope. Package's concrete adapter
    /// must override this method; the default is an explicit cross-owner attachment gate, never
    /// a fallback to the identity-ambiguous snapshot contract.
    fn fresh_snapshot_for_caller(
        &self,
        _calling_uid: i32,
    ) -> Result<Arc<dyn PackageInstallerPackageSnapshot>, String> {
        Err(
            "PackageInstaller Package source has not attached the caller-bound snapshot contract"
                .to_owned(),
        )
    }
    fn is_snapshot_current(
        &self,
        receipt: PackageInstallerPackageSnapshotReceipt,
    ) -> Result<bool, String>;
}

/// SystemConfig-owned staged-installer allowlist.
pub trait PackageInstallerSystemConfigEnvironmentSource: Send + Sync {
    fn ensure_ready(&self) -> Result<(), String>;
    fn is_staged_installer_allowed(&self, package_name: &str) -> Result<bool, String>;
}

/// Existing apexd/APEX owner capability queried only for an APEX create-session request.
pub trait PackageInstallerApexEnvironmentSource: Send + Sync {
    fn ensure_ready(&self) -> Result<(), String>;
    fn apex_supported(&self) -> Result<bool, String>;
}

/// AppOps-owned UID/package ownership check used before installer attribution is accepted.
pub trait PackageInstallerAppOpsEnvironmentSource: Send + Sync {
    fn ensure_ready(&self) -> Result<(), String>;
    fn check_package(&self, uid: i32, package_name: &str) -> Result<(), String>;
}

/// Permission-owned checks. Inputs are captured at the original Binder boundary.
pub trait PackageInstallerPermissionEnvironmentSource: Send + Sync {
    fn ensure_ready(&self) -> Result<(), String>;
    fn has_permission(&self, uid: i32, pid: i32, permission: &str) -> Result<bool, String>;
    fn has_uid_permission(&self, uid: i32, permission: &str) -> Result<bool, String>;
}

/// User-owned cross-user and install-restriction policy.
pub trait PackageInstallerUserEnvironmentSource: Send + Sync {
    fn ensure_ready(&self) -> Result<(), String>;
    fn enforce_cross_user(
        &self,
        calling_uid: i32,
        calling_pid: i32,
        user_id: i32,
        require_full: bool,
        check_shell: bool,
        operation: &str,
    ) -> Result<(), String>;
    fn is_install_restricted(&self, user_id: i32) -> Result<bool, String>;

    /// Returns API-34 `UserManagerService.getProfileParent` for the original concrete session
    /// user while PackageInstaller's already-owned handler is dispatching a new-install
    /// `ACTION_SESSION_COMMITTED` event.
    ///
    /// `None` is the observable nullable result for a full user, an unknown user, or a missing
    /// parent.  Implementations must not substitute `original_session_user_id` here: PMS makes
    /// that fallback only after the nullable User query.  The post-install path runs as
    /// system_server after its Binder caller has completed, so it deliberately receives neither
    /// a reconstructed calling UID/PID nor a cross-user authorization request.
    ///
    /// The default is deliberately fail-closed while an owner has not attached this live User
    /// capability.  It must never fabricate a delivery user from a session or Package snapshot.
    fn profile_parent_for_session_commit(
        &self,
        original_session_user_id: i32,
    ) -> Result<Option<i32>, String> {
        Err(format!(
            "PackageInstaller User profile-parent projection is unavailable for session user {original_session_user_id}"
        ))
    }
}

/// DevicePolicy-owned organization, silent-install, and secure-FRP decisions.
pub trait PackageInstallerDevicePolicyEnvironmentSource: Send + Sync {
    fn ensure_ready(&self) -> Result<(), String>;
    fn is_user_organization_managed(&self, user_id: i32) -> Result<bool, String>;
    fn can_silently_install(&self, package_name: &str, uid: i32) -> Result<bool, String>;
    fn secure_frp_install_allowed(&self, calling_uid: i32) -> Result<bool, String>;
}

/// Settings/DeviceConfig facts read at the operation boundary.
pub trait PackageInstallerConfigurationEnvironmentSource: Send + Sync {
    fn ensure_ready(&self) -> Result<(), String>;
    fn secure_frp_enabled(&self) -> Result<bool, String>;
    fn preapproval_available(&self) -> Result<bool, String>;
}

/// StorageManager's live, policy-free inputs to PI's API-34 install-volume decision.
///
/// Candidate order is the real `StorageManager.getVolumes()` order after filtering to
/// mounted-writable private volumes. UUID lookup and allocatable-byte queries must preserve the
/// real StorageManager permission, AppOps, StorageStats, reserve, and error semantics. Each
/// capacity query receives the immutable inbound PackageInstaller caller because PI has already
/// cleared ambient Binder identity before it reaches this source. Implementations must consume
/// that borrowed context synchronously and must not cache or replace its caller facts.
pub trait PackageInstallerInstallVolumeStorageSource: Send + Sync {
    fn ensure_ready(&self) -> Result<(), String>;
    fn mounted_writable_private_volumes(
        &self,
    ) -> Result<Vec<PackageInstallerPrivateVolume>, String>;
    fn uuid_for_path(&self, canonical_path: &str) -> Result<Option<String>, String>;
    fn get_allocatable_bytes(
        &self,
        caller: &PackageInstallerInstallVolumeCallerContext,
        volume_uuid: Option<&str>,
        storage_allocate_flags: i32,
    ) -> Result<i64, String>;
}

/// SettingsProvider's live `Settings.Global.FORCE_ALLOW_ON_EXTERNAL` fact.
pub trait PackageInstallerInstallVolumeSettingsSource: Send + Sync {
    fn ensure_ready(&self) -> Result<(), String>;
    fn force_allow_on_external(&self) -> Result<bool, String>;
}

/// Resources/RRO's live `config_allow3rdPartyAppOnInternal` fact.
pub trait PackageInstallerInstallVolumeResourcesSource: Send + Sync {
    fn ensure_ready(&self) -> Result<(), String>;
    fn allow_3rd_party_on_internal(&self) -> Result<bool, String>;
}

/// SystemProperties' live API-34 maximum-size-check escape-hatch fact.
pub trait PackageInstallerInstallVolumeSystemPropertiesSource: Send + Sync {
    fn ensure_ready(&self) -> Result<(), String>;
    fn install_skip_size_check_for_max_int(&self) -> Result<bool, String>;
}

/// Stateless production view of API-34's install-size debug property.
///
/// The property service is a D01 process prerequisite, so it has no separate connection or
/// readiness lifecycle to retain. Every fact query re-enters the mature property authority;
/// absent and malformed values use `SystemProperties.getBoolean`'s explicit `false` default,
/// while property-service failures remain errors.
#[derive(Clone, Copy, Debug, Default)]
pub struct NativePackageInstallerInstallVolumeSystemPropertiesSource;

impl NativePackageInstallerInstallVolumeSystemPropertiesSource {
    pub const fn new() -> Self {
        Self
    }
}

impl PackageInstallerInstallVolumeSystemPropertiesSource
    for NativePackageInstallerInstallVolumeSystemPropertiesSource
{
    fn ensure_ready(&self) -> Result<(), String> {
        // Unlike a Binder endpoint, libc's initialized property area has no independent
        // readiness transaction. Reading here as well would perform two live reads for one AOSP
        // `SystemProperties.getBoolean` call and could combine different property generations.
        Ok(())
    }

    fn install_skip_size_check_for_max_int(&self) -> Result<bool, String> {
        rustutils::system_properties::read_bool(INSTALL_SKIP_SIZE_CHECK_FOR_MAX_INT_PROPERTY, false)
            .map_err(|error| {
                format!(
                "read system property {INSTALL_SKIP_SIZE_CHECK_FOR_MAX_INT_PROPERTY:?}: {error}"
            )
            })
    }
}

/// Process/build inputs which are neither Package nor policy state.
pub trait PackageInstallerPlatformEnvironmentSource: Send + Sync {
    fn ensure_ready(&self) -> Result<(), String>;
    fn random_session_id(&self) -> Result<i32, String>;
    fn is_debuggable(&self) -> Result<bool, String>;
}

/// Stateless production source for PackageInstaller's process/build facts.
pub struct NativePackageInstallerPlatformEnvironmentSource;

impl NativePackageInstallerPlatformEnvironmentSource {
    pub const fn new() -> Self {
        Self
    }
}

impl Default for NativePackageInstallerPlatformEnvironmentSource {
    fn default() -> Self {
        Self::new()
    }
}

impl PackageInstallerPlatformEnvironmentSource for NativePackageInstallerPlatformEnvironmentSource {
    fn ensure_ready(&self) -> Result<(), String> {
        // The kernel random source and Android's initialized property area have no independent
        // owner endpoint to await. Each operation below enters its authoritative source directly.
        Ok(())
    }

    fn random_session_id(&self) -> Result<i32, String> {
        loop {
            let mut bytes = [0_u8; std::mem::size_of::<u32>()];
            getrandom::getrandom(&mut bytes)
                .map_err(|error| format!("generate PackageInstaller session ID: {error}"))?;
            let bits = u32::from_ne_bytes(bytes) & i32::MAX as u32;
            if bits < SESSION_ID_RANDOM_BOUND {
                return Ok((bits + 1) as i32);
            }
        }
    }

    fn is_debuggable(&self) -> Result<bool, String> {
        Ok(
            rustutils::system_properties::read(BUILD_DEBUGGABLE_PROPERTY)
                .map_err(|error| {
                    format!("read system property {BUILD_DEBUGGABLE_PROPERTY:?}: {error}")
                })?
                .as_deref()
                == Some("1"),
        )
    }
}

/// Production implementation of [`PackageInstallerEnvironment`].
pub struct ProductionPackageInstallerEnvironment {
    package: Arc<dyn PackageInstallerPackageEnvironmentSource>,
    system_config: Arc<dyn PackageInstallerSystemConfigEnvironmentSource>,
    apex: Arc<dyn PackageInstallerApexEnvironmentSource>,
    app_ops: Arc<dyn PackageInstallerAppOpsEnvironmentSource>,
    permission: Arc<dyn PackageInstallerPermissionEnvironmentSource>,
    user: Arc<dyn PackageInstallerUserEnvironmentSource>,
    device_policy: Arc<dyn PackageInstallerDevicePolicyEnvironmentSource>,
    configuration: Arc<dyn PackageInstallerConfigurationEnvironmentSource>,
    install_volume: Arc<LatePackageInstallerInstallVolumeSources>,
    platform: Arc<dyn PackageInstallerPlatformEnvironmentSource>,
}

impl ProductionPackageInstallerEnvironment {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        package: Arc<dyn PackageInstallerPackageEnvironmentSource>,
        system_config: Arc<dyn PackageInstallerSystemConfigEnvironmentSource>,
        apex: Arc<dyn PackageInstallerApexEnvironmentSource>,
        app_ops: Arc<dyn PackageInstallerAppOpsEnvironmentSource>,
        permission: Arc<dyn PackageInstallerPermissionEnvironmentSource>,
        user: Arc<dyn PackageInstallerUserEnvironmentSource>,
        device_policy: Arc<dyn PackageInstallerDevicePolicyEnvironmentSource>,
        configuration: Arc<dyn PackageInstallerConfigurationEnvironmentSource>,
        platform: Arc<dyn PackageInstallerPlatformEnvironmentSource>,
    ) -> Self {
        Self::new_with_install_volume_sources(
            package,
            system_config,
            apex,
            app_ops,
            permission,
            user,
            device_policy,
            configuration,
            Arc::new(LatePackageInstallerInstallVolumeSources::default()),
            platform,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new_with_install_volume_sources(
        package: Arc<dyn PackageInstallerPackageEnvironmentSource>,
        system_config: Arc<dyn PackageInstallerSystemConfigEnvironmentSource>,
        apex: Arc<dyn PackageInstallerApexEnvironmentSource>,
        app_ops: Arc<dyn PackageInstallerAppOpsEnvironmentSource>,
        permission: Arc<dyn PackageInstallerPermissionEnvironmentSource>,
        user: Arc<dyn PackageInstallerUserEnvironmentSource>,
        device_policy: Arc<dyn PackageInstallerDevicePolicyEnvironmentSource>,
        configuration: Arc<dyn PackageInstallerConfigurationEnvironmentSource>,
        install_volume: Arc<LatePackageInstallerInstallVolumeSources>,
        platform: Arc<dyn PackageInstallerPlatformEnvironmentSource>,
    ) -> Self {
        Self {
            package,
            system_config,
            apex,
            app_ops,
            permission,
            user,
            device_policy,
            configuration,
            install_volume,
            platform,
        }
    }
}

impl PackageInstallerEnvironment for ProductionPackageInstallerEnvironment {
    fn ensure_ready(&self) -> Result<(), String> {
        // These are the authorities used while PackageInstaller restores its own session graph.
        // DevicePolicy and Settings/DeviceConfig are deliberately operation-scoped: both start
        // after PackageManager construction and neither is consulted by API-34 session-file
        // recovery. Their late adapters fail the first operation that actually needs them.
        self.package.ensure_ready()?;
        self.app_ops.ensure_ready()?;
        self.permission.ensure_ready()?;
        self.user.ensure_ready()?;
        self.platform.ensure_ready()
    }

    fn now_millis(&self) -> i64 {
        match SystemTime::now().duration_since(UNIX_EPOCH) {
            Ok(duration) => i64::try_from(duration.as_millis()).unwrap_or(i64::MAX),
            Err(error) => -i64::try_from(error.duration().as_millis()).unwrap_or(i64::MAX),
        }
    }

    fn random_session_id(&self) -> Result<i32, String> {
        self.platform.random_session_id()
    }

    fn enforce_cross_user(
        &self,
        calling_uid: i32,
        calling_pid: i32,
        user_id: i32,
        require_full: bool,
        check_shell: bool,
        operation: &str,
    ) -> Result<(), String> {
        self.user.enforce_cross_user(
            calling_uid,
            calling_pid,
            user_id,
            require_full,
            check_shell,
            operation,
        )
    }

    fn is_install_restricted(&self, user_id: i32) -> Result<bool, String> {
        self.user.is_install_restricted(user_id)
    }

    fn has_permission(&self, uid: i32, pid: i32, permission: &str) -> Result<bool, String> {
        self.permission.has_permission(uid, pid, permission)
    }

    fn has_uid_permission(&self, uid: i32, permission: &str) -> Result<bool, String> {
        self.permission.has_uid_permission(uid, permission)
    }

    fn check_package(&self, uid: i32, package_name: &str) -> Result<(), String> {
        self.app_ops.check_package(uid, package_name)
    }

    fn is_root_or_shell(&self, uid: i32) -> bool {
        matches!(uid, ROOT_UID | SHELL_UID)
    }

    fn is_system_or_root(&self, uid: i32) -> bool {
        matches!(uid, ROOT_UID | SYSTEM_UID)
    }

    fn is_system_root_or_shell(&self, uid: i32) -> bool {
        matches!(uid, ROOT_UID | SYSTEM_UID | SHELL_UID)
    }

    fn is_debuggable(&self) -> Result<bool, String> {
        self.platform.is_debuggable()
    }

    fn is_adopted_shell(&self, uid: i32) -> Result<bool, String> {
        Ok(uid != SYSTEM_UID
            && self
                .permission
                .has_uid_permission(uid, PERMISSION_USE_SYSTEM_DATA_LOADERS)?)
    }

    fn fresh_package_snapshot(
        &self,
        calling_uid: i32,
    ) -> Result<Arc<dyn PackageInstallerPackageSnapshot>, String> {
        self.package.fresh_snapshot_for_caller(calling_uid)
    }

    fn callback_computer(&self) -> Result<Arc<dyn PackageInstallerCallbackComputer>,
        native_framework::native_handler_runtime::CallbackFailure> {
        self.package.callback_computer()
    }

    fn ensure_package_snapshot_current(
        &self,
        receipt: PackageInstallerPackageSnapshotReceipt,
    ) -> Result<(), String> {
        if self.package.is_snapshot_current(receipt)? {
            Ok(())
        } else {
            Err(format!(
                "Package snapshot generation {} became stale during PackageInstaller operation",
                receipt.generation()
            ))
        }
    }

    fn is_staged_installer_allowed(&self, package_name: &str) -> Result<bool, String> {
        self.system_config.ensure_ready()?;
        self.system_config.is_staged_installer_allowed(package_name)
    }

    fn apex_supported(&self) -> Result<bool, String> {
        self.apex.ensure_ready()?;
        self.apex.apex_supported()
    }

    fn is_user_organization_managed(&self, user_id: i32) -> Result<bool, String> {
        self.device_policy.is_user_organization_managed(user_id)
    }

    fn can_silently_install(&self, package_name: &str, uid: i32) -> Result<bool, String> {
        self.device_policy.can_silently_install(package_name, uid)
    }

    fn secure_frp_enabled(&self) -> Result<bool, String> {
        self.configuration.secure_frp_enabled()
    }

    fn secure_frp_install_allowed(&self, calling_uid: i32) -> Result<bool, String> {
        self.device_policy.secure_frp_install_allowed(calling_uid)
    }

    fn preapproval_available(&self) -> Result<bool, String> {
        self.configuration.preapproval_available()
    }

    fn ensure_install_volume_storage_ready(&self) -> Result<(), String> {
        let source = self.install_volume.require_storage("Storage readiness")?;
        source.ensure_ready()
    }

    fn mounted_writable_private_volumes(
        &self,
    ) -> Result<Vec<PackageInstallerPrivateVolume>, String> {
        let source = self
            .install_volume
            .require_storage("mounted-writable private-volume query")?;
        source.ensure_ready()?;
        source.mounted_writable_private_volumes()
    }

    fn install_volume_uuid_for_path(&self, canonical_path: &str) -> Result<Option<String>, String> {
        let source = self
            .install_volume
            .require_storage("path-to-volume UUID query")?;
        source.ensure_ready()?;
        source.uuid_for_path(canonical_path)
    }

    fn install_volume_allocatable_bytes(
        &self,
        caller: &PackageInstallerInstallVolumeCallerContext,
        volume_uuid: Option<&str>,
        flags: i32,
    ) -> Result<i64, String> {
        let source = self
            .install_volume
            .require_storage("allocatable-byte query")?;
        source.ensure_ready()?;
        source.get_allocatable_bytes(caller, volume_uuid, flags)
    }

    fn force_allow_on_external(&self) -> Result<bool, String> {
        let source = self
            .install_volume
            .require_settings("force-allow-on-external query")?;
        source.ensure_ready()?;
        source.force_allow_on_external()
    }

    fn allow_3rd_party_on_internal(&self) -> Result<bool, String> {
        let source = self
            .install_volume
            .require_resources("allow-third-party-on-internal query")?;
        source.ensure_ready()?;
        source.allow_3rd_party_on_internal()
    }

    fn install_skip_size_check_for_max_int(&self) -> Result<bool, String> {
        let source = self
            .install_volume
            .require_system_properties("maximum-size-check property query")?;
        source.ensure_ready()?;
        source.install_skip_size_check_for_max_int()
    }
}

/// Exact-once late attachment for D02's DevicePolicy authority.
///
/// PackageInstaller is constructed with PackageManager before DevicePolicy starts. This cell
/// retains only D04's live endpoint and every policy read re-enters that endpoint. It contains no
/// policy defaults, cache, or readiness bit of its own.
#[derive(Default)]
pub(crate) struct LatePackageInstallerDevicePolicyEnvironmentSource {
    endpoint: Mutex<Option<Arc<dyn PackageInstallerDevicePolicyEnvironmentSource>>>,
}

impl LatePackageInstallerDevicePolicyEnvironmentSource {
    pub(crate) fn attach(
        &self,
        endpoint: Arc<dyn PackageInstallerDevicePolicyEnvironmentSource>,
    ) -> Result<(), String> {
        let mut slot = self
            .endpoint
            .lock()
            .map_err(|_| "PackageInstaller DevicePolicy attachment lock is poisoned".to_owned())?;
        if slot.is_some() {
            return Err("PackageInstaller DevicePolicy was already attached".to_owned());
        }
        *slot = Some(endpoint);
        Ok(())
    }

    fn require(
        &self,
        operation: &str,
    ) -> Result<Arc<dyn PackageInstallerDevicePolicyEnvironmentSource>, String> {
        self.endpoint
            .lock()
            .map_err(|_| "PackageInstaller DevicePolicy attachment lock is poisoned".to_owned())?
            .as_ref()
            .cloned()
            .ok_or_else(|| format!("PackageInstaller DevicePolicy is not attached for {operation}"))
    }
}

impl PackageInstallerDevicePolicyEnvironmentSource
    for LatePackageInstallerDevicePolicyEnvironmentSource
{
    fn ensure_ready(&self) -> Result<(), String> {
        self.require("readiness")?.ensure_ready()
    }

    fn is_user_organization_managed(&self, user_id: i32) -> Result<bool, String> {
        let endpoint = self.require("organization-managed query")?;
        endpoint.ensure_ready()?;
        endpoint.is_user_organization_managed(user_id)
    }

    fn can_silently_install(&self, package_name: &str, uid: i32) -> Result<bool, String> {
        let endpoint = self.require("silent-install authorization")?;
        endpoint.ensure_ready()?;
        endpoint.can_silently_install(package_name, uid)
    }

    fn secure_frp_install_allowed(&self, calling_uid: i32) -> Result<bool, String> {
        let endpoint = self.require("secure-FRP authorization")?;
        endpoint.ensure_ready()?;
        endpoint.secure_frp_install_allowed(calling_uid)
    }
}

/// Exact-once late attachment for Settings/DeviceConfig facts used only by live operations.
#[derive(Default)]
pub(crate) struct LatePackageInstallerConfigurationEnvironmentSource {
    endpoint: Mutex<Option<Arc<dyn PackageInstallerConfigurationEnvironmentSource>>>,
}

impl LatePackageInstallerConfigurationEnvironmentSource {
    pub(crate) fn attach(
        &self,
        endpoint: Arc<dyn PackageInstallerConfigurationEnvironmentSource>,
    ) -> Result<(), String> {
        let mut slot = self
            .endpoint
            .lock()
            .map_err(|_| "PackageInstaller configuration attachment lock is poisoned".to_owned())?;
        if slot.is_some() {
            return Err("PackageInstaller configuration was already attached".to_owned());
        }
        *slot = Some(endpoint);
        Ok(())
    }

    fn require(
        &self,
        operation: &str,
    ) -> Result<Arc<dyn PackageInstallerConfigurationEnvironmentSource>, String> {
        self.endpoint
            .lock()
            .map_err(|_| "PackageInstaller configuration attachment lock is poisoned".to_owned())?
            .as_ref()
            .cloned()
            .ok_or_else(|| {
                format!("PackageInstaller configuration is not attached for {operation}")
            })
    }
}

impl PackageInstallerConfigurationEnvironmentSource
    for LatePackageInstallerConfigurationEnvironmentSource
{
    fn ensure_ready(&self) -> Result<(), String> {
        self.require("readiness")?.ensure_ready()
    }

    fn secure_frp_enabled(&self) -> Result<bool, String> {
        let endpoint = self.require("secure-FRP configuration")?;
        endpoint.ensure_ready()?;
        endpoint.secure_frp_enabled()
    }

    fn preapproval_available(&self) -> Result<bool, String> {
        let endpoint = self.require("preapproval configuration")?;
        endpoint.ensure_ready()?;
        endpoint.preapproval_available()
    }
}

/// Four independent exact-once owner slots for PI's install-volume inputs.
///
/// This is composition state only: it stores live handles, no fact values or readiness snapshot.
/// Each lock is released before its owner is called, and one missing source blocks only the policy
/// branch that actually reads it.
#[derive(Default)]
pub(crate) struct LatePackageInstallerInstallVolumeSources {
    storage: Mutex<Option<Arc<dyn PackageInstallerInstallVolumeStorageSource>>>,
    settings: Mutex<Option<Arc<dyn PackageInstallerInstallVolumeSettingsSource>>>,
    resources: Mutex<Option<Arc<dyn PackageInstallerInstallVolumeResourcesSource>>>,
    system_properties: Mutex<Option<Arc<dyn PackageInstallerInstallVolumeSystemPropertiesSource>>>,
}

impl LatePackageInstallerInstallVolumeSources {
    pub(crate) fn attach_storage(
        &self,
        source: Arc<dyn PackageInstallerInstallVolumeStorageSource>,
    ) -> Result<(), String> {
        attach_install_volume_source(&self.storage, source, "Storage")
    }

    pub(crate) fn attach_settings(
        &self,
        source: Arc<dyn PackageInstallerInstallVolumeSettingsSource>,
    ) -> Result<(), String> {
        attach_install_volume_source(&self.settings, source, "Settings")
    }

    pub(crate) fn attach_resources(
        &self,
        source: Arc<dyn PackageInstallerInstallVolumeResourcesSource>,
    ) -> Result<(), String> {
        attach_install_volume_source(&self.resources, source, "Resources")
    }

    pub(crate) fn attach_system_properties(
        &self,
        source: Arc<dyn PackageInstallerInstallVolumeSystemPropertiesSource>,
    ) -> Result<(), String> {
        attach_install_volume_source(&self.system_properties, source, "SystemProperties")
    }

    fn require_storage(
        &self,
        operation: &str,
    ) -> Result<Arc<dyn PackageInstallerInstallVolumeStorageSource>, String> {
        require_install_volume_source(&self.storage, "Storage", operation)
    }

    fn require_settings(
        &self,
        operation: &str,
    ) -> Result<Arc<dyn PackageInstallerInstallVolumeSettingsSource>, String> {
        require_install_volume_source(&self.settings, "Settings", operation)
    }

    fn require_resources(
        &self,
        operation: &str,
    ) -> Result<Arc<dyn PackageInstallerInstallVolumeResourcesSource>, String> {
        require_install_volume_source(&self.resources, "Resources", operation)
    }

    fn require_system_properties(
        &self,
        operation: &str,
    ) -> Result<Arc<dyn PackageInstallerInstallVolumeSystemPropertiesSource>, String> {
        require_install_volume_source(&self.system_properties, "SystemProperties", operation)
    }
}

fn attach_install_volume_source<T: ?Sized>(
    slot: &Mutex<Option<Arc<T>>>,
    source: Arc<T>,
    owner: &str,
) -> Result<(), String> {
    let mut slot = slot.lock().map_err(|_| {
        format!("PackageInstaller install-volume {owner} attachment lock is poisoned")
    })?;
    if slot.is_some() {
        return Err(format!(
            "PackageInstaller install-volume {owner} source was already attached"
        ));
    }
    *slot = Some(source);
    Ok(())
}

fn require_install_volume_source<T: ?Sized>(
    slot: &Mutex<Option<Arc<T>>>,
    owner: &str,
    operation: &str,
) -> Result<Arc<T>, String> {
    slot.lock()
        .map_err(|_| {
            format!("PackageInstaller install-volume {owner} attachment lock is poisoned")
        })?
        .as_ref()
        .cloned()
        .ok_or_else(|| {
            format!(
                "PackageInstaller install-volume {owner} source is not attached for {operation}"
            )
        })
}

/// Package-owned install transaction, checksum, and direct package operations.
pub trait PackageInstallerPackageEffectsSource: Send + Sync {
    fn ensure_ready(&self) -> Result<(), String>;
    fn verify_checksum_signature(
        &self,
        checksums: &[NativeChecksum],
        signature: &[u8],
    ) -> Result<(), String>;
    fn request_checksums(
        &self,
        request: PackageChecksumRequest,
        completion: Box<dyn FnOnce(Vec<NativeApkChecksum>) + Send>,
    ) -> Result<(), PackageChecksumStartError>;
    /// Enters Package's one PackageHandler/install-lock authority. The implementation must map
    /// this immutable set to one atomic InstallRequest batch and perform prepare, scan,
    /// reconcile, durable commit, app-data/Incremental post-commit, and post-install dispatch
    /// before completing. It may not publish a partial batch or create another Package snapshot.
    fn install_session(
        &self,
        sessions: SessionSetWork,
        no_kill_observers: Vec<PackageInstallerNoKillInstallObserverRegistration>,
        completion: Box<dyn FnOnce(Result<InstallCompletion, (i32, String)>) + Send>,
    ) -> Result<(), String>;
    fn on_system_data_loader_unrecoverable(
        &self,
        session: SessionInstallWork,
    ) -> Result<(), String>;
    #[allow(clippy::too_many_arguments)]
    fn uninstall(
        &self,
        package_name: String,
        version_code: i64,
        caller_package: String,
        flags: i32,
        user_id: i32,
        calling_uid: i32,
        silent: bool,
        existing_only: bool,
        completion: Box<dyn FnOnce(NativeInstallResult) + Send>,
    ) -> Result<(), String>;
    #[allow(clippy::too_many_arguments)]
    fn install_existing(
        &self,
        package_name: String,
        install_flags: i32,
        install_reason: i32,
        user_id: i32,
        calling_uid: i32,
        install_restricted: bool,
        allowlisted_permissions: Vec<String>,
        completion: Box<dyn FnOnce(NativeInstallResult) + Send>,
    ) -> Result<(), String>;
}

/// Verification-owner edge used after Package validation and before install/staging commit.
pub trait PackageInstallerVerificationEffectsSource: Send + Sync {
    fn ensure_ready(&self) -> Result<(), String>;
    fn verify_session(
        &self,
        sessions: SessionSetWork,
        completion: Box<dyn FnOnce(Result<(), (i32, String)>) + Send>,
    ) -> Result<(), String>;
}

/// DataLoader/Incremental owner edge. It owns all generation handles and release semantics.
pub trait PackageInstallerStreamingEffectsSource: Send + Sync {
    fn ensure_ready(&self) -> Result<(), String>;
    fn shutdown(&self) -> Result<(), String>;
    fn prepare_data_loader(
        &self,
        sessions: SessionSetWork,
        generation: u64,
        progress: Arc<dyn Fn(i32, f32) + Send + Sync>,
        fatal: Arc<dyn Fn(i32, String) + Send + Sync>,
        system_unrecoverable: Arc<dyn Fn(i32) + Send + Sync>,
        completion: Box<dyn FnOnce(DataLoaderPreparationResult) + Send>,
    ) -> Result<(), String>;
    fn release_data_loader(
        &self,
        session: SessionInstallWork,
        reason: DataLoaderReleaseReason,
    ) -> Result<(), String>;
    fn incremental_finalization_capability(
        &self,
        session_id: i32,
        generation: u64,
    ) -> Result<Option<IncrementalInstallFinalizationCapability>, String>;
    fn make_incremental_validation_file(
        &self,
        session_id: i32,
        name: &str,
        content: &[u8],
        mode: i32,
    ) -> Result<(), String>;
    fn make_incremental_validation_link(
        &self,
        session_id: i32,
        relative_path: &str,
    ) -> Result<bool, String>;
}

impl PackageInstallerStreamingEffectsSource for PackageInstallerStreamingAdapter {
    fn ensure_ready(&self) -> Result<(), String> {
        PackageInstallerStreamingAdapter::ensure_ready(self)
    }

    fn shutdown(&self) -> Result<(), String> {
        PackageInstallerStreamingAdapter::shutdown(self)
    }

    fn prepare_data_loader(
        &self,
        sessions: SessionSetWork,
        generation: u64,
        progress: Arc<dyn Fn(i32, f32) + Send + Sync>,
        fatal: Arc<dyn Fn(i32, String) + Send + Sync>,
        system_unrecoverable: Arc<dyn Fn(i32) + Send + Sync>,
        completion: Box<dyn FnOnce(DataLoaderPreparationResult) + Send>,
    ) -> Result<(), String> {
        self.prepare(
            sessions,
            generation,
            progress,
            fatal,
            system_unrecoverable,
            completion,
        )
    }

    fn release_data_loader(
        &self,
        session: SessionInstallWork,
        reason: DataLoaderReleaseReason,
    ) -> Result<(), String> {
        self.release(session, reason)
    }

    fn incremental_finalization_capability(
        &self,
        session_id: i32,
        generation: u64,
    ) -> Result<Option<IncrementalInstallFinalizationCapability>, String> {
        self.finalization_capability(session_id, generation)
    }

    fn make_incremental_validation_file(
        &self,
        session_id: i32,
        name: &str,
        content: &[u8],
        mode: i32,
    ) -> Result<(), String> {
        self.make_incremental_file(session_id, name, content, mode)
    }

    fn make_incremental_validation_link(
        &self,
        session_id: i32,
        relative_path: &str,
    ) -> Result<bool, String> {
        self.make_incremental_link(session_id, relative_path)
    }
}

/// StagingManager/apexd owner edge used by boot recovery and staged installs.
pub trait PackageInstallerStagingEffectsSource: Send + Sync {
    /// Runs StagingManager's exact-once systemReady transition.
    fn on_system_ready(&self) -> Result<(), String>;
    fn ensure_restore_ready(&self, has_staged_roots: bool) -> Result<(), String>;
    fn shutdown(&self) -> Result<(), String>;
    /// Consumes the one complete recovered batch and invokes `completion` only after all APEX,
    /// checkpoint, deferred-verification and Package restore-install work represented by that
    /// batch has reached its authoritative completion boundary.
    fn restore_staged_sessions(
        &self,
        batch: StagedSessionRestoreBatch,
        completion: Box<dyn FnOnce(Result<StagedSessionRestoreBatchResult, String>) + Send>,
    ) -> Result<(), String>;
    /// PHASE_BOOT_COMPLETED/ACTION_BOOT_COMPLETED continuation. The returned IDs must be the
    /// exact current subset accepted by StagingManager for deferred verification.
    fn on_boot_completed(&self, deferred_session_ids: Vec<i32>) -> Result<Vec<i32>, String>;
    fn abort_staged_session(&self, session_id: i32, stages: Vec<StageLease>) -> Result<(), String>;
}

/// Exact-once late edge to StagingManager. PMS constructs PackageInstaller before the later
/// SystemServer services consumed by staged recovery; no placeholder authority is accepted.
#[derive(Default)]
pub(crate) struct LatePackageInstallerStagingEffectsSource {
    endpoint: Mutex<Option<Arc<dyn PackageInstallerStagingEffectsSource>>>,
}

impl LatePackageInstallerStagingEffectsSource {
    pub(crate) fn attach(
        &self,
        endpoint: Arc<dyn PackageInstallerStagingEffectsSource>,
    ) -> Result<(), String> {
        let mut slot = self
            .endpoint
            .lock()
            .map_err(|_| "PackageInstaller Staging attachment lock is poisoned".to_owned())?;
        if slot.is_some() {
            return Err("PackageInstaller Staging was already attached".to_owned());
        }
        *slot = Some(endpoint);
        Ok(())
    }

    fn require(
        &self,
        operation: &str,
    ) -> Result<Arc<dyn PackageInstallerStagingEffectsSource>, String> {
        self.endpoint
            .lock()
            .map_err(|_| "PackageInstaller Staging attachment lock is poisoned".to_owned())?
            .as_ref()
            .cloned()
            .ok_or_else(|| format!("PackageInstaller Staging is not attached for {operation}"))
    }
}

impl PackageInstallerStagingEffectsSource for LatePackageInstallerStagingEffectsSource {
    fn on_system_ready(&self) -> Result<(), String> {
        self.require("systemReady")?.on_system_ready()
    }
    fn ensure_restore_ready(&self, has_staged_roots: bool) -> Result<(), String> {
        self.require("staged restore")?
            .ensure_restore_ready(has_staged_roots)
    }
    fn shutdown(&self) -> Result<(), String> {
        let endpoint = self
            .endpoint
            .lock()
            .map_err(|_| "PackageInstaller Staging attachment lock is poisoned".to_owned())?
            .as_ref()
            .cloned();
        match endpoint {
            Some(endpoint) => endpoint.shutdown(),
            None => Ok(()),
        }
    }
    fn restore_staged_sessions(
        &self,
        batch: StagedSessionRestoreBatch,
        completion: Box<dyn FnOnce(Result<StagedSessionRestoreBatchResult, String>) + Send>,
    ) -> Result<(), String> {
        self.require("staged restore")?
            .restore_staged_sessions(batch, completion)
    }
    fn on_boot_completed(&self, deferred_session_ids: Vec<i32>) -> Result<Vec<i32>, String> {
        self.require("BOOT_COMPLETED")?
            .on_boot_completed(deferred_session_ids)
    }
    fn abort_staged_session(&self, session_id: i32, stages: Vec<StageLease>) -> Result<(), String> {
        self.require("staged abort")?
            .abort_staged_session(session_id, stages)
    }
}

/// PackageInstaller UI/icon owner edge. It is deliberately not a boot readiness dependency.
pub trait PackageInstallerUiEffectsSource: Send + Sync {
    fn normalize_icon(&self, icon_png: &[u8]) -> Result<Vec<u8>, String>;
    fn request_preapproval(
        &self,
        session: SessionInstallWork,
        details: NativePreapprovalDetails,
        completion: Box<dyn FnOnce(bool) + Send>,
    ) -> Result<(), String>;
}

/// Exact-once late attachment for the real UI/PendingIntent consumer.
///
/// UI is not a PackageInstaller boot-readiness dependency. Missing UI therefore blocks only icon
/// normalization and preapproval instead of fabricating a successful/no-action result.
#[derive(Default)]
pub(crate) struct LatePackageInstallerUiEffectsSource {
    endpoint: Mutex<Option<Arc<dyn PackageInstallerUiEffectsSource>>>,
}

impl LatePackageInstallerUiEffectsSource {
    pub(crate) fn attach(
        &self,
        endpoint: Arc<dyn PackageInstallerUiEffectsSource>,
    ) -> Result<(), String> {
        let mut slot = self
            .endpoint
            .lock()
            .map_err(|_| "PackageInstaller UI attachment lock is poisoned".to_owned())?;
        if slot.is_some() {
            return Err("PackageInstaller UI was already attached".to_owned());
        }
        *slot = Some(endpoint);
        Ok(())
    }

    fn require(&self, operation: &str) -> Result<Arc<dyn PackageInstallerUiEffectsSource>, String> {
        self.endpoint
            .lock()
            .map_err(|_| "PackageInstaller UI attachment lock is poisoned".to_owned())?
            .as_ref()
            .cloned()
            .ok_or_else(|| format!("PackageInstaller UI is not attached for {operation}"))
    }
}

impl PackageInstallerUiEffectsSource for LatePackageInstallerUiEffectsSource {
    fn normalize_icon(&self, icon_png: &[u8]) -> Result<Vec<u8>, String> {
        self.require("icon normalization")?.normalize_icon(icon_png)
    }

    fn request_preapproval(
        &self,
        session: SessionInstallWork,
        details: NativePreapprovalDetails,
        completion: Box<dyn FnOnce(bool) + Send>,
    ) -> Result<(), String> {
        self.require("preapproval UI")?
            .request_preapproval(session, details, completion)
    }
}

/// D03-owned receipt for a complete immutable session-committed broadcast projection.
///
/// Package constructs the projection from PI's scrubbed owner payload and the live User, Role,
/// Package, and Resources facts.  D03 receives neither those sources nor a raw PI session event,
/// so it cannot infer a recipient, re-resolve HOME, or turn an absent target into an implicit
/// broadcast.
pub trait PackageInstallerSessionCommitBroadcastConsumer: Send + Sync {
    /// Confirms that D03 can durably receive a projection on its own broadcast path.
    fn ensure_ready(&self) -> Result<(), String>;

    /// Accepts the frozen zero-to-two-target projection. D03 owns all later broadcast routing,
    /// receiver resolution, ordering, protected-broadcast policy, and retry semantics.
    fn accept_package_session_commit_broadcast(
        &self,
        projection: PackageSessionCommitBroadcastProjection,
    ) -> Result<(), String>;
}

/// D02 Package-side committed-session projection handoff.
///
/// The historical composition slot remains named for ActivityManager because it reaches D03,
/// but its input is deliberately the raw PI event. The Package adapter installed in this slot
/// must consume that event into [`PackageInstallerSessionCommitBroadcastConsumer`] before D03
/// sees it; it must not call AMS or a BroadcastQueue directly.
pub trait PackageInstallerActivityManagerEffectsSource: Send + Sync {
    fn ensure_ready(&self) -> Result<(), String>;
    fn handoff_package_session_committed(
        &self,
        event: PackageSessionCommitEvent,
    ) -> Result<(), String>;
}

/// Owner-specific constraint evaluation; not required for boot session restoration.
pub trait PackageInstallerConstraintEffectsSource: Send + Sync {
    /// Registers GentleUpdateHelper's two AMS UID-importance listeners at systemReady.
    fn on_system_ready(&self) -> Result<(), String>;
    fn check_install_constraints(
        &self,
        request_id: u64,
        package_names: Vec<String>,
        constraints: NativeInstallConstraints,
        timeout_millis: i64,
        completion: Box<dyn FnOnce(bool) + Send>,
    ) -> Result<(), String>;
}

/// Exact-once late edge to GentleUpdate/AMS/JobScheduler constraint consumers.
#[derive(Default)]
pub(crate) struct LatePackageInstallerConstraintEffectsSource {
    endpoint: Mutex<Option<Arc<dyn PackageInstallerConstraintEffectsSource>>>,
}

impl LatePackageInstallerConstraintEffectsSource {
    pub(crate) fn attach(
        &self,
        endpoint: Arc<dyn PackageInstallerConstraintEffectsSource>,
    ) -> Result<(), String> {
        let mut slot = self
            .endpoint
            .lock()
            .map_err(|_| "PackageInstaller constraints attachment lock is poisoned".to_owned())?;
        if slot.is_some() {
            return Err("PackageInstaller constraints were already attached".to_owned());
        }
        *slot = Some(endpoint);
        Ok(())
    }

    fn require(
        &self,
        operation: &str,
    ) -> Result<Arc<dyn PackageInstallerConstraintEffectsSource>, String> {
        self.endpoint
            .lock()
            .map_err(|_| "PackageInstaller constraints attachment lock is poisoned".to_owned())?
            .as_ref()
            .cloned()
            .ok_or_else(|| format!("PackageInstaller constraints are not attached for {operation}"))
    }
}

impl PackageInstallerConstraintEffectsSource for LatePackageInstallerConstraintEffectsSource {
    fn on_system_ready(&self) -> Result<(), String> {
        self.require("systemReady")?.on_system_ready()
    }

    fn check_install_constraints(
        &self,
        request_id: u64,
        package_names: Vec<String>,
        constraints: NativeInstallConstraints,
        timeout_millis: i64,
        completion: Box<dyn FnOnce(bool) + Send>,
    ) -> Result<(), String> {
        self.require("constraint evaluation")?
            .check_install_constraints(
                request_id,
                package_names,
                constraints,
                timeout_millis,
                completion,
            )
    }
}

/// Production non-Storage effects adapter.
pub struct ProductionPackageInstallerEffects {
    operation_effects: Mutex<Option<Arc<PackageInstallerOperationEffects>>>,
    streaming: Arc<dyn PackageInstallerStreamingEffectsSource>,
    staging: Arc<dyn PackageInstallerStagingEffectsSource>,
    ui: Arc<dyn PackageInstallerUiEffectsSource>,
    constraints: Arc<dyn PackageInstallerConstraintEffectsSource>,
}

/// Effects that are not reached by the matched empty-session boot, attached atomically before a
/// real install, verification, staged root, or committed-session broadcast may execute.
pub struct PackageInstallerOperationEffects {
    pub package: Arc<dyn PackageInstallerPackageEffectsSource>,
    pub verification: Arc<dyn PackageInstallerVerificationEffectsSource>,
    pub activity_manager: Arc<dyn PackageInstallerActivityManagerEffectsSource>,
}

impl ProductionPackageInstallerEffects {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        package: Arc<dyn PackageInstallerPackageEffectsSource>,
        verification: Arc<dyn PackageInstallerVerificationEffectsSource>,
        streaming: Arc<dyn PackageInstallerStreamingEffectsSource>,
        staging: Arc<dyn PackageInstallerStagingEffectsSource>,
        ui: Arc<dyn PackageInstallerUiEffectsSource>,
        activity_manager: Arc<dyn PackageInstallerActivityManagerEffectsSource>,
        constraints: Arc<dyn PackageInstallerConstraintEffectsSource>,
    ) -> Self {
        Self {
            operation_effects: Mutex::new(Some(Arc::new(PackageInstallerOperationEffects {
                package,
                verification,
                activity_manager,
            }))),
            streaming,
            staging,
            ui,
            constraints,
        }
    }

    pub(crate) fn new_for_boot_restore(
        streaming: Arc<dyn PackageInstallerStreamingEffectsSource>,
        staging: Arc<dyn PackageInstallerStagingEffectsSource>,
        ui: Arc<dyn PackageInstallerUiEffectsSource>,
        constraints: Arc<dyn PackageInstallerConstraintEffectsSource>,
    ) -> Self {
        Self {
            operation_effects: Mutex::new(None),
            streaming,
            staging,
            ui,
            constraints,
        }
    }

    pub(crate) fn attach_operation_effects(
        &self,
        effects: PackageInstallerOperationEffects,
    ) -> Result<(), String> {
        let mut slot = self
            .operation_effects
            .lock()
            .map_err(|_| "PackageInstaller operation-effects lock is poisoned".to_owned())?;
        if slot.is_some() {
            return Err("PackageInstaller operation effects were already attached".to_owned());
        }
        *slot = Some(Arc::new(effects));
        Ok(())
    }

    fn operation_effects(&self) -> Result<Arc<PackageInstallerOperationEffects>, String> {
        self.operation_effects
            .lock()
            .map_err(|_| "PackageInstaller operation-effects lock is poisoned".to_owned())?
            .as_ref()
            .cloned()
            .ok_or_else(|| "PackageInstaller operation effects are not attached".to_owned())
    }
}

impl PackageInstallerEffects for ProductionPackageInstallerEffects {
    fn ensure_ready(&self) -> Result<(), String> {
        self.ensure_staged_restore_ready(true)
    }

    fn ensure_system_ready(&self) -> Result<(), String> {
        self.staging.on_system_ready()?;
        self.constraints.on_system_ready()
    }

    fn ensure_staged_restore_ready(&self, has_staged_roots: bool) -> Result<(), String> {
        self.staging.ensure_restore_ready(has_staged_roots)?;
        if !has_staged_roots {
            return Ok(());
        }
        let effects = self.operation_effects()?;
        effects.package.ensure_ready()?;
        effects.verification.ensure_ready()?;
        self.streaming.ensure_ready()?;
        effects.activity_manager.ensure_ready()
    }

    fn shutdown(&self) -> Result<(), String> {
        let streaming = self.streaming.shutdown();
        let staging = self.staging.shutdown();
        streaming.and(staging)
    }

    fn normalize_icon(&self, icon_png: &[u8]) -> Result<Vec<u8>, String> {
        self.ui.normalize_icon(icon_png)
    }

    fn verify_checksum_signature(
        &self,
        checksums: &[NativeChecksum],
        signature: &[u8],
    ) -> Result<(), String> {
        self.operation_effects()?
            .package
            .verify_checksum_signature(checksums, signature)
    }

    fn request_checksums(
        &self,
        request: PackageChecksumRequest,
        completion: Box<dyn FnOnce(Vec<NativeApkChecksum>) + Send>,
    ) -> Result<(), PackageChecksumStartError> {
        self.operation_effects()
            .map_err(PackageChecksumStartError::OwnerUnavailable)?
            .package
            .request_checksums(request, completion)
    }

    fn prepare_data_loader(
        &self,
        sessions: SessionSetWork,
        generation: u64,
        progress: Arc<dyn Fn(i32, f32) + Send + Sync>,
        fatal: Arc<dyn Fn(i32, String) + Send + Sync>,
        system_unrecoverable: Arc<dyn Fn(i32) + Send + Sync>,
        completion: Box<dyn FnOnce(DataLoaderPreparationResult) + Send>,
    ) -> Result<(), String> {
        self.streaming.prepare_data_loader(
            sessions,
            generation,
            progress,
            fatal,
            system_unrecoverable,
            completion,
        )
    }

    fn release_data_loader(
        &self,
        session: SessionInstallWork,
        reason: DataLoaderReleaseReason,
    ) -> Result<(), String> {
        self.streaming.release_data_loader(session, reason)
    }

    fn incremental_finalization_capability(
        &self,
        session_id: i32,
        generation: u64,
    ) -> Result<Option<IncrementalInstallFinalizationCapability>, String> {
        self.streaming
            .incremental_finalization_capability(session_id, generation)
    }

    fn make_incremental_validation_file(
        &self,
        session_id: i32,
        name: &str,
        content: &[u8],
        mode: i32,
    ) -> Result<(), String> {
        self.streaming
            .make_incremental_validation_file(session_id, name, content, mode)
    }

    fn make_incremental_validation_link(
        &self,
        session_id: i32,
        relative_path: &str,
    ) -> Result<bool, String> {
        self.streaming
            .make_incremental_validation_link(session_id, relative_path)
    }

    fn on_system_data_loader_unrecoverable(
        &self,
        session: SessionInstallWork,
    ) -> Result<(), String> {
        self.operation_effects()?
            .package
            .on_system_data_loader_unrecoverable(session)
    }

    fn verify_session(
        &self,
        sessions: SessionSetWork,
        completion: Box<dyn FnOnce(Result<(), (i32, String)>) + Send>,
    ) -> Result<(), String> {
        self.operation_effects()?
            .verification
            .verify_session(sessions, completion)
    }

    fn install_session(
        &self,
        sessions: SessionSetWork,
        no_kill_observers: Vec<PackageInstallerNoKillInstallObserverRegistration>,
        completion: Box<dyn FnOnce(Result<InstallCompletion, (i32, String)>) + Send>,
    ) -> Result<(), String> {
        self.operation_effects()?
            .package
            .install_session(sessions, no_kill_observers, completion)
    }

    fn restore_staged_session(
        &self,
        _sessions: SessionSetWork,
        _no_kill_observers: Vec<PackageInstallerNoKillInstallObserverRegistration>,
        _completion: Box<dyn FnOnce(Result<InstallCompletion, (i32, String)>) + Send>,
    ) -> Result<(), String> {
        Err("PackageInstaller staged restore must use one authoritative boot batch".to_owned())
    }

    fn restore_staged_sessions(
        &self,
        batch: StagedSessionRestoreBatch,
        completion: Box<dyn FnOnce(Result<StagedSessionRestoreBatchResult, String>) + Send>,
    ) -> Result<(), String> {
        self.staging.restore_staged_sessions(batch, completion)
    }

    fn on_staged_boot_completed(&self, deferred_session_ids: Vec<i32>) -> Result<Vec<i32>, String> {
        self.staging.on_boot_completed(deferred_session_ids)
    }

    fn request_preapproval(
        &self,
        session: SessionInstallWork,
        details: NativePreapprovalDetails,
        completion: Box<dyn FnOnce(bool) + Send>,
    ) -> Result<(), String> {
        self.ui.request_preapproval(session, details, completion)
    }

    fn abort_staged_session(&self, session_id: i32, stages: Vec<StageLease>) -> Result<(), String> {
        self.staging.abort_staged_session(session_id, stages)
    }

    fn handoff_package_session_committed(
        &self,
        event: PackageSessionCommitEvent,
    ) -> Result<(), String> {
        self.operation_effects()?
            .activity_manager
            .handoff_package_session_committed(event)
    }

    fn uninstall(
        &self,
        package_name: String,
        version_code: i64,
        caller_package: String,
        flags: i32,
        user_id: i32,
        calling_uid: i32,
        silent: bool,
        existing_only: bool,
        completion: Box<dyn FnOnce(NativeInstallResult) + Send>,
    ) -> Result<(), String> {
        self.operation_effects()?.package.uninstall(
            package_name,
            version_code,
            caller_package,
            flags,
            user_id,
            calling_uid,
            silent,
            existing_only,
            completion,
        )
    }

    fn install_existing(
        &self,
        package_name: String,
        install_flags: i32,
        install_reason: i32,
        user_id: i32,
        calling_uid: i32,
        install_restricted: bool,
        allowlisted_permissions: Vec<String>,
        completion: Box<dyn FnOnce(NativeInstallResult) + Send>,
    ) -> Result<(), String> {
        self.operation_effects()?.package.install_existing(
            package_name,
            install_flags,
            install_reason,
            user_id,
            calling_uid,
            install_restricted,
            allowlisted_permissions,
            completion,
        )
    }

    fn check_install_constraints(
        &self,
        request_id: u64,
        package_names: Vec<String>,
        constraints: NativeInstallConstraints,
        timeout_millis: i64,
        completion: Box<dyn FnOnce(bool) + Send>,
    ) -> Result<(), String> {
        self.constraints.check_install_constraints(
            request_id,
            package_names,
            constraints,
            timeout_millis,
            completion,
        )
    }
}
