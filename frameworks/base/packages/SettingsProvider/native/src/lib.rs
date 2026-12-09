// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 SettingsProvider persistence authority.
//!
//! This crate owns the live per-user `Settings.System`/`Secure`/SSAID files and the system-user
//! `Settings.Global`/`Config` files. All clones retain the same SettingsState mutation lock,
//! generations, persistence queue and observer authority.

mod settings_dump;
mod settings_tables;
#[cfg(target_os = "android")]
mod bootstrap;
#[cfg(target_os = "android")]
mod upgrade_controller;
#[cfg(target_os = "android")]
pub use bootstrap::{NativeSettingsStateBootstrap, SettingsBootstrapError, SettingsDatabaseContext,
    SettingsDatabaseResources, SettingsDatabaseTelephony};
#[cfg(target_os = "android")]
pub use upgrade_controller::UpgradeEnvironment;
mod generation_registry;
// Reuse the existing generated policy inventory; this owner consumes the ALL
// sets while the image's permission/moved-setting policy consumes the others.
#[allow(dead_code)]
mod settings_api_policy_data;

pub use settings_tables::*;
pub use generation_registry::GenerationData;

#[cfg(not(target_os = "android"))]
use android_binary_xml::{Event as AbxEvent, Reader as AbxReader, Writer as AbxWriter};
#[cfg(target_os = "android")]
use native_xml_binary_sdk::{Event as AbxEvent, Reader as AbxReader, Writer as AbxWriter};
#[cfg(not(target_os="android"))]
use base64::{engine::general_purpose::STANDARD as BASE64_STANDARD, Engine as _};
use native_async_task_executor::Executor;
#[cfg(not(target_os = "android"))]
use native_atomic_file::{atomic_file_exists, open_atomic_read, start_atomic_write,
    finish_atomic_write, fail_atomic_write, is_file_not_found};
#[cfg(target_os = "android")]
use native_atomic_file_sdk::{AtomicFile, atomic_file_exists, is_file_not_found};
#[cfg(target_os = "android")]
use native_file_input_stream_sdk::ScopedInput;
#[cfg(target_os = "android")]
use native_file_output_stream_sdk::ScopedOutput;
use native_binder_process::BinderCallingIdentity;
use native_handler_runtime::{
    uptime_millis, Handler, MessageOptions, ObjectToken, TypedEventDispatcher, TypedHandler,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
#[cfg(any(test, not(target_os = "android")))]
use std::fs;
use std::io::{self, Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use xml::reader::{EventReader, XmlEvent};

const DEFAULT_DATA_ROOT: &str = "/data";
const CURRENT_SETTINGS_VERSION: i32 = 220;
const SETTINGS_VERSION_NEW_ENCODING: i32 = 121;
const SETTINGS_FILE_GLOBAL: &str = "settings_global.xml";
const SETTINGS_FILE_SYSTEM: &str = "settings_system.xml";
const SETTINGS_FILE_SECURE: &str = "settings_secure.xml";
const SETTINGS_FILE_SSAID: &str = "settings_ssaid.xml";
const SETTINGS_FILE_CONFIG: &str = "settings_config.xml";
const FALLBACK_FILE_SUFFIX: &str = ".fallback";
const SYSTEM_PACKAGE_NAME: &str = "android";
const NULL_VALUE_OLD_STYLE: &str = "null";
const BINARY_XML_PROPERTY: &str = "persist.sys.binary_xml";
const DEBUGGABLE_PROPERTY: &str = "ro.debuggable";
const HISTORICAL_OPERATION_COUNT: usize = 20;
const HISTORICAL_OPERATION_UPDATE: &str = "update";
const HISTORICAL_OPERATION_DELETE: &str = "delete";
const HISTORICAL_OPERATION_PERSIST: &str = "persist";
const HISTORICAL_OPERATION_INITIALIZE: &str = "initialize";
const HISTORICAL_OPERATION_RESET: &str = "reset";
const ABX_MAGIC: &[u8; 4] = b"ABX\0";
const USER_SETUP_COMPLETE: &str = "user_setup_complete";
const DEVICE_CONFIG_SYNC_DISABLED: &str = "device_config_sync_disabled";
const SECURE_FRP_MODE: &str = "secure_frp_mode";
const SECURE_ASSISTANT: &str = "assistant";
const SECURE_DIALER_DEFAULT_APPLICATION: &str = "dialer_default_application";
const SECURE_SMS_DEFAULT_APPLICATION: &str = "sms_default_application";
const SECURE_EMERGENCY_ASSISTANCE_APPLICATION: &str = "emergency_assistance_application";
const GLOBAL_PACKAGE_VERIFIER_TIMEOUT: &str = "verifier_timeout";
const GLOBAL_FORCE_ALLOW_ON_EXTERNAL: &str = "force_allow_on_external";
const GLOBAL_SYS_STORAGE_THRESHOLD_PERCENTAGE: &str = "sys_storage_threshold_percentage";
const GLOBAL_SYS_STORAGE_THRESHOLD_MAX_BYTES: &str = "sys_storage_threshold_max_bytes";
const GLOBAL_SYS_STORAGE_FULL_THRESHOLD_BYTES: &str = "sys_storage_full_threshold_bytes";
const DEFAULT_STORAGE_THRESHOLD_PERCENT_LOW: i32 = 5;
const DEFAULT_STORAGE_THRESHOLD_MAX_BYTES: i64 = 500 * 1_024 * 1_024;
const DEFAULT_STORAGE_FULL_THRESHOLD_BYTES: i64 = 1_024 * 1_024;
const WRITE_SETTINGS_DELAY_MILLIS: u64 = 200;
const MAX_WRITE_SETTINGS_DELAY_MILLIS: u64 = 2_000;
const WHAT_PERSIST_SETTINGS: i32 = 1;
const WHAT_NOTIFY_SETTINGS: i32 = 2;
const PER_USER_RANGE: u32 = 100_000;
const SHELL_APP_ID: u32 = 2_000;
const PUBLIC_DEVICE_CONFIG_NAMESPACES: [&str; 8] = [
    "textclassifier",
    "runtime",
    "statsd_java",
    "statsd_java_boot",
    "selection_toolbar",
    "autofill",
    "device_policy_manager",
    "content_capture",
];

/// One main-Looper task produced by SettingsProvider's notification state machine.
///
/// The loadable SettingsProvider image uses this narrow scheduler boundary so the Integration
/// owner can retain the already-existing system-server main Handler without passing a Rust
/// `Handler` object across the image C ABI. The task remains owned and executed by this crate.
pub type SettingsNotificationTask = Box<dyn FnOnce() + Send + 'static>;

/// Existing application-main-Looper scheduling capability required by SettingsProvider.
///
/// Implementations enqueue on the supplied main Handler; they must not execute inline or create a
/// thread. A rejected task is dropped by the caller and reported before the mutation is exposed.
pub trait SettingsNotificationScheduler: Send + Sync + 'static {
    /// Enqueues `task` on the existing application main Looper.
    ///
    /// Success transfers responsibility to the scheduler, which invokes the task exactly once.
    /// Failure means it was not enqueued and the scheduler drops it without invoking it.
    fn schedule(&self, task: SettingsNotificationTask) -> Result<(), String>;
}

struct HandlerSettingsNotificationScheduler {
    tasks: TypedHandler<SettingsNotificationTask>,
}

impl SettingsNotificationScheduler for HandlerSettingsNotificationScheduler {
    fn schedule(&self, task: SettingsNotificationTask) -> Result<(), String> {
        self.tasks
            .send(task, MessageOptions::default())
            .map_err(|error| error.to_string())
    }
}

struct NotificationQueue {
    scheduler: Arc<dyn SettingsNotificationScheduler>,
    authority: Weak<AuthorityLock>,
    write_binary_xml: bool,
}

impl NotificationQueue {
    fn send(&self, event: SettingsProviderEvent) -> Result<(), String> {
        let authority = self.authority.clone();
        let write_binary_xml = self.write_binary_xml;
        self.scheduler.schedule(Box::new(move || {
            dispatch_provider_event(&authority, write_binary_xml, event)
        }))
    }
}

/// Failure to access, recover, parse, or atomically persist the Settings authority.
#[derive(Debug)]
pub enum SettingsReadError {
    /// Original Framework I/O/path failure outside an IOException-only catch.
    Original(native_handler_runtime::CallbackFailure),
    /// Original Settings-owner bootstrap failure with its Context source intact.
    Bootstrap(native_handler_runtime::CallbackFailure),
    /// Original MemoryIntArray failure not caught as IOException by GenerationRegistry.
    Generation(native_memory_int_array_client::Error),
    /// AtomicFile or filesystem access failed.
    Io {
        /// Operation that failed.
        operation: &'static str,
        /// SettingsState base-file path.
        path: PathBuf,
        /// Underlying filesystem error.
        source: io::Error,
    },
    /// The primary file was corrupt and no readable fallback existed.
    CorruptWithoutFallback {
        /// Corrupt primary SettingsState path.
        path: PathBuf,
        /// Primary parser diagnostic.
        primary_error: String,
        /// Missing or unreadable fallback diagnostic.
        fallback_error: String,
    },
    /// Both the primary and fallback documents were malformed.
    CorruptFallback {
        /// Corrupt primary SettingsState path.
        path: PathBuf,
        /// Primary parser diagnostic.
        primary_error: String,
        /// Fallback parser diagnostic.
        fallback_error: String,
    },
    /// The one SettingsProvider authority monitor was poisoned by a failed owner operation.
    AuthorityPoisoned,
    /// A per-SettingsState write serialization lock was poisoned.
    PersistenceLockPoisoned {
        /// SettingsState base file whose write lock failed.
        path: PathBuf,
    },
    /// A caller supplied an Android sentinel or negative user rather than a concrete user.
    InvalidUserId {
        /// Rejected Android user identifier.
        user_id: i32,
    },
    /// A narrow owner projection received a user ID outside Android's signed user-id domain.
    InvalidProjectionUserId {
        /// Rejected unsigned user identifier.
        user_id: u32,
    },
    /// A per-user projection was requested before SettingsProvider loaded that user's restored
    /// SettingsState, or after its existing stop/removal lifecycle released it.
    UserSettingsNotLoaded {
        /// Concrete Android user whose Secure SettingsState is unavailable.
        user_id: u32,
    },
    /// A narrow system-user Global projection was requested before the live authority loaded its
    /// restored Global SettingsState.
    GlobalSettingsNotLoaded,
    /// A Java UTF-16 value cannot be represented by the Rust consumer string surface.
    InvalidUtf16 {
        /// SettingsState file containing the Java string.
        path: PathBuf,
        /// Setting name whose value cannot cross the Rust string surface.
        setting: String,
    },
    /// Invalid namespace, property name, or resolved calling package at the owner boundary.
    InvalidDeviceConfigMutation {
        /// Stable validation diagnostic.
        detail: String,
    },
    /// Invalid table/name/package metadata at the general Settings owner boundary.
    InvalidSettingsMutation {
        /// Stable validation diagnostic.
        detail: String,
    },
    /// A required live owner effect failed; Settings state was not fabricated.
    Dependency {
        /// External API-34 effect.
        operation: &'static str,
        /// Owner diagnostic.
        detail: String,
    },
    /// A live Package/Permission dependency required by the Config provider boundary failed.
    DeviceConfigDependency {
        /// Dependency operation that failed.
        operation: &'static str,
        /// Owner-supplied diagnostic.
        detail: String,
    },
    /// Android's binary-XML selection property could not be read at authority construction.
    AuthorityConfiguration {
        /// Property-read diagnostic.
        detail: String,
    },
    /// The AOSP SettingsProvider persistence and main-notification Handlers have not both been
    /// attached during `onCreate()`.
    HandlerUnavailable,
    /// The SettingsProvider Handler queue rejected an owner event.
    HandlerQueue {
        /// Event that could not be enqueued.
        operation: &'static str,
        /// Shared Handler diagnostic.
        detail: String,
    },
    /// The process-local SettingsProvider has not completed its real ContentProvider publication,
    /// or that exact endpoint has died and been detached by AMS.
    ProviderUnavailable,
    /// A legacy SQLite database exists but no owner migration adapter has produced XML state.
    LegacyDatabaseMigrationRequired {
        /// Legacy per-user database which must be migrated before publication.
        path: PathBuf,
    },
    /// Settings XML needs the API-34 UpgradeController before it can be published.
    SettingsUpgradeRequired {
        /// State file carrying the stale schema.
        path: PathBuf,
        /// Persisted schema version.
        found: i32,
        /// API-34 schema required by this owner.
        required: i32,
    },
    /// First-boot or new-user defaults have not been materialized by UpgradeController.
    SettingsBootstrapRequired {
        /// Missing SettingsState file whose defaults/identifier state must be initialized.
        path: PathBuf,
    },
    /// A non-system package exceeded Settings.System's per-package memory cap.
    SettingsQuotaExceeded {
        /// Resolved calling package.
        package_name: String,
        /// Proposed API-34 UTF-16 accounting size.
        bytes: usize,
        /// SettingsState cap.
        limit: usize,
    },
}

impl SettingsReadError {
    /// Transfers the reached Context failure without replacing it with a Settings diagnostic.
    pub fn into_callback_failure(self) -> native_handler_runtime::CallbackFailure {
        match self { Self::Bootstrap(error) | Self::Original(error) => error,
            #[cfg(target_os = "android")]
            Self::Io { source, .. } => native_atomic_file_sdk::into_callback_failure(source),
            error => native_handler_runtime::CallbackFailure::new(error) }
    }
}

impl fmt::Display for SettingsReadError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bootstrap(error) | Self::Original(error) => fmt::Display::fmt(error, formatter),
            Self::Generation(source) => source.fmt(formatter),
            Self::Io {
                operation,
                path,
                source,
            } => write!(
                formatter,
                "{operation} SettingsState {}: {source}",
                path.display()
            ),
            Self::CorruptWithoutFallback {
                path,
                primary_error,
                fallback_error,
            } => write!(
                formatter,
                "SettingsState {} is corrupt ({primary_error}) and has no readable fallback ({fallback_error})",
                path.display()
            ),
            Self::CorruptFallback {
                path,
                primary_error,
                fallback_error,
            } => write!(
                formatter,
                "SettingsState {} and its fallback are corrupt ({primary_error}; {fallback_error})",
                path.display()
            ),
            Self::AuthorityPoisoned => {
                formatter.write_str("SettingsProvider authority lock is poisoned")
            }
            Self::PersistenceLockPoisoned { path } => write!(
                formatter,
                "SettingsState {} persistence lock is poisoned",
                path.display()
            ),
            Self::InvalidUserId { user_id } => write!(
                formatter,
                "Settings.Secure requires a concrete non-negative user, got {user_id}"
            ),
            Self::InvalidProjectionUserId { user_id } => write!(
                formatter,
                "SettingsProvider projection requires a signed Android user, got {user_id}"
            ),
            Self::UserSettingsNotLoaded { user_id } => write!(
                formatter,
                "SettingsProvider has not loaded Secure SettingsState for user {user_id}"
            ),
            Self::GlobalSettingsNotLoaded => {
                formatter.write_str("SettingsProvider has not loaded Global SettingsState")
            }
            Self::InvalidUtf16 { path, setting } => write!(
                formatter,
                "SettingsState {} value {setting:?} contains an unpaired Java UTF-16 surrogate",
                path.display()
            ),
            Self::InvalidDeviceConfigMutation { detail } => {
                write!(formatter, "invalid DeviceConfig mutation: {detail}")
            }
            Self::InvalidSettingsMutation { detail } => {
                write!(formatter, "invalid Settings mutation: {detail}")
            }
            Self::Dependency { operation, detail } => {
                write!(formatter, "{operation} dependency failed: {detail}")
            }
            Self::DeviceConfigDependency { operation, detail } => {
                write!(formatter, "DeviceConfig {operation} dependency failed: {detail}")
            }
            Self::AuthorityConfiguration { detail } => {
                write!(formatter, "read SettingsProvider authority configuration: {detail}")
            }
            Self::HandlerUnavailable => {
                formatter.write_str("SettingsProvider Handlers are not attached")
            }
            Self::HandlerQueue { operation, detail } => {
                write!(formatter, "SettingsProvider Handler rejected {operation}: {detail}")
            }
            Self::ProviderUnavailable => {
                formatter.write_str("SettingsProvider ContentProvider endpoint is not published")
            }
            Self::LegacyDatabaseMigrationRequired { path } => write!(
                formatter,
                "legacy SettingsProvider database {} requires owner migration before XML publication",
                path.display()
            ),
            Self::SettingsUpgradeRequired {
                path,
                found,
                required,
            } => write!(
                formatter,
                "SettingsState {} is schema {found}, but API-34 schema {required} is required",
                path.display()
            ),
            Self::SettingsBootstrapRequired { path } => write!(
                formatter,
                "SettingsState {} requires API-34 UpgradeController/bootstrap before publication",
                path.display()
            ),
            Self::SettingsQuotaExceeded {
                package_name,
                bytes,
                limit,
            } => write!(
                formatter,
                "package {package_name:?} would use {bytes} bytes of Settings.System; limit is {limit}"
            ),
        }
    }
}

impl std::error::Error for SettingsReadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self { Self::Bootstrap(error) | Self::Original(error) => Some(error),
            Self::Io { source, .. } => Some(source), _ => None }
    }
}

/// Raw SettingsState presence and nullable-value projection.
///
/// `Absent` and `Present(None)` both collapse to Java `getString() == null`, but remain distinct
/// for owner persistence and the typed Binder extension.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SettingValue {
    /// No setting record exists.
    Absent,
    /// A setting record exists and carries either a Java string or Java null.
    Present(Option<String>),
}

/// One atomic DeviceConfig property read and its SettingsProvider namespace generation.
///
/// API-34 tracks Config cache invalidation by `namespace/` prefix, not by individual property.
/// Generation zero is the initial generation after SettingsProvider startup; it is deliberately
/// process-local, just like `GenerationRegistry`'s `MemoryIntArray` backing store.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DeviceConfigValueSnapshot {
    generation: u64,
    value: SettingValue,
}

impl DeviceConfigValueSnapshot {
    /// Returns the namespace-prefix generation observed atomically with the value.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Returns the raw absent/present-null/present-string value.
    pub fn value(&self) -> &SettingValue {
        &self.value
    }

    /// Consumes the snapshot and returns its raw value.
    pub fn into_value(self) -> SettingValue {
        self.value
    }
}

impl SettingValue {
    /// Collapses absent and present-null exactly as `Settings.*.getString()` does.
    pub fn into_nullable_string(self) -> Option<String> {
        match self {
            Self::Absent | Self::Present(None) => None,
            Self::Present(Some(value)) => Some(value),
        }
    }

    /// Returns whether the persisted SettingsState contains the setting record.
    pub fn is_present(&self) -> bool {
        matches!(self, Self::Present(_))
    }
}

/// Live Settings-owned input for Role's API-34 legacy Secure-settings migration.
///
/// This is deliberately an owner-local carrier rather than an implementation of Role's trait:
/// system_server adapts it only after it has the real SettingsProvider app-process authority.
/// Every call reads exactly one key from that authority. It neither remembers a migration result
/// nor changes the one-shot ordering owned by Role's legacy migration. Raw record presence is
/// retained so the thin Role adapter can apply API-34 `getStringForUser()` null folding without
/// making a missing provider or unloaded user look like an absent setting.
#[derive(Clone)]
pub struct NativeRoleLegacySecureSettingsProjection {
    authority: NativeSettingsProvider,
}

impl NativeRoleLegacySecureSettingsProjection {
    /// Reads raw `Settings.Secure.ASSISTANT` state for one concrete user.
    pub fn assistant(&self, user_id: u32) -> Result<SettingValue, SettingsReadError> {
        self.read(user_id, SECURE_ASSISTANT)
    }

    /// Reads raw `Settings.Secure.DIALER_DEFAULT_APPLICATION` state for one concrete user.
    pub fn dialer_default_application(
        &self,
        user_id: u32,
    ) -> Result<SettingValue, SettingsReadError> {
        self.read(user_id, SECURE_DIALER_DEFAULT_APPLICATION)
    }

    /// Reads raw `Settings.Secure.SMS_DEFAULT_APPLICATION` state for one concrete user.
    pub fn sms_default_application(&self, user_id: u32) -> Result<SettingValue, SettingsReadError> {
        self.read(user_id, SECURE_SMS_DEFAULT_APPLICATION)
    }

    /// Reads raw `Settings.Secure.EMERGENCY_ASSISTANCE_APPLICATION` state for one concrete user.
    pub fn emergency_assistance_application(
        &self,
        user_id: u32,
    ) -> Result<SettingValue, SettingsReadError> {
        self.read(user_id, SECURE_EMERGENCY_ASSISTANCE_APPLICATION)
    }

    fn read(&self, user_id: u32, name: &str) -> Result<SettingValue, SettingsReadError> {
        self.authority
            .read_loaded_secure_value_for_user(user_id, name)
    }
}

/// Live Settings-owned input for Package's API-34 domain-verification timeout.
///
/// The returned [`SettingValue`] intentionally retains `Absent`, present-null, and present-string
/// separately. Package alone owns `Settings.Global.getLong` parsing, its default, and the
/// `VerificationUtils` clamp; this projection never substitutes any of them.
#[derive(Clone)]
pub struct NativePackageDomainVerificationTimeoutProjection {
    authority: NativeSettingsProvider,
}

/// One live API-34 `Settings.Global.FORCE_ALLOW_ON_EXTERNAL` read.
///
/// The generation is SettingsProvider's process-local generation for this exact Global name and
/// is observed under the same authority lock as the value. Consumers must not cache the boolean;
/// it is carried only so the composition boundary can reject or diagnose a stale read without
/// inventing another Settings generation authority.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NativeForceAllowOnExternalSnapshot {
    generation: u64,
    enabled: bool,
}

impl NativeForceAllowOnExternalSnapshot {
    /// Returns the per-name SettingsProvider generation observed with the value.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Returns `Settings.Global.getInt(..., 0) != 0` for this read.
    pub fn enabled(&self) -> bool {
        self.enabled
    }
}

/// SettingsProvider-owned live source for PackageInstaller's install-volume policy input.
///
/// This retains the one published Settings authority and its exact provider endpoint. It does not
/// cache the setting, clear Binder identity, or expose a database/path surface to PackageInstaller.
#[derive(Clone)]
pub struct NativePackageInstallerInstallVolumeSettingsProjection {
    authority: NativeSettingsProvider,
    endpoint_id: u64,
}

/// One typed `Settings.Global.getInt` result for Storage's low-space reserve input.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NativeStorageGlobalIntSnapshot {
    generation: u64,
    value: i32,
}

impl NativeStorageGlobalIntSnapshot {
    /// Returns the per-name SettingsProvider generation observed with this value.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Returns the parsed signed 32-bit value or its exact AOSP default.
    pub fn value(&self) -> i32 {
        self.value
    }
}

/// One typed `Settings.Global.getLong` result for Storage's low/full reserve inputs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NativeStorageGlobalLongSnapshot {
    generation: u64,
    value: i64,
}

impl NativeStorageGlobalLongSnapshot {
    /// Returns the per-name SettingsProvider generation observed with this value.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Returns the parsed signed 64-bit value or its exact AOSP default.
    pub fn value(&self) -> i64 {
        self.value
    }
}

/// SettingsProvider-owned live Global inputs for Storage's API-34 low/full reserve calculations.
///
/// Storage retains all volume capacity, arithmetic, flags, and reserve-selection authority. This
/// projection only performs the three `Settings.Global` typed reads used by
/// `StorageManager.getStorageLowBytes()` and `getStorageFullBytes()`. Every read preserves the
/// ambient Binder identity; `StorageManagerService.getAllocatableBytes()` owns its original
/// clear/restore scope around these calls.
#[derive(Clone)]
pub struct NativeStorageLowFullReserveSettingsProjection {
    authority: NativeSettingsProvider,
    endpoint_id: u64,
}

/// Live cross-owner projections released exactly once after the real `settings` ContentProvider
/// and its owner Binder services have been published from `SettingsProvider.onCreate()`.
///
/// These projections retain the same process-local authority. If AMS later detaches that endpoint,
/// all existing projection calls fail closed; a restarted provider must publish a new handoff.
pub struct NativeSettingsProviderPublishedProjections {
    /// Role's per-user legacy Secure-setting reads.
    pub role_legacy_secure_settings: NativeRoleLegacySecureSettingsProjection,
    /// Package DomainVerification's raw Global verifier-timeout read.
    pub package_domain_verification_timeout: NativePackageDomainVerificationTimeoutProjection,
    /// PackageInstaller's typed live Global force-allow-on-external read.
    pub package_installer_install_volume: NativePackageInstallerInstallVolumeSettingsProjection,
    /// Storage's typed live Global low/full reserve inputs.
    pub storage_low_full_reserve: NativeStorageLowFullReserveSettingsProjection,
}

impl NativePackageDomainVerificationTimeoutProjection {
    /// Reads the raw system-user `Settings.Global.PACKAGE_VERIFIER_TIMEOUT` setting.
    ///
    /// The read is rejected until the real SettingsProvider Handler is attached during
    /// `onCreate()`, so a recovery-only or unhosted provider cannot be mistaken for a published
    /// live Settings authority.
    pub fn package_verifier_timeout_setting(&self) -> Result<SettingValue, SettingsReadError> {
        self.authority
            .read_published_global_value(GLOBAL_PACKAGE_VERIFIER_TIMEOUT)
    }
}

impl NativePackageInstallerInstallVolumeSettingsProjection {
    /// Verifies that the exact SettingsProvider endpoint which released this projection remains
    /// published. This is a readiness probe only; [`Self::force_allow_on_external`] repeats the
    /// same check atomically with every value read.
    pub fn ensure_ready(&self) -> Result<(), SettingsReadError> {
        self.authority
            .read_published_global_value_snapshot(self.endpoint_id, GLOBAL_FORCE_ALLOW_ON_EXTERNAL)
            .map(|_| ())
    }

    /// Reads the current system-user Global value and its per-name generation atomically.
    ///
    /// Missing, null, malformed, and out-of-range values use API-34 `getInt(..., 0)`'s zero
    /// default. Any successfully parsed nonzero signed 32-bit value enables the setting. The
    /// caller's Binder identity is deliberately left untouched, matching an ordinary synchronous
    /// read initiated by PackageInstaller's owner thread.
    pub fn force_allow_on_external(
        &self,
    ) -> Result<NativeForceAllowOnExternalSnapshot, SettingsReadError> {
        let (generation, value) = self.authority.read_published_global_value_snapshot(
            self.endpoint_id,
            GLOBAL_FORCE_ALLOW_ON_EXTERNAL,
        )?;
        let enabled = value
            .into_nullable_string()
            .and_then(|value| value.parse::<i32>().ok())
            .unwrap_or(0)
            != 0;
        Ok(NativeForceAllowOnExternalSnapshot {
            generation,
            enabled,
        })
    }
}

impl NativeStorageLowFullReserveSettingsProjection {
    /// Verifies that this projection's exact published endpoint and Global state remain ready.
    pub fn ensure_ready(&self) -> Result<(), SettingsReadError> {
        self.authority
            .read_published_global_value_snapshot(
                self.endpoint_id,
                GLOBAL_SYS_STORAGE_THRESHOLD_PERCENTAGE,
            )
            .map(|_| ())
    }

    /// Reads `SYS_STORAGE_THRESHOLD_PERCENTAGE` using API-34's signed-int range. Missing, null,
    /// malformed, and overflowing values use default 5; valid values are not clamped.
    pub fn storage_threshold_percentage(
        &self,
    ) -> Result<NativeStorageGlobalIntSnapshot, SettingsReadError> {
        self.read_int(
            GLOBAL_SYS_STORAGE_THRESHOLD_PERCENTAGE,
            DEFAULT_STORAGE_THRESHOLD_PERCENT_LOW,
        )
    }

    /// Reads `SYS_STORAGE_THRESHOLD_MAX_BYTES` using API-34's signed-long range. Missing, null,
    /// malformed, and overflowing values use the 500 MiB default; negative in-range values are
    /// retained for Storage's original arithmetic.
    pub fn storage_threshold_max_bytes(
        &self,
    ) -> Result<NativeStorageGlobalLongSnapshot, SettingsReadError> {
        self.read_long(
            GLOBAL_SYS_STORAGE_THRESHOLD_MAX_BYTES,
            DEFAULT_STORAGE_THRESHOLD_MAX_BYTES,
        )
    }

    /// Reads `SYS_STORAGE_FULL_THRESHOLD_BYTES` using API-34's signed-long range. Missing, null,
    /// malformed, and overflowing values use the 1 MiB default; negative in-range values are
    /// retained for Storage's original arithmetic.
    pub fn storage_full_threshold_bytes(
        &self,
    ) -> Result<NativeStorageGlobalLongSnapshot, SettingsReadError> {
        self.read_long(
            GLOBAL_SYS_STORAGE_FULL_THRESHOLD_BYTES,
            DEFAULT_STORAGE_FULL_THRESHOLD_BYTES,
        )
    }

    fn read_int(
        &self,
        name: &str,
        default_value: i32,
    ) -> Result<NativeStorageGlobalIntSnapshot, SettingsReadError> {
        let (generation, value) = self
            .authority
            .read_published_global_value_snapshot(self.endpoint_id, name)?;
        let value = value
            .into_nullable_string()
            .and_then(|value| value.parse::<i32>().ok())
            .unwrap_or(default_value);
        Ok(NativeStorageGlobalIntSnapshot { generation, value })
    }

    fn read_long(
        &self,
        name: &str,
        default_value: i64,
    ) -> Result<NativeStorageGlobalLongSnapshot, SettingsReadError> {
        let (generation, value) = self
            .authority
            .read_published_global_value_snapshot(self.endpoint_id, name)?;
        let value = value
            .into_nullable_string()
            .and_then(|value| value.parse::<i64>().ok())
            .unwrap_or(default_value);
        Ok(NativeStorageGlobalLongSnapshot { generation, value })
    }
}

/// One live `DeviceConfig.Properties` projection.
///
/// Presence is kept separately from a null value, matching `Properties.getKeyset()` followed by
/// a typed getter. Names are unprefixed; the persisted Config keys remain `namespace/name`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DeviceConfigProperties {
    namespace: String,
    generation: u64,
    values: BTreeMap<String, Option<String>>,
}

impl DeviceConfigProperties {
    /// Returns the namespace supplied to DeviceConfig.
    pub fn namespace(&self) -> &str {
        &self.namespace
    }

    /// Returns SettingsProvider's generation for this namespace-prefix snapshot.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Returns whether the key is present, including a present key with a null value.
    pub fn contains_key(&self, name: &str) -> bool {
        self.values.contains_key(name)
    }

    /// Returns the complete sorted unprefixed value map from this atomic namespace snapshot.
    pub fn values(&self) -> &BTreeMap<String, Option<String>> {
        &self.values
    }

    /// Returns the raw absent/present-null/present-string state for one property.
    pub fn value(&self, name: &str) -> SettingValue {
        match self.values.get(name) {
            Some(value) => SettingValue::Present(value.clone()),
            None => SettingValue::Absent,
        }
    }

    /// Returns a string property or the supplied default for absent/null.
    pub fn get_string(&self, name: &str, default_value: &str) -> String {
        self.values
            .get(name)
            .and_then(|value| value.as_ref())
            .cloned()
            .unwrap_or_else(|| default_value.to_owned())
    }

    /// Returns a long property with `DeviceConfig.Properties.getLong` semantics.
    pub fn get_long(&self, name: &str, default_value: i64) -> i64 {
        self.values
            .get(name)
            .and_then(|value| value.as_deref())
            .and_then(|value| value.parse::<i64>().ok())
            .unwrap_or(default_value)
    }

    /// Returns an int property with `DeviceConfig.Properties.getInt` semantics.
    pub fn get_int(&self, name: &str, default_value: i32) -> i32 {
        self.values
            .get(name)
            .and_then(|value| value.as_deref())
            .and_then(|value| value.parse::<i32>().ok())
            .unwrap_or(default_value)
    }

    /// Returns a boolean property with `DeviceConfig.Properties.getBoolean` semantics.
    pub fn get_boolean(&self, name: &str, default_value: bool) -> bool {
        match self.values.get(name).and_then(|value| value.as_deref()) {
            Some(value) => value.eq_ignore_ascii_case("true"),
            None => default_value,
        }
    }
}

/// One SettingsProvider change delivered after its mutation is published in the live authority.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SettingsChange {
    /// One published `Settings.Global` key notification.
    Global {
        /// Changed Global setting name.
        name: String,
    },
    /// One published per-user `Settings.Secure` key notification.
    Secure {
        /// Changed Secure setting name.
        name: String,
        /// Original concrete user carried by the ContentObserver URI/user cut.
        user_id: i32,
    },
    /// One published per-user `Settings.System` key notification.
    System {
        /// Changed System setting name.
        name: String,
        /// Concrete Android user.
        user_id: i32,
    },
    /// DeviceConfig's changed-key Properties payload.
    DeviceConfigProperties(DeviceConfigProperties),
}

/// ContentObserver/DeviceConfig-listener endpoint placed on the caller-supplied AOSP executor.
pub trait SettingsChangeListener: Send + Sync + 'static {
    /// Receives one change on the executor supplied at registration.
    fn on_change(&self, change: SettingsChange);
}

impl<F> SettingsChangeListener for F
where
    F: Fn(SettingsChange) + Send + Sync + 'static,
{
    fn on_change(&self, change: SettingsChange) {
        self(change)
    }
}

/// Diagnostic for an observer whose existing executor rejected delivery.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ObserverDispatchFailure {
    /// Exact registration whose executor rejected the callback.
    pub observer_id: u64,
    /// Executor rejection diagnostic.
    pub detail: String,
}

/// Asynchronous persistence failure retained by the live Settings authority.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SettingsPersistenceFailure {
    /// SettingsState base file whose snapshot failed to commit.
    pub path: PathBuf,
    /// AtomicFile/serialization failure diagnostic.
    pub detail: String,
}

/// API-34 result of atomically replacing one complete DeviceConfig namespace.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeviceConfigSetAllResult {
    /// RescueParty rejected the exact configuration previously recorded as bad.
    Failure,
    /// The namespace replacement was accepted (including an effective no-op).
    Success,
    /// Bulk DeviceConfig sync is currently disabled.
    Disabled,
}

/// API-34 DeviceConfig bulk-sync disable mode retained by SettingsProvider.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeviceConfigSyncDisabledMode {
    /// Bulk namespace updates are enabled.
    None,
    /// Disabled through the persisted Global setting.
    Persistent,
    /// Disabled only for this SettingsProvider process lifetime.
    UntilReboot,
}

/// API-34 reset modes accepted by the `device_config reset` shell command.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeviceConfigResetMode {
    /// Reset values written by non-system packages to their recorded defaults.
    UntrustedDefaults,
    /// Reset system-defaulted values and delete other values written by non-system packages.
    UntrustedChanges,
    /// Reset every system-defaulted value and delete every other value.
    TrustedDefaults,
}

/// API-34 reset modes shared by `Settings.Global` and per-user `Settings.Secure`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SettingsResetMode {
    /// Reset only values last written by the original calling package, optionally matching a tag.
    PackageDefaults,
    /// Reset values written by non-system packages to their recorded defaults.
    UntrustedDefaults,
    /// Reset system-defaulted values and delete other values written by non-system packages.
    UntrustedChanges,
    /// Reset every system-defaulted value and delete every other value.
    TrustedDefaults,
}

/// The two payloads emitted by API-34's single process-wide DeviceConfig monitor callback.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DeviceConfigMonitorEvent {
    /// A non-public namespace was read through `CALL_METHOD_LIST_CONFIG`.
    Access {
        /// Attribution package whose live Config read triggered the monitor event.
        calling_package: String,
        /// Unprefixed DeviceConfig namespace that was read.
        namespace: String,
    },
    /// A non-public namespace changed through an effective bulk `setProperties` operation.
    NamespaceUpdated {
        /// Unprefixed DeviceConfig namespace whose published values changed.
        namespace: String,
    },
}

/// DeviceConfig monitor endpoint. The caller supplies the executor used for every delivery.
pub trait DeviceConfigMonitorCallback: Send + Sync + 'static {
    /// Receives one access or namespace-update payload on the registration's supplied executor.
    fn on_monitor_event(&self, event: DeviceConfigMonitorEvent);
}

impl<F> DeviceConfigMonitorCallback for F
where
    F: Fn(DeviceConfigMonitorEvent) + Send + Sync + 'static,
{
    fn on_monitor_event(&self, event: DeviceConfigMonitorEvent) {
        self(event)
    }
}

/// Live Package classification used by API-34 SettingsState reset policy.
///
/// The Settings owner deliberately retains no package snapshot. Implementations must delegate to
/// Package's shared authority; shell and root must be classified as non-system packages.
pub trait DeviceConfigSystemPackageAuthority: Send + Sync + 'static {
    /// Returns whether `package_name` is a current Android system package. The production adapter
    /// must perform any Package Binder query under a scoped cleared calling identity, exactly as
    /// `SettingsState.isSystemPackage()` does on its cache-miss path, then restore the original
    /// Settings caller before returning.
    fn is_system_package(&self, package_name: &str) -> Result<bool, String>;
}

/// Removal handle for one exact observer registration.
pub struct SettingsObserverRegistration {
    id: u64,
    active: Arc<AtomicBool>,
    authority: Weak<AuthorityLock>,
}

impl Drop for SettingsObserverRegistration {
    fn drop(&mut self) {
        // Suppress already-enqueued callbacks before attempting registry removal. A poisoned
        // authority must not turn dropping a registration into a retained callback source.
        self.active.store(false, Ordering::Release);
        if let Some(authority) = self.authority.upgrade() {
            match authority.lock() {
                Ok(mut authority) => {
                    authority.observers.observers.remove(&self.id);
                }
                Err(poisoned) => {
                    poisoned.into_inner().observers.observers.remove(&self.id);
                }
            }
        }
    }
}

/// Lifetime/death token for the one DeviceConfig monitor slot.
///
/// A Binder adapter drops this token on callback death. Replacement is generation-safe: dropping
/// an older registration cannot clear a newer monitor callback.
pub struct DeviceConfigMonitorRegistration {
    id: u64,
    active: Arc<AtomicBool>,
    authority: Weak<AuthorityLock>,
}

impl Drop for DeviceConfigMonitorRegistration {
    fn drop(&mut self) {
        self.active.store(false, Ordering::Release);
        let Some(authority) = self.authority.upgrade() else {
            return;
        };
        let mut authority = match authority.lock() {
            Ok(authority) => authority,
            Err(poisoned) => poisoned.into_inner(),
        };
        if authority
            .device_config_monitor
            .as_ref()
            .map_or(false, |monitor| monitor.id == self.id)
        {
            authority.device_config_monitor = None;
        }
    }
}

/// The one process-local SettingsProvider persistence authority used during D01-D03 construction.
///
/// Clones retain the same AOSP-style in-memory SettingsState, mutation lock, observer registry,
/// diagnostics, and file root. They do not create a second owner or a consumer-side boot cache.
#[derive(Clone)]
pub struct NativeSettingsProvider {
    user_system_root: PathBuf,
    write_binary_xml: bool,
    debuggable: bool,
    max_generation_backing_stores: u32,
    authority: Arc<AuthorityLock>,
}

impl NativeSettingsProvider {
    /// Opens `/data/system/users` and validates system-user System/Global/Secure/SSAID/Config.
    /// `max_supported_users` is the API-34 `UserManager.getMaxSupportedUsers()` construction fact
    /// used to size the one GenerationRegistry before any client receives generation tracking.
    /// Global/Secure migration markers must be present after the bootstrap owner completes.
    /// Other absent tables are initialized by SettingsState; corruption still uses the original
    /// fallback copy and unreached legacy primary-table upgrades remain owner-local failures.
    pub fn open_default(max_supported_users: u32) -> Result<Self, SettingsReadError> {
        let provider = Self::construct_default(max_supported_users)?;
        provider.require_default_migration_markers()?;
        provider.load_system_user_state()?;
        Ok(provider)
    }

    /// Constructs the Settings object without opening files or starting a HandlerThread.
    /// Its existing authority is populated only by the provider's onCreate path.
    pub fn construct_default(max_supported_users: u32) -> Result<Self, SettingsReadError> {
        Ok(Self {
            user_system_root: Path::new(DEFAULT_DATA_ROOT).join("system/users"),
            write_binary_xml: binary_xml_default()?,
            debuggable: debuggable_default()?,
            max_generation_backing_stores: generation_backing_store_limit(max_supported_users),
            authority: Arc::new(AuthorityLock::new(AuthorityState::default())),
        })
    }

    /// Runs migrateAllLegacySettingsIfNeeded after onCreate attaches handlers and caches packages.
    /// Existing state is loaded later by the per-user SSAID synchronization path.
    pub fn initialize_default_with_bootstrap(
        &self, bootstrap: &dyn SettingsStateBootstrapAuthority,
    ) -> Result<(), SettingsReadError> {
        if lock_authority(&self.authority)?.lifecycle != ProviderLifecycle::HandlersAttached {
            return Err(SettingsReadError::ProviderUnavailable);
        }
        bootstrap.prepare_user_settings_state(Path::new(DEFAULT_DATA_ROOT), 0, true)
            .map_err(SettingsReadError::Bootstrap)?;
        Ok(())
    }

    fn require_default_migration_markers(&self) -> Result<(), SettingsReadError> {
        self.require_legacy_database_migrated(0, true)?;
        for path in [self.global_file(), self.secure_file(0)] {
            if !atomic_file_exists(&path).map_err(|source| SettingsReadError::Io {
                operation: "migration marker exists", path: path.clone(), source,
            })? {
                return Err(SettingsReadError::SettingsBootstrapRequired { path });
            }
        }
        Ok(())
    }

    fn load_system_user_state(&self) -> Result<(), SettingsReadError> {
        let mut authority = lock_authority(&self.authority)?;
        if !authority.documents.is_empty() {
            return Err(SettingsReadError::ProviderUnavailable);
        }
        for path in [
            self.config_file(), self.global_file(), self.secure_file(0),
            self.system_file(0), self.ssaid_file(0),
        ] {
            let state = self.read_state_from_disk(&path)?;
            authority.documents.insert(path, state);
        }
        Ok(())
    }

    /// Opens already-migrated SettingsState files below `<data_root>/system/users`.
    pub fn open_for_data_root(data_root: impl AsRef<Path>) -> Result<Self, SettingsReadError> {
        Self::open_for_data_root_with_configuration(
            data_root,
            binary_xml_default()?,
            debuggable_default()?,
            1,
        )
    }

    #[cfg(test)]
    fn open_for_data_root_with_encoding(
        data_root: impl AsRef<Path>,
        write_binary_xml: bool,
    ) -> Result<Self, SettingsReadError> {
        Self::open_for_data_root_with_configuration(
            data_root,
            write_binary_xml,
            debuggable_default()?,
            1,
        )
    }

    fn open_for_data_root_with_configuration(
        data_root: impl AsRef<Path>,
        write_binary_xml: bool,
        debuggable: bool,
        max_supported_users: u32,
    ) -> Result<Self, SettingsReadError> {
        let provider = Self {
            user_system_root: data_root.as_ref().join("system/users"),
            write_binary_xml,
            debuggable,
            max_generation_backing_stores: generation_backing_store_limit(max_supported_users),
            authority: Arc::new(AuthorityLock::new(AuthorityState::default())),
        };
        provider.require_legacy_database_migrated(0, true)?;
        provider.load_system_user_state()?;
        Ok(provider)
    }

    /// Returns API-34 `Build.IS_DEBUGGABLE` captured for this SettingsProvider process.
    pub fn is_debuggable(&self) -> bool {
        self.debuggable
    }

    /// Attaches the two existing API-34 `SettingsProvider.onCreate()` Handler positions.
    ///
    /// `persistence_handler` is backed by SettingsProvider's background-priority HandlerThread and
    /// owns delayed `SettingsState` writes. `notification_handler` is backed by the application
    /// main Looper used by `SettingsRegistry.MyHandler` for URI observers and Backup notifications.
    /// No thread or Looper is created here. Attachment is single-shot and precedes publication.
    pub fn attach_provider_handlers(
        &self,
        persistence_handler: Handler,
        notification_handler: Handler,
    ) -> Result<(), SettingsReadError> {
        let dispatcher: Arc<dyn TypedEventDispatcher<SettingsNotificationTask>> =
            Arc::new(|task: SettingsNotificationTask| task());
        let scheduler: Arc<dyn SettingsNotificationScheduler> =
            Arc::new(HandlerSettingsNotificationScheduler {
                tasks: notification_handler
                    .create_handler(false, false)
                    .typed::<SettingsNotificationTask>(dispatcher),
            });
        self.attach_provider_schedulers(persistence_handler, scheduler)
    }

    /// Attaches SettingsProvider's existing persistence HandlerThread and an injected view of the
    /// already-existing application main Handler.
    ///
    /// This is the image-safe equivalent of [`Self::attach_provider_handlers`]. It preserves the
    /// original two queue positions while avoiding a Rust object or Looper-global crossing the DSO
    /// boundary. The scheduler must enqueue and must not run tasks inline.
    pub fn attach_provider_schedulers(
        &self,
        persistence_handler: Handler,
        notification_scheduler: Arc<dyn SettingsNotificationScheduler>,
    ) -> Result<(), SettingsReadError> {
        let weak_authority = Arc::downgrade(&self.authority);
        let write_binary_xml = self.write_binary_xml;
        let dispatcher: Arc<dyn TypedEventDispatcher<SettingsProviderEvent>> =
            Arc::new(move |event| {
                dispatch_provider_event(&weak_authority, write_binary_xml, event)
            });
        let persistence = persistence_handler
            .create_handler(false, false)
            .typed::<SettingsProviderEvent>(dispatcher);
        let notifications = NotificationQueue {
            scheduler: notification_scheduler,
            authority: Arc::downgrade(&self.authority),
            write_binary_xml,
        };
        let mut authority = lock_authority(&self.authority)?;
        if authority.lifecycle != ProviderLifecycle::Constructed
            || authority.persistence_handler.is_some()
            || authority.notification_handler.is_some()
        {
            return Err(SettingsReadError::HandlerQueue {
                operation: "duplicate provider Handler attachment",
                detail: "SettingsProvider Handlers were already attached or published".to_owned(),
            });
        }
        authority.persistence_handler = Some(persistence);
        authority.notification_handler = Some(notifications);
        authority.lifecycle = ProviderLifecycle::HandlersAttached;
        Ok(())
    }

    #[cfg(test)]
    fn attach_provider_handler(&self, handler: Handler) -> Result<(), SettingsReadError> {
        self.attach_provider_handlers(handler.clone(), handler)
    }

    /// Makes the initialized provider callable before ServiceManager exposes its raw Binders.
    /// API-34 onCreate finishes registry initialization before addService; it does not wait for
    /// ActivityThread's later publishContentProviders acknowledgement to serve those Binders.
    /// The caller must have completed the real registry startup on this same authority.
    pub fn complete_provider_initialization(&self, endpoint_id: u64) -> Result<(), SettingsReadError> {
        if endpoint_id == 0 {
            return Err(SettingsReadError::ProviderUnavailable);
        }
        let mut authority = lock_authority(&self.authority)?;
        if authority.lifecycle != ProviderLifecycle::HandlersAttached {
            return Err(SettingsReadError::ProviderUnavailable);
        }
        require_handler(&authority)?;
        authority.lifecycle = ProviderLifecycle::Initialized(endpoint_id);
        Ok(())
    }

    /// Completes the one real ContentProvider/Binder publication handoff and releases D02's live
    /// projections. `endpoint_id` is the nonzero identity of the exact local provider endpoint
    /// installed in AMS; this method must be called only after `SettingsProvider.onCreate()` has
    /// also published its real `settings` and `device_config` Binder objects.
    pub fn complete_provider_publication(
        &self,
        endpoint_id: u64,
    ) -> Result<NativeSettingsProviderPublishedProjections, SettingsReadError> {
        if endpoint_id == 0 {
            return Err(SettingsReadError::ProviderUnavailable);
        }
        let mut authority = lock_authority(&self.authority)?;
        if authority.lifecycle != ProviderLifecycle::Initialized(endpoint_id) {
            return Err(SettingsReadError::ProviderUnavailable);
        }
        authority.lifecycle = ProviderLifecycle::Published(endpoint_id);
        drop(authority);
        Ok(NativeSettingsProviderPublishedProjections {
            role_legacy_secure_settings: NativeRoleLegacySecureSettingsProjection {
                authority: self.clone(),
            },
            package_domain_verification_timeout: NativePackageDomainVerificationTimeoutProjection {
                authority: self.clone(),
            },
            package_installer_install_volume:
                NativePackageInstallerInstallVolumeSettingsProjection {
                    authority: self.clone(),
                    endpoint_id,
                },
            storage_low_full_reserve: NativeStorageLowFullReserveSettingsProjection {
                authority: self.clone(),
                endpoint_id,
            },
        })
    }

    /// Marks the exact provider publication dead before AMS removes its provider record.
    /// A mismatched or repeated endpoint id is rejected and cannot invalidate a newer process.
    pub fn detach_provider_publication(&self, endpoint_id: u64) -> Result<(), SettingsReadError> {
        let mut authority = lock_authority(&self.authority)?;
        match authority.lifecycle {
            ProviderLifecycle::Initialized(current) | ProviderLifecycle::Published(current)
                if current == endpoint_id => {
                authority.lifecycle = ProviderLifecycle::Detached;
                Ok(())
            }
            _ => Err(SettingsReadError::ProviderUnavailable),
        }
    }

    /// Verifies that this exact local provider endpoint completed ActivityThread/AMS
    /// publication.
    ///
    /// This is an acknowledgement check for post-publication handoffs, not the call-availability
    /// gate. Raw services are already callable during onCreate before this acknowledgement.
    pub fn require_published_provider_endpoint(
        &self,
        endpoint_id: u64,
    ) -> Result<(), SettingsReadError> {
        if endpoint_id == 0 {
            return Err(SettingsReadError::ProviderUnavailable);
        }
        let authority = lock_authority(&self.authority)?;
        match authority.lifecycle {
            ProviderLifecycle::Published(current) if current == endpoint_id => Ok(()),
            _ => Err(SettingsReadError::ProviderUnavailable),
        }
    }

    /// Checks readiness of the exact initialized endpoint, independently of its later AMS ack.
    /// Factory-time transports, mismatched endpoints and detached providers remain unavailable.
    pub fn require_initialized_provider_endpoint(
        &self, endpoint_id: u64,
    ) -> Result<(), SettingsReadError> {
        if endpoint_id == 0 { return Err(SettingsReadError::ProviderUnavailable); }
        let authority = lock_authority(&self.authority)?;
        match authority.lifecycle {
            ProviderLifecycle::Initialized(current) | ProviderLifecycle::Published(current)
                if current == endpoint_id => Ok(()),
            _ => Err(SettingsReadError::ProviderUnavailable),
        }
    }

    /// Live raw `Settings.Global` read retaining absent versus present-null.
    pub fn global_read(&self, name: &str) -> Result<SettingValue, SettingsReadError> {
        let mut authority = lock_authority(&self.authority)?;
        self.read_value_locked(&mut authority, &self.global_file(), name)
    }

    /// Live `Settings.Global.getString()` projection.
    pub fn global_get_string(&self, name: &str) -> Result<Option<String>, SettingsReadError> {
        self.global_read(name)
            .map(SettingValue::into_nullable_string)
    }

    /// Live raw `Settings.Secure.getStringForUser()` source retaining record presence.
    pub fn secure_read_for_user(
        &self,
        user_id: i32,
        name: &str,
    ) -> Result<SettingValue, SettingsReadError> {
        let user_id = concrete_user_id(user_id)?;
        let mut authority = lock_authority(&self.authority)?;
        self.read_value_locked(&mut authority, &self.secure_file(user_id), name)
    }

    /// Live `Settings.Secure.getStringForUser()` projection used by owner adapters.
    pub fn secure_get_string_for_user(
        &self,
        user_id: i32,
        name: &str,
    ) -> Result<Option<String>, SettingsReadError> {
        self.secure_read_for_user(user_id, name)
            .map(SettingValue::into_nullable_string)
    }

    /// API-34 `Settings.Secure.putStringForUser()` owner mutation.
    ///
    /// The system-server caller is recorded as package `android`. Existing metadata follows
    /// `SettingsState.Setting.update`: effective updates allocate a new id, system writes update
    /// the canonical default, clear the tag, and apply preserve-in-restore rules. `None` creates
    /// or updates a present-null record; it never deletes the setting. The complete document is
    /// published in memory before this call returns. Ordinary keys enqueue their Secure notify
    /// immediately and SettingsState persistence after 200 ms on the attached Handler;
    /// `USER_SETUP_COMPLETE` synchronously persists its snapshot before notification because it
    /// is API-34's sole critical Secure setting.
    pub fn secure_put_string_for_user(
        &self,
        user_id: i32,
        name: &str,
        value: Option<&str>,
    ) -> Result<bool, SettingsReadError> {
        let concrete_user = concrete_user_id(user_id)?;
        let path = self.secure_file(concrete_user);
        let change = SettingsChange::Secure {
            name: name.to_owned(),
            user_id,
        };
        let mut authority = lock_authority(&self.authority)?;
        require_handler(&authority)?;
        let (changed, was_unset_nonpredefined) = {
            let state = self.document_locked(&mut authority, &path)?;
            let was_unset = !settings_tables::setting_predefined(SettingsTable::Secure, name)
                && state.document.setting(name).is_none();
            (state.put_string_from_system(name, value), was_unset)
        };
        if !changed {
            // NameValueCache reports a successful provider call even when SettingsState found no
            // effective mutation, and SettingsProvider emits no notification in that case.
            return Ok(true);
        }

        schedule_write_if_needed_locked(&mut authority, &path, uptime_millis())?;

        if name == USER_SETUP_COMPLETE {
            cancel_scheduled_persist_locked(&mut authority, &path);
            let (snapshot, write_lock) = {
                let state = authority
                    .documents
                    .get_mut(&path)
                    .expect("loaded SettingsState disappeared under authority lock");
                state.dirty = false;
                state.write_scheduled = false;
                (state.document.clone(), state.write_lock.clone())
            };
            let persist_result = match write_lock.lock() {
                Ok(_write) => self.persist_state_unlocked(&path, &snapshot),
                Err(_) => Err(SettingsReadError::PersistenceLockPoisoned { path: path.clone() }),
            };
            if persist_result.is_ok() {
                authority
                    .documents
                    .get_mut(&path)
                    .expect("persisted Secure SettingsState disappeared under authority lock")
                    .add_historical_operation(HISTORICAL_OPERATION_PERSIST, None);
            }
            if let Err(error) = persist_result {
                // `doWriteState` has already cleared dirty/scheduled with its snapshot. API-34
                // records AtomicFile failure but does not restore either flag or retry.
                authority
                    .persistence_failures
                    .push(SettingsPersistenceFailure {
                        path,
                        detail: error.to_string(),
                    });
                // SettingsRegistry still reaches notifyForSettingsChange after persistSyncLocked:
                // surface the native authority failure only after preserving that observable cut.
                settings_tables::increment_setting_generation(
                    &mut authority, SettingsTable::Secure, concrete_user, name)?;
                let _ = enqueue_notification_locked(&authority, change);
                if was_unset_nonpredefined {
                    authority.generation_registry.increment_generation_for_unset(
                        settings_tables::generation_key(SettingsTable::Secure, concrete_user))
                        .map_err(SettingsReadError::Generation)?;
                }
                return Err(error);
            }
        }
        settings_tables::increment_setting_generation(
            &mut authority, SettingsTable::Secure, concrete_user, name)?;
        enqueue_notification_locked(&authority, change)?;
        if was_unset_nonpredefined {
            authority.generation_registry.increment_generation_for_unset(
                settings_tables::generation_key(SettingsTable::Secure, concrete_user))
                .map_err(SettingsReadError::Generation)?;
        }
        Ok(true)
    }

    /// Resets the system-user Global SettingsState after the ContentProvider has enforced the
    /// original caller's permission, mode and incoming-user policy.
    pub fn reset_global_settings_for_system_user<P: DeviceConfigSystemPackageAuthority + ?Sized>(
        &self,
        mode: SettingsResetMode,
        calling_package: &str,
        tag: Option<&str>,
        packages: &P,
    ) -> Result<usize, SettingsReadError> {
        self.reset_settings_document(
            self.global_file(),
            None,
            mode,
            calling_package,
            tag,
            packages,
        )
    }

    /// Resets one concrete user's Secure SettingsState through the same persistence and observer
    /// authority used by ordinary Secure reads and writes.
    pub fn reset_secure_settings_for_user<P: DeviceConfigSystemPackageAuthority + ?Sized>(
        &self,
        user_id: i32,
        mode: SettingsResetMode,
        calling_package: &str,
        tag: Option<&str>,
        packages: &P,
    ) -> Result<usize, SettingsReadError> {
        let concrete_user = concrete_user_id(user_id)?;
        self.reset_settings_document(
            self.secure_file(concrete_user),
            Some(user_id),
            mode,
            calling_package,
            tag,
            packages,
        )
    }

    fn reset_settings_document<P: DeviceConfigSystemPackageAuthority + ?Sized>(
        &self,
        path: PathBuf,
        secure_user_id: Option<i32>,
        mode: SettingsResetMode,
        calling_package: &str,
        tag: Option<&str>,
        packages: &P,
    ) -> Result<usize, SettingsReadError> {
        validate_device_config_calling_package(calling_package)?;
        let (changed_count, global_publications) = {
            let mut authority = lock_authority(&self.authority)?;
            require_handler(&authority)?;
            let records = self
                .document_locked(&mut authority, &path)?
                .document
                .settings
                .iter()
                .filter(|setting| setting.name != SECURE_FRP_MODE)
                .cloned()
                .collect::<Vec<_>>();
            // Existing reset projection pre-resolves Package facts; original per-setting
            // failure/notification ordering remains a separate unverified boundary.
            let records = records.into_iter().map(|record| {
                let is_system = match mode {
                    SettingsResetMode::UntrustedDefaults | SettingsResetMode::UntrustedChanges =>
                        packages.is_system_package(&record.package_name)
                            .map_err(|detail| SettingsReadError::DeviceConfigDependency {
                                operation: "system-package classification for Settings reset", detail,
                            })?,
                    _ => false,
                };
                Ok((record, is_system))
            }).collect::<Result<Vec<_>, SettingsReadError>>()?;
            let requested_tag = tag.map(JavaString::from_rust);
            let mut changed_count = 0;
            let mut global_publications = Vec::new();
            for (record, is_system) in records {
                let applies = match mode {
                    SettingsResetMode::PackageDefaults => {
                        record.package_name == calling_package
                            && requested_tag
                                .as_ref()
                                .map_or(true, |tag| record.tag.as_ref() == Some(tag))
                    }
                    SettingsResetMode::UntrustedDefaults | SettingsResetMode::UntrustedChanges => {
                        !is_system
                    }
                    SettingsResetMode::TrustedDefaults => true,
                };
                if !applies {
                    continue;
                }
                let changed = {
                    let state = self.document_locked(&mut authority, &path)?;
                    match mode {
                        SettingsResetMode::PackageDefaults
                        | SettingsResetMode::UntrustedDefaults => state.reset_setting(&record.name),
                        SettingsResetMode::UntrustedChanges
                        | SettingsResetMode::TrustedDefaults => {
                            if record.default_from_system {
                                state.reset_setting(&record.name)
                            } else {
                                state.delete_setting(&record.name)
                            }
                        }
                    }
                };
                if !changed {
                    continue;
                }
                changed_count += 1;
                schedule_write_if_needed_locked(&mut authority, &path, uptime_millis())?;
                let (table, owner_user) = match secure_user_id {
                    Some(user) => (SettingsTable::Secure, concrete_user_id(user)?),
                    None => (SettingsTable::Global, 0),
                };
                settings_tables::increment_setting_generation(
                    &mut authority, table, owner_user, &record.name)?;
                let change = match secure_user_id {
                    Some(user_id) => SettingsChange::Secure {
                        name: record.name.clone(),
                        user_id,
                    },
                    None => SettingsChange::Global {
                        name: record.name.clone(),
                    },
                };
                if secure_user_id.is_some() {
                    enqueue_notification_locked(&authority, change)?;
                } else {
                    let deliveries = matching_deliveries(&authority.observers, &change);
                    global_publications.push((change, deliveries));
                }

                // `resetSettingsLocked` invokes `persistSyncLocked` after each changed setting.
                cancel_scheduled_persist_locked(&mut authority, &path);
                let (snapshot, write_lock) = {
                    let state = authority
                        .documents
                        .get_mut(&path)
                        .expect("loaded SettingsState disappeared during reset");
                    state.dirty = false;
                    state.write_scheduled = false;
                    (state.document.clone(), state.write_lock.clone())
                };
                let persist_result = match write_lock.lock() {
                    Ok(_write) => self.persist_state_unlocked(&path, &snapshot),
                    Err(_) => {
                        Err(SettingsReadError::PersistenceLockPoisoned { path: path.clone() })
                    }
                };
                if persist_result.is_ok() {
                    authority
                        .documents
                        .get_mut(&path)
                        .expect("persisted SettingsState disappeared during reset")
                        .add_historical_operation(HISTORICAL_OPERATION_PERSIST, None);
                }
                if let Err(error) = persist_result {
                    authority
                        .persistence_failures
                        .push(SettingsPersistenceFailure {
                            path: path.clone(),
                            detail: error.to_string(),
                        });
                }
            }
            (changed_count, global_publications)
        };

        let _identity = BinderCallingIdentity::clear();
        let mut failures = Vec::new();
        for (change, deliveries) in global_publications {
            failures.extend(dispatch_deliveries(deliveries, change));
        }
        record_dispatch_failures(&self.authority, failures);
        Ok(changed_count)
    }

    /// Live raw `Settings.Config` read for one DeviceConfig property.
    pub fn device_config_read(
        &self,
        namespace: &str,
        name: &str,
    ) -> Result<SettingValue, SettingsReadError> {
        self.device_config_read_snapshot(namespace, name)
            .map(DeviceConfigValueSnapshot::into_value)
    }

    /// Atomically reads one live Config value and the generation of its `namespace/` prefix.
    ///
    /// Consumers that need a current decision should call this for that decision instead of
    /// retaining another flag cache. A generation is comparable only while this authority
    /// instance remains alive; Binder clients discard their proxy on owner death and reacquire
    /// the restarted authority before another read.
    pub fn device_config_read_snapshot(
        &self,
        namespace: &str,
        name: &str,
    ) -> Result<DeviceConfigValueSnapshot, SettingsReadError> {
        let mut authority = lock_authority(&self.authority)?;
        let value = self.read_value_locked(
            &mut authority,
            &self.config_file(),
            &config_name(namespace, name),
        )?;
        let generation = *authority
            .device_config_generations
            .entry(namespace.to_owned())
            .or_insert(0);
        Ok(DeviceConfigValueSnapshot { generation, value })
    }

    /// Live `DeviceConfig.getString(namespace, name, null)` projection.
    pub fn device_config_get_string(
        &self,
        namespace: &str,
        name: &str,
    ) -> Result<Option<String>, SettingsReadError> {
        self.device_config_read(namespace, name)
            .map(SettingValue::into_nullable_string)
    }

    /// `DeviceConfig.getLong`: only absent/null/malformed values use the caller-owned default.
    /// Persistence, recovery, locking, and UTF-16 failures remain errors.
    pub fn device_config_get_long(
        &self,
        namespace: &str,
        name: &str,
        default_value: i64,
    ) -> Result<i64, SettingsReadError> {
        Ok(self
            .device_config_get_string(namespace, name)?
            .and_then(|value| value.parse::<i64>().ok())
            .unwrap_or(default_value))
    }

    /// `DeviceConfig.getBoolean`, including false for every non-null value other than `true`.
    pub fn device_config_get_boolean(
        &self,
        namespace: &str,
        name: &str,
        default_value: bool,
    ) -> Result<bool, SettingsReadError> {
        Ok(match self.device_config_get_string(namespace, name)? {
            Some(value) => value.eq_ignore_ascii_case("true"),
            None => default_value,
        })
    }

    /// One atomic live namespace read matching `DeviceConfig.getProperties()`.
    ///
    /// An empty `names` slice returns every property in the namespace; otherwise only existing
    /// requested names are included.
    pub fn device_config_get_properties(
        &self,
        namespace: &str,
        names: &[&str],
    ) -> Result<DeviceConfigProperties, SettingsReadError> {
        let mut authority = lock_authority(&self.authority)?;
        self.device_config_get_properties_locked(&mut authority, namespace, names)
    }

    /// Returns every persisted Config entry using its composite `namespace/name` key.
    ///
    /// This is the API-34 `CALL_METHOD_LIST_CONFIG` source used by `device_config list` without a
    /// namespace. The returned map is sorted for deterministic shell output and is a transient
    /// call result, not another Settings authority.
    pub fn device_config_list_all(
        &self,
    ) -> Result<BTreeMap<String, Option<String>>, SettingsReadError> {
        let path = self.config_file();
        let mut authority = lock_authority(&self.authority)?;
        let document = &self.document_locked(&mut authority, &path)?.document;
        document
            .settings
            .iter()
            .map(|setting| Ok((setting.name.clone(), setting.value_to_rust(&path)?)))
            .collect()
    }

    /// API-34 `Settings.Config.putString` owner mutation after the ContentProvider boundary has
    /// enforced write permission and resolved the real calling package.
    ///
    /// The value, namespace generation, changed-key observer payload, and delayed atomic write are
    /// published from one authority cut. `Ok(false)` is an effective no-op, matching
    /// `SettingsState.insertSettingLocked`'s no-notification path.
    pub fn device_config_put_string(
        &self,
        namespace: &str,
        name: &str,
        value: Option<&str>,
        make_default: bool,
        calling_package: &str,
    ) -> Result<bool, SettingsReadError> {
        validate_device_config_mutation(namespace, name, calling_package)?;
        let path = self.config_file();
        let composite_name = config_name(namespace, name);
        let (change, deliveries) = {
            let mut authority = lock_authority(&self.authority)?;
            require_handler(&authority)?;
            let changed = self
                .document_locked(&mut authority, &path)?
                .put_string_from_non_system_package(
                    &composite_name,
                    value,
                    make_default,
                    calling_package,
                );
            if !changed {
                return Ok(false);
            }
            schedule_write_if_needed_locked(&mut authority, &path, uptime_millis())?;
            device_config_change_locked(self, &mut authority, namespace, &[name])?
        };
        let failures = dispatch_device_config_change(change, deliveries);
        record_dispatch_failures(&self.authority, failures);
        Ok(true)
    }

    /// API-34 `Settings.Config.deleteString` owner mutation after write authorization.
    pub fn device_config_delete_string(
        &self,
        namespace: &str,
        name: &str,
        calling_package: &str,
    ) -> Result<bool, SettingsReadError> {
        validate_device_config_mutation(namespace, name, calling_package)?;
        let path = self.config_file();
        let composite_name = config_name(namespace, name);
        let (change, deliveries) = {
            let mut authority = lock_authority(&self.authority)?;
            require_handler(&authority)?;
            let changed = self
                .document_locked(&mut authority, &path)?
                .delete_setting(&composite_name);
            if !changed {
                return Ok(false);
            }
            schedule_write_if_needed_locked(&mut authority, &path, uptime_millis())?;
            device_config_change_locked(self, &mut authority, namespace, &[name])?
        };
        let failures = dispatch_device_config_change(change, deliveries);
        record_dispatch_failures(&self.authority, failures);
        Ok(true)
    }

    /// API-34 Config reset mutation used by the real ContentProvider and legacy shell service.
    ///
    /// Package classification is queried from Package's shared authority while holding the same
    /// Settings cut used for the reset, matching SettingsProvider's cached-system-package check
    /// without retaining a second package snapshot. Root resets ban the pre-reset namespace
    /// configuration for RescueParty; shell resets deliberately do not. Effective changes publish
    /// one generation/observer event per key, as `SettingsRegistry.resetSettingsLocked` does.
    /// Returns the changed composite names and their notification generations in reset order.
    pub fn device_config_reset<P: DeviceConfigSystemPackageAuthority + ?Sized>(
        &self,
        mode: DeviceConfigResetMode,
        namespace: Option<&str>,
        calling_uid: u32,
        packages: &P,
    ) -> Result<Vec<(String, u64)>, SettingsReadError> {
        if let Some(namespace) = namespace {
            validate_device_config_namespace(namespace)?;
        }
        let path = self.config_file();
        let prefix = namespace.map(|namespace| format!("{namespace}/"));
        let publications = {
            let mut authority = lock_authority(&self.authority)?;
            require_handler(&authority)?;
            let records = self
                .document_locked(&mut authority, &path)?
                .document
                .settings
                .iter()
                .filter(|setting| {
                    prefix
                        .as_deref()
                        .map_or(true, |prefix| setting.name.starts_with(prefix))
                })
                .cloned()
                .collect::<Vec<_>>();
            // Complete every fallible Package classification before changing Settings state.
            // This preserves fail-closed dependency behavior without creating a partial native
            // reset path that cannot occur with API-34's pre-populated system-package set.
            let records = records
                .into_iter()
                .map(|record| {
                    let is_system = if mode == DeviceConfigResetMode::TrustedDefaults {
                        false
                    } else {
                        packages
                            .is_system_package(&record.package_name)
                            .map_err(|detail| SettingsReadError::DeviceConfigDependency {
                                operation: "system-package classification",
                                detail,
                            })?
                    };
                    Ok((record, is_system))
                })
                .collect::<Result<Vec<_>, SettingsReadError>>()?;

            if calling_uid % PER_USER_RANGE != SHELL_APP_ID {
                self.document_locked(&mut authority, &path)?
                    .document
                    .ban_current_configurations(prefix.as_deref());
            }

            let mut publications = Vec::new();
            for (record, is_system) in records {
                let composite_name = record.name;
                let did_change = {
                    let state = self.document_locked(&mut authority, &path)?;
                    match mode {
                        DeviceConfigResetMode::UntrustedDefaults if !is_system => {
                            state.reset_setting(&composite_name)
                        }
                        DeviceConfigResetMode::UntrustedChanges if !is_system => {
                            if record.default_from_system {
                                state.reset_setting(&composite_name)
                            } else {
                                state.delete_setting(&composite_name)
                            }
                        }
                        DeviceConfigResetMode::TrustedDefaults => {
                            if record.default_from_system {
                                state.reset_setting(&composite_name)
                            } else {
                                state.delete_setting(&composite_name)
                            }
                        }
                        _ => false,
                    }
                };
                if !did_change {
                    continue;
                }

                schedule_write_if_needed_locked(&mut authority, &path, uptime_millis())?;
                let (namespace, name) = split_config_name(&composite_name);
                let notification = device_config_change_locked(
                    self,
                    &mut authority,
                    namespace,
                    &[name],
                )?;
                let generation = authority.device_config_generations[namespace];
                publications.push((composite_name, generation, notification));
                cancel_scheduled_persist_locked(&mut authority, &path);
                let (snapshot, write_lock) = {
                    let state = authority
                        .documents
                        .get_mut(&path)
                        .expect("loaded Config SettingsState disappeared under authority lock");
                    state.dirty = false;
                    state.write_scheduled = false;
                    (state.document.clone(), state.write_lock.clone())
                };
                let persist_result = match write_lock.lock() {
                    Ok(_write) => self.persist_state_unlocked(&path, &snapshot),
                    Err(_) => {
                        Err(SettingsReadError::PersistenceLockPoisoned { path: path.clone() })
                    }
                };
                if persist_result.is_ok() {
                    authority
                        .documents
                        .get_mut(&path)
                        .expect("persisted Config SettingsState disappeared during reset")
                        .add_historical_operation(HISTORICAL_OPERATION_PERSIST, None);
                }
                if let Err(error) = persist_result {
                    // `SettingsState.doWriteState()` restores AtomicFile's backup and logs the
                    // failure, but `persistSyncLocked()` does not fail the provider transaction.
                    authority
                        .persistence_failures
                        .push(SettingsPersistenceFailure {
                            path: path.clone(),
                            detail: error.to_string(),
                        });
                }
            }
            publications
        };

        let mut failures = Vec::new();
        let mut changed_keys = Vec::with_capacity(publications.len());
        for (name, generation, (change, deliveries)) in publications {
            failures.extend(dispatch_device_config_change(change, deliveries));
            changed_keys.push((name, generation));
        }
        record_dispatch_failures(&self.authority, failures);
        Ok(changed_keys)
    }

    /// API-34 `Settings.Config.setStrings` complete-namespace replacement.
    ///
    /// Keys are unprefixed and are atomically mapped to `namespace/key`. RescueParty's persisted
    /// banned hash and the persistent DeviceConfig sync-disable setting remain in the shared
    /// Settings authority; no consumer-side copy is created.
    pub fn device_config_set_all(
        &self,
        namespace: &str,
        values: &BTreeMap<String, Option<String>>,
        calling_package: &str,
    ) -> Result<DeviceConfigSetAllResult, SettingsReadError> {
        validate_device_config_namespace(namespace)?;
        validate_device_config_calling_package(calling_package)?;
        let _scope = self.authority.monitor.enter();
        for name in values.keys() {
            validate_device_config_name(name)?;
        }
        let path = self.config_file();
        let prefix = format!("{namespace}/");
        let composite_values = values
            .iter()
            .map(|(name, value)| {
                (
                    format!("{prefix}{name}"),
                    value
                        .as_deref()
                        .filter(|value| *value != NULL_VALUE_OLD_STYLE)
                        .map(JavaString::from_rust),
                )
            })
            .collect::<BTreeMap<_, _>>();

        let (publication, monitor_delivery) = {
            let mut authority = lock_authority(&self.authority)?;
            require_handler(&authority)?;
            if device_config_sync_disabled_locked(self, &mut authority)? {
                return Ok(DeviceConfigSetAllResult::Disabled);
            }
            let state = self.document_locked(&mut authority, &path)?;
            if state.document.is_banned_config(&prefix, &composite_values) {
                return Ok(DeviceConfigSetAllResult::Failure);
            }
            let unbanned = state.document.unban_all_if_namespace_was_banned(&prefix);
            let changed_names = state.set_namespace(&prefix, &composite_values, calling_package);
            if changed_names.is_empty() {
                if unbanned {
                    schedule_write_if_needed_locked(&mut authority, &path, uptime_millis())?;
                }
                (None, None)
            } else {
                schedule_write_if_needed_locked(&mut authority, &path, uptime_millis())?;
                let names = changed_names.iter().map(String::as_str).collect::<Vec<_>>();
                let publication =
                    device_config_change_locked(self, &mut authority, namespace, &names)?;
                let monitor = (!is_public_device_config_namespace(namespace))
                    .then(|| current_device_config_monitor(&authority))
                    .flatten();
                (Some(publication), monitor)
            }
        };
        let mut failures = Vec::new();
        // API-34 reports the monitor update before publishing Config ContentObserver/listener
        // notifications from `notifyForConfigSettingsChangeLocked`.
        failures.extend(dispatch_device_config_monitor(
            monitor_delivery,
            DeviceConfigMonitorEvent::NamespaceUpdated {
                namespace: namespace.to_owned(),
            },
        ).map_err(SettingsReadError::Original)?);
        if let Some((change, deliveries)) = publication {
            failures.extend(dispatch_device_config_change(change, deliveries));
        }
        record_dispatch_failures(&self.authority, failures);
        Ok(DeviceConfigSetAllResult::Success)
    }

    /// Updates SettingsProvider's API-34 DeviceConfig bulk-sync mode after the provider boundary
    /// has enforced `WRITE_DEVICE_CONFIG` or `READ_WRITE_SYNC_DISABLED_MODE_CONFIG`.
    pub fn device_config_set_sync_disabled_mode(
        &self,
        mode: DeviceConfigSyncDisabledMode,
    ) -> Result<(), SettingsReadError> {
        let path = self.global_file();
        let (changed, change, deliveries) = {
            let mut authority = lock_authority(&self.authority)?;
            require_handler(&authority)?;
            authority.device_config_sync_disabled_until_reboot =
                mode == DeviceConfigSyncDisabledMode::UntilReboot;
            let persistent_value = if mode == DeviceConfigSyncDisabledMode::Persistent {
                "1"
            } else {
                "0"
            };
            let changed = self
                .document_locked(&mut authority, &path)?
                .put_string_from_system(DEVICE_CONFIG_SYNC_DISABLED, Some(persistent_value));
            if changed {
                schedule_write_if_needed_locked(&mut authority, &path, uptime_millis())?;
            }
            let change = SettingsChange::Global {
                name: DEVICE_CONFIG_SYNC_DISABLED.to_owned(),
            };
            let deliveries = changed
                .then(|| matching_deliveries(&authority.observers, &change))
                .unwrap_or_default();
            (changed, change, deliveries)
        };
        if changed {
            let _identity = BinderCallingIdentity::clear();
            let failures = dispatch_deliveries(deliveries, change);
            record_dispatch_failures(&self.authority, failures);
        }
        Ok(())
    }

    /// Returns the current DeviceConfig bulk-sync mode from the same authority state.
    pub fn device_config_sync_disabled_mode(
        &self,
    ) -> Result<DeviceConfigSyncDisabledMode, SettingsReadError> {
        let mut authority = lock_authority(&self.authority)?;
        if authority.device_config_sync_disabled_until_reboot {
            return Ok(DeviceConfigSyncDisabledMode::UntilReboot);
        }
        if device_config_sync_disabled_locked(self, &mut authority)? {
            Ok(DeviceConfigSyncDisabledMode::Persistent)
        } else {
            Ok(DeviceConfigSyncDisabledMode::None)
        }
    }

    /// Replaces API-34's one process-wide DeviceConfig monitor callback.
    ///
    /// Permission and attribution are enforced by the ContentProvider boundary. The returned
    /// token is retained by that boundary and dropped on explicit unregister or callback death.
    pub fn register_device_config_monitor(
        &self,
        executor: Arc<dyn Executor>,
        callback: Arc<dyn DeviceConfigMonitorCallback>,
    ) -> Result<DeviceConfigMonitorRegistration, SettingsReadError> {
        let mut authority = lock_authority(&self.authority)?;
        let id = loop {
            authority.next_device_config_monitor_id =
                authority.next_device_config_monitor_id.wrapping_add(1);
            if authority.next_device_config_monitor_id != 0 {
                break authority.next_device_config_monitor_id;
            }
        };
        let active = Arc::new(AtomicBool::new(true));
        if let Some(previous) =
            authority
                .device_config_monitor
                .replace(RegisteredDeviceConfigMonitor {
                    id,
                    active: active.clone(),
                    endpoint: MonitorEndpoint::Injected { executor, callback },
                })
        {
            previous.active.store(false, Ordering::Release);
        }
        Ok(DeviceConfigMonitorRegistration {
            id,
            active,
            authority: Arc::downgrade(&self.authority),
        })
    }

    /// Actual SettingsProvider.setMonitorCallback: one original RemoteCallback strong field.
    /// No new executor, Binder identity clear, death registration or Drop-unregister token.
    #[cfg(target_os = "android")]
    pub fn set_device_config_monitor_callback(&self,
        callback: native_remote_callback_client::RemoteCallback) -> Result<(), SettingsReadError> {
        let old = {
            let mut authority = lock_authority(&self.authority)?;
            authority.next_device_config_monitor_id = authority.next_device_config_monitor_id.wrapping_add(1);
            let id = authority.next_device_config_monitor_id;
            let old = authority.device_config_monitor.replace(RegisteredDeviceConfigMonitor {
                id, active: Arc::new(AtomicBool::new(true)), endpoint: MonitorEndpoint::Remote(callback),
            });
            if let Some(old) = &old { old.active.store(false, Ordering::Release); }
            old
        };
        // Retire the old callback/source only after releasing the original lock/data borrow.
        drop(old);
        Ok(())
    }

    /// Clears the process-wide monitor slot, matching `clearMonitorCallback`.
    pub fn clear_device_config_monitor(&self) -> Result<(), SettingsReadError> {
        let old = {
            let mut authority = lock_authority(&self.authority)?;
            let old = authority.device_config_monitor.take();
            if let Some(old) = &old { old.active.store(false, Ordering::Release); }
            old
        };
        drop(old);
        Ok(())
    }

    /// Reports one successful `LIST_CONFIG` access after the caller package was resolved at the
    /// ContentProvider boundary. Public namespaces are intentionally silent.
    pub fn report_device_config_access(
        &self,
        calling_package: &str,
        namespace: &str,
    ) -> Result<(), SettingsReadError> {
        validate_device_config_calling_package(calling_package)?;
        if is_public_device_config_namespace(namespace) {
            return Ok(());
        }
        let _scope = self.authority.monitor.enter();
        let delivery = {
            let authority = lock_authority(&self.authority)?;
            current_device_config_monitor(&authority)
        };
        let failures = dispatch_device_config_monitor(
            delivery,
            DeviceConfigMonitorEvent::Access {
                calling_package: calling_package.to_owned(),
                namespace: namespace.to_owned(),
            },
        ).map_err(SettingsReadError::Original)?;
        record_dispatch_failures(&self.authority, failures);
        Ok(())
    }

    /// Registers the Global observer before taking its initial read on the same authority lock.
    pub fn observe_global_then_read(
        &self,
        name: &str,
        executor: Arc<dyn Executor>,
        listener: Arc<dyn SettingsChangeListener>,
    ) -> Result<(SettingsObserverRegistration, Option<String>), SettingsReadError> {
        let mut authority = lock_authority(&self.authority)?;
        let (id, active) =
            authority
                .observers
                .insert(ObserverKey::Global(name.to_owned()), executor, listener);
        let value = match self.read_value_locked(&mut authority, &self.global_file(), name) {
            Ok(value) => value.into_nullable_string(),
            Err(error) => {
                active.store(false, Ordering::Release);
                authority.observers.observers.remove(&id);
                return Err(error);
            }
        };
        drop(authority);
        Ok((self.registration(id, active), value))
    }

    /// Registers an API-34 Secure ContentObserver for exact names and `USER_ALL`.
    ///
    /// Taking the authority lock is the event cut: a same-authority write is either fully before
    /// this registration or publishes and snapshots this registration afterward. This method
    /// does not perform an initial read or synthesize an all-user replay.
    pub fn observe_secure_for_all_users(
        &self,
        names: &[&str],
        executor: Arc<dyn Executor>,
        listener: Arc<dyn SettingsChangeListener>,
    ) -> Result<SettingsObserverRegistration, SettingsReadError> {
        let mut authority = lock_authority(&self.authority)?;
        let names = names.iter().map(|name| (*name).to_owned()).collect();
        let (id, active) =
            authority
                .observers
                .insert(ObserverKey::SecureAllUsers(names), executor, listener);
        drop(authority);
        Ok(self.registration(id, active))
    }

    /// Registers one DeviceConfig namespace listener on the supplied existing executor.
    pub fn observe_device_config(
        &self,
        namespace: &str,
        executor: Arc<dyn Executor>,
        listener: Arc<dyn SettingsChangeListener>,
    ) -> Result<SettingsObserverRegistration, SettingsReadError> {
        validate_device_config_namespace(namespace)?;
        let mut authority = lock_authority(&self.authority)?;
        require_provider_initialized(&authority)?;
        let (id, active) = authority.observers.insert(
            ObserverKey::ConfigNamespace(namespace.to_owned()),
            executor,
            listener,
        );
        drop(authority);
        Ok(self.registration(id, active))
    }

    /// Registers a DeviceConfig namespace listener before its initial properties read.
    pub fn observe_device_config_then_read(
        &self,
        namespace: &str,
        names: &[&str],
        executor: Arc<dyn Executor>,
        listener: Arc<dyn SettingsChangeListener>,
    ) -> Result<(SettingsObserverRegistration, DeviceConfigProperties), SettingsReadError> {
        let mut authority = lock_authority(&self.authority)?;
        let (id, active) = authority.observers.insert(
            ObserverKey::ConfigNamespace(namespace.to_owned()),
            executor,
            listener,
        );
        let properties =
            match self.device_config_get_properties_locked(&mut authority, namespace, names) {
                Ok(properties) => properties,
                Err(error) => {
                    active.store(false, Ordering::Release);
                    authority.observers.observers.remove(&id);
                    return Err(error);
                }
            };
        drop(authority);
        Ok((self.registration(id, active), properties))
    }

    /// Synchronously notifies one Global change after clearing Binder identity, matching
    /// `notifySettingChangeForRunningUsers`; registered consumers still choose their Handler.
    pub fn notify_global_changed(
        &self,
        name: &str,
    ) -> Result<Vec<ObserverDispatchFailure>, SettingsReadError> {
        let change = SettingsChange::Global {
            name: name.to_owned(),
        };
        let authority = lock_authority(&self.authority)?;
        let deliveries = matching_deliveries(&authority.observers, &change);
        drop(authority);
        let _identity = BinderCallingIdentity::clear();
        Ok(dispatch_deliveries(deliveries, change))
    }

    /// Enqueues one already-published Secure mutation while retaining the original user id.
    ///
    /// Owner-local writes should use [`Self::secure_put_string_for_user`], which establishes the
    /// mutation/registration cut itself. This entry point is reserved for the later full provider
    /// transaction after it has published through this same authority.
    pub fn notify_secure_changed(
        &self,
        user_id: i32,
        name: &str,
    ) -> Result<Vec<ObserverDispatchFailure>, SettingsReadError> {
        concrete_user_id(user_id)?;
        let authority = lock_authority(&self.authority)?;
        enqueue_notification_locked(
            &authority,
            SettingsChange::Secure {
                name: name.to_owned(),
                user_id,
            },
        )?;
        Ok(Vec::new())
    }

    /// Synchronously dispatches Config namespace changes after clearing Binder identity, matching
    /// API-34 Global/Config notification topology and `DeviceConfig.handleChange()` payloads.
    ///
    /// `changed_names` is the exact URI suffix set. Deleted names remain present with null values
    /// in the callback even though the post-mutation namespace read no longer contains them.
    pub fn notify_device_config_changed(
        &self,
        namespace: &str,
        changed_names: &[&str],
    ) -> Result<Vec<ObserverDispatchFailure>, SettingsReadError> {
        let mut authority = lock_authority(&self.authority)?;
        let (change, deliveries) =
            device_config_change_locked(self, &mut authority, namespace, changed_names)?;
        drop(authority);
        Ok(dispatch_device_config_change(change, deliveries))
    }

    /// Drains visible executor-rejection diagnostics from published owner writes.
    pub fn take_observer_dispatch_failures(
        &self,
    ) -> Result<Vec<ObserverDispatchFailure>, SettingsReadError> {
        let mut authority = lock_authority(&self.authority)?;
        Ok(std::mem::take(&mut authority.dispatch_failures))
    }

    /// Drains asynchronous AtomicFile failures. API-34 clears dirty/scheduled with the snapshot
    /// and does not retry a failed write until a later effective mutation schedules a new one.
    pub fn take_persistence_failures(
        &self,
    ) -> Result<Vec<SettingsPersistenceFailure>, SettingsReadError> {
        let mut authority = lock_authority(&self.authority)?;
        Ok(std::mem::take(&mut authority.persistence_failures))
    }

    fn device_config_get_properties_locked(
        &self,
        authority: &mut AuthorityState,
        namespace: &str,
        names: &[&str],
    ) -> Result<DeviceConfigProperties, SettingsReadError> {
        let path = self.config_file();
        let generation = *authority
            .device_config_generations
            .entry(namespace.to_owned())
            .or_insert(0);
        let document = &self.document_locked(authority, &path)?.document;
        properties_from_document(document, &path, namespace, generation, names)
    }

    /// Original SettingsRegistry.getSettingsFile for this Provider's five system-user states.
    /// The APP schedule suffix consumes these actual owner-selected paths, not a second root.
    pub fn fallback_settings_files(&self) -> [PathBuf; 5] {
        [self.global_file(), self.system_file(0), self.secure_file(0),
            self.ssaid_file(0), self.config_file()]
    }

    fn global_file(&self) -> PathBuf {
        self.user_system_root.join("0").join(SETTINGS_FILE_GLOBAL)
    }

    fn config_file(&self) -> PathBuf {
        self.user_system_root.join("0").join(SETTINGS_FILE_CONFIG)
    }

    fn secure_file(&self, user_id: u32) -> PathBuf {
        self.user_system_root
            .join(user_id.to_string())
            .join(SETTINGS_FILE_SECURE)
    }

    fn system_file(&self, user_id: u32) -> PathBuf {
        self.user_system_root
            .join(user_id.to_string())
            .join(SETTINGS_FILE_SYSTEM)
    }

    fn ssaid_file(&self, user_id: u32) -> PathBuf {
        self.user_system_root
            .join(user_id.to_string())
            .join(SETTINGS_FILE_SSAID)
    }

    fn require_legacy_database_migrated(
        &self,
        user_id: u32,
        include_global: bool,
    ) -> Result<(), SettingsReadError> {
        let migration_marker = if include_global {
            self.global_file()
        } else {
            self.secure_file(user_id)
        };
        if atomic_file_exists(&migration_marker).map_err(|source| SettingsReadError::Io {
            operation: "migration marker exists", path: migration_marker.clone(), source,
        })? {
            return Ok(());
        }
        let data_root = self
            .user_system_root
            .parent()
            .and_then(Path::parent)
            .unwrap_or_else(|| Path::new(DEFAULT_DATA_ROOT));
        let mut candidates = vec![self
            .user_system_root
            .join(user_id.to_string())
            .join("settings.db")];
        if user_id == 0 {
            candidates.extend([
                data_root.join("user_de/0/com.android.providers.settings/databases/settings.db"),
                data_root.join("data/com.android.providers.settings/databases/settings.db"),
            ]);
        }
        if let Some(path) = candidates.into_iter().find(|path| path.exists()) {
            return Err(SettingsReadError::LegacyDatabaseMigrationRequired { path });
        }
        Ok(())
    }

    fn read_value_locked(
        &self,
        authority: &mut AuthorityState,
        path: &Path,
        name: &str,
    ) -> Result<SettingValue, SettingsReadError> {
        let document = &self.document_locked(authority, path)?.document;
        match document.setting(name) {
            Some(setting) => Ok(SettingValue::Present(setting.value_to_rust(path)?)),
            None => Ok(SettingValue::Absent),
        }
    }

    /// Reads one Global value only after the real provider Handler exists.
    ///
    /// SettingsProvider's `onCreate()` starts that Handler before it exposes the `settings` and
    /// `device_config` services. Requiring the same attachment prevents an unhosted recovery
    /// authority from serving a live cross-owner projection.
    fn read_published_global_value(&self, name: &str) -> Result<SettingValue, SettingsReadError> {
        let path = self.global_file();
        let mut authority = lock_authority(&self.authority)?;
        require_provider_published(&authority)?;
        let document = authority
            .documents
            .get_mut(&path)
            .ok_or(SettingsReadError::GlobalSettingsNotLoaded)?;
        match document.document.setting(name) {
            Some(setting) => Ok(SettingValue::Present(setting.value_to_rust(&path)?)),
            None => Ok(SettingValue::Absent),
        }
    }

    /// Atomically reads one Global value and its per-name generation for an exact published
    /// provider endpoint. Global is owned by system user zero; no caller-supplied user is accepted.
    fn read_published_global_value_snapshot(
        &self,
        endpoint_id: u64,
        name: &str,
    ) -> Result<(u64, SettingValue), SettingsReadError> {
        if endpoint_id == 0 {
            return Err(SettingsReadError::ProviderUnavailable);
        }
        settings_tables::validate_settings_name(name)?;
        let path = self.global_file();
        let mut authority = lock_authority(&self.authority)?;
        match authority.lifecycle {
            ProviderLifecycle::Published(current) if current == endpoint_id => {}
            _ => return Err(SettingsReadError::ProviderUnavailable),
        }
        require_handler(&authority)?;
        let generation =
            settings_tables::name_generation(&mut authority, SettingsTable::Global, 0, name);
        let document = authority
            .documents
            .get_mut(&path)
            .ok_or(SettingsReadError::GlobalSettingsNotLoaded)?;
        let value = match document.document.setting(name) {
            Some(setting) => SettingValue::Present(setting.value_to_rust(&path)?),
            None => SettingValue::Absent,
        };
        Ok((generation, value))
    }

    /// Reads one per-user Secure value from the state already loaded by the Settings user
    /// lifecycle.
    ///
    /// Unlike the generic owner read surface, this narrow cross-owner source never lazily opens a
    /// user file: user creation, restore/upgrade, unlock/start, stop, and removal remain on the
    /// existing SettingsProvider lifecycle paths. The caller gets an explicit failure rather
    /// than a fabricated absent setting while that state is unavailable.
    fn read_loaded_secure_value_for_user(
        &self,
        user_id: u32,
        name: &str,
    ) -> Result<SettingValue, SettingsReadError> {
        i32::try_from(user_id)
            .map_err(|_| SettingsReadError::InvalidProjectionUserId { user_id })?;
        let path = self.secure_file(user_id);
        let mut authority = lock_authority(&self.authority)?;
        require_provider_published(&authority)?;
        let document = authority
            .documents
            .get_mut(&path)
            .ok_or(SettingsReadError::UserSettingsNotLoaded { user_id })?;
        match document.document.setting(name) {
            Some(setting) => Ok(SettingValue::Present(setting.value_to_rust(&path)?)),
            None => Ok(SettingValue::Absent),
        }
    }

    fn document_locked<'a>(
        &self,
        authority: &'a mut AuthorityState,
        path: &Path,
    ) -> Result<&'a mut DocumentState, SettingsReadError> {
        if !authority.documents.contains_key(path) {
            let state = self.read_state_from_disk(path)?;
            authority.documents.insert(path.to_owned(), state);
        }
        Ok(authority
            .documents
            .get_mut(path)
            .expect("SettingsState was inserted while holding authority lock"))
    }

    fn read_state_from_disk(&self, path: &Path) -> Result<DocumentState, SettingsReadError> {
        let primary = match read_atomic_bytes(path) {
            Ok(Some(bytes)) => bytes,
            Ok(None) => {
                log_missing_settings_state(path);
                let mut state = DocumentState::new(SettingsDocument {
                    version: -1, // SettingsState.VERSION_UNDEFINED; not an executed upgrade.
                    ..SettingsDocument::new_current()
                }, self.debuggable);
                state.add_historical_operation(HISTORICAL_OPERATION_INITIALIZE, None);
                return Ok(state);
            }
            #[cfg(target_os = "android")]
            Err(source) if !native_atomic_file_sdk::is_io_error(&source) => {
                return Err(SettingsReadError::Original(native_atomic_file_sdk::into_callback_failure(source)));
            }
            #[cfg(target_os = "android")]
            Err(source) => {
                // Original parseStateFromXmlStreamLocked catches IOException and then tries
                // the fallback. An unchecked policy/Error failure must not take this branch.
                return self.read_fallback(path, source.to_string())
                    .map(|document| DocumentState::new(document, self.debuggable));
            }
            #[cfg(not(target_os = "android"))]
            Err(source) => {
                return Err(SettingsReadError::Io {
                    operation: "read",
                    path: path.to_owned(),
                    source,
                })
            }
        };
        match parse_settings_document(&primary) {
            Ok(state) if settings_state_version_is_accepted(path, state.version) => Ok(state),
            Ok(state) => Err(SettingsReadError::SettingsUpgradeRequired {
                path: path.to_owned(),
                found: state.version,
                required: CURRENT_SETTINGS_VERSION,
            }),
            Err(ParseFailure::Malformed(primary_error)) => self.read_fallback(path, primary_error),
            Err(ParseFailure::Original(error)) => Err(SettingsReadError::Original(error)),
        }.map(|document| DocumentState::new(document, self.debuggable))
    }

    fn read_fallback(
        &self,
        path: &Path,
        primary_error: String,
    ) -> Result<SettingsDocument, SettingsReadError> {
        let fallback_path = settings_fallback_file(path);
        let fallback = match read_atomic_bytes(&fallback_path) {
            Ok(Some(bytes)) => bytes,
            Ok(None) => {
                return Err(SettingsReadError::CorruptWithoutFallback {
                    path: path.to_owned(),
                    primary_error,
                    fallback_error: "fallback file is absent".to_owned(),
                })
            }
            Err(error) => {
                #[cfg(target_os = "android")]
                if !native_atomic_file_sdk::is_io_error(&error) {
                    return Err(SettingsReadError::Original(native_atomic_file_sdk::into_callback_failure(error)));
                }
                return Err(SettingsReadError::CorruptWithoutFallback {
                    path: path.to_owned(),
                    primary_error,
                    fallback_error: error.to_string(),
                })
            }
        };
        let state = parse_settings_document(&fallback).map_err(|failure| match failure {
            ParseFailure::Original(error) => SettingsReadError::Original(error),
            ParseFailure::Malformed(fallback_error) => SettingsReadError::CorruptFallback {
                path: path.to_owned(), primary_error, fallback_error,
            },
        })?;

        if !settings_state_version_is_accepted(path, state.version) {
            return Err(SettingsReadError::SettingsUpgradeRequired {
                path: fallback_path,
                found: state.version,
                required: CURRENT_SETTINGS_VERSION,
            });
        }

        // SettingsState treats restoration-copy failure as non-fatal after parsing the fallback.
        #[cfg(not(target_os = "android"))]
        let _ = fs::copy(&fallback_path, path);
        #[cfg(target_os = "android")]
        {
            let source = native_file_path_client::FilePath::from_native_path(&fallback_path)
                .map_err(|error| SettingsReadError::Original(native_atomic_file_sdk::into_callback_failure(error)))?;
            let target = native_file_path_client::FilePath::from_native_path(path)
                .map_err(|error| SettingsReadError::Original(native_atomic_file_sdk::into_callback_failure(error)))?;
            if let Err(original) = native_file_utils_sdk::copy_file(&source, &target) {
                if native_throwable_sdk::catch_membership(&original)
                    != Some(native_throwable_sdk::CatchMembership::IOException) {
                    return Err(SettingsReadError::Original(original));
                }
            }
        }
        Ok(state)
    }

    fn persist_state_unlocked(
        &self,
        path: &Path,
        document: &SettingsDocument,
    ) -> Result<(), SettingsReadError> {
        persist_state_file(path, document, self.write_binary_xml)
    }

    fn registration(&self, id: u64, active: Arc<AtomicBool>) -> SettingsObserverRegistration {
        SettingsObserverRegistration {
            id,
            active,
            authority: Arc::downgrade(&self.authority),
        }
    }
}

#[derive(Clone)]
enum SettingsProviderEvent {
    Persist(PathBuf),
    NotifySecure(SettingsChange),
}

struct DocumentState {
    document: SettingsDocument,
    historical_operations: Option<Vec<HistoricalOperation>>,
    next_historical_operation_index: usize,
    dirty: bool,
    write_scheduled: bool,
    first_unwritten_mutation_uptime_millis: u64,
    persist_token: ObjectToken,
    write_lock: Arc<Mutex<()>>,
}

impl DocumentState {
    fn new(document: SettingsDocument, debuggable: bool) -> Self {
        Self {
            document,
            historical_operations: debuggable.then(Vec::new),
            next_historical_operation_index: 0,
            dirty: false,
            write_scheduled: false,
            first_unwritten_mutation_uptime_millis: 0,
            persist_token: ObjectToken::new(),
            write_lock: Arc::new(Mutex::new(())),
        }
    }

    fn add_historical_operation(&mut self, operation: &'static str, setting: Option<&str>) {
        let Some(operations) = self.historical_operations.as_mut() else {
            return;
        };
        let entry = HistoricalOperation {
            timestamp_millis: current_time_millis(),
            operation,
            setting: setting.map(str::to_owned),
        };
        if self.next_historical_operation_index >= operations.len() {
            operations.push(entry);
        } else {
            operations[self.next_historical_operation_index] = entry;
        }
        self.next_historical_operation_index += 1;
        if self.next_historical_operation_index >= HISTORICAL_OPERATION_COUNT {
            self.next_historical_operation_index = 0;
        }
    }

    fn historical_operations_newest_first(&self) -> Vec<&HistoricalOperation> {
        let Some(operations) = self.historical_operations.as_ref() else {
            return Vec::new();
        };
        (0..operations.len())
            .map(|offset| {
                let index = (self.next_historical_operation_index + operations.len() - 1 - offset)
                    % operations.len();
                &operations[index]
            })
            .collect()
    }

    fn put_string_from_system(&mut self, name: &str, value: Option<&str>) -> bool {
        let changed = self.document.put_string_from_system(name, value);
        if changed {
            self.add_historical_operation(HISTORICAL_OPERATION_UPDATE, Some(name));
        }
        changed
    }

    fn put_string_from_non_system_package(
        &mut self,
        name: &str,
        value: Option<&str>,
        make_default: bool,
        package_name: &str,
    ) -> bool {
        let changed = self.document.put_string_from_non_system_package(
            name,
            value,
            make_default,
            package_name,
        );
        if changed {
            self.add_historical_operation(HISTORICAL_OPERATION_UPDATE, Some(name));
        }
        changed
    }

    fn put_provider_setting(
        &mut self,
        request: &SettingsWriteRequest<'_>,
    ) -> Result<bool, SettingsReadError> {
        let changed = self.document.put_provider_setting(request)?;
        if changed {
            self.add_historical_operation(HISTORICAL_OPERATION_UPDATE, Some(request.name));
        }
        Ok(changed)
    }

    fn delete_setting(&mut self, name: &str) -> bool {
        let changed = self.document.delete_setting(name);
        if changed {
            self.add_historical_operation(HISTORICAL_OPERATION_DELETE, Some(name));
        }
        changed
    }

    fn reset_setting(&mut self, name: &str) -> bool {
        let changed = self.document.reset_setting(name);
        if changed {
            self.add_historical_operation(HISTORICAL_OPERATION_RESET, Some(name));
        }
        changed
    }

    fn set_namespace(
        &mut self,
        prefix: &str,
        values: &BTreeMap<String, Option<JavaString>>,
        package_name: &str,
    ) -> Vec<String> {
        let (changed_names, operations) = self.document.set_namespace(prefix, values, package_name);
        for (operation, name) in operations {
            self.add_historical_operation(operation, Some(&name));
        }
        changed_names
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct HistoricalOperation {
    timestamp_millis: i64,
    operation: &'static str,
    setting: Option<String>,
}

fn require_handler(authority: &AuthorityState) -> Result<(), SettingsReadError> {
    if authority.persistence_handler.is_some() && authority.notification_handler.is_some() {
        Ok(())
    } else {
        Err(SettingsReadError::HandlerUnavailable)
    }
}

fn require_provider_published(authority: &AuthorityState) -> Result<(), SettingsReadError> {
    require_handler(authority)?;
    if matches!(authority.lifecycle, ProviderLifecycle::Published(_)) {
        Ok(())
    } else {
        Err(SettingsReadError::ProviderUnavailable)
    }
}

fn require_provider_initialized(authority: &AuthorityState) -> Result<(), SettingsReadError> {
    require_handler(authority)?;
    if matches!(authority.lifecycle, ProviderLifecycle::Initialized(_) | ProviderLifecycle::Published(_)) {
        Ok(())
    } else {
        Err(SettingsReadError::ProviderUnavailable)
    }
}

fn send_provider_event_locked(
    authority: &AuthorityState,
    event: SettingsProviderEvent,
    what: i32,
    delay_millis: u64,
) -> Result<(), SettingsReadError> {
    if what != WHAT_PERSIST_SETTINGS {
        if delay_millis != 0 {
            return Err(SettingsReadError::HandlerQueue {
                operation: "Settings change notification",
                detail: "SettingsProvider main notifications must not be delayed".to_owned(),
            });
        }
        return authority
            .notification_handler
            .as_ref()
            .ok_or(SettingsReadError::HandlerUnavailable)?
            .send(event)
            .map_err(|detail| SettingsReadError::HandlerQueue {
                operation: "Settings change notification",
                detail,
            });
    }
    let handler = authority
        .persistence_handler
        .as_ref()
        .ok_or(SettingsReadError::HandlerUnavailable)?;
    let options = MessageOptions {
        what,
        ..MessageOptions::default()
    };
    let result = if delay_millis == 0 {
        handler.send(event, options)
    } else {
        handler.send_delayed(event, delay_millis, options)
    };
    result.map_err(|error| SettingsReadError::HandlerQueue {
        operation: "SettingsState persistence",
        detail: error.to_string(),
    })
}

fn enqueue_notification_locked(
    authority: &AuthorityState,
    change: SettingsChange,
) -> Result<(), SettingsReadError> {
    send_provider_event_locked(
        authority,
        SettingsProviderEvent::NotifySecure(change),
        WHAT_NOTIFY_SETTINGS,
        0,
    )
}

fn cancel_scheduled_persist_locked(authority: &mut AuthorityState, path: &Path) {
    let Some(handler) = authority.persistence_handler.as_ref().cloned() else {
        return;
    };
    let Some(state) = authority.documents.get_mut(path) else {
        return;
    };
    if state.write_scheduled {
        let _ = handler
            .handler()
            .remove_messages_with_token(WHAT_PERSIST_SETTINGS, Some(state.persist_token));
        state.write_scheduled = false;
    }
}

fn schedule_write_if_needed_locked(
    authority: &mut AuthorityState,
    path: &Path,
    now_uptime_millis: u64,
) -> Result<(), SettingsReadError> {
    let dirty = authority
        .documents
        .get(path)
        .expect("scheduled SettingsState must be loaded")
        .dirty;
    if dirty {
        return Ok(());
    }
    authority
        .documents
        .get_mut(path)
        .expect("scheduled SettingsState must be loaded")
        .dirty = true;
    write_state_async_locked(authority, path, now_uptime_millis)
}

fn write_state_async_locked(
    authority: &mut AuthorityState,
    path: &Path,
    now_uptime_millis: u64,
) -> Result<(), SettingsReadError> {
    let handler = authority
        .persistence_handler
        .as_ref()
        .cloned()
        .ok_or(SettingsReadError::HandlerUnavailable)?;
    let state = authority
        .documents
        .get_mut(path)
        .expect("scheduled SettingsState must be loaded");
    let deadline = if state.write_scheduled {
        handler
            .handler()
            .remove_messages_with_token(WHAT_PERSIST_SETTINGS, Some(state.persist_token))
            .map_err(|error| SettingsReadError::HandlerQueue {
                operation: "replace SettingsState persistence",
                detail: error.to_string(),
            })?;
        let elapsed =
            now_uptime_millis.saturating_sub(state.first_unwritten_mutation_uptime_millis);
        if elapsed >= MAX_WRITE_SETTINGS_DELAY_MILLIS {
            now_uptime_millis
        } else {
            let maximum_delay = state
                .first_unwritten_mutation_uptime_millis
                .saturating_add(MAX_WRITE_SETTINGS_DELAY_MILLIS)
                .saturating_sub(now_uptime_millis);
            now_uptime_millis.saturating_add(WRITE_SETTINGS_DELAY_MILLIS.min(maximum_delay))
        }
    } else {
        state.first_unwritten_mutation_uptime_millis = now_uptime_millis;
        now_uptime_millis.saturating_add(WRITE_SETTINGS_DELAY_MILLIS)
    };
    let event = SettingsProviderEvent::Persist(path.to_owned());
    let options = MessageOptions {
        what: WHAT_PERSIST_SETTINGS,
        object_token: Some(state.persist_token),
        ..MessageOptions::default()
    };
    if let Err(error) = handler.send_at_time(event, deadline, options) {
        return Err(SettingsReadError::HandlerQueue {
            operation: "schedule SettingsState persistence",
            detail: error.to_string(),
        });
    }
    state.write_scheduled = true;
    Ok(())
}

fn enqueue_immediate_persist_locked(
    authority: &mut AuthorityState,
    path: &Path,
) -> Result<(), SettingsReadError> {
    let handler = authority
        .persistence_handler
        .as_ref()
        .cloned()
        .ok_or(SettingsReadError::HandlerUnavailable)?;
    let state = authority
        .documents
        .get_mut(path)
        .expect("stopped SettingsState must be loaded");
    let options = MessageOptions {
        what: WHAT_PERSIST_SETTINGS,
        object_token: Some(state.persist_token),
        ..MessageOptions::default()
    };
    handler
        .send(SettingsProviderEvent::Persist(path.to_owned()), options)
        .map_err(|error| SettingsReadError::HandlerQueue {
            operation: "enqueue stopped-user SettingsState persistence",
            detail: error.to_string(),
        })?;
    state.write_scheduled = true;
    Ok(())
}

fn dispatch_provider_event(
    weak_authority: &Weak<AuthorityLock>,
    write_binary_xml: bool,
    event: SettingsProviderEvent,
) {
    let Some(authority) = weak_authority.upgrade() else {
        return;
    };
    match event {
        SettingsProviderEvent::Persist(path) => {
            dispatch_persist_event(&authority, path, write_binary_xml)
        }
        SettingsProviderEvent::NotifySecure(change) => dispatch_change_event(&authority, change),
    }
}

fn dispatch_persist_event(
    authority: &Arc<AuthorityLock>,
    path: PathBuf,
    write_binary_xml: bool,
) {
    let (snapshot, write_lock) = {
        let mut authority = match authority.lock() {
            Ok(authority) => authority,
            Err(_) => return,
        };
        let Some(state) = authority.documents.get_mut(&path) else {
            return;
        };
        // `doWriteState` clears both flags while taking the complete snapshot, before disk I/O.
        // A persist message already dequeued before a critical removeMessages may write the same
        // current state once more; API-34 has no stale-message rejection for that race.
        state.write_scheduled = false;
        state.dirty = false;
        (state.document.clone(), state.write_lock.clone())
    };

    let result = match write_lock.lock() {
        Ok(_write) => persist_state_file(&path, &snapshot, write_binary_xml),
        Err(_) => Err(SettingsReadError::PersistenceLockPoisoned { path: path.clone() }),
    };

    if let Err(error) = result {
        // API-34 failWrite emits a diagnostic but does not re-dirty or retry. A later effective
        // mutation is the only event that can schedule another snapshot.
        if let Ok(mut authority) = authority.lock() {
            authority
                .persistence_failures
                .push(SettingsPersistenceFailure {
                    path: path.clone(),
                    detail: error.to_string(),
                });
        }
    } else if let Ok(mut authority) = authority.lock() {
        if let Some(state) = authority.documents.get_mut(&path) {
            state.add_historical_operation(HISTORICAL_OPERATION_PERSIST, None);
        }
    }
    if let Ok(mut authority) = authority.lock() {
        if authority.pending_unloads.remove(&path) {
            authority.documents.remove(&path);
        }
    }
}

fn dispatch_change_event(authority: &Arc<AuthorityLock>, change: SettingsChange) {
    let deliveries = {
        let authority = match authority.lock() {
            Ok(authority) => authority,
            Err(_) => return,
        };
        matching_deliveries(&authority.observers, &change)
    };
    record_dispatch_failures(authority, dispatch_deliveries(deliveries, change));
}

fn record_dispatch_failures(
    authority: &Arc<AuthorityLock>,
    failures: Vec<ObserverDispatchFailure>,
) {
    if failures.is_empty() {
        return;
    }
    if let Ok(mut authority) = authority.lock() {
        authority.dispatch_failures.extend(failures);
    }
}

fn device_config_change_locked(
    provider: &NativeSettingsProvider,
    authority: &mut AuthorityState,
    namespace: &str,
    changed_names: &[&str],
) -> Result<(SettingsChange, Vec<ObserverDelivery>), SettingsReadError> {
    authority.generation_registry.increment_config(namespace)
        .map_err(SettingsReadError::Generation)?;
    if let Some(generation) = authority.device_config_generations.get_mut(namespace) {
        *generation = generation.wrapping_add(1);
    }
    let mut properties =
        provider.device_config_get_properties_locked(authority, namespace, changed_names)?;
    for name in changed_names {
        properties.values.entry((*name).to_owned()).or_insert(None);
    }
    let change = SettingsChange::DeviceConfigProperties(properties);
    let deliveries = matching_deliveries(&authority.observers, &change);
    Ok((change, deliveries))
}

fn dispatch_device_config_change(
    change: SettingsChange,
    deliveries: Vec<ObserverDelivery>,
) -> Vec<ObserverDispatchFailure> {
    let _identity = BinderCallingIdentity::clear();
    dispatch_deliveries(deliveries, change)
}

fn current_device_config_monitor(
    authority: &AuthorityState,
) -> Option<DeviceConfigMonitorDelivery> {
    authority.device_config_monitor.as_ref().map(|monitor| {
        (
            monitor.id,
            monitor.active.clone(),
            monitor.endpoint.clone(),
        )
    })
}

fn dispatch_device_config_monitor(
    delivery: Option<DeviceConfigMonitorDelivery>,
    event: DeviceConfigMonitorEvent,
) -> Result<Vec<ObserverDispatchFailure>, native_handler_runtime::CallbackFailure> {
    let Some((id, active, endpoint)) = delivery else {
        return Ok(Vec::new());
    };
    if !active.load(Ordering::Acquire) {
        return Ok(Vec::new());
    }
    #[cfg(target_os = "android")]
    if let MonitorEndpoint::Remote(callback) = &endpoint {
        use native_bundle_object_client::Bundle;
        let (kind, package, namespace) = match &event {
            DeviceConfigMonitorEvent::Access { calling_package, namespace } =>
                ("access_callback", Some(calling_package.as_str()), namespace.as_str()),
            DeviceConfigMonitorEvent::NamespaceUpdated { namespace } =>
                ("namespace_updated_callback", None, namespace.as_str()),
        };
        let bundle = Bundle::new();
        bundle.put_string(Some("monitor_callback_type"), Some(&kind.encode_utf16().collect::<Vec<_>>()))?;
        if let Some(package) = package {
            bundle.put_string(Some("calling_package"), Some(&package.encode_utf16().collect::<Vec<_>>()))?;
        }
        bundle.put_string(Some("namespace"), Some(&namespace.encode_utf16().collect::<Vec<_>>()))?;
        // Original direct RemoteCallback.sendResult, under the same outer mLock acquisition,
        // with no live AuthorityState borrow, and without changing the Binder caller identity.
        // Its own shared owner catches RemoteException only and preserves unchecked failures.
        callback.send_result(Some(&bundle))?;
        return Ok(Vec::new());
    }
    let (executor, callback) = match endpoint {
        MonitorEndpoint::Injected { executor, callback } => (executor, callback),
        #[cfg(target_os = "android")]
        MonitorEndpoint::Remote(_) => unreachable!("Remote monitor returned above"),
    };
    let _identity = BinderCallingIdentity::clear();
    match executor.execute(Box::new(move || {
        if active.load(Ordering::Acquire) {
            callback.on_monitor_event(event);
        }
    })) {
        Ok(()) => Ok(Vec::new()),
        Err(error) => Ok(vec![ObserverDispatchFailure {
            observer_id: id,
            detail: error.to_string(),
        }]),
    }
}

/// Returns whether API-34 exempts `namespace` from DeviceConfig read permission and monitor
/// access/update reporting.
pub fn is_public_device_config_namespace(namespace: &str) -> bool {
    PUBLIC_DEVICE_CONFIG_NAMESPACES.contains(&namespace)
}

fn device_config_sync_disabled_locked(
    provider: &NativeSettingsProvider,
    authority: &mut AuthorityState,
) -> Result<bool, SettingsReadError> {
    if authority.device_config_sync_disabled_until_reboot {
        return Ok(true);
    }
    let value = provider
        .read_value_locked(
            authority,
            &provider.global_file(),
            DEVICE_CONFIG_SYNC_DISABLED,
        )?
        .into_nullable_string();
    Ok(value.as_deref().map_or(false, |value| value != "0"))
}

fn validate_device_config_mutation(
    namespace: &str,
    name: &str,
    calling_package: &str,
) -> Result<(), SettingsReadError> {
    validate_device_config_namespace(namespace)?;
    validate_device_config_name(name)?;
    validate_device_config_calling_package(calling_package)
}

fn validate_device_config_namespace(namespace: &str) -> Result<(), SettingsReadError> {
    if namespace.is_empty() || namespace.contains('/') || is_binary_xml_string(namespace) {
        return Err(SettingsReadError::InvalidDeviceConfigMutation {
            detail: format!("invalid namespace {namespace:?}"),
        });
    }
    Ok(())
}

fn validate_device_config_name(name: &str) -> Result<(), SettingsReadError> {
    if name.is_empty() || name.contains('/') || is_binary_xml_string(name) {
        return Err(SettingsReadError::InvalidDeviceConfigMutation {
            detail: format!("invalid property name {name:?}"),
        });
    }
    Ok(())
}

fn validate_device_config_calling_package(calling_package: &str) -> Result<(), SettingsReadError> {
    if calling_package.is_empty() || is_binary_xml_string(calling_package) {
        return Err(SettingsReadError::InvalidDeviceConfigMutation {
            detail: format!("invalid resolved calling package {calling_package:?}"),
        });
    }
    Ok(())
}

fn properties_from_document(
    document: &SettingsDocument,
    path: &Path,
    namespace: &str,
    generation: u64,
    names: &[&str],
) -> Result<DeviceConfigProperties, SettingsReadError> {
    let prefix = format!("{namespace}/");
    let requested = names.iter().copied().collect::<BTreeSet<_>>();
    let mut values = BTreeMap::new();
    for setting in &document.settings {
        let Some(name) = setting.name.strip_prefix(&prefix) else {
            continue;
        };
        if !names.is_empty() && !requested.contains(name) {
            continue;
        }
        values.insert(name.to_owned(), setting.value_to_rust(path)?);
    }
    Ok(DeviceConfigProperties {
        namespace: namespace.to_owned(),
        generation,
        values,
    })
}

fn persist_state_file(
    path: &Path,
    document: &SettingsDocument,
    write_binary_xml: bool,
) -> Result<(), SettingsReadError> {
    #[cfg(target_os = "android")]
    let mut destination = settings_state_atomic_file(path).map_err(SettingsReadError::Original)?;
    #[cfg(target_os = "android")]
    let opened = destination.start_write().map(ScopedOutput);
    #[cfg(not(target_os = "android"))]
    let opened = start_atomic_write(path).map(|(output, _)| output);
    let mut output = opened.map_err(|source| SettingsReadError::Io {
            operation: "start atomic write",
            path: path.to_owned(),
            source,
        })?;
    let write_result = write_settings_document(&mut output, document, write_binary_xml)
        .and_then(|()| {
            #[cfg(target_os = "android")]
            { destination.finish_write(Some(&output.0)) }
            #[cfg(not(target_os = "android"))]
            { finish_atomic_write(path, &output) }
        });
    if let Err(source) = write_result {
        // SettingsState.doWriteState catches Throwable, unlike the DPMS IOException catch.
        // A rollback exception supersedes the original failure; RAII still closes the stream.
        #[cfg(target_os = "android")]
        let rollback = destination.fail_write(Some(&output.0));
        #[cfg(not(target_os = "android"))]
        let rollback = fail_atomic_write(path, &output);
        let source = rollback.err().unwrap_or(source);
        return Err(SettingsReadError::Io {
            operation: "write",
            path: path.to_owned(),
            source,
        });
    }
    Ok(())
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct JavaString(Vec<u16>);

impl JavaString {
    fn from_rust(value: &str) -> Self {
        Self(value.encode_utf16().collect())
    }

    fn to_rust(&self, path: &Path, setting: &str) -> Result<String, SettingsReadError> {
        String::from_utf16(&self.0).map_err(|_| SettingsReadError::InvalidUtf16 {
            path: path.to_owned(),
            setting: setting.to_owned(),
        })
    }

    fn valid_rust(&self) -> Option<String> {
        String::from_utf16(&self.0).ok()
    }

    fn base64(&self) -> io::Result<String> {
        let allocation_failure = || {
            #[cfg(target_os="android")]
            { io::Error::new(io::ErrorKind::Other, native_throwable_sdk::out_of_memory_failure()) }
            #[cfg(not(target_os="android"))]
            { io::Error::new(io::ErrorKind::Other, "Settings UTF-16 byte-array allocation failed") }
        };
        let length = self.0.len().checked_mul(2).ok_or_else(&allocation_failure)?;
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(length).map_err(|_| allocation_failure())?;
        for unit in &self.0 { bytes.extend_from_slice(&unit.to_be_bytes()); }
        #[cfg(target_os="android")]
        { native_xml_binary_sdk::base64_encode(&bytes, 2) }
        #[cfg(not(target_os="android"))]
        { Ok(BASE64_STANDARD.encode(bytes)) }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct SettingRecord {
    id: String,
    name: String,
    value: Option<JavaString>,
    default_value: Option<JavaString>,
    package_name: String,
    tag: Option<JavaString>,
    default_from_system: bool,
    preserve_in_restore: bool,
}

impl SettingRecord {
    fn value_to_rust(&self, path: &Path) -> Result<Option<String>, SettingsReadError> {
        self.value
            .as_ref()
            .map(|value| value.to_rust(path, &self.name))
            .transpose()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct NamespaceHash {
    namespace: String,
    banned_hash: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct SettingsDocument {
    version: i32,
    next_id: i64,
    settings: Vec<SettingRecord>,
    namespace_hashes: Vec<NamespaceHash>,
}

extern "C" {
    fn __android_log_write(priority: i32, tag: *const std::os::raw::c_char,
        message: *const std::os::raw::c_char) -> i32;
}

fn log_missing_settings_state(path: &Path) {
    // Use the existing liblog owner directly: a separately loaded provider image must not rely
    // on a private Rust log facade having been initialized by its process host.
    let message = std::ffi::CString::new(
        format!("No settings state {}", path.display()).replace('\0', "\\0"),
    ).expect("escaped log message contains no NUL");
    unsafe { __android_log_write(5, b"SettingsState\0".as_ptr().cast(), message.as_ptr()); }
}

// The reached restore path uses Secure's version for UpgradeController. SSAID and Config can
// remain VERSION_UNDEFINED when they have not been persisted; their own file versions do not
// trigger a separate database migration. The still-unimplemented legacy System/Global/Secure
// upgrade branches retain their existing owner-local rejection.
fn settings_state_version_is_accepted(path: &Path, version: i32) -> bool {
    version == CURRENT_SETTINGS_VERSION
        || path.file_name() == Some(std::ffi::OsStr::new(SETTINGS_FILE_SSAID))
        || path.file_name() == Some(std::ffi::OsStr::new(SETTINGS_FILE_CONFIG))
}

impl SettingsDocument {
    fn new_current() -> Self {
        Self {
            version: CURRENT_SETTINGS_VERSION,
            next_id: 0,
            settings: Vec::new(),
            namespace_hashes: Vec::new(),
        }
    }

    fn with_version(version: i32) -> Self {
        Self {
            version,
            ..Self::new_current()
        }
    }

    fn setting(&self, name: &str) -> Option<&SettingRecord> {
        self.settings.iter().find(|setting| setting.name == name)
    }

    fn insert_parsed(&mut self, setting: SettingRecord) -> Result<(), String> {
        let id = setting
            .id
            .parse::<i64>()
            .map_err(|_| format!("setting {:?} id is not a Java long", setting.name))?;
        self.next_id = self.next_id.max(id.wrapping_add(1));
        if let Some(index) = self
            .settings
            .iter()
            .position(|existing| existing.name == setting.name)
        {
            self.settings[index] = setting;
        } else {
            self.settings.push(setting);
        }
        Ok(())
    }

    fn insert_namespace_hash(&mut self, hash: NamespaceHash) {
        if let Some(index) = self
            .namespace_hashes
            .iter()
            .position(|existing| existing.namespace == hash.namespace)
        {
            self.namespace_hashes[index] = hash;
        } else {
            self.namespace_hashes.push(hash);
        }
    }

    fn allocate_id(&mut self) -> String {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        id.to_string()
    }

    fn put_string_from_system(&mut self, name: &str, value: Option<&str>) -> bool {
        if name.is_empty() || is_binary_xml_string(name) {
            return false;
        }
        // SettingsState treats the literal old-style sentinel as Java null even in new files.
        let value = value
            .filter(|value| *value != NULL_VALUE_OLD_STYLE)
            .map(JavaString::from_rust);
        if let Some(index) = self
            .settings
            .iter()
            .position(|setting| setting.name == name)
        {
            let old = &self.settings[index];
            // A same non-null system reinitialization is the Setting.update exception;
            // otherwise overrideableByRestore=false preserves the value during restore.
            let preserve_in_restore = value.is_none() || value != old.value;
            let replacement = SettingRecord {
                id: String::new(),
                name: old.name.clone(),
                value: value.clone(),
                default_value: value.clone(),
                package_name: SYSTEM_PACKAGE_NAME.to_owned(),
                tag: None,
                default_from_system: value.is_some(),
                preserve_in_restore,
            };
            if old.value == replacement.value
                && old.default_value == replacement.default_value
                && old.package_name == replacement.package_name
                && old.tag == replacement.tag
                && old.default_from_system == replacement.default_from_system
                && old.preserve_in_restore == replacement.preserve_in_restore
            {
                return false;
            }
            let mut replacement = replacement;
            replacement.id = self.allocate_id();
            self.settings[index] = replacement;
            true
        } else {
            let setting = SettingRecord {
                id: self.allocate_id(),
                name: name.to_owned(),
                value: value.clone(),
                default_value: value.clone(),
                package_name: SYSTEM_PACKAGE_NAME.to_owned(),
                tag: None,
                default_from_system: value.is_some(),
                // Setting's constructor treats first initialization as overrideable by restore.
                preserve_in_restore: false,
            };
            self.settings.push(setting);
            true
        }
    }

    fn put_string_from_non_system_package(
        &mut self,
        name: &str,
        value: Option<&str>,
        make_default: bool,
        package_name: &str,
    ) -> bool {
        if name.is_empty() || is_binary_xml_string(name) {
            return false;
        }
        // SettingsState.Setting.update() treats the literal sentinel as Java null before storing.
        let value = value
            .filter(|value| *value != NULL_VALUE_OLD_STYLE)
            .map(JavaString::from_rust);
        if let Some(index) = self
            .settings
            .iter()
            .position(|setting| setting.name == name)
        {
            let old = &self.settings[index];
            let mut default_value = old.default_value.clone();
            let mut default_from_system = old.default_from_system;
            if make_default && value != old.default_value && !old.default_from_system {
                default_value = value.clone();
                if default_value.is_none() {
                    default_from_system = false;
                }
            }
            let replacement = SettingRecord {
                id: String::new(),
                name: old.name.clone(),
                value,
                default_value,
                package_name: package_name.to_owned(),
                tag: None,
                default_from_system,
                // DeviceConfig forces the non-system path and its ordinary writes are not
                // overrideable by restore. Once set, preservation is sticky.
                preserve_in_restore: true,
            };
            if old.value == replacement.value
                && old.default_value == replacement.default_value
                && old.package_name == replacement.package_name
                && old.tag == replacement.tag
                && old.default_from_system == replacement.default_from_system
                && old.preserve_in_restore == replacement.preserve_in_restore
            {
                return false;
            }
            let mut replacement = replacement;
            replacement.id = self.allocate_id();
            self.settings[index] = replacement;
            true
        } else {
            let id = self.allocate_id();
            self.settings.push(SettingRecord {
                id,
                name: name.to_owned(),
                value: value.clone(),
                default_value: make_default.then_some(value).flatten(),
                package_name: package_name.to_owned(),
                tag: None,
                default_from_system: false,
                // First initialization is overrideable by restore in API-34.
                preserve_in_restore: false,
            });
            true
        }
    }

    fn delete_setting(&mut self, name: &str) -> bool {
        let Some(index) = self
            .settings
            .iter()
            .position(|setting| setting.name == name)
        else {
            return false;
        };
        self.settings.remove(index);
        true
    }

    fn reset_setting(&mut self, name: &str) -> bool {
        let Some(index) = self
            .settings
            .iter()
            .position(|setting| setting.name == name)
        else {
            return false;
        };
        let old = &self.settings[index];
        let replacement = SettingRecord {
            id: String::new(),
            name: old.name.clone(),
            value: old.default_value.clone(),
            default_value: old.default_value.clone(),
            package_name: old.package_name.clone(),
            tag: None,
            default_from_system: old.default_from_system,
            // SettingsState.Setting.reset() always clears preserve-in-restore.
            preserve_in_restore: false,
        };
        if old.value == replacement.value
            && old.default_value == replacement.default_value
            && old.package_name == replacement.package_name
            && old.tag == replacement.tag
            && old.default_from_system == replacement.default_from_system
            && old.preserve_in_restore == replacement.preserve_in_restore
        {
            return false;
        }
        let mut replacement = replacement;
        replacement.id = self.allocate_id();
        self.settings[index] = replacement;
        true
    }

    fn ban_current_configurations(&mut self, selected_prefix: Option<&str>) {
        let prefixes = if let Some(prefix) = selected_prefix {
            BTreeSet::from([prefix.to_owned()])
        } else {
            self.settings
                .iter()
                .map(|setting| {
                    let namespace = setting.name.split('/').next().unwrap_or(&setting.name);
                    format!("{namespace}/")
                })
                .collect()
        };
        for prefix in prefixes {
            let values = self
                .settings
                .iter()
                .filter(|setting| setting.name.starts_with(&prefix))
                .map(|setting| (setting.name.clone(), setting.value.clone()))
                .collect::<BTreeMap<_, _>>();
            if !values.is_empty() {
                self.insert_namespace_hash(NamespaceHash {
                    namespace: prefix,
                    banned_hash: java_map_hash(&values).to_string(),
                });
            }
        }
    }

    fn is_banned_config(
        &self,
        prefix: &str,
        values: &BTreeMap<String, Option<JavaString>>,
    ) -> bool {
        let namespace = prefix.strip_suffix('/').unwrap_or(prefix);
        self.namespace_hashes.iter().any(|hash| {
            (hash.namespace == prefix || hash.namespace == namespace)
                && hash.banned_hash == java_map_hash(values).to_string()
        })
    }

    fn unban_all_if_namespace_was_banned(&mut self, prefix: &str) -> bool {
        let namespace = prefix.strip_suffix('/').unwrap_or(prefix);
        if self
            .namespace_hashes
            .iter()
            .any(|hash| hash.namespace == prefix || hash.namespace == namespace)
        {
            self.namespace_hashes.clear();
            true
        } else {
            false
        }
    }

    fn set_namespace(
        &mut self,
        prefix: &str,
        values: &BTreeMap<String, Option<JavaString>>,
        package_name: &str,
    ) -> (Vec<String>, Vec<(&'static str, String)>) {
        let mut changed = BTreeSet::new();
        let mut operations = Vec::new();
        self.settings.retain(|setting| {
            let remove = setting.name.starts_with(prefix) && !values.contains_key(&setting.name);
            if remove {
                if let Some(name) = setting.name.strip_prefix(prefix) {
                    changed.insert(name.to_owned());
                }
                operations.push((HISTORICAL_OPERATION_DELETE, setting.name.clone()));
            }
            !remove
        });
        for (composite_name, value) in values {
            let value = value.as_ref().and_then(JavaString::valid_rust);
            if self.put_string_from_non_system_package(
                composite_name,
                value.as_deref(),
                false,
                package_name,
            ) {
                if let Some(name) = composite_name.strip_prefix(prefix) {
                    changed.insert(name.to_owned());
                }
                operations.push((HISTORICAL_OPERATION_UPDATE, composite_name.clone()));
            }
        }
        (changed.into_iter().collect(), operations)
    }
}

fn java_map_hash(values: &BTreeMap<String, Option<JavaString>>) -> i32 {
    values.iter().fold(0_i32, |hash, (key, value)| {
        let entry_hash =
            java_string_hash(key) ^ value.as_ref().map_or(0, |value| java_utf16_hash(&value.0));
        hash.wrapping_add(entry_hash)
    })
}

fn java_string_hash(value: &str) -> i32 {
    java_utf16_hash(&value.encode_utf16().collect::<Vec<_>>())
}

fn java_utf16_hash(value: &[u16]) -> i32 {
    value.iter().fold(0_i32, |hash, unit| {
        hash.wrapping_mul(31).wrapping_add(i32::from(*unit))
    })
}

// Parse recovery catches only the original IOException/XmlPullParserException.
// Other SDK failures keep their real owned payload and never try the fallback.
#[derive(Debug)]
enum ParseFailure {
    Malformed(String),
    Original(native_handler_runtime::CallbackFailure),
}
impl From<String> for ParseFailure {
    fn from(error: String) -> Self { Self::Malformed(error) }
}
impl ParseFailure {
    fn context(self, context: String) -> Self {
        match self { Self::Malformed(detail) => Self::Malformed(format!("{context}: {detail}")),
            Self::Original(error) => Self::Original(error) }
    }
    #[cfg(target_os="android")]
    fn xml(error: io::Error) -> Self {
        if let Some(original) = error.get_ref().and_then(|value| value.downcast_ref::<native_handler_runtime::CallbackFailure>()) {
            use native_throwable_sdk::{has_catch_membership, CatchMembership};
            if has_catch_membership(original, CatchMembership::IOException)
                || has_catch_membership(original, CatchMembership::XmlPullParser) {
                Self::Malformed(error.to_string())
            } else { Self::Original(original.clone()) }
        } else { Self::Original(native_handler_runtime::CallbackFailure::new(error)) }
    }
    #[cfg(not(target_os="android"))]
    fn xml(error: io::Error) -> Self { Self::Malformed(error.to_string()) }
}
// SettingsState's own named-attribute operations. The APP binary variant only
// calls its same Framework parser's public/typed getters; the existing text
// parser still owns its ordinary String map and follows the same conversions.
trait SettingsAttributes {
    fn utf16(&self, name: &str) -> Result<Option<Vec<u16>>, ParseFailure>;
    fn string(&self, name: &str) -> Result<Option<String>, ParseFailure> {
        self.utf16(name)?.map(|units| String::from_utf16(&units).map_err(|_| ParseFailure::Malformed(
            format!("attribute {name:?} cannot cross this Settings scalar-metadata boundary")))).transpose()
    }
    fn integer(&self, name: &str) -> Result<i32, ParseFailure>;
    fn boolean(&self, name: &str, default: bool) -> Result<bool, ParseFailure>;
}
#[cfg(target_os="android")]
impl SettingsAttributes for native_xml_binary_sdk::Element<'_> {
    fn utf16(&self, name: &str) -> Result<Option<Vec<u16>>, ParseFailure> { self.utf16(name).map_err(ParseFailure::xml) }
    fn integer(&self, name: &str) -> Result<i32, ParseFailure> { self.integer(name).map_err(ParseFailure::xml) }
    fn boolean(&self, name: &str, default: bool) -> Result<bool, ParseFailure> { self.boolean(name, default).map_err(ParseFailure::xml) }
}
#[cfg(not(target_os="android"))]
impl SettingsAttributes for android_binary_xml::Element {
    fn utf16(&self, name: &str) -> Result<Option<Vec<u16>>, ParseFailure> { Ok(self.attributes.get(name).and_then(android_binary_xml::AttributeValue::as_utf16)) }
    fn integer(&self, name: &str) -> Result<i32, ParseFailure> {
        self.i32(name).ok_or_else(|| ParseFailure::Malformed("settings root has no integer version".to_owned()))
    }
    fn boolean(&self, name: &str, default: bool) -> Result<bool, ParseFailure> { Ok(self.boolean(name).unwrap_or(default)) }
}
impl SettingsAttributes for BTreeMap<String, String> {
    fn utf16(&self, name: &str) -> Result<Option<Vec<u16>>, ParseFailure> { Ok(self.get(name).map(|value| value.encode_utf16().collect())) }
    fn boolean(&self, name: &str, default: bool) -> Result<bool, ParseFailure> {
        Ok(match self.get(name) { Some(value) if value.eq_ignore_ascii_case("true") => true,
            Some(value) if value.eq_ignore_ascii_case("false") => false, _ => default })
    }
    fn integer(&self, name: &str) -> Result<i32, ParseFailure> {
        let missing = || ParseFailure::Malformed("settings root has no integer version".to_owned());
        let value = self.get(name).ok_or_else(missing)?;
        let units: Vec<u16> = value.encode_utf16().collect();
        #[cfg(target_os="android")]
        { match native_integer_client::parse_int(Some(&units)) {
            Ok(value) => Ok(value),
            Err(error) if native_throwable_sdk::has_catch_membership(&error, native_throwable_sdk::CatchMembership::NumberFormat) => Err(missing()),
            Err(error) => Err(ParseFailure::Original(error)),
        } }
        #[cfg(not(target_os="android"))]
        { native_decimal_parse::i32_from_utf16(&units).ok_or_else(missing) }
    }
}

fn parse_settings_document(bytes: &[u8]) -> Result<SettingsDocument, ParseFailure> {
    if bytes.starts_with(ABX_MAGIC) {
        parse_abx(bytes)
    } else {
        parse_text_xml(bytes)
    }
}

fn parse_abx(bytes: &[u8]) -> Result<SettingsDocument, ParseFailure> {
    #[cfg(not(target_os="android"))]
    let mut reader = AbxReader::new(Cursor::new(bytes)).map_err(ParseFailure::xml)?;
    #[cfg(target_os="android")]
    let mut reader = AbxReader::resolve_binary(bytes).map_err(ParseFailure::xml)?;
    let mut document = None;
    let mut settings_depth = None;
    let mut hashes_depth = None;
    loop {
        match reader.next_event().map_err(ParseFailure::xml)? {
            AbxEvent::Start(element) if element.name == "settings" => {
                let version = SettingsAttributes::integer(&element, "version")?;
                document = Some(SettingsDocument::with_version(version));
                settings_depth = Some(element.depth);
            }
            AbxEvent::Start(element) if settings_depth.is_some() && element.name == "setting" => {
                let version = document
                    .as_ref()
                    .expect("settings depth requires document")
                    .version;
                let setting = parse_setting_attributes(version, &element)?;
                document
                    .as_mut()
                    .expect("settings depth requires document")
                    .insert_parsed(setting)?;
            }
            AbxEvent::Start(element) if element.name == "namespaceHashes" => {
                hashes_depth = Some(element.depth);
            }
            AbxEvent::Start(element)
                if hashes_depth.is_some() && element.name == "namespaceHash" =>
            {
                let hash = parse_namespace_hash_attributes(&element)?;
                document
                    .as_mut()
                    .ok_or_else(|| "namespaceHashes precedes settings root".to_owned())?
                    .insert_namespace_hash(hash);
            }
            AbxEvent::End { name, depth }
                if name == "settings" && settings_depth == Some(depth) =>
            {
                settings_depth = None;
            }
            AbxEvent::End { name, depth }
                if name == "namespaceHashes" && hashes_depth == Some(depth) =>
            {
                hashes_depth = None;
            }
            AbxEvent::EndDocument => break,
            _ => {}
        }
    }
    if settings_depth.is_some() || hashes_depth.is_some() {
        return Err("unterminated SettingsState ABX document".to_owned().into());
    }
    document.ok_or_else(|| ParseFailure::Malformed("missing settings root".to_owned()))
}

fn parse_text_xml(bytes: &[u8]) -> Result<SettingsDocument, ParseFailure> {
    let wrapped = wrap_text_fragments(bytes)?;
    let mut document = None;
    let mut settings_depth = None;
    let mut hashes_depth = None;
    let mut depth = 0_usize;
    for event in EventReader::new(Cursor::new(wrapped)) {
        match event.map_err(|error| error.to_string())? {
            XmlEvent::StartElement {
                name, attributes, ..
            } => {
                depth += 1;
                let attributes = attributes
                    .into_iter()
                    .map(|attribute| {
                        (
                            attribute.name.local_name,
                            attribute.value,
                        )
                    })
                    .collect::<BTreeMap<_, _>>();
                match name.local_name.as_str() {
                    "settings" => {
                        let version = attributes.integer("version")?;
                        document = Some(SettingsDocument::with_version(version));
                        settings_depth = Some(depth);
                    }
                    "setting" if settings_depth.is_some() => {
                        let version = document
                            .as_ref()
                            .expect("settings depth requires document")
                            .version;
                        let setting = parse_setting_attributes(version, &attributes)?;
                        document
                            .as_mut()
                            .expect("settings depth requires document")
                            .insert_parsed(setting)?;
                    }
                    "namespaceHashes" => hashes_depth = Some(depth),
                    "namespaceHash" if hashes_depth.is_some() => {
                        let hash = parse_namespace_hash_attributes(&attributes)?;
                        document
                            .as_mut()
                            .ok_or_else(|| "namespaceHashes precedes settings root".to_owned())?
                            .insert_namespace_hash(hash);
                    }
                    _ => {}
                }
            }
            XmlEvent::EndElement { name } => {
                if name.local_name == "settings" && settings_depth == Some(depth) {
                    settings_depth = None;
                }
                if name.local_name == "namespaceHashes" && hashes_depth == Some(depth) {
                    hashes_depth = None;
                }
                depth = depth.saturating_sub(1);
            }
            _ => {}
        }
    }
    if settings_depth.is_some() || hashes_depth.is_some() {
        return Err("unterminated SettingsState text document".to_owned().into());
    }
    document.ok_or_else(|| ParseFailure::Malformed("missing settings root".to_owned()))
}

fn wrap_text_fragments(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut bytes = bytes;
    if bytes.starts_with(&[0xef, 0xbb, 0xbf]) {
        bytes = &bytes[3..];
    }
    let leading = bytes
        .iter()
        .position(|byte| !byte.is_ascii_whitespace())
        .unwrap_or(bytes.len());
    bytes = &bytes[leading..];
    if bytes.starts_with(b"<?xml") {
        let end = bytes
            .windows(2)
            .position(|window| window == b"?>")
            .ok_or_else(|| "unterminated XML declaration".to_owned())?;
        bytes = &bytes[end + 2..];
    }
    let mut wrapped = Vec::with_capacity(bytes.len() + 64);
    wrapped.extend_from_slice(b"<native-settings-document>");
    wrapped.extend_from_slice(bytes);
    wrapped.extend_from_slice(b"</native-settings-document>");
    Ok(wrapped)
}

fn parse_setting_attributes(
    version: i32,
    attributes: &impl SettingsAttributes,
) -> Result<SettingRecord, ParseFailure> {
    let id = required_string(attributes, "id", "setting")?;
    let name = required_string(attributes, "name", "setting")?;
    let package_name = required_string(attributes, "package", "setting")?;
    if is_binary_xml_string(&id)
        || is_binary_xml_string(&name)
        || is_binary_xml_string(&package_name)
    {
        return Err(format!(
            "setting {name:?} has a binary id, name, or package"
        ).into());
    }
    let value = parse_java_value(version, attributes, "value", "valueBase64")
        .map_err(|error| error.context(format!("setting {name:?}")))?;
    let default_value = parse_java_value(version, attributes, "defaultValue", "defaultValueBase64")
        .map_err(|error| error.context(format!("setting {name:?} default")))?;
    let (tag, default_from_system) = if default_value.is_some() {
        (
            parse_java_value(version, attributes, "tag", "tagBase64")
                .map_err(|error| error.context(format!("setting {name:?} tag")))?,
            attributes.boolean("defaultSysSet", false)?,
        )
    } else {
        (None, false)
    };
    Ok(SettingRecord {
        id,
        name,
        value,
        default_value,
        package_name,
        tag,
        default_from_system,
        preserve_in_restore: attributes.boolean("preserve_in_restore", false)?,
    })
}

fn parse_namespace_hash_attributes(
    attributes: &impl SettingsAttributes,
) -> Result<NamespaceHash, ParseFailure> {
    Ok(NamespaceHash {
        namespace: required_string(attributes, "namespace", "namespaceHash")?,
        banned_hash: required_string(attributes, "bannedHash", "namespaceHash")?,
    })
}

fn required_string(
    attributes: &impl SettingsAttributes,
    name: &str,
    element: &str,
) -> Result<String, ParseFailure> {
    attributes.string(name)?
        .ok_or_else(|| ParseFailure::Malformed(format!("{element} has no {name:?} attribute")))
}

fn parse_java_value(
    version: i32,
    attributes: &impl SettingsAttributes,
    value_name: &str,
    base64_name: &str,
) -> Result<Option<JavaString>, ParseFailure> {
    let value = attributes.utf16(value_name)?;
    if version >= SETTINGS_VERSION_NEW_ENCODING {
        if let Some(value) = value {
            return Ok(Some(JavaString(value)));
        }
        let Some(encoded) = attributes.utf16(base64_name)?
        else {
            return Ok(None);
        };
        decode_java_utf16_base64(&encoded).map(Some)
    } else {
        match value {
            Some(value) if value.iter().copied().eq(NULL_VALUE_OLD_STYLE.encode_utf16()) => Ok(None),
            Some(value) => Ok(Some(JavaString(value))),
            None => Ok(None),
        }
    }
}

fn decode_java_utf16_base64(encoded: &[u16]) -> Result<JavaString, ParseFailure> {
    #[cfg(target_os="android")]
    let bytes = native_xml_binary_sdk::base64_decode(encoded, 0).map_err(|error| {
        // SettingsState.getValueAttribute does not catch Base64.decode's
        // IllegalArgumentException (or Error); these never enter XML fallback.
        let original = error.get_ref().and_then(|value| value.downcast_ref::<native_handler_runtime::CallbackFailure>())
            .cloned().unwrap_or_else(|| native_handler_runtime::CallbackFailure::new(error));
        ParseFailure::Original(original)
    })?;
    #[cfg(not(target_os="android"))]
    let bytes = {
        let encoded = String::from_utf16(encoded).map_err(|_| ParseFailure::Malformed("invalid host Base64 string".to_owned()))?;
        let compact = encoded.chars().filter(|character| !character.is_ascii_whitespace()).collect::<String>();
        BASE64_STANDARD.decode(compact.as_bytes()).map_err(|error| ParseFailure::Malformed(format!("invalid Java UTF-16 base64: {error}")))?
    };
    // API-34 SettingsState.fromBytes() consumes complete big-endian pairs and silently ignores
    // one trailing byte rather than treating the persisted document as malformed.
    Ok(JavaString(
        bytes
            .chunks_exact(2)
            .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
            .collect(),
    ))
}

fn write_settings_document(
    output: &mut impl Write,
    document: &SettingsDocument,
    binary: bool,
) -> io::Result<()> {
    if binary {
        write_abx(output, document)
    } else {
        write_text_xml(output, document)
    }
}

fn write_abx(output: &mut impl Write, document: &SettingsDocument) -> io::Result<()> {
    let mut writer = AbxWriter::new(output)?;
    writer.start_document()?;
    writer.start_tag("settings")?;
    writer.attribute_int("version", document.version)?;
    for setting in &document.settings {
        writer.start_tag("setting")?;
        writer.attribute_string("id", &setting.id)?;
        writer.attribute_string("name", &setting.name)?;
        write_java_value_abx(
            &mut writer,
            document.version,
            "value",
            "valueBase64",
            setting.value.as_ref(),
        )?;
        writer.attribute_string("package", &setting.package_name)?;
        if setting.default_value.is_some() {
            write_java_value_abx(
                &mut writer,
                document.version,
                "defaultValue",
                "defaultValueBase64",
                setting.default_value.as_ref(),
            )?;
            writer.attribute_boolean("defaultSysSet", setting.default_from_system)?;
            write_java_value_abx(
                &mut writer,
                document.version,
                "tag",
                "tagBase64",
                setting.tag.as_ref(),
            )?;
        }
        if setting.preserve_in_restore {
            writer.attribute_boolean("preserve_in_restore", true)?;
        }
        writer.end_tag("setting")?;
    }
    writer.end_tag("settings")?;
    writer.start_tag("namespaceHashes")?;
    for hash in &document.namespace_hashes {
        writer.start_tag("namespaceHash")?;
        writer.attribute_string("namespace", &hash.namespace)?;
        writer.attribute_string("bannedHash", &hash.banned_hash)?;
        writer.end_tag("namespaceHash")?;
    }
    writer.end_tag("namespaceHashes")?;
    writer.end_document()
}

fn write_java_value_abx<W: Write>(
    writer: &mut AbxWriter<W>,
    version: i32,
    value_name: &str,
    base64_name: &str,
    value: Option<&JavaString>,
) -> io::Result<()> {
    if version >= SETTINGS_VERSION_NEW_ENCODING {
        let Some(value) = value else { return Ok(()) };
        if let Some(text) = value
            .valid_rust()
            .filter(|text| !is_binary_xml_string(text))
        {
            writer.attribute_string(value_name, &text)
        } else {
            writer.attribute_string(base64_name, &value.base64()?)
        }
    } else {
        match value {
            Some(value) => {
                let text = value.valid_rust().ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        "legacy SettingsState cannot encode unpaired UTF-16",
                    )
                })?;
                writer.attribute_string(value_name, &text)
            }
            None => writer.attribute_string(value_name, NULL_VALUE_OLD_STYLE),
        }
    }
}

fn write_text_xml(output: &mut impl Write, document: &SettingsDocument) -> io::Result<()> {
    output.write_all(b"<?xml version='1.0' encoding='UTF-8' standalone='yes' ?>")?;
    write!(output, "<settings version=\"{}\">", document.version)?;
    for setting in &document.settings {
        output.write_all(b"<setting")?;
        write_text_attribute(output, "id", &setting.id)?;
        write_text_attribute(output, "name", &setting.name)?;
        write_java_value_text(
            output,
            document.version,
            "value",
            "valueBase64",
            setting.value.as_ref(),
        )?;
        write_text_attribute(output, "package", &setting.package_name)?;
        if setting.default_value.is_some() {
            write_java_value_text(
                output,
                document.version,
                "defaultValue",
                "defaultValueBase64",
                setting.default_value.as_ref(),
            )?;
            write_text_attribute(
                output,
                "defaultSysSet",
                if setting.default_from_system {
                    "true"
                } else {
                    "false"
                },
            )?;
            write_java_value_text(
                output,
                document.version,
                "tag",
                "tagBase64",
                setting.tag.as_ref(),
            )?;
        }
        if setting.preserve_in_restore {
            write_text_attribute(output, "preserve_in_restore", "true")?;
        }
        output.write_all(b" />")?;
    }
    output.write_all(b"</settings><namespaceHashes>")?;
    for hash in &document.namespace_hashes {
        output.write_all(b"<namespaceHash")?;
        write_text_attribute(output, "namespace", &hash.namespace)?;
        write_text_attribute(output, "bannedHash", &hash.banned_hash)?;
        output.write_all(b" />")?;
    }
    output.write_all(b"</namespaceHashes>")
}

fn write_java_value_text(
    output: &mut impl Write,
    version: i32,
    value_name: &str,
    base64_name: &str,
    value: Option<&JavaString>,
) -> io::Result<()> {
    if version >= SETTINGS_VERSION_NEW_ENCODING {
        let Some(value) = value else { return Ok(()) };
        if let Some(text) = value
            .valid_rust()
            .filter(|text| !is_binary_xml_string(text))
        {
            write_text_attribute(output, value_name, &text)
        } else {
            write_text_attribute(output, base64_name, &value.base64()?)
        }
    } else {
        match value {
            Some(value) => {
                let text = value.valid_rust().ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        "legacy SettingsState cannot encode unpaired UTF-16",
                    )
                })?;
                write_text_attribute(output, value_name, &text)
            }
            None => write_text_attribute(output, value_name, NULL_VALUE_OLD_STYLE),
        }
    }
}

fn write_text_attribute(output: &mut impl Write, name: &str, value: &str) -> io::Result<()> {
    write!(output, " {name}=\"")?;
    for character in value.chars() {
        match character {
            '&' => output.write_all(b"&amp;")?,
            '<' => output.write_all(b"&lt;")?,
            '>' => output.write_all(b"&gt;")?,
            '"' => output.write_all(b"&quot;")?,
            character => write!(output, "{character}")?,
        }
    }
    output.write_all(b"\"")
}

fn is_binary_xml_string(value: &str) -> bool {
    value
        .encode_utf16()
        .any(|unit| !((0x20..=0xd7ff).contains(&unit) || (0xe000..=0xfffd).contains(&unit)))
}

fn read_atomic_bytes(path: &Path) -> io::Result<Option<Vec<u8>>> {
    #[cfg(target_os = "android")]
    let opened = AtomicFile::from_native_path(path)?.open_read().map(ScopedInput);
    #[cfg(not(target_os = "android"))]
    let opened = open_atomic_read(path);
    let mut file = match opened {
        Ok(file) => file,
        Err(error) if is_file_not_found(&error) => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(Some(bytes))
}

// The .fallback suffix is SettingsState-owned, not AtomicFile's .new/.bak state machine.
fn settings_fallback_file(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(FALLBACK_FILE_SUFFIX);
    PathBuf::from(name)
}

/// Original SettingsState constructor's mStatePersistTag for this owner's Registry paths.
/// The Registry's existing table/user path is the Native representation of its same key;
/// no filesystem lookup, alternate root, global map or different authority is consulted.
#[cfg(target_os = "android")]
pub fn settings_state_atomic_file(path: &Path)
    -> Result<AtomicFile, native_handler_runtime::CallbackFailure> {
    let state_type = match path.file_name().and_then(std::ffi::OsStr::to_str) {
        Some(SETTINGS_FILE_GLOBAL) => 0,
        Some(SETTINGS_FILE_SYSTEM) => 1,
        Some(SETTINGS_FILE_SECURE) => 2,
        Some(SETTINGS_FILE_SSAID) => 3,
        Some(SETTINGS_FILE_CONFIG) => 4,
        _ => return Err(native_handler_runtime::CallbackFailure::new(io::Error::new(
            io::ErrorKind::InvalidInput, "SettingsState Registry path has no original table key"))),
    };
    let user = path.parent().and_then(Path::file_name).and_then(std::ffi::OsStr::to_str)
        .and_then(|value| value.parse::<u32>().ok()).ok_or_else(||
            native_handler_runtime::CallbackFailure::new(io::Error::new(io::ErrorKind::InvalidInput,
                "SettingsState Registry path has no original user key")))?;
    let base = native_file_path_client::FilePath::from_native_path(path)
        .map_err(native_atomic_file_sdk::into_callback_failure)?;
    AtomicFile::with_commit_tag(base, &format!("settings-{state_type}-{user}"))
}

fn config_name(namespace: &str, name: &str) -> String {
    format!("{namespace}/{name}")
}

fn split_config_name(composite_name: &str) -> (&str, &str) {
    composite_name
        .split_once('/')
        .unwrap_or((composite_name, ""))
}

fn concrete_user_id(user_id: i32) -> Result<u32, SettingsReadError> {
    u32::try_from(user_id).map_err(|_| SettingsReadError::InvalidUserId { user_id })
}

// Same original SettingsProvider.mLock at every existing authority read/write entrance.
// The short Rust borrow ends before RemoteCallback; a separately held acquisition of this
// SAME monitor keeps the original synchronized scope across synchronous reentry.
struct AuthorityLock {
    monitor: native_monitor_client::Monitor,
    fields: Mutex<AuthorityState>,
}
struct AuthorityGuard<'a> {
    // Fields must retire before the monitor acquisition, including poisoned/error unwinds.
    fields: MutexGuard<'a, AuthorityState>,
    _monitor: native_monitor_client::Guard<'a>,
}
impl std::ops::Deref for AuthorityGuard<'_> {
    type Target = AuthorityState;
    fn deref(&self) -> &AuthorityState { &self.fields }
}
impl std::ops::DerefMut for AuthorityGuard<'_> {
    fn deref_mut(&mut self) -> &mut AuthorityState { &mut self.fields }
}
impl AuthorityLock {
    fn new(fields: AuthorityState) -> Self {
        Self { monitor: native_monitor_client::Monitor::new(), fields: Mutex::new(fields) }
    }
    fn lock(&self) -> std::sync::LockResult<AuthorityGuard<'_>> {
        let monitor = self.monitor.enter();
        match self.fields.lock() {
            Ok(fields) => Ok(AuthorityGuard { fields, _monitor: monitor }),
            Err(poisoned) => Err(std::sync::PoisonError::new(
                AuthorityGuard { fields: poisoned.into_inner(), _monitor: monitor })),
        }
    }
}

fn lock_authority(mutex: &AuthorityLock) -> Result<AuthorityGuard<'_>, SettingsReadError> {
    mutex
        .lock()
        .map_err(|_| SettingsReadError::AuthorityPoisoned)
}

#[cfg(target_os = "android")]
fn binary_xml_default() -> Result<bool, SettingsReadError> {
    rustutils::system_properties::read_bool(BINARY_XML_PROPERTY, true).map_err(|error| {
        SettingsReadError::AuthorityConfiguration {
            detail: error.to_string(),
        }
    })
}

#[cfg(target_os = "android")]
fn debuggable_default() -> Result<bool, SettingsReadError> {
    rustutils::system_properties::read_bool(DEBUGGABLE_PROPERTY, false).map_err(|error| {
        SettingsReadError::AuthorityConfiguration {
            detail: error.to_string(),
        }
    })
}

#[cfg(not(target_os = "android"))]
fn binary_xml_default() -> Result<bool, SettingsReadError> {
    let _ = BINARY_XML_PROPERTY;
    Ok(true)
}

#[cfg(not(target_os = "android"))]
fn debuggable_default() -> Result<bool, SettingsReadError> {
    let _ = DEBUGGABLE_PROPERTY;
    Ok(true)
}

fn generation_backing_store_limit(max_supported_users: u32) -> u32 {
    max_supported_users
        .saturating_add(2)
        .saturating_mul(2)
        .saturating_add(2)
        .clamp(8, 38)
}

fn current_time_millis() -> i64 {
    use std::time::{SystemTime, UNIX_EPOCH};

    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    i64::try_from(millis).unwrap_or(i64::MAX)
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum ObserverKey {
    Global(String),
    SecureAllUsers(BTreeSet<String>),
    ConfigNamespace(String),
}

struct RegisteredObserver {
    key: ObserverKey,
    active: Arc<AtomicBool>,
    executor: Arc<dyn Executor>,
    listener: Arc<dyn SettingsChangeListener>,
}

struct RegisteredDeviceConfigMonitor {
    id: u64,
    active: Arc<AtomicBool>,
    endpoint: MonitorEndpoint,
}

#[derive(Clone)]
enum MonitorEndpoint {
    // Existing injected sample API only. Production stores the actual RemoteCallback below,
    // whose listener (in Framework Settings.Config) alone selects the caller's executor.
    Injected { executor: Arc<dyn Executor>, callback: Arc<dyn DeviceConfigMonitorCallback> },
    #[cfg(target_os = "android")]
    Remote(native_remote_callback_client::RemoteCallback),
}

type DeviceConfigMonitorDelivery = (
    u64,
    Arc<AtomicBool>,
    MonitorEndpoint,
);

type ObserverDelivery = (
    u64,
    Arc<AtomicBool>,
    Arc<dyn Executor>,
    Arc<dyn SettingsChangeListener>,
);

fn matching_deliveries(
    registry: &ObserverRegistry,
    change: &SettingsChange,
) -> Vec<ObserverDelivery> {
    registry
        .observers
        .iter()
        .filter(|(_, observer)| observer_matches(&observer.key, change))
        .map(|(id, observer)| {
            (
                *id,
                observer.active.clone(),
                observer.executor.clone(),
                observer.listener.clone(),
            )
        })
        .collect()
}

fn observer_matches(key: &ObserverKey, change: &SettingsChange) -> bool {
    match (key, change) {
        (ObserverKey::Global(registered), SettingsChange::Global { name }) => registered == name,
        (ObserverKey::SecureAllUsers(names), SettingsChange::Secure { name, user_id: _ }) => {
            names.contains(name)
        }
        (
            ObserverKey::ConfigNamespace(registered),
            SettingsChange::DeviceConfigProperties(properties),
        ) => registered == properties.namespace(),
        _ => false,
    }
}

fn dispatch_deliveries(
    deliveries: Vec<ObserverDelivery>,
    change: SettingsChange,
) -> Vec<ObserverDispatchFailure> {
    let mut failures = Vec::new();
    for (id, active, executor, listener) in deliveries {
        if !active.load(Ordering::Acquire) {
            continue;
        }
        let callback_active = active.clone();
        let callback_change = change.clone();
        if let Err(error) = executor.execute(Box::new(move || {
            if callback_active.load(Ordering::Acquire) {
                listener.on_change(callback_change);
            }
        })) {
            failures.push(ObserverDispatchFailure {
                observer_id: id,
                detail: error.to_string(),
            });
        }
    }
    failures
}

#[derive(Default)]
struct ObserverRegistry {
    next_id: u64,
    observers: BTreeMap<u64, RegisteredObserver>,
}

impl ObserverRegistry {
    fn insert(
        &mut self,
        key: ObserverKey,
        executor: Arc<dyn Executor>,
        listener: Arc<dyn SettingsChangeListener>,
    ) -> (u64, Arc<AtomicBool>) {
        loop {
            self.next_id = self.next_id.wrapping_add(1);
            if self.next_id != 0 && !self.observers.contains_key(&self.next_id) {
                break;
            }
        }
        let id = self.next_id;
        let active = Arc::new(AtomicBool::new(true));
        self.observers.insert(
            id,
            RegisteredObserver {
                key,
                active: active.clone(),
                executor,
                listener,
            },
        );
        (id, active)
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum ProviderLifecycle {
    #[default]
    Constructed,
    HandlersAttached,
    Initialized(u64),
    Published(u64),
    Detached,
}

#[derive(Default)]
struct AuthorityState {
    generation_registry: generation_registry::GenerationRegistry,
    observers: ObserverRegistry,
    next_device_config_monitor_id: u64,
    device_config_monitor: Option<RegisteredDeviceConfigMonitor>,
    device_config_generations: BTreeMap<String, u64>,
    settings_generations: BTreeMap<(SettingsTable, u32), u64>,
    settings_name_generations: BTreeMap<(SettingsTable, u32, String), u64>,
    device_config_sync_disabled_until_reboot: bool,
    dispatch_failures: Vec<ObserverDispatchFailure>,
    persistence_failures: Vec<SettingsPersistenceFailure>,
    documents: BTreeMap<PathBuf, DocumentState>,
    pending_unloads: BTreeSet<PathBuf>,
    persistence_handler: Option<TypedHandler<SettingsProviderEvent>>,
    notification_handler: Option<NotificationQueue>,
    lifecycle: ProviderLifecycle,
}

#[cfg(test)]
mod tests {
    use super::*;
    use native_async_task_executor::{ExecutorError, ExecutorTask};
    use std::time::{SystemTime, UNIX_EPOCH};

    struct InlineExecutor;

    impl Executor for InlineExecutor {
        fn execute(&self, task: ExecutorTask) -> Result<(), ExecutorError> {
            task();
            Ok(())
        }
    }

    #[derive(Default)]
    struct QueueExecutor(Mutex<Vec<ExecutorTask>>);

    impl Executor for QueueExecutor {
        fn execute(&self, task: ExecutorTask) -> Result<(), ExecutorError> {
            self.0.lock().unwrap().push(task);
            Ok(())
        }
    }

    impl QueueExecutor {
        fn run(&self) {
            for task in std::mem::take(&mut *self.0.lock().unwrap()) {
                task();
            }
        }
    }

    fn temporary_data_root(name: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "native-settings-{name}-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn secure_path(root: &Path, user_id: i32) -> PathBuf {
        root.join("system/users")
            .join(user_id.to_string())
            .join(SETTINGS_FILE_SECURE)
    }

    fn on_test_looper(test: impl FnOnce(&native_handler_runtime::Looper) + Send + 'static) {
        std::thread::spawn(move || {
            let looper = native_handler_runtime::Looper::prepare_current_thread().unwrap();
            test(&looper);
        })
        .join()
        .unwrap();
    }

    fn flush_scheduled_persist_for_test(provider: &NativeSettingsProvider, path: &Path) {
        {
            let mut authority = lock_authority(&provider.authority).unwrap();
            cancel_scheduled_persist_locked(&mut authority, path);
        }
        dispatch_persist_event(
            &provider.authority,
            path.to_owned(),
            provider.write_binary_xml,
        );
    }

    fn fixture() -> &'static [u8] {
        br#"<?xml version='1.0' encoding='UTF-8' standalone='yes' ?>
<settings version="220">
  <setting id="7" name="credential_service" value="old" package="owner.pkg"
      defaultValue="owner-default" defaultSysSet="false" tag="owner-tag"
      preserve_in_restore="true" />
  <setting id="10" name="unrelated" valueBase64="AAA=" package="other.pkg"
      defaultValue="other-default" defaultSysSet="true" tag="other-tag" />
</settings>
<namespaceHashes><namespaceHash namespace="privacy" bannedHash="123" /></namespaceHashes>"#
    }

    #[test]
    fn initialized_endpoint_serves_before_ack_but_not_before_startup_or_after_detach() {
        on_test_looper(|looper| {
            let provider = NativeSettingsProvider {
                user_system_root: PathBuf::from("/unused-settings-lifecycle-test"),
                write_binary_xml: true,
                debuggable: false,
                max_generation_backing_stores: generation_backing_store_limit(1),
                authority: Arc::new(AuthorityLock::new(AuthorityState::default())),
            };
            assert!(provider.complete_provider_initialization(17).is_err());
            provider.attach_provider_handler(Handler::new(looper)).unwrap();
            assert!(provider.require_initialized_provider_endpoint(17).is_err());
            assert!(provider.complete_provider_publication(17).is_err());
            assert!(provider.complete_provider_initialization(0).is_err());
            provider.complete_provider_initialization(17).unwrap();
            provider.require_initialized_provider_endpoint(17).unwrap();
            assert!(provider.require_initialized_provider_endpoint(18).is_err());
            assert!(provider.require_published_provider_endpoint(17).is_err());
            assert!(provider.complete_provider_initialization(17).is_err());
            assert!(provider.complete_provider_publication(18).is_err());
            assert!(provider.detach_provider_publication(18).is_err());
            let projections = provider.complete_provider_publication(17).unwrap();
            provider.require_published_provider_endpoint(17).unwrap();
            assert!(provider.complete_provider_publication(17).is_err());
            provider.detach_provider_publication(17).unwrap();
            assert!(provider.require_initialized_provider_endpoint(17).is_err());
            assert!(provider.require_published_provider_endpoint(17).is_err());
            assert!(provider.complete_provider_initialization(17).is_err());
            drop(projections);

            // Partial addService failure must also invalidate a ready-but-not-acknowledged owner.
            let provider = NativeSettingsProvider {
                user_system_root: PathBuf::from("/unused-settings-lifecycle-test"),
                write_binary_xml: true,
                debuggable: false,
                max_generation_backing_stores: generation_backing_store_limit(1),
                authority: Arc::new(AuthorityLock::new(AuthorityState::default())),
            };
            provider.attach_provider_handler(Handler::new(looper)).unwrap();
            provider.complete_provider_initialization(19).unwrap();
            provider.detach_provider_publication(19).unwrap();
            assert!(provider.require_initialized_provider_endpoint(19).is_err());
            assert!(provider.complete_provider_publication(19).is_err());
        });
    }

    #[test]
    fn system_put_preserves_document_and_applies_settings_state_metadata() {
        on_test_looper(|looper| {
            let root = temporary_data_root("put");
            let path = secure_path(&root, 10);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, fixture()).unwrap();
            let provider =
                NativeSettingsProvider::open_for_data_root_with_encoding(&root, true).unwrap();
            provider
                .attach_provider_handler(Handler::new(looper))
                .unwrap();

            let tracked = provider.settings_generation_data(
                SettingsTable::Secure, 10, "credential_service", true).unwrap().unwrap();
            let reader = native_memory_int_array_client::MemoryIntArray::from_owned_fd(
                tracked.array.duplicate_fd().unwrap()).unwrap();
            assert_eq!(reader.get(tracked.index).unwrap(), tracked.generation);

            assert!(provider
                .secure_put_string_for_user(10, "credential_service", Some("new"))
                .unwrap());
            assert_eq!(
                provider
                    .secure_get_string_for_user(10, "credential_service")
                    .unwrap(),
                Some("new".to_owned())
            );
            assert_eq!(reader.get(tracked.index).unwrap(), tracked.generation.wrapping_add(1));
            flush_scheduled_persist_for_test(&provider, &path);
            let bytes = read_atomic_bytes(&path).unwrap().unwrap();
            assert!(bytes.starts_with(ABX_MAGIC));
            let document = parse_settings_document(&bytes).unwrap();
            let changed = document.setting("credential_service").unwrap();
            assert_eq!(changed.id, "11");
            assert_eq!(changed.value, Some(JavaString::from_rust("new")));
            assert_eq!(changed.default_value, Some(JavaString::from_rust("new")));
            assert_eq!(changed.package_name, SYSTEM_PACKAGE_NAME);
            assert_eq!(changed.tag, None);
            assert!(changed.default_from_system);
            assert!(changed.preserve_in_restore);
            let unrelated = document.setting("unrelated").unwrap();
            assert_eq!(unrelated.id, "10");
            assert_eq!(unrelated.value, Some(JavaString(vec![0])));
            assert_eq!(unrelated.package_name, "other.pkg");
            assert_eq!(document.namespace_hashes.len(), 1);
            assert_eq!(document.namespace_hashes[0].namespace, "privacy");
            // AOSP Setting.shouldPreserveSetting clears preserve-in-restore on the
            // first same-value system reinitialization: this is still a mutation.
            assert!(provider.secure_put_string_for_user(10, "credential_service", Some("new"))
                .unwrap());
            assert_eq!(reader.get(tracked.index).unwrap(), tracked.generation.wrapping_add(2));
            assert!(provider.secure_put_string_for_user(10, "credential_service", Some("new"))
                .unwrap());
            assert_eq!(reader.get(tracked.index).unwrap(), tracked.generation.wrapping_add(2));
            let missing = provider.settings_generation_data(
                SettingsTable::Secure, 10, "native_generation_probe", false).unwrap().unwrap();
            provider.secure_put_string_for_user(10, "native_generation_probe", Some("present"))
                .unwrap();
            assert_eq!(missing.array.get(missing.index).unwrap(), missing.generation.wrapping_add(1));
            flush_scheduled_persist_for_test(&provider, &path);
            fs::remove_dir_all(root).unwrap();
        });
    }

    #[test]
    fn ordinary_secure_notifies_before_disk_and_critical_put_flushes() {
        on_test_looper(|looper| {
            let root = temporary_data_root("null");
            let path = secure_path(&root, 11);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, fixture()).unwrap();
            let provider =
                NativeSettingsProvider::open_for_data_root_with_encoding(&root, false).unwrap();
            provider
                .attach_provider_handler(Handler::new(looper))
                .unwrap();
            let observed = Arc::new(Mutex::new(Vec::new()));
            let observed_clone = observed.clone();
            let _registration = provider
                .observe_secure_for_all_users(
                    &["credential_service"],
                    Arc::new(InlineExecutor),
                    Arc::new(move |change| observed_clone.lock().unwrap().push(change)),
                )
                .unwrap();

            provider
                .secure_put_string_for_user(11, "credential_service", None)
                .unwrap();
            assert_eq!(
                provider
                    .secure_read_for_user(11, "credential_service")
                    .unwrap(),
                SettingValue::Present(None)
            );
            assert!(observed.lock().unwrap().is_empty());
            assert_eq!(
                parse_settings_document(&fs::read(&path).unwrap())
                    .unwrap()
                    .setting("credential_service")
                    .unwrap()
                    .value,
                Some(JavaString::from_rust("old"))
            );

            assert_eq!(
                looper.poll_once(0).unwrap(),
                native_handler_runtime::PollResult::Dispatched
            );
            assert_eq!(
                *observed.lock().unwrap(),
                vec![SettingsChange::Secure {
                    name: "credential_service".to_owned(),
                    user_id: 11,
                }]
            );
            assert_eq!(
                parse_settings_document(&fs::read(&path).unwrap())
                    .unwrap()
                    .setting("credential_service")
                    .unwrap()
                    .value,
                Some(JavaString::from_rust("old"))
            );

            provider
                .secure_put_string_for_user(11, USER_SETUP_COMPLETE, Some("1"))
                .unwrap();
            let bytes = fs::read(path).unwrap();
            assert!(!bytes.starts_with(ABX_MAGIC));
            let document = parse_settings_document(&bytes).unwrap();
            let changed = document.setting("credential_service").unwrap();
            assert_eq!(changed.value, None);
            assert_eq!(changed.default_value, None);
            assert_eq!(changed.package_name, SYSTEM_PACKAGE_NAME);
            assert_eq!(changed.tag, None);
            assert!(!changed.default_from_system);
            fs::remove_dir_all(root).unwrap();
        });
    }

    #[test]
    fn corrupt_primary_recovers_fallback_before_mutation() {
        on_test_looper(|looper| {
            let root = temporary_data_root("fallback");
            let path = secure_path(&root, 12);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, b"broken").unwrap();
            fs::write(settings_fallback_file(&path), fixture()).unwrap();
            let provider =
                NativeSettingsProvider::open_for_data_root_with_encoding(&root, true).unwrap();
            provider
                .attach_provider_handler(Handler::new(looper))
                .unwrap();
            provider
                .secure_put_string_for_user(12, "credential_service_primary", Some("component"))
                .unwrap();
            assert_eq!(
                provider
                    .secure_get_string_for_user(12, "credential_service")
                    .unwrap(),
                Some("old".to_owned())
            );
            assert_eq!(
                provider
                    .secure_get_string_for_user(12, "credential_service_primary")
                    .unwrap(),
                Some("component".to_owned())
            );
            fs::remove_dir_all(root).unwrap();
        });
    }

    #[test]
    fn failed_register_then_read_leaves_no_observer() {
        let root = temporary_data_root("registration-failure");
        let global = root.join("system/users/0").join(SETTINGS_FILE_GLOBAL);
        fs::create_dir_all(global.parent().unwrap()).unwrap();
        fs::write(&global, b"broken").unwrap();
        let provider = NativeSettingsProvider {
            user_system_root: root.join("system/users"),
            write_binary_xml: true,
            debuggable: false,
            max_generation_backing_stores: generation_backing_store_limit(1),
            authority: Arc::new(AuthorityLock::new(AuthorityState::default())),
        };
        let queue = Arc::new(QueueExecutor::default());
        let observed = Arc::new(Mutex::new(Vec::new()));
        let observed_clone = observed.clone();
        assert!(provider
            .observe_global_then_read(
                "app_ops_constants",
                queue.clone(),
                Arc::new(move |change| observed_clone.lock().unwrap().push(change)),
            )
            .is_err());
        provider.notify_global_changed("app_ops_constants").unwrap();
        queue.run();
        assert!(observed.lock().unwrap().is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn registration_tokens_remove_only_their_exact_callback_slot() {
        on_test_looper(|looper| {
            let root = temporary_data_root("tokens");
            let provider =
                NativeSettingsProvider::open_for_data_root_with_encoding(&root, true).unwrap();
            provider
                .attach_provider_handler(Handler::new(looper))
                .unwrap();
            let queue = Arc::new(QueueExecutor::default());
            let count = Arc::new(Mutex::new(0_u32));
            let listener: Arc<dyn SettingsChangeListener> = {
                let count = count.clone();
                Arc::new(move |_change| *count.lock().unwrap() += 1)
            };
            let first = provider
                .observe_secure_for_all_users(
                    &["credential_service"],
                    queue.clone(),
                    listener.clone(),
                )
                .unwrap();
            let _second = provider
                .observe_secure_for_all_users(&["credential_service"], queue.clone(), listener)
                .unwrap();
            provider
                .notify_secure_changed(0, "credential_service")
                .unwrap();
            drop(first);
            assert_eq!(
                looper.poll_once(0).unwrap(),
                native_handler_runtime::PollResult::Dispatched
            );
            queue.run();
            assert_eq!(*count.lock().unwrap(), 1);
            fs::remove_dir_all(root).unwrap();
        });
    }

    #[test]
    fn device_config_deleted_name_is_present_null_in_change_payload() {
        let root = temporary_data_root("config-delete");
        let provider =
            NativeSettingsProvider::open_for_data_root_with_encoding(&root, true).unwrap();
        let observed = Arc::new(Mutex::new(Vec::new()));
        let observed_clone = observed.clone();
        let (_registration, _initial) = provider
            .observe_device_config_then_read(
                "privacy",
                &["deleted"],
                Arc::new(InlineExecutor),
                Arc::new(move |change| observed_clone.lock().unwrap().push(change)),
            )
            .unwrap();
        provider
            .notify_device_config_changed("privacy", &["deleted"])
            .unwrap();
        let SettingsChange::DeviceConfigProperties(properties) =
            observed.lock().unwrap().pop().unwrap()
        else {
            panic!("expected DeviceConfig properties")
        };
        assert_eq!(properties.generation(), 1);
        assert_eq!(properties.value("deleted"), SettingValue::Present(None));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn device_config_read_returns_value_and_namespace_generation_atomically() {
        let root = temporary_data_root("config-generation");
        let config = root.join("system/users/0").join(SETTINGS_FILE_CONFIG);
        fs::create_dir_all(config.parent().unwrap()).unwrap();
        fs::write(
            &config,
            br#"<settings version="220"><setting id="1" name="privacy/safety_label_change_notifications_enabled" value="true" package="com.android.shell" /></settings>"#,
        )
        .unwrap();
        let provider =
            NativeSettingsProvider::open_for_data_root_with_encoding(&root, true).unwrap();

        let initial = provider
            .device_config_read_snapshot("privacy", "safety_label_change_notifications_enabled")
            .unwrap();
        assert_eq!(initial.generation(), 0);
        assert_eq!(
            initial.value(),
            &SettingValue::Present(Some("true".to_owned()))
        );

        provider
            .notify_device_config_changed("privacy", &["safety_label_change_notifications_enabled"])
            .unwrap();
        let updated = provider
            .device_config_read_snapshot("privacy", "safety_label_change_notifications_enabled")
            .unwrap();
        assert_eq!(updated.generation(), 1);
        assert_eq!(updated.value(), initial.value());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn device_config_mutations_publish_generation_value_and_deletion_from_one_cut() {
        on_test_looper(|looper| {
            let root = temporary_data_root("config-mutation");
            let provider =
                NativeSettingsProvider::open_for_data_root_with_encoding(&root, false).unwrap();
            provider
                .attach_provider_handler(Handler::new(looper))
                .unwrap();
            let observed = Arc::new(Mutex::new(Vec::new()));
            let observed_clone = observed.clone();
            let (_registration, initial) = provider
                .observe_device_config_then_read(
                    "privacy",
                    &["safety_label_change_notifications_enabled"],
                    Arc::new(InlineExecutor),
                    Arc::new(move |change| observed_clone.lock().unwrap().push(change)),
                )
                .unwrap();
            assert_eq!(initial.generation(), 0);
            let tracked = provider.config_generation_data("privacy/").unwrap().unwrap();
            let reader = native_memory_int_array_client::MemoryIntArray::from_owned_fd(
                tracked.array.duplicate_fd().unwrap()).unwrap();
            assert_eq!(reader.get(tracked.index).unwrap(), tracked.generation);

            assert!(provider
                .device_config_put_string(
                    "privacy",
                    "safety_label_change_notifications_enabled",
                    Some("true"),
                    false,
                    "com.android.shell",
                )
                .unwrap());
            let SettingsChange::DeviceConfigProperties(put) =
                observed.lock().unwrap().remove(0)
            else {
                panic!("expected put properties")
            };
            assert_eq!(put.generation(), 1);
            assert_eq!(reader.get(tracked.index).unwrap(), tracked.generation.wrapping_add(1));
            assert!(put.get_boolean("safety_label_change_notifications_enabled", false));

            assert!(provider
                .device_config_delete_string(
                    "privacy",
                    "safety_label_change_notifications_enabled",
                    "com.android.shell",
                )
                .unwrap());
            let SettingsChange::DeviceConfigProperties(delete) =
                observed.lock().unwrap().remove(0)
            else {
                panic!("expected delete properties")
            };
            assert_eq!(delete.generation(), 2);
            assert_eq!(reader.get(tracked.index).unwrap(), tracked.generation.wrapping_add(2));
            assert_eq!(
                delete.value("safety_label_change_notifications_enabled"),
                SettingValue::Present(None)
            );
            fs::remove_dir_all(root).unwrap();
        });
    }

    #[test]
    fn device_config_set_all_honors_banned_hash_and_sync_disabled_authority() {
        on_test_looper(|looper| {
            let root = temporary_data_root("config-set-all");
            let config = root.join("system/users/0").join(SETTINGS_FILE_CONFIG);
            fs::create_dir_all(config.parent().unwrap()).unwrap();
            let requested = BTreeMap::from([(
                "privacy/enabled".to_owned(),
                Some(JavaString::from_rust("true")),
            )]);
            fs::write(
                &config,
                format!(
                    "<settings version=\"220\"></settings><namespaceHashes><namespaceHash namespace=\"privacy\" bannedHash=\"{}\" /></namespaceHashes>",
                    java_map_hash(&requested)
                ),
            )
            .unwrap();
            let provider =
                NativeSettingsProvider::open_for_data_root_with_encoding(&root, false).unwrap();
            provider
                .attach_provider_handler(Handler::new(looper))
                .unwrap();
            let values = BTreeMap::from([("enabled".to_owned(), Some("true".to_owned()))]);
            assert_eq!(
                provider
                    .device_config_set_all("privacy", &values, "com.android.shell")
                    .unwrap(),
                DeviceConfigSetAllResult::Failure
            );
            assert_eq!(
                provider
                    .device_config_get_string("privacy", "enabled")
                    .unwrap(),
                None
            );

            provider
                .device_config_set_sync_disabled_mode(DeviceConfigSyncDisabledMode::UntilReboot)
                .unwrap();
            let different = BTreeMap::from([("enabled".to_owned(), Some("false".to_owned()))]);
            assert_eq!(
                provider
                    .device_config_set_all("privacy", &different, "com.android.shell")
                    .unwrap(),
                DeviceConfigSetAllResult::Disabled
            );
            fs::remove_dir_all(root).unwrap();
        });
    }

    struct SystemPackages;

    impl DeviceConfigSystemPackageAuthority for SystemPackages {
        fn is_system_package(&self, package_name: &str) -> Result<bool, String> {
            Ok(package_name == SYSTEM_PACKAGE_NAME)
        }
    }

    #[test]
    fn device_config_list_and_reset_share_authority_generation_ban_and_sync_persistence() {
        on_test_looper(|looper| {
            let root = temporary_data_root("config-reset");
            let config = root.join("system/users/0").join(SETTINGS_FILE_CONFIG);
            fs::create_dir_all(config.parent().unwrap()).unwrap();
            fs::write(
                &config,
                br#"<settings version="220">
<setting id="1" name="privacy/system" value="false" defaultValue="true" package="android" defaultSysSet="true" />
<setting id="2" name="privacy/shell" value="changed" package="com.android.shell" />
<setting id="3" name="runtime/other" value="kept" package="com.android.shell" />
</settings>"#,
            )
            .unwrap();
            let provider =
                NativeSettingsProvider::open_for_data_root_with_encoding(&root, false).unwrap();
            provider
                .attach_provider_handler(Handler::new(looper))
                .unwrap();
            let observed = Arc::new(Mutex::new(Vec::new()));
            let observed_clone = observed.clone();
            let (_registration, initial) = provider
                .observe_device_config_then_read(
                    "privacy",
                    &[],
                    Arc::new(InlineExecutor),
                    Arc::new(move |change| observed_clone.lock().unwrap().push(change)),
                )
                .unwrap();
            assert_eq!(initial.generation(), 0);
            assert_eq!(provider.device_config_list_all().unwrap().len(), 3);

            assert_eq!(
                provider
                    .device_config_reset(
                        DeviceConfigResetMode::TrustedDefaults,
                        Some("privacy"),
                        0,
                        &SystemPackages,
                    )
                    .unwrap()
                    .len(),
                2
            );
            assert_eq!(
                provider
                    .device_config_get_string("privacy", "system")
                    .unwrap(),
                Some("true".to_owned())
            );
            assert_eq!(
                provider.device_config_read("privacy", "shell").unwrap(),
                SettingValue::Absent
            );
            assert_eq!(
                provider
                    .device_config_get_string("runtime", "other")
                    .unwrap(),
                Some("kept".to_owned())
            );
            assert_eq!(observed.lock().unwrap().len(), 2);
            assert_eq!(
                provider
                    .device_config_read_snapshot("privacy", "system")
                    .unwrap()
                    .generation(),
                2
            );

            let persisted = parse_settings_document(&fs::read(&config).unwrap()).unwrap();
            assert_eq!(
                persisted
                    .setting("privacy/system")
                    .unwrap()
                    .value_to_rust(&config)
                    .unwrap(),
                Some("true".to_owned())
            );
            assert!(persisted.setting("privacy/shell").is_none());
            assert_eq!(persisted.namespace_hashes.len(), 1);
            assert_eq!(persisted.namespace_hashes[0].namespace, "privacy/");
            fs::remove_dir_all(root).unwrap();
        });
    }

    #[test]
    fn secure_reset_is_per_user_tag_scoped_and_persisted_synchronously() {
        on_test_looper(|looper| {
            let root = temporary_data_root("secure-reset");
            let path = secure_path(&root, 12);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, fixture()).unwrap();
            let provider =
                NativeSettingsProvider::open_for_data_root_with_encoding(&root, false).unwrap();
            provider
                .attach_provider_handler(Handler::new(looper))
                .unwrap();

            assert_eq!(
                provider
                    .reset_secure_settings_for_user(
                        12,
                        SettingsResetMode::PackageDefaults,
                        "owner.pkg",
                        Some("owner-tag"),
                        &SystemPackages,
                    )
                    .unwrap(),
                1
            );
            assert_eq!(
                provider
                    .secure_get_string_for_user(12, "credential_service")
                    .unwrap(),
                Some("owner-default".to_owned())
            );
            assert_eq!(
                parse_settings_document(&fs::read(&path).unwrap())
                    .unwrap()
                    .setting("credential_service")
                    .unwrap()
                    .value_to_rust(&path)
                    .unwrap(),
                Some("owner-default".to_owned())
            );
            assert_eq!(
                provider
                    .secure_get_string_for_user(0, "credential_service")
                    .unwrap(),
                None
            );
            fs::remove_dir_all(root).unwrap();
        });
    }

    #[test]
    fn device_config_monitor_is_single_slot_public_filtered_and_generation_safe() {
        on_test_looper(|looper| {
            let root = temporary_data_root("config-monitor");
            let provider =
                NativeSettingsProvider::open_for_data_root_with_encoding(&root, false).unwrap();
            provider
                .attach_provider_handler(Handler::new(looper))
                .unwrap();
            let first_events = Arc::new(Mutex::new(Vec::new()));
            let first_events_clone = first_events.clone();
            let first = provider
                .register_device_config_monitor(
                    Arc::new(InlineExecutor),
                    Arc::new(move |event| first_events_clone.lock().unwrap().push(event)),
                )
                .unwrap();
            let events = Arc::new(Mutex::new(Vec::new()));
            let events_clone = events.clone();
            let second = provider
                .register_device_config_monitor(
                    Arc::new(InlineExecutor),
                    Arc::new(move |event| events_clone.lock().unwrap().push(event)),
                )
                .unwrap();
            drop(first);

            provider
                .report_device_config_access("android", "runtime")
                .unwrap();
            provider
                .report_device_config_access("android", "privacy")
                .unwrap();
            provider
                .device_config_set_all(
                    "privacy",
                    &BTreeMap::from([("enabled".to_owned(), Some("true".to_owned()))]),
                    "android",
                )
                .unwrap();
            assert!(first_events.lock().unwrap().is_empty());
            assert_eq!(
                *events.lock().unwrap(),
                vec![
                    DeviceConfigMonitorEvent::Access {
                        calling_package: "android".to_owned(),
                        namespace: "privacy".to_owned(),
                    },
                    DeviceConfigMonitorEvent::NamespaceUpdated {
                        namespace: "privacy".to_owned(),
                    },
                ]
            );

            drop(second);
            provider
                .report_device_config_access("android", "privacy")
                .unwrap();
            assert_eq!(events.lock().unwrap().len(), 2);
            fs::remove_dir_all(root).unwrap();
        });
    }

    #[test]
    fn legacy_database_blocks_empty_xml_authority_publication() {
        let root = temporary_data_root("legacy-db");
        let database = root.join("user_de/0/com.android.providers.settings/databases/settings.db");
        fs::create_dir_all(database.parent().unwrap()).unwrap();
        fs::write(&database, b"legacy sqlite authority").unwrap();

        assert!(matches!(
            NativeSettingsProvider::open_for_data_root_with_encoding(&root, false),
            Err(SettingsReadError::LegacyDatabaseMigrationRequired { path }) if path == database
        ));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn stale_fallback_schema_never_bypasses_upgrade_controller() {
        let root = temporary_data_root("stale-fallback");
        let global = root.join("system/users/0/settings_global.xml");
        fs::create_dir_all(global.parent().unwrap()).unwrap();
        fs::write(&global, b"not settings XML").unwrap();
        let fallback = settings_fallback_file(&global);
        fs::write(&fallback, b"<settings version=\"219\"></settings>").unwrap();

        assert!(matches!(
            NativeSettingsProvider::open_for_data_root_with_encoding(&root, false),
            Err(SettingsReadError::SettingsUpgradeRequired {
                path,
                found: 219,
                required: CURRENT_SETTINGS_VERSION,
            }) if path == fallback
        ));
        fs::remove_dir_all(root).unwrap();
    }
}
