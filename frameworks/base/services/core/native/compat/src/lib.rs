// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native owner for Android 14 platform compatibility changes.
//!
//! The owner keeps AOSP's early SystemServer construction order, synchronous override file,
//! target-SDK defaults, per-package evaluation, reporting de-duplication and existing native
//! Binder ABI. Package and ActivityManager facts are attached once their original owners start;
//! requests that arrive before those authorities are ready fail instead of using guessed state.

#![allow(missing_docs)]

#[cfg(not(native_services_image))]
extern crate self as native_platform_compat_runtime;
#[cfg(not(native_services_image))]
extern crate native_activity_manager_runtime;
#[cfg(not(native_services_image))]
extern crate native_package_state;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod binder_service;
mod explicit_intent_filter;
mod native_service;
mod persistence;
mod settings_provider_consumer;
mod system_server;

pub use binder_service::NativePlatformCompatBinderService;
pub use explicit_intent_filter::ExplicitIntentFilterCompatSource;
pub use native_service::NativePlatformCompatService;
pub use settings_provider_consumer::{SettingsProviderCompatFactsSource};
#[cfg(not(native_services_image))]
pub use settings_provider_consumer::{SettingsProviderCompatChangeProjection};
pub use system_server::{NativePlatformCompatSystemServerComposition};
#[cfg(not(native_services_image))]
pub use system_server::{
    NativePlatformCompatPublishedBinders,
    NativePlatformCompatSystemServerDependencies,
    PLATFORM_COMPAT_PUBLICATION_ORDER,
};

use crate::native_activity_manager_runtime::broadcast::BroadcastCompatSource;
use crate::native_activity_manager_runtime::pending_intent::PendingIntentCompatSource;
use crate::native_activity_manager_runtime::process::{ProcessCompatSource, ProcessStartSpec,
    ProcessRecordCreationInfo};
use crate::native_activity_manager_runtime::services::ServiceCompatSource;
use native_framework::native_binder_process::BinderCallingIdentity;
use crate::native_package_state::abi::{AbiBitness, PackageProcessInstructionSetKind};
use parking_lot::{Mutex, ReentrantMutex, RwLock};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{c_char, CString};
use std::fmt::{self, Write as _};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

pub const PLATFORM_COMPAT_SERVICE: &str = "platform_compat";
pub const PLATFORM_COMPAT_NATIVE_SERVICE: &str = "platform_compat_native";

pub const LOG_COMPAT_CHANGE: &str = "android.permission.LOG_COMPAT_CHANGE";
pub const READ_COMPAT_CHANGE_CONFIG: &str = "android.permission.READ_COMPAT_CHANGE_CONFIG";
pub const OVERRIDE_COMPAT_CHANGE_CONFIG: &str = "android.permission.OVERRIDE_COMPAT_CHANGE_CONFIG";
pub const OVERRIDE_COMPAT_CHANGE_CONFIG_ON_RELEASE_BUILD: &str =
    "android.permission.OVERRIDE_COMPAT_CHANGE_CONFIG_ON_RELEASE_BUILD";
pub const DUMP: &str = "android.permission.DUMP";
pub const PACKAGE_USAGE_STATS: &str = "android.permission.PACKAGE_USAGE_STATS";

pub const DYNAMIC_RECEIVER_EXPLICIT_EXPORT_REQUIRED: i64 = 161_145_287;
pub const ENFORCE_INTENTS_TO_MATCH_INTENT_FILTERS: i64 = 161_252_188;
const GWP_ASAN_CHANGE_ID: i64 = 135_634_846;
const NATIVE_HEAP_POINTER_TAGGING_CHANGE_ID: i64 = 135_754_954;
const NATIVE_MEMTAG_ASYNC_CHANGE_ID: i64 = 135_772_972;
const NATIVE_MEMTAG_SYNC_CHANGE_ID: i64 = 177_438_394;
const NATIVE_HEAP_ZERO_INIT_CHANGE_ID: i64 = 178_038_272;
const MEMORY_TAG_LEVEL_TBI: u32 = 1 << 19;
const MEMORY_TAG_LEVEL_ASYNC: u32 = 2 << 19;
const MEMORY_TAG_LEVEL_SYNC: u32 = 3 << 19;
const GWP_ASAN_LEVEL_LOTTERY: u32 = 1 << 21;
const GWP_ASAN_LEVEL_ALWAYS: u32 = 2 << 21;
const GWP_ASAN_LEVEL_DEFAULT: u32 = 3 << 21;
const NATIVE_HEAP_ZERO_INIT_ENABLED: u32 = 1 << 23;
const PER_USER_RANGE: i32 = 100_000;

const REPORT_STATE_ENABLED: i32 = 1;
const REPORT_STATE_DISABLED: i32 = 2;
const REPORT_STATE_LOGGED: i32 = 3;

extern "C" {
    fn native_platform_compat_write_report(uid: i32, change_id: i64, state: i32, source: i32);
    fn native_platform_compat_is_debuggable_build() -> bool;
    fn native_platform_compat_is_final_build() -> bool;
    fn native_platform_compat_platform_target_sdk() -> i32;
    fn native_platform_compat_memtag_app_override(package_name: *const c_char) -> i32;
    fn native_platform_compat_memtag_app_default() -> i32;
    fn native_platform_compat_memtag_default() -> i32;
    fn native_platform_compat_supports_memory_tagging() -> bool;
    fn native_platform_compat_supports_tagged_pointers() -> bool;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum MemtagPropertyValue {
    Other,
    Sync,
    Async,
    Off,
}

impl MemtagPropertyValue {
    fn from_bridge(value: i32) -> Result<Self, String> {
        match value {
            0 => Ok(Self::Other),
            1 => Ok(Self::Sync),
            2 => Ok(Self::Async),
            3 => Ok(Self::Off),
            value => Err(format!(
                "Native memory-tag property bridge returned invalid value {value}"
            )),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum MemoryTagLevel {
    None,
    Tbi,
    Async,
    Sync,
}

impl MemoryTagLevel {
    fn runtime_flags(self) -> u32 {
        match self {
            Self::None => 0,
            Self::Tbi => MEMORY_TAG_LEVEL_TBI,
            Self::Async => MEMORY_TAG_LEVEL_ASYNC,
            Self::Sync => MEMORY_TAG_LEVEL_SYNC,
        }
    }
}

trait MemorySafetyPlatformFacts {
    fn app_override(&self, package_name: &str) -> Result<MemtagPropertyValue, String>;
    fn app_default(&self) -> Result<MemtagPropertyValue, String>;
    fn platform_default(&self) -> Result<MemtagPropertyValue, String>;
    fn supports_memory_tagging(&self) -> bool;
    fn supports_tagged_pointers(&self) -> bool;
    fn is_debuggable_build(&self) -> bool;
}

struct AndroidMemorySafetyPlatformFacts;

impl MemorySafetyPlatformFacts for AndroidMemorySafetyPlatformFacts {
    fn app_override(&self, package_name: &str) -> Result<MemtagPropertyValue, String> {
        let package_name = CString::new(package_name)
            .map_err(|_| "memory-safety package name contains NUL".to_owned())?;
        MemtagPropertyValue::from_bridge(unsafe {
            native_platform_compat_memtag_app_override(package_name.as_ptr())
        })
    }

    fn app_default(&self) -> Result<MemtagPropertyValue, String> {
        MemtagPropertyValue::from_bridge(unsafe { native_platform_compat_memtag_app_default() })
    }

    fn platform_default(&self) -> Result<MemtagPropertyValue, String> {
        MemtagPropertyValue::from_bridge(unsafe { native_platform_compat_memtag_default() })
    }

    fn supports_memory_tagging(&self) -> bool {
        unsafe { native_platform_compat_supports_memory_tagging() }
    }

    fn supports_tagged_pointers(&self) -> bool {
        unsafe { native_platform_compat_supports_tagged_pointers() }
    }

    fn is_debuggable_build(&self) -> bool {
        unsafe { native_platform_compat_is_debuggable_build() }
    }
}

#[derive(Clone, Copy)]
struct MemoryTagRequest<'a> {
    package_name: &'a str,
    manifest_mode: i32,
    allows_pointer_tagging: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PackageOverride {
    min_version_code: i64,
    max_version_code: i64,
    enabled: bool,
}

impl Default for PackageOverride {
    fn default() -> Self {
        Self {
            min_version_code: i64::MIN,
            max_version_code: i64::MAX,
            enabled: false,
        }
    }
}

impl PackageOverride {
    pub fn new(
        min_version_code: i64,
        max_version_code: i64,
        enabled: bool,
    ) -> Result<Self, CompatError> {
        if min_version_code > max_version_code {
            return Err(CompatError::InvalidArgument(
                "minVersionCode must not be larger than maxVersionCode".to_owned(),
            ));
        }
        Ok(Self {
            min_version_code,
            max_version_code,
            enabled,
        })
    }

    pub fn unbounded(enabled: bool) -> Self {
        Self {
            enabled,
            ..Self::default()
        }
    }

    pub fn min_version_code(self) -> i64 {
        self.min_version_code
    }

    pub fn max_version_code(self) -> i64 {
        self.max_version_code
    }

    pub fn is_enabled(self) -> bool {
        self.enabled
    }

    pub fn evaluate(self, version_code: i64) -> EvaluatedOverride {
        if (self.min_version_code..=self.max_version_code).contains(&version_code) {
            if self.enabled {
                EvaluatedOverride::Enabled
            } else {
                EvaluatedOverride::Disabled
            }
        } else {
            EvaluatedOverride::Undefined
        }
    }

    pub fn evaluate_for_all_versions(self) -> EvaluatedOverride {
        if self.min_version_code == i64::MIN && self.max_version_code == i64::MAX {
            if self.enabled {
                EvaluatedOverride::Enabled
            } else {
                EvaluatedOverride::Disabled
            }
        } else {
            EvaluatedOverride::Undefined
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EvaluatedOverride {
    Undefined,
    Enabled,
    Disabled,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CompatApplication {
    pub uid: i32,
    pub package_name: String,
    pub target_sdk_version: i32,
    pub version_code: i64,
    pub debuggable: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CompatibilityChangeInfo {
    pub id: i64,
    pub name: Option<String>,
    pub enable_since_target_sdk: i32,
    pub disabled: bool,
    pub logging_only: bool,
    pub description: Option<String>,
    pub overridable: bool,
}

pub trait CompatPackageSource: Send + Sync + 'static {
    fn application(
        &self,
        package_name: Option<&[u16]>,
        user_id: i32,
    ) -> binder::Result<Option<CompatApplication>>;

    fn application_any_user(&self, package_name: &str)
        -> Result<Option<CompatApplication>, String>;
}

/// The narrow Package-to-PlatformCompat lifecycle edge.
///
/// Android 14's `PlatformCompat.registerPackageReceiver()` receives the three package broadcasts
/// below for every user and asks `CompatConfig` to re-evaluate the package's raw overrides.  The
/// Package owner remains the producer of those lifecycle facts; this owner only consumes them.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CompatPackageEvent {
    Added,
    Replaced,
    Removed,
}

pub trait CompatPackageLifecycleConsumer: Send + Sync + 'static {
    fn on_compat_package_event(
        &self,
        package_name: &str,
        event: CompatPackageEvent,
    ) -> Result<(), String>;
}

// Original PlatformCompat Context and generated Stub's cached PermissionEnforcer. Neither
// construction performs an ActivityManager lookup nor waits for an injected AM projection.
struct PermissionContext {
    context: native_framework::native_context_impl::NativeApplicationContext,
    enforcer: native_framework::native_context_impl::NativeContextPermissionEnforcer,
}

/// Narrow ActivityManager boundary used by PlatformCompat after a debug override mutation.
///
/// AOSP calls `IActivityManager.killUid(appId, USER_ALL, "PlatformCompat overrides")` after the
/// override has been committed. The ActivityManager implementation remains owned by D03's AMS
/// main chain; this owner only retains its original consumer boundary.
pub trait CompatProcessControl: Send + Sync + 'static {
    fn kill_uid(&self, app_id: i32, user_id: i32, reason: &str) -> Result<(), String>;
}

/// AppOps half of DumpUtils.checkUsageStatsPermission for non-system callers.
pub trait CompatUsageStatsSource: Send + Sync + 'static {
    fn note_get_usage_stats_allowed(&self, uid: i32) -> Result<bool, String>;
}

pub trait CompatChangeReportSink: Send + Sync + 'static {
    fn write_report(&self, uid: i32, change_id: i64, state: i32);
}

#[derive(Default)]
pub struct PlatformStatsReportSink;

impl CompatChangeReportSink for PlatformStatsReportSink {
    fn write_report(&self, uid: i32, change_id: i64, state: i32) {
        unsafe { native_platform_compat_write_report(uid, change_id, state, 2) }
    }
}

pub trait CompatChangeListener: Send + Sync + 'static {
    fn on_compat_change(&self, package_name: &str);
}

impl<F> CompatChangeListener for F
where
    F: Fn(&str) + Send + Sync + 'static,
{
    fn on_compat_change(&self, package_name: &str) {
        self(package_name)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CompatBuildInfo {
    pub debuggable_build: bool,
    pub final_build: bool,
    pub platform_target_sdk: i32,
}

impl CompatBuildInfo {
    pub fn android() -> Self {
        Self {
            debuggable_build: unsafe { native_platform_compat_is_debuggable_build() },
            final_build: unsafe { native_platform_compat_is_final_build() },
            platform_target_sdk: unsafe { native_platform_compat_platform_target_sdk() },
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CompatPaths {
    pub config_directories: Vec<PathBuf>,
    pub static_overrides_file: PathBuf,
    pub dynamic_overrides_file: PathBuf,
}

impl CompatPaths {
    /// Builds Android paths from ApexManager's authoritative active-APEX mount list.
    ///
    /// The caller must pass the mounts returned by the shared APEX owner. Walking `/apex` here
    /// would create a second, subtly different active-module authority (including stale/versioned
    /// mounts), unlike CompatConfig's `ApexManager.getActiveApexInfos()` construction path.
    pub fn android(active_apex_mounts: impl IntoIterator<Item = PathBuf>) -> Self {
        let mut config_directories = vec![
            PathBuf::from("/system/etc/compatconfig"),
            PathBuf::from("/system/system_ext/etc/compatconfig"),
        ];
        config_directories.extend(
            active_apex_mounts
                .into_iter()
                .map(|mount| mount.join("etc/compatconfig")),
        );
        Self {
            config_directories,
            static_overrides_file: PathBuf::from(
                "/product/etc/appcompat/compat_framework_overrides.xml",
            ),
            dynamic_overrides_file: PathBuf::from(
                "/data/misc/appcompat/compat_framework_overrides.xml",
            ),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CompatPackageOverride {
    pub package_name: String,
    pub change_id: i64,
    pub package_override: PackageOverride,
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct CompatOverrideRemoval {
    pub package_name: String,
    pub change_id: i64,
}

#[derive(Debug)]
pub enum CompatError {
    Binder(Box<binder::Status>),
    Security(String),
    InvalidArgument(String),
    NotReady(String),
    Package(String),
    Failed(String),
    Cache(native_framework::native_compat_changes_client::PropertyWriteError),
}

impl CompatError {
    pub(crate) fn native_status(&self) -> i32 {
        match self {
            Self::Binder(error) => match error.exception_code() {
                binder::ExceptionCode::SECURITY => 1,
                binder::ExceptionCode::ILLEGAL_ARGUMENT => 2,
                _ => 3, // Legacy C++ diagnostic ABI; the Rust Binder path retains the status.
            },
            Self::Security(_) => 1,
            Self::InvalidArgument(_) => 2,
            Self::NotReady(_) | Self::Package(_) | Self::Failed(_) | Self::Cache(_) => 3,
        }
    }
}

impl fmt::Display for CompatError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Binder(error) => fmt::Display::fmt(error, formatter),
            Self::Security(message) => formatter.write_str(message),
            Self::InvalidArgument(message) => formatter.write_str(message),
            Self::NotReady(message) => write!(formatter, "PlatformCompat is not ready: {message}"),
            Self::Package(message) => write!(formatter, "Package owner failed: {message}"),
            Self::Failed(message) => formatter.write_str(message),
            Self::Cache(error) => fmt::Display::fmt(error, formatter),
        }
    }
}

impl std::error::Error for CompatError {}
impl From<binder::Status> for CompatError {
    fn from(error: binder::Status) -> Self { Self::Binder(Box::new(error)) }
}

#[derive(Clone, Debug)]
pub(crate) struct CompatChange {
    pub(crate) id: i64,
    pub(crate) name: Option<String>,
    pub(crate) enable_since_target_sdk: i32,
    pub(crate) disabled: bool,
    pub(crate) logging_only: bool,
    pub(crate) description: Option<String>,
    pub(crate) overridable: bool,
    pub(crate) raw_overrides: BTreeMap<String, PackageOverride>,
    pub(crate) evaluated_overrides: BTreeMap<String, bool>,
}

impl CompatChange {
    pub(crate) fn unknown(id: i64) -> Self {
        Self {
            id,
            name: None,
            enable_since_target_sdk: -1,
            disabled: false,
            logging_only: false,
            description: None,
            overridable: false,
            raw_overrides: BTreeMap::new(),
            evaluated_overrides: BTreeMap::new(),
        }
    }

    fn default_value(&self) -> bool {
        !self.disabled
    }

    fn is_enabled(&self, application: &CompatApplication) -> bool {
        if let Some(enabled) = self.evaluated_overrides.get(&application.package_name) {
            return *enabled;
        }
        if self.disabled {
            return false;
        }
        self.enable_since_target_sdk == -1
            || application.target_sdk_version >= self.enable_since_target_sdk
    }

    fn will_be_enabled(&self, package_name: &str) -> bool {
        self.raw_override_value(self.raw_overrides.get(package_name))
    }

    fn will_be_enabled_utf16(&self, package_name: &[u16]) -> bool {
        // Query the same override map. Existing owned keys are valid Unicode,
        // so an unpaired unit cannot equal a key; no lossy conversion or null substitution.
        self.raw_override_value(self.raw_overrides.iter().find(|(name, _)|
            name.encode_utf16().eq(package_name.iter().copied())).map(|(_, value)| value))
    }

    fn raw_override_value(&self, value: Option<&PackageOverride>) -> bool {
        match value.copied().map(PackageOverride::evaluate_for_all_versions) {
            Some(EvaluatedOverride::Enabled) => true,
            Some(EvaluatedOverride::Disabled) => false,
            Some(EvaluatedOverride::Undefined) | None => self.default_value(),
        }
    }

    fn dump_line(&self) -> String {
        let mut output = format!("ChangeId({}", self.id);
        if let Some(name) = &self.name {
            let _ = write!(output, "; name={name}");
        }
        if self.enable_since_target_sdk != -1 {
            let _ = write!(
                output,
                "; enableSinceTargetSdk={}",
                self.enable_since_target_sdk
            );
        }
        if self.disabled {
            output.push_str("; disabled");
        }
        if self.logging_only {
            output.push_str("; loggingOnly");
        }
        if !self.evaluated_overrides.is_empty() {
            output.push_str("; packageOverrides=");
            output.push_str(&format_evaluated_overrides(&self.evaluated_overrides));
        }
        if !self.raw_overrides.is_empty() {
            output.push_str("; rawOverrides=");
            output.push_str(&format_raw_overrides(&self.raw_overrides));
        }
        if self.overridable {
            output.push_str("; overridable");
        }
        output.push(')');
        output
    }
}

fn format_evaluated_overrides(overrides: &BTreeMap<String, bool>) -> String {
    let body = overrides
        .iter()
        .map(|(package_name, enabled)| format!("{package_name}={enabled}"))
        .collect::<Vec<_>>()
        .join(", ");
    format!("{{{body}}}")
}

fn format_raw_overrides(overrides: &BTreeMap<String, PackageOverride>) -> String {
    let body = overrides
        .iter()
        .map(|(package_name, package_override)| {
            let value = if package_override.min_version_code() == i64::MIN
                && package_override.max_version_code() == i64::MAX
            {
                package_override.is_enabled().to_string()
            } else {
                format!(
                    "[{},{},{}]",
                    package_override.min_version_code(),
                    package_override.max_version_code(),
                    package_override.is_enabled()
                )
            };
            format!("{package_name}={value}")
        })
        .collect::<Vec<_>>()
        .join(", ");
    format!("{{{body}}}")
}

#[derive(Default)]
struct CompatState {
    changes: BTreeMap<i64, CompatChange>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum OverrideAllowedState {
    Allowed,
    DeferredVerification,
    LoggingOnlyChange,
    PlatformTooOld,
    NotDebuggable,
    NonTargetSdk,
    TargetSdkTooHigh,
}

impl OverrideAllowedState {
    fn enforce(self, change_id: i64, package_name: &str) -> Result<(), CompatError> {
        // Android's OverrideAllowedState.enforce() deliberately accepts a deferred decision so
        // pre-install raw overrides can be persisted and evaluated on PACKAGE_ADDED/REPLACED.
        if matches!(self, Self::Allowed | Self::DeferredVerification) {
            return Ok(());
        }
        let reason = match self {
            Self::DeferredVerification => "the package is not installed",
            Self::LoggingOnlyChange => "the change is logging-only",
            Self::PlatformTooOld => "the platform is too old for this target-SDK change",
            Self::NotDebuggable => "the package is not debuggable",
            Self::NonTargetSdk => "a default-enabled non-target-SDK change cannot be overridden",
            Self::TargetSdkTooHigh => "the package target SDK is too high",
            Self::Allowed => unreachable!(),
        };
        Err(CompatError::Security(format!(
            "override of change {change_id} for {package_name:?} is not allowed: {reason}"
        )))
    }
}

struct ChangeReporter {
    sink: Arc<dyn CompatChangeReportSink>,
    owner: native_framework::ChangeReporter,
}

impl ChangeReporter {
    fn new(sink: Arc<dyn CompatChangeReportSink>) -> Self {
        Self { sink, owner: native_framework::ChangeReporter::new(2) }
    }

    fn report(&self, uid: i32, change_id: i64, state: i32) {
        self.owner.report_with(uid, change_id, state, || {
            self.sink.write_report(uid, change_id, state);
        });
    }

    fn reset(&self, uid: i32) {
        self.owner.reset(uid);
    }
}

mod settings_observer;

pub struct CompatAuthority {
    settings_observers: Mutex<settings_observer::SettingsObservers>,
    state: RwLock<CompatState>,
    mutation_lock: ReentrantMutex<()>,
    package_source: RwLock<Option<Arc<dyn CompatPackageSource>>>,
    permission_context: Option<PermissionContext>,
    process_control: RwLock<Option<Arc<dyn CompatProcessControl>>>,
    usage_stats_source: RwLock<Option<Arc<dyn CompatUsageStatsSource>>>,
    listeners: Mutex<BTreeMap<i64, Arc<dyn CompatChangeListener>>>,
    reporter: ChangeReporter,
    paths: CompatPaths,
    build: CompatBuildInfo,
    force_non_debuggable_final_build: AtomicBool,
    package_state_reconciled: AtomicBool,
    generation: AtomicU64,
}

impl CompatAuthority {
    /// The hardware capability shared with the Zygote memory-tagging checks.
    pub fn supports_memory_tagging(&self) -> bool {
        AndroidMemorySafetyPlatformFacts.supports_memory_tagging()
    }

    pub fn load_android(context: native_framework::native_context_impl::NativeApplicationContext,
        active_apex_mounts: impl IntoIterator<Item = PathBuf>) -> Result<Self, CompatError> {
        // IPlatformCompat.Stub's superclass constructor runs before CompatConfig.create.
        let enforcer = context.permission_enforcer()?;
        let mut owner = Self::load(
            CompatPaths::android(active_apex_mounts),
            CompatBuildInfo::android(),
            Arc::new(PlatformStatsReportSink),
        )?;
        owner.permission_context = Some(PermissionContext { context, enforcer });
        Ok(owner)
    }

    pub fn load(
        paths: CompatPaths,
        build: CompatBuildInfo,
        report_sink: Arc<dyn CompatChangeReportSink>,
    ) -> Result<Self, CompatError> {
        let mut state = CompatState::default();
        for directory in &paths.config_directories {
            Self::load_config_directory(&mut state, directory);
        }
        for change in state.changes.values_mut() {
            change.raw_overrides.clear();
            change.evaluated_overrides.clear();
        }
        Self::load_override_file(&mut state, &paths.static_overrides_file);

        let backup = persistence::backup_path(&paths.dynamic_overrides_file);
        if backup.exists() {
            if let Err(error) = fs::remove_file(&paths.dynamic_overrides_file) {
                if error.kind() != std::io::ErrorKind::NotFound {
                    log::warn!(
                        "could not remove stale PlatformCompat override file {}: {}",
                        paths.dynamic_overrides_file.display(),
                        error
                    );
                }
            }
            if let Err(error) = fs::rename(&backup, &paths.dynamic_overrides_file) {
                log::warn!(
                    "could not restore PlatformCompat override backup {}: {}",
                    backup.display(),
                    error
                );
            }
        }
        Self::load_override_file(&mut state, &paths.dynamic_overrides_file);

        let authority = Self {
            state: RwLock::new(state),
            mutation_lock: ReentrantMutex::new(()),
            package_source: RwLock::new(None),
            permission_context: None, // Configuration-only loader; production uses load_android.
            process_control: RwLock::new(None),
            usage_stats_source: RwLock::new(None),
            listeners: Mutex::new(BTreeMap::new()),
            reporter: ChangeReporter::new(report_sink),
            paths,
            build,
            settings_observers: Mutex::new(Vec::new()),
            force_non_debuggable_final_build: AtomicBool::new(false),
            // The persisted `validated` section is only a snapshot from the prior Package state.
            // Do not expose a production Binder endpoint until the authoritative Package owner has
            // rechecked those raw overrides after its own restore.
            package_state_reconciled: AtomicBool::new(false),
            generation: AtomicU64::new(1),
        };
        if authority.paths.static_overrides_file.exists() {
            authority.save_overrides_best_effort();
        }
        // CompatConfig.create invalidates after initOverrides, including an empty config.
        authority.invalidate_cache()?;
        Ok(authority)
    }

    fn load_config_directory(state: &mut CompatState, directory: &Path) {
        if !directory.is_dir() {
            log::debug!(
                "No PlatformCompat directory {}, skipping",
                directory.display()
            );
            return;
        }
        let entries = match fs::read_dir(directory) {
            Ok(entries) => entries,
            Err(error) => {
                log::error!(
                    "could not enumerate PlatformCompat directory {}: {}",
                    directory.display(),
                    error
                );
                return;
            }
        };
        for entry in entries {
            let path = match entry {
                Ok(entry) => entry.path(),
                Err(error) => {
                    log::error!("could not enumerate PlatformCompat config entry: {error}");
                    continue;
                }
            };
            match persistence::read_config(&path) {
                Ok(changes) => {
                    for change in changes {
                        state.changes.insert(change.id, change);
                    }
                }
                Err(error) => log::error!(
                    "error reading PlatformCompat config {}: {}",
                    path.display(),
                    error
                ),
            }
        }
    }

    fn load_override_file(state: &mut CompatState, path: &Path) {
        if !path.exists() {
            return;
        }
        match persistence::read_overrides(path) {
            Ok(overrides) => persistence::apply_loaded_overrides(&mut state.changes, overrides),
            Err(error) => log::warn!(
                "error processing PlatformCompat overrides {}: {}",
                path.display(),
                error
            ),
        }
    }

    pub fn attach_package_source(
        &self,
        source: Arc<dyn CompatPackageSource>,
    ) -> Result<(), CompatError> {
        let mut slot = self.package_source.write();
        if slot.is_some() {
            return Err(CompatError::Failed(
                "PlatformCompat Package source is already attached".to_owned(),
            ));
        }
        *slot = Some(source);
        self.package_state_reconciled
            .store(false, Ordering::Release);
        Ok(())
    }

    pub fn attach_process_control(
        &self,
        control: Arc<dyn CompatProcessControl>,
    ) -> Result<(), CompatError> {
        let mut slot = self.process_control.write();
        if slot.is_some() {
            return Err(CompatError::Failed(
                "PlatformCompat ActivityManager process control is already attached".to_owned(),
            ));
        }
        *slot = Some(control);
        Ok(())
    }

    pub fn attach_usage_stats_source(
        &self,
        source: Arc<dyn CompatUsageStatsSource>,
    ) -> Result<(), CompatError> {
        let mut slot = self.usage_stats_source.write();
        if slot.is_some() {
            return Err(CompatError::Failed(
                "PlatformCompat usage-stats AppOps source is already attached".to_owned(),
            ));
        }
        *slot = Some(source);
        Ok(())
    }

    pub(crate) fn attach_production_sources(
        &self,
        package_source: Arc<dyn CompatPackageSource>,
        process_control: Arc<dyn CompatProcessControl>,
        usage_stats_source: Arc<dyn CompatUsageStatsSource>,
    ) -> Result<(), CompatError> {
        // A SystemServer composition either owns every original dependency edge or none.  Holding
        // this fixed lock order prevents a failed duplicate attachment from leaving an authority
        // that looks partially production-ready.
        let mut package_slot = self.package_source.write();
        let mut process_slot = self.process_control.write();
        let mut usage_stats_slot = self.usage_stats_source.write();
        if package_slot.is_some()
            || process_slot.is_some()
            || usage_stats_slot.is_some()
        {
            return Err(CompatError::Failed(
                "PlatformCompat production sources are already attached".to_owned(),
            ));
        }
        *package_slot = Some(package_source);
        *process_slot = Some(process_control);
        *usage_stats_slot = Some(usage_stats_source);
        self.package_state_reconciled
            .store(false, Ordering::Release);
        Ok(())
    }

    fn packages(&self) -> Result<Arc<dyn CompatPackageSource>, CompatError> {
        self.package_source
            .read()
            .clone()
            .ok_or_else(|| CompatError::NotReady("Package authority is not attached".to_owned()))
    }

    fn application_any_user(
        &self,
        package_name: &str,
    ) -> Result<Option<CompatApplication>, CompatError> {
        let application = self
            .packages()?
            .application_any_user(package_name)
            .map_err(CompatError::Package)?;
        if let Some(application) = application.as_ref() {
            self.validate_application(package_name, None, application)?;
        }
        Ok(application)
    }

    fn application_for_user(
        &self,
        package_name: &str,
        user_id: i32,
    ) -> Result<Option<CompatApplication>, CompatError> {
        self.packages()?
            .application(Some(&package_name.to_utf16_vec()), user_id)
            .map_err(CompatError::from)
    }

    /// Re-evaluates every persisted raw override against the restored Package/User state.
    ///
    /// This is the one-time recovery counterpart of Android 14's later all-user package receiver.
    /// It must run after the Package source has restored its settings, manifests and users, and
    /// before final SystemServer readiness exposes the Package lifecycle consumer. Package events
    /// after this point use [`Self::recheck_overrides`] through
    /// [`CompatPackageLifecycleConsumer`].
    pub fn reconcile_package_overrides_after_restore(&self) -> Result<(), CompatError> {
        let _mutation = self.mutation_lock.lock();
        if self.package_state_reconciled.load(Ordering::Acquire) {
            return Err(CompatError::Failed(
                "persisted package overrides were already reconciled".to_owned(),
            ));
        }
        // Resolve the source first so an empty override set cannot accidentally certify an
        // unattached Package authority as ready.
        let _ = self.packages()?;
        let package_names = {
            let state = self.state.read();
            state
                .changes
                .values()
                .flat_map(|change| change.raw_overrides.keys().cloned())
                .collect::<BTreeSet<_>>()
        };
        for package_name in package_names {
            self.recheck_overrides(&package_name)?;
        }
        self.package_state_reconciled.store(true, Ordering::Release);
        Ok(())
    }

    /// Verifies the late PlatformCompat runtime graph after AOSP's early Binder publication.
    ///
    /// Android 14 registers both PlatformCompat service names before PackageManagerService and
    /// ActivityManagerService exist.  This check intentionally does *not* move that registration:
    /// it is for final SystemServer readiness and for handing Package the lifecycle consumer.
    /// A partially wired graph remains unready rather than receiving substitute facts.
    pub fn ensure_runtime_dependencies_ready(&self) -> Result<(), CompatError> {
        if self.package_source.read().is_none() {
            return Err(CompatError::NotReady(
                "Package authority is not attached".to_owned(),
            ));
        }
        if !self.package_state_reconciled.load(Ordering::Acquire) {
            return Err(CompatError::NotReady(
                "persisted package overrides have not been reconciled".to_owned(),
            ));
        }
        if self.permission_context.is_none() {
            return Err(CompatError::NotReady(
                "configuration-only Compat instance has no Framework Context".to_owned(),
            ));
        }
        if self.process_control.read().is_none() {
            return Err(CompatError::NotReady(
                "ActivityManager process control is not attached".to_owned(),
            ));
        }
        if self.usage_stats_source.read().is_none() {
            return Err(CompatError::NotReady(
                "usage-stats AppOps authority is not attached".to_owned(),
            ));
        }
        Ok(())
    }

    pub(crate) fn enforce_permission(
        &self,
        permission: &str,
        calling_pid: i32,
        calling_uid: u32,
    ) -> Result<(), CompatError> {
        self.permission_context()?.enforcer.enforce_permission(permission, calling_pid, calling_uid as i32)
            .map_err(CompatError::from)
    }

    pub(crate) fn has_permission(
        &self,
        permission: &str,
        calling_pid: i32,
        calling_uid: u32,
    ) -> Result<bool, CompatError> {
        self.permission_context()?.context.check_permission(Some(permission), calling_pid, calling_uid as i32)
            .map(|result| result == 0).map_err(CompatError::from)
    }

    fn permission_context(&self) -> Result<&PermissionContext, CompatError> {
        self.permission_context.as_ref().ok_or_else(|| CompatError::NotReady(
            "configuration-only Compat instance has no Framework Context".to_owned()))
    }

    pub(crate) fn enforce_query_permissions(
        &self,
        calling_pid: i32,
        calling_uid: u32,
    ) -> Result<(), CompatError> {
        self.permission_context()?.enforcer.enforce_permissions_all_of(
            &[LOG_COMPAT_CHANGE, READ_COMPAT_CHANGE_CONFIG], calling_pid, calling_uid as i32)
            .map_err(CompatError::from)
    }

    pub fn report_change_by_package_name(
        &self,
        change_id: i64,
        package_name: &str,
        user_id: i32,
    ) -> Result<(), CompatError> {
        if let Some(application) = self
            .packages()?
            .application(Some(&package_name.to_utf16_vec()), user_id)
            .map_err(CompatError::from)?
        {
            self.reporter
                .report(application.uid, change_id, REPORT_STATE_LOGGED);
        }
        Ok(())
    }

    pub fn report_change_by_uid(&self, change_id: i64, uid: i32) {
        self.reporter.report(uid, change_id, REPORT_STATE_LOGGED);
    }

    pub fn is_change_enabled_by_package_name(
        &self,
        change_id: i64,
        package_name: &str,
        user_id: i32,
    ) -> Result<bool, CompatError> {
        self.is_change_enabled_by_package_name_nullable(change_id,
            Some(&package_name.to_utf16_vec()), user_id)
    }

    /// Original `CompatChanges` package query permits a null String at runtime. PackageManager
    /// still performs its user/flags/cross-user preamble; a missing ApplicationInfo then uses
    /// `CompatChange.willBeEnabled(null)`, which returns that change's default value.
    pub fn is_change_enabled_by_package_name_nullable(
        &self,
        change_id: i64,
        package_name: Option<&[u16]>,
        user_id: i32,
    ) -> Result<bool, CompatError> {
        let application = self
            .packages()?
            .application(package_name, user_id)
            .map_err(CompatError::from)?;
        let Some(application) = application else {
            return Ok(match package_name {
                Some(package_name) => self.state.read().changes.get(&change_id)
                    .map_or(true, |change| change.will_be_enabled_utf16(package_name)),
                None => self.default_change_value(change_id),
            });
        };
        let enabled = self.is_change_enabled_for_application(change_id, &application);
        self.reporter.report(
            application.uid,
            change_id,
            if enabled {
                REPORT_STATE_ENABLED
            } else {
                REPORT_STATE_DISABLED
            },
        );
        Ok(enabled)
    }

    pub fn is_change_enabled_by_uid(&self, change_id: i64, uid: i32) -> Result<bool, CompatError> {
        self.query_uid(change_id, uid, || Ok(()))
    }

    pub(crate) fn is_change_enabled_by_uid_for_caller(&self, change_id: i64, uid: i32,
        pid: i32, calling_uid: u32) -> Result<bool, CompatError> {
        self.query_uid(change_id, uid, || self.enforce_query_permissions(pid, calling_uid))
    }

    fn query_uid(&self, change_id: i64, uid: i32,
        check: impl Fn() -> Result<(), CompatError>) -> Result<bool, CompatError> {
        check()?;
        let manager = self.permission_context()?.context.package_manager()?
            .ok_or_else(|| binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                Some("PlatformCompat Context PackageManager is null")))?;
        let names = manager.package_names_for_uid(uid)?;
        let Some(names) = names.filter(|names| !names.is_empty()) else {
            return Ok(self.default_change_value(change_id));
        };
        let mut all_enabled = true;
        // Original public method calls isChangeEnabledByPackageName for EVERY name, including
        // after false. Each call repeats permission checks and then takes fresh PMI metadata;
        // no up-front batch of ApplicationInfo hides removals or changes error/report ordering.
        for name in names {
            check()?;
            all_enabled &= self.is_change_enabled_by_package_name(change_id, &name, uid / PER_USER_RANGE)?;
        }
        Ok(all_enabled)
    }

    pub fn is_change_enabled_for_application(
        &self,
        change_id: i64,
        application: &CompatApplication,
    ) -> bool {
        self.state
            .read()
            .changes
            .get(&change_id)
            .map_or(true, |change| change.is_enabled(application))
    }

    pub fn is_change_enabled_while_parsing(
        &self,
        change_id: i64,
        package_name: &str,
        target_sdk_version: i32,
    ) -> bool {
        if !self.will_change_be_enabled(change_id, package_name) {
            return false;
        }
        self.is_change_enabled_for_application(
            change_id,
            &CompatApplication {
                uid: -1,
                package_name: package_name.to_owned(),
                target_sdk_version,
                version_code: 0,
                debuggable: false,
            },
        )
    }

    pub fn disabled_changes(&self, application: &CompatApplication) -> Vec<i64> {
        self.state
            .read()
            .changes
            .values()
            .filter(|change| !change.is_enabled(application))
            .map(|change| change.id)
            .collect()
    }

    pub fn disabled_changes_by_package_name(
        &self,
        package_name: &str,
        user_id: i32,
    ) -> Result<Vec<i64>, CompatError> {
        let application = self
            .packages()?
            .application(Some(&package_name.to_utf16_vec()), user_id)
            .map_err(CompatError::from)?
            .ok_or_else(|| {
                CompatError::InvalidArgument(format!(
                    "package {package_name:?} is not installed for user {user_id}"
                ))
            })?;
        Ok(self.disabled_changes(&application))
    }

    pub fn default_change_value(&self, change_id: i64) -> bool {
        self.state
            .read()
            .changes
            .get(&change_id)
            .map_or(true, CompatChange::default_value)
    }

    pub fn will_change_be_enabled(&self, change_id: i64, package_name: &str) -> bool {
        self.state
            .read()
            .changes
            .get(&change_id)
            .map_or(true, |change| change.will_be_enabled(package_name))
    }

    pub fn is_known_change_id(&self, change_id: i64) -> bool {
        self.state.read().changes.contains_key(&change_id)
    }

    pub fn lookup_change_id(&self, name: &str) -> i64 {
        self.state
            .read()
            .changes
            .values()
            .find(|change| change.name.as_deref() == Some(name))
            .map_or(-1, |change| change.id)
    }

    pub fn list_all_changes(&self) -> Vec<CompatibilityChangeInfo> {
        self.state
            .read()
            .changes
            .values()
            .map(|change| CompatibilityChangeInfo {
                id: change.id,
                name: change.name.clone(),
                enable_since_target_sdk: change.enable_since_target_sdk,
                disabled: change.disabled,
                logging_only: change.logging_only,
                description: change.description.clone(),
                overridable: change.overridable,
            })
            .collect()
    }

    pub fn dump_config_lines(&self) -> Vec<String> {
        let state = self.state.read();
        if state.changes.is_empty() {
            return vec!["No compat overrides.".to_owned()];
        }
        state
            .changes
            .values()
            .map(CompatChange::dump_line)
            .collect()
    }

    pub(crate) fn check_dump_access(
        &self,
        calling_pid: i32,
        calling_uid: u32,
    ) -> Result<Option<String>, CompatError> {
        if !self.has_permission(DUMP, calling_pid, calling_uid)? {
            return Ok(Some(format!(
                "Permission Denial: can't dump platform_compat from from pid={calling_pid}, \
                 uid={calling_uid} due to missing android.permission.DUMP permission"
            )));
        }

        let privileged_usage_stats_uid = matches!(calling_uid, 0 | 1000 | 1067 | 2000);
        if !privileged_usage_stats_uid {
            if !self.has_permission(PACKAGE_USAGE_STATS, calling_pid, calling_uid)? {
                return Ok(Some(format!(
                    "Permission Denial: can't dump platform_compat from from pid={calling_pid}, \
                     uid={calling_uid} due to missing \
                     android.permission.PACKAGE_USAGE_STATS permission"
                )));
            }
            let uid = i32::try_from(calling_uid).map_err(|_| {
                CompatError::Security(format!("Android UID {calling_uid} exceeds signed range"))
            })?;
            let allowed = self
                .usage_stats_source
                .read()
                .clone()
                .map(|source| source.note_get_usage_stats_allowed(uid))
                .transpose()
                .map_err(CompatError::Failed)?
                .unwrap_or(false);
            if !allowed {
                return Ok(Some(format!(
                    "Permission Denial: can't dump platform_compat from from pid={calling_pid}, \
                     uid={calling_uid} due to android:get_usage_stats app-op not allowed"
                )));
            }
        }

        // PlatformCompat performs these two explicit checks only after DumpUtils grants access.
        self.enforce_permission(READ_COMPAT_CHANGE_CONFIG, calling_pid, calling_uid)?;
        self.enforce_permission(LOG_COMPAT_CHANGE, calling_pid, calling_uid)?;
        Ok(None)
    }

    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    fn invalidate_cache(&self) -> Result<(), CompatError> {
        native_framework::native_compat_changes_client::invalidate().map_err(CompatError::Cache)?;
        self.generation.fetch_add(1, Ordering::AcqRel);
        Ok(())
    }

    pub fn reset_reporting(&self, uid: i32) {
        self.reporter.reset(uid);
    }

    pub fn register_listener(
        &self,
        change_id: i64,
        listener: Arc<dyn CompatChangeListener>,
    ) -> Result<bool, CompatError> {
        let _mutation = self.mutation_lock.lock();
        let already_known = self.state.read().changes.contains_key(&change_id);
        if !already_known {
            // Original computeIfAbsent invalidates BEFORE publishing the unknown change.
            self.invalidate_cache()?;
            self.state.write().changes.entry(change_id)
                .or_insert_with(|| CompatChange::unknown(change_id));
        }
        let mut listeners = self.listeners.lock();
        if listeners.contains_key(&change_id) {
            return Err(CompatError::Failed(format!(
                "listener for compatibility change {change_id} is already registered"
            )));
        }
        listeners.insert(change_id, listener);
        Ok(already_known)
    }

    /// Applies the debug/developer override shape used by `am compat` and IPlatformCompat.
    /// Disabled IDs win when the same ID is present in both sets, matching PlatformCompat's map
    /// construction order.
    pub fn set_overrides(
        &self,
        package_name: &str,
        enabled_change_ids: impl IntoIterator<Item = i64>,
        disabled_change_ids: impl IntoIterator<Item = i64>,
        caller_has_release_permission: bool,
        kill_package: bool,
    ) -> Result<(), CompatError> {
        let mut overrides = BTreeMap::new();
        for change_id in enabled_change_ids {
            overrides.insert(change_id, PackageOverride::unbounded(true));
        }
        for change_id in disabled_change_ids {
            overrides.insert(change_id, PackageOverride::unbounded(false));
        }
        self.add_debug_package_overrides(package_name, overrides, caller_has_release_permission)?;
        if kill_package {
            self.kill_package_best_effort(package_name);
        }
        Ok(())
    }

    /// Removes one debug override and optionally applies PlatformCompat's post-mutation UID kill.
    pub fn clear_override(
        &self,
        change_id: i64,
        package_name: &str,
        caller_has_release_permission: bool,
        kill_package: bool,
    ) -> Result<bool, CompatError> {
        let _mutation = self.mutation_lock.lock();
        let application = self.application_any_user(package_name)?;
        let mut notifications = Vec::new();
        let removed = {
            let mut state = self.state.write();
            match state.changes.get_mut(&change_id) {
                Some(change) if change.raw_overrides.contains_key(package_name) => {
                    self.override_allowed_state(
                        change,
                        application.as_ref(),
                        false,
                        caller_has_release_permission,
                    )
                    .enforce(change_id, package_name)?;
                    change.raw_overrides.remove(package_name);
                    if change.evaluated_overrides.remove(package_name).is_some() {
                        notifications.push((change_id, package_name.to_owned()));
                    }
                    true
                }
                Some(_) | None => false,
            }
        };
        self.notify_listeners(&notifications);
        if removed {
            self.save_overrides_best_effort();
            self.invalidate_cache()?;
        }
        drop(_mutation);
        if kill_package {
            self.kill_package_best_effort(package_name);
        }
        Ok(removed)
    }

    /// Removes every raw override for a package and optionally kills its appId for all users.
    pub fn clear_overrides(
        &self,
        package_name: &str,
        caller_has_release_permission: bool,
        kill_package: bool,
    ) -> Result<(), CompatError> {
        let _mutation = self.mutation_lock.lock();
        let application = self.application_any_user(package_name)?;
        let mut notifications = Vec::new();
        let mut removed = false;
        {
            let mut state = self.state.write();
            for change in state.changes.values_mut() {
                if !change.raw_overrides.contains_key(package_name) {
                    continue;
                }
                self.override_allowed_state(
                    change,
                    application.as_ref(),
                    false,
                    caller_has_release_permission,
                )
                .enforce(change.id, package_name)?;
                change.raw_overrides.remove(package_name);
                if change.evaluated_overrides.remove(package_name).is_some() {
                    notifications.push((change.id, package_name.to_owned()));
                }
                removed = true;
            }
        }
        self.notify_listeners(&notifications);
        if removed {
            self.save_overrides_best_effort();
            self.invalidate_cache()?;
        }
        drop(_mutation);
        if kill_package {
            self.kill_package_best_effort(package_name);
        }
        Ok(())
    }

    /// Enables or disables all changes whose `enableSinceTargetSdk` is exactly the supplied SDK.
    pub fn set_target_sdk_changes(
        &self,
        package_name: &str,
        target_sdk_version: i32,
        enabled: bool,
        caller_has_release_permission: bool,
    ) -> Result<i32, CompatError> {
        let _mutation = self.mutation_lock.lock();
        let application = self.application_any_user(package_name)?;
        let change_ids = {
            let state = self.state.read();
            state
                .changes
                .values()
                .filter(|change| change.enable_since_target_sdk == target_sdk_version)
                .filter(|change| {
                    self.override_allowed_state(
                        change,
                        application.as_ref(),
                        false,
                        caller_has_release_permission,
                    ) == OverrideAllowedState::Allowed
                })
                .map(|change| change.id)
                .collect::<Vec<_>>()
        };
        for change_id in &change_ids {
            let mut notifications = Vec::new();
            {
                let mut state = self.state.write();
                let change = state
                    .changes
                    .get_mut(change_id)
                    .expect("target-SDK change disappeared during serialized mutation");
                let allowed = self.override_allowed_state(
                    change,
                    application.as_ref(),
                    false,
                    caller_has_release_permission,
                );
                allowed.enforce(*change_id, package_name)?;
                change
                    .raw_overrides
                    .insert(package_name.to_owned(), PackageOverride::unbounded(enabled));
                Self::recheck_change_override(
                    change,
                    package_name,
                    allowed,
                    application
                        .as_ref()
                        .map(|application| application.version_code),
                    &mut notifications,
                );
            }
            self.notify_listeners(&notifications);
            // CompatConfig.addOverrideUnsafe invalidates each applied entry, before the
            // outer save/final invalidate and before a later entry can fail.
            self.invalidate_cache()?;
        }
        if !change_ids.is_empty() {
            self.save_overrides_best_effort();
            self.invalidate_cache()?;
        }
        // PlatformCompat kills even when no matching/allowed change exists.
        drop(_mutation);
        self.kill_package_best_effort(package_name);
        i32::try_from(change_ids.len()).map_err(|_| {
            CompatError::Failed("target-SDK compatibility change count exceeds i32".to_owned())
        })
    }

    fn add_debug_package_overrides(
        &self,
        package_name: &str,
        overrides: BTreeMap<i64, PackageOverride>,
        caller_has_release_permission: bool,
    ) -> Result<(), CompatError> {
        let _mutation = self.mutation_lock.lock();
        let application = self.application_any_user(package_name)?;
        for (change_id, package_override) in overrides {
            let mut notifications = Vec::new();
            {
                let mut state = self.state.write();
                let allowed = state.changes.get(&change_id).map_or_else(
                    || {
                        self.override_allowed_state(
                            &CompatChange::unknown(change_id),
                            application.as_ref(),
                            false,
                            caller_has_release_permission,
                        )
                    },
                    |change| {
                        self.override_allowed_state(
                            change,
                            application.as_ref(),
                            false,
                            caller_has_release_permission,
                        )
                    },
                );
                allowed.enforce(change_id, package_name)?;
                let change = state
                    .changes
                    .entry(change_id)
                    .or_insert_with(|| CompatChange::unknown(change_id));
                change
                    .raw_overrides
                    .insert(package_name.to_owned(), package_override);
                Self::recheck_change_override(
                    change,
                    package_name,
                    allowed,
                    application
                        .as_ref()
                        .map(|application| application.version_code),
                    &mut notifications,
                );
            }
            self.notify_listeners(&notifications);
            self.invalidate_cache()?;
        }
        self.save_overrides_best_effort();
        self.invalidate_cache()?;
        Ok(())
    }

    pub fn put_release_overrides(
        &self,
        overrides: impl IntoIterator<Item = CompatPackageOverride>,
    ) -> Result<(), CompatError> {
        let canonical = overrides
            .into_iter()
            .map(|entry| {
                (
                    (entry.package_name, entry.change_id),
                    entry.package_override,
                )
            })
            .collect::<BTreeMap<_, _>>();
        let _mutation = self.mutation_lock.lock();
        self.check_all_known_overridable(canonical.keys().map(|(_, id)| *id))?;
        let mut applications = BTreeMap::new();
        let known_change_ids = self
            .state
            .read()
            .changes
            .keys()
            .copied()
            .collect::<BTreeSet<_>>();
        for (package_name, change_id) in canonical.keys() {
            // Release-build APIs skip unknown IDs before consulting Package/override policy.
            if !known_change_ids.contains(change_id) {
                continue;
            }
            if !applications.contains_key(package_name) {
                applications.insert(
                    package_name.clone(),
                    self.application_any_user(package_name)?,
                );
            }
        }

        for ((package_name, change_id), package_override) in canonical {
            let mut notifications = Vec::new();
            {
                let mut state = self.state.write();
                let Some(change) = state.changes.get_mut(&change_id) else {
                    log::warn!("Trying to add override for unknown change ID {change_id}; skipping");
                    continue;
                };
                let application = applications.get(&package_name).and_then(Option::as_ref);
                let allowed = self.override_allowed_state(change, application, false, true);
                allowed.enforce(change_id, &package_name)?;
                change
                    .raw_overrides
                    .insert(package_name.clone(), package_override);
                Self::recheck_change_override(
                    change,
                    &package_name,
                    allowed,
                    application.map(|application| application.version_code),
                    &mut notifications,
                );
            }
            self.notify_listeners(&notifications);
            self.invalidate_cache()?;
        }
        self.save_overrides_best_effort();
        self.invalidate_cache()?;
        Ok(())
    }

    pub fn remove_release_overrides(
        &self,
        removals: impl IntoIterator<Item = CompatOverrideRemoval>,
    ) -> Result<(), CompatError> {
        let removals = removals.into_iter().collect::<BTreeSet<_>>();
        let _mutation = self.mutation_lock.lock();
        self.check_all_known_overridable(removals.iter().map(|entry| entry.change_id))?;
        let mut applications = BTreeMap::new();
        let known_change_ids = self
            .state
            .read()
            .changes
            .keys()
            .copied()
            .collect::<BTreeSet<_>>();
        for removal in &removals {
            // CompatConfig skips unknown removals before Package/validator lookup.
            if !known_change_ids.contains(&removal.change_id) {
                continue;
            }
            if !applications.contains_key(&removal.package_name) {
                applications.insert(
                    removal.package_name.clone(),
                    self.application_any_user(&removal.package_name)?,
                );
            }
        }

        let mut changed = false;
        let mut notifications = Vec::new();
        {
            let mut state = self.state.write();
            for removal in removals {
                let Some(change) = state.changes.get_mut(&removal.change_id) else {
                    log::warn!(
                        "Trying to remove override for unknown change ID {}; skipping",
                        removal.change_id
                    );
                    continue;
                };
                if !change.raw_overrides.contains_key(&removal.package_name) {
                    continue;
                }
                let application = applications
                    .get(&removal.package_name)
                    .and_then(Option::as_ref);
                self.override_allowed_state(change, application, false, true)
                    .enforce(removal.change_id, &removal.package_name)?;
                change.raw_overrides.remove(&removal.package_name);
                if change
                    .evaluated_overrides
                    .remove(&removal.package_name)
                    .is_some()
                {
                    notifications.push((removal.change_id, removal.package_name.clone()));
                }
                changed = true;
            }
        }
        self.notify_listeners(&notifications);
        if changed {
            self.save_overrides_best_effort();
            self.invalidate_cache()?;
        }
        Ok(())
    }

    pub fn recheck_overrides(&self, package_name: &str) -> Result<(), CompatError> {
        let _mutation = self.mutation_lock.lock();
        let application = self.application_any_user(package_name)?;
        let mut should_invalidate = false;
        let mut notifications = Vec::new();
        {
            let mut state = self.state.write();
            for change in state.changes.values_mut() {
                let allowed =
                    self.override_allowed_state(change, application.as_ref(), true, false);
                should_invalidate |= Self::recheck_change_override(
                    change,
                    package_name,
                    allowed,
                    application
                        .as_ref()
                        .map(|application| application.version_code),
                    &mut notifications,
                );
            }
        }
        self.notify_listeners(&notifications);
        if should_invalidate {
            self.invalidate_cache()?;
        }
        Ok(())
    }

    pub fn set_force_non_debuggable_final_build(&self, enabled: bool) {
        self.force_non_debuggable_final_build
            .store(enabled, Ordering::Release);
    }

    fn recheck_change_override(
        change: &mut CompatChange,
        package_name: &str,
        allowed: OverrideAllowedState,
        version_code: Option<i64>,
        notifications: &mut Vec<(i64, String)>,
    ) -> bool {
        let Some(version_code) = version_code else {
            if change.evaluated_overrides.remove(package_name).is_some() {
                notifications.push((change.id, package_name.to_owned()));
            }
            return false;
        };
        let Some(package_override) = change.raw_overrides.get(package_name).copied() else {
            if change.evaluated_overrides.remove(package_name).is_some() {
                notifications.push((change.id, package_name.to_owned()));
            }
            return false;
        };
        if allowed != OverrideAllowedState::Allowed {
            if change.evaluated_overrides.remove(package_name).is_some() {
                notifications.push((change.id, package_name.to_owned()));
            }
            return false;
        }
        match package_override.evaluate(version_code) {
            EvaluatedOverride::Undefined => {
                if change.evaluated_overrides.remove(package_name).is_some() {
                    notifications.push((change.id, package_name.to_owned()));
                }
            }
            EvaluatedOverride::Enabled => {
                change
                    .evaluated_overrides
                    .insert(package_name.to_owned(), true);
                notifications.push((change.id, package_name.to_owned()));
            }
            EvaluatedOverride::Disabled => {
                change
                    .evaluated_overrides
                    .insert(package_name.to_owned(), false);
                notifications.push((change.id, package_name.to_owned()));
            }
        }
        true
    }

    fn override_allowed_state(
        &self,
        change: &CompatChange,
        application: Option<&CompatApplication>,
        recheck: bool,
        caller_has_release_permission: bool,
    ) -> OverrideAllowedState {
        if change.logging_only {
            return OverrideAllowedState::LoggingOnlyChange;
        }
        let force_non_debuggable_final = self
            .force_non_debuggable_final_build
            .load(Ordering::Acquire);
        if self.build.debuggable_build && !force_non_debuggable_final {
            return OverrideAllowedState::Allowed;
        }
        let final_build = self.build.final_build || force_non_debuggable_final;
        let max_target_sdk = if change.enable_since_target_sdk == -1 {
            -1
        } else {
            change.enable_since_target_sdk - 1
        };
        if max_target_sdk >= self.build.platform_target_sdk {
            return OverrideAllowedState::PlatformTooOld;
        }
        let Some(application) = application else {
            return OverrideAllowedState::DeferredVerification;
        };
        if change.overridable && (recheck || caller_has_release_permission) {
            return OverrideAllowedState::Allowed;
        }
        if !application.debuggable {
            return OverrideAllowedState::NotDebuggable;
        }
        if !final_build {
            return OverrideAllowedState::Allowed;
        }
        if max_target_sdk == -1 && !change.disabled {
            return OverrideAllowedState::NonTargetSdk;
        }
        if change.disabled || application.target_sdk_version <= max_target_sdk {
            OverrideAllowedState::Allowed
        } else {
            OverrideAllowedState::TargetSdkTooHigh
        }
    }

    fn check_all_known_overridable(
        &self,
        change_ids: impl IntoIterator<Item = i64>,
    ) -> Result<(), CompatError> {
        let state = self.state.read();
        for change_id in change_ids {
            if let Some(change) = state.changes.get(&change_id) {
                if !change.overridable {
                    return Err(CompatError::Security(format!(
                        "only change IDs marked Overridable can be overridden; {change_id} is not"
                    )));
                }
            }
        }
        Ok(())
    }

    fn notify_listeners(&self, notifications: &[(i64, String)]) {
        for (change_id, package_name) in notifications {
            let listener = self.listeners.lock().get(change_id).cloned();
            if let Some(listener) = listener {
                listener.on_compat_change(package_name);
            }
        }
    }

    fn kill_package_best_effort(&self, package_name: &str) {
        let application = match self.application_for_user(package_name, 0) {
            Ok(Some(application)) => application,
            Ok(None) => {
                log::warn!("Didn't find package {package_name} on device");
                return;
            }
            Err(error) => {
                log::warn!("Could not resolve package {package_name} before compat kill: {error}");
                return;
            }
        };
        if application.uid < 0 {
            log::warn!(
                "Package authority returned invalid UID {} for {package_name}",
                application.uid
            );
            return;
        }
        let Some(control) = self.process_control.read().clone() else {
            // During PlatformCompat's early construction ActivityManager does not exist yet.
            // Calls that can mutate overrides arrive later; retain AOSP's null-AM no-op rather
            // than inventing a queued kill or another daemon/thread.
            log::warn!("ActivityManager is unavailable for PlatformCompat package kill");
            return;
        };
        let app_id = application.uid.rem_euclid(PER_USER_RANGE);
        let _identity = BinderCallingIdentity::clear();
        if let Err(error) = control.kill_uid(app_id, -1, "PlatformCompat overrides") {
            // PlatformCompat ignores RemoteException from the same-process AMS boundary.
            log::warn!("Could not kill appId {app_id} after PlatformCompat override: {error}");
        }
    }

    fn save_overrides_best_effort(&self) {
        if let Err(error) = persistence::write_overrides(
            &self.paths.dynamic_overrides_file,
            &self.state.read().changes,
        ) {
            log::error!(
                "could not persist PlatformCompat overrides {}: {}",
                self.paths.dynamic_overrides_file.display(),
                error
            );
        }
    }

    fn validate_application(
        &self,
        expected_package: &str,
        expected_user: Option<i32>,
        application: &CompatApplication,
    ) -> Result<(), CompatError> {
        if application.package_name != expected_package {
            return Err(CompatError::Package(format!(
                "Package authority returned {:?} while resolving {expected_package:?}",
                application.package_name
            )));
        }
        if let Some(user_id) = expected_user {
            if user_id >= 0 && application.uid >= 0 && application.uid / PER_USER_RANGE != user_id {
                return Err(CompatError::Package(format!(
                    "Package authority returned UID {} for package {:?} in user {user_id}",
                    application.uid, application.package_name
                )));
            }
        }
        Ok(())
    }
}

impl CompatPackageLifecycleConsumer for CompatAuthority {
    fn on_compat_package_event(
        &self,
        package_name: &str,
        event: CompatPackageEvent,
    ) -> Result<(), String> {
        // Android's receiver sends all three actions to the same CompatConfig recheck path.
        match event {
            CompatPackageEvent::Added
            | CompatPackageEvent::Replaced
            | CompatPackageEvent::Removed => self.recheck_overrides(package_name),
        }
        .map_err(|error| error.to_string())
    }
}

impl BroadcastCompatSource for CompatAuthority {
    fn dynamic_receiver_requires_explicit_export(&self, uid: u32) -> Result<bool, String> {
        let uid = i32::try_from(uid)
            .map_err(|_| format!("Android UID {uid} exceeds the signed range"))?;
        self.is_change_enabled_by_uid(DYNAMIC_RECEIVER_EXPLICIT_EXPORT_REQUIRED, uid)
            .map_err(|error| error.to_string())
    }

    fn is_change_enabled_for_uid(&self, change_id: u64, uid: u32) -> Result<bool, String> {
        let change_id = i64::try_from(change_id)
            .map_err(|_| format!("compat change ID {change_id} exceeds Android long"))?;
        let uid = i32::try_from(uid)
            .map_err(|_| format!("Android UID {uid} exceeds the signed range"))?;
        CompatAuthority::is_change_enabled_by_uid(self, change_id, uid)
            .map_err(|error| error.to_string())
    }
}

impl PendingIntentCompatSource for CompatAuthority {
    fn is_change_enabled_for_package(
        &self,
        change_id: i64,
        package_name: &str,
        user_id: i32,
    ) -> Result<bool, String> {
        self.is_change_enabled_by_package_name(change_id, package_name, user_id)
            .map_err(|error| error.to_string())
    }

    fn is_change_enabled_for_uid(&self, change_id: i64, uid: u32) -> Result<bool, String> {
        let uid = i32::try_from(uid)
            .map_err(|_| format!("Android UID {uid} exceeds the signed range"))?;
        self.is_change_enabled_by_uid(change_id, uid)
            .map_err(|error| error.to_string())
    }
}

impl ServiceCompatSource for CompatAuthority {
    fn is_change_enabled_for_uid(&self, change_id: i64, uid: u32) -> Result<bool, String> {
        let uid = i32::try_from(uid)
            .map_err(|_| format!("Android UID {uid} exceeds the signed range"))?;
        self.is_change_enabled_by_uid(change_id, uid)
            .map_err(|error| error.to_string())
    }
}

fn validate_target_instruction_set(spec: &ProcessStartSpec) -> Result<bool, String> {
    let instruction_set = spec.target_instruction_set.instruction_set();
    let bitness = spec.target_instruction_set.bitness();
    let expected_bitness = match instruction_set {
        "arm" | "x86" => AbiBitness::Bit32,
        "arm64" | "x86_64" | "riscv64" => AbiBitness::Bit64,
        value => return Err(format!("unsupported target instruction set {value:?}")),
    };
    if bitness != expected_bitness {
        return Err(format!(
            "target instruction set {instruction_set:?} contradicts Package bitness {bitness:?}"
        ));
    }
    match spec.target_instruction_set.kind() {
        PackageProcessInstructionSetKind::SystemDefault => Ok(instruction_set == "arm64"),
        PackageProcessInstructionSetKind::Arm64 if instruction_set == "arm64" => Ok(true),
        PackageProcessInstructionSetKind::Arm64 => Err(format!(
            "Arm64 target kind contradicts instruction set {instruction_set:?}"
        )),
        PackageProcessInstructionSetKind::Other if instruction_set != "arm64" => Ok(false),
        PackageProcessInstructionSetKind::Other => {
            Err("Other target kind cannot carry the arm64 instruction set".to_owned())
        }
    }
}

fn requested_memory_tag_level(
    request: MemoryTagRequest<'_>,
    platform: &dyn MemorySafetyPlatformFacts,
    compat_enabled: &mut dyn FnMut(i64) -> bool,
) -> Result<MemoryTagLevel, String> {
    match platform.app_override(request.package_name)? {
        MemtagPropertyValue::Sync => return Ok(MemoryTagLevel::Sync),
        MemtagPropertyValue::Async => return Ok(MemoryTagLevel::Async),
        MemtagPropertyValue::Off => return Ok(MemoryTagLevel::None),
        MemtagPropertyValue::Other => {}
    }

    match request.manifest_mode {
        2 => return Ok(MemoryTagLevel::Sync),
        1 => return Ok(MemoryTagLevel::Async),
        0 => return Ok(MemoryTagLevel::None),
        -1 => {}
        mode => return Err(format!("invalid memory-tag manifest mode {mode}")),
    }

    if compat_enabled(NATIVE_MEMTAG_SYNC_CHANGE_ID) {
        return Ok(MemoryTagLevel::Sync);
    }
    if compat_enabled(NATIVE_MEMTAG_ASYNC_CHANGE_ID) {
        return Ok(MemoryTagLevel::Async);
    }
    if !request.allows_pointer_tagging {
        return Ok(MemoryTagLevel::None);
    }

    match platform.app_default()? {
        MemtagPropertyValue::Sync => return Ok(MemoryTagLevel::Sync),
        MemtagPropertyValue::Async => return Ok(MemoryTagLevel::Async),
        MemtagPropertyValue::Other | MemtagPropertyValue::Off => {}
    }

    if compat_enabled(NATIVE_HEAP_POINTER_TAGGING_CHANGE_ID) {
        Ok(MemoryTagLevel::Tbi)
    } else {
        Ok(MemoryTagLevel::None)
    }
}

fn decide_memory_tag_level(
    request: MemoryTagRequest<'_>,
    platform: &dyn MemorySafetyPlatformFacts,
    compat_enabled: &mut dyn FnMut(i64) -> bool,
) -> Result<MemoryTagLevel, String> {
    let mut level = requested_memory_tag_level(request, platform, compat_enabled)?;
    if platform.supports_memory_tagging() {
        if level == MemoryTagLevel::Tbi {
            level = MemoryTagLevel::None;
        }
    } else if platform.supports_tagged_pointers() {
        if matches!(level, MemoryTagLevel::Async | MemoryTagLevel::Sync) {
            level = MemoryTagLevel::Tbi;
        }
    } else {
        level = MemoryTagLevel::None;
    }

    if level == MemoryTagLevel::Async
        && platform.is_debuggable_build()
        && platform.platform_default()? == MemtagPropertyValue::Sync
    {
        level = MemoryTagLevel::Sync;
    }
    Ok(level)
}

impl ProcessCompatSource for CompatAuthority {
    fn oom_change_enabled(&self, change: i64, app: &ProcessRecordCreationInfo)
        -> Result<bool, native_framework::native_handler_runtime::CallbackFailure> {
        Ok(self.is_change_enabled_for_application(change, &CompatApplication {
            uid: app.package_uid as i32, package_name: app.package_name.clone(),
            target_sdk_version: app.target_sdk_version,
            // isChangeEnabledInternalNoLogging reads the already evaluated override.
            // ApplicationInfo's version is not an input to this query.
            version_code: app.long_version_code.unwrap_or(0),
            debuggable: app.application_info_flags.public & 2 != 0,
        }))
    }

    fn register_oom_change_listener(&self, change: i64,
        listener: Arc<dyn Fn(&str) + Send + Sync>)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.register_listener(change, Arc::new(move |package: &str| listener(package)))
            .map(|_| ()).map_err(native_framework::native_handler_runtime::CallbackFailure::new)
    }

    fn disabled_changes_for_process(&self, spec: &ProcessStartSpec)
        -> Result<Vec<i64>, native_framework::native_handler_runtime::CallbackFailure> {
        let uid = i32::try_from(spec.package_uid)
            .map_err(|_| native_framework::native_handler_runtime::CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other,
                    format!("Android UID {} exceeds the signed range", spec.package_uid))))?;
        Ok(self.disabled_changes(&CompatApplication {
            uid,
            package_name: spec.package_name.clone(),
            target_sdk_version: spec.target_sdk_version,
            // ProcessList consumes the already evaluated package override. Version/debug facts
            // are needed only when Package install/update rechecks that evaluated state.
            version_code: 0,
            debuggable: false,
        }))
    }

    fn reset_reporting(&self, uid: u32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let uid = i32::try_from(uid)
            .map_err(|_| native_framework::native_handler_runtime::CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other,
                    format!("Android UID {uid} exceeds the signed range"))))?;
        CompatAuthority::reset_reporting(self, uid);
        Ok(())
    }

    fn native_memory_safety_flags(&self, spec: &ProcessStartSpec)
        -> Result<u32, native_framework::native_handler_runtime::CallbackFailure> {
        // These validation/property failures describe a Native carrier invariant, not a
        // producer Throwable. Preserve that distinction at ProcessList's RuntimeException
        // catch instead of assigning a Java category from a former String return type.
        let evaluate = || -> Result<u32, String> {
        let uid = i32::try_from(spec.memory_safety_uid).map_err(|_| {
            format!(
                "Android UID {} exceeds the signed range",
                spec.memory_safety_uid
            )
        })?;
        let application = CompatApplication {
            uid,
            package_name: spec.memory_safety_package_name.clone(),
            target_sdk_version: spec.target_sdk_version,
            version_code: 0,
            debuggable: spec.debuggable,
        };
        let mut compat_enabled = |change_id| {
            let enabled = self.is_change_enabled_for_application(change_id, &application);
            self.reporter.report(
                uid,
                change_id,
                if enabled {
                    REPORT_STATE_ENABLED
                } else {
                    REPORT_STATE_DISABLED
                },
            );
            enabled
        };

        let mut flags = match spec.gwp_asan_mode {
            1 => GWP_ASAN_LEVEL_ALWAYS,
            0 => 0,
            -1 if compat_enabled(GWP_ASAN_CHANGE_ID) => GWP_ASAN_LEVEL_ALWAYS,
            -1 if spec.system_app => GWP_ASAN_LEVEL_LOTTERY,
            -1 => GWP_ASAN_LEVEL_DEFAULT,
            mode => return Err(format!("invalid GWP-ASan manifest mode {mode}")),
        };

        if !matches!(spec.memtag_mode, -1 | 0 | 1 | 2) {
            return Err(format!(
                "invalid memory-tag manifest mode {}",
                spec.memtag_mode
            ));
        }
        if validate_target_instruction_set(spec)? {
            flags |= decide_memory_tag_level(
                MemoryTagRequest {
                    package_name: &spec.memory_safety_package_name,
                    manifest_mode: spec.memtag_mode,
                    allows_pointer_tagging: spec.allows_native_heap_pointer_tagging,
                },
                &AndroidMemorySafetyPlatformFacts,
                &mut compat_enabled,
            )?
            .runtime_flags();
        }

        let zero_initialize = match spec.native_heap_zero_initialized {
            1 => true,
            0 => false,
            -1 => compat_enabled(NATIVE_HEAP_ZERO_INIT_CHANGE_ID),
            mode => {
                return Err(format!(
                    "invalid Native heap zero-init manifest mode {mode}"
                ))
            }
        };
        if zero_initialize {
            flags |= NATIVE_HEAP_ZERO_INIT_ENABLED;
        }
        Ok(flags)
        };
        evaluate().map_err(|message| native_framework::native_handler_runtime::CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other, message)))
    }
}

#[cfg(test)]
mod memory_safety_tests {
    use super::*;
    use std::cell::RefCell;

    struct FakePlatformFacts {
        app_override: MemtagPropertyValue,
        app_default: MemtagPropertyValue,
        platform_default: MemtagPropertyValue,
        memory_tagging: bool,
        tagged_pointers: bool,
        debuggable: bool,
    }

    impl MemorySafetyPlatformFacts for FakePlatformFacts {
        fn app_override(&self, _package_name: &str) -> Result<MemtagPropertyValue, String> {
            Ok(self.app_override)
        }

        fn app_default(&self) -> Result<MemtagPropertyValue, String> {
            Ok(self.app_default)
        }

        fn platform_default(&self) -> Result<MemtagPropertyValue, String> {
            Ok(self.platform_default)
        }

        fn supports_memory_tagging(&self) -> bool {
            self.memory_tagging
        }

        fn supports_tagged_pointers(&self) -> bool {
            self.tagged_pointers
        }

        fn is_debuggable_build(&self) -> bool {
            self.debuggable
        }
    }

    fn facts() -> FakePlatformFacts {
        FakePlatformFacts {
            app_override: MemtagPropertyValue::Other,
            app_default: MemtagPropertyValue::Other,
            platform_default: MemtagPropertyValue::Other,
            memory_tagging: true,
            tagged_pointers: true,
            debuggable: false,
        }
    }

    fn request(manifest_mode: i32, allows_pointer_tagging: bool) -> MemoryTagRequest<'static> {
        MemoryTagRequest {
            package_name: "com.android.test",
            manifest_mode,
            allows_pointer_tagging,
        }
    }

    #[test]
    fn requested_level_obeys_property_manifest_and_compat_precedence() {
        let mut platform = facts();
        platform.app_override = MemtagPropertyValue::Sync;
        let level = requested_memory_tag_level(request(0, false), &platform, &mut |_| {
            panic!("per-app override must precede compat")
        })
        .unwrap();
        assert_eq!(level, MemoryTagLevel::Sync);

        platform.app_override = MemtagPropertyValue::Other;
        let queried = RefCell::new(Vec::new());
        let level = requested_memory_tag_level(request(-1, true), &platform, &mut |change_id| {
            queried.borrow_mut().push(change_id);
            change_id == NATIVE_MEMTAG_ASYNC_CHANGE_ID
        })
        .unwrap();
        assert_eq!(level, MemoryTagLevel::Async);
        assert_eq!(
            queried.into_inner(),
            [NATIVE_MEMTAG_SYNC_CHANGE_ID, NATIVE_MEMTAG_ASYNC_CHANGE_ID]
        );
    }

    #[test]
    fn pointer_opt_out_precedes_default_and_tbi_change() {
        let platform = facts();
        let queried = RefCell::new(Vec::new());
        let level = requested_memory_tag_level(request(-1, false), &platform, &mut |change_id| {
            queried.borrow_mut().push(change_id);
            change_id == NATIVE_HEAP_POINTER_TAGGING_CHANGE_ID
        })
        .unwrap();
        assert_eq!(level, MemoryTagLevel::None);
        assert_eq!(
            queried.into_inner(),
            [NATIVE_MEMTAG_SYNC_CHANGE_ID, NATIVE_MEMTAG_ASYNC_CHANGE_ID]
        );
    }

    #[test]
    fn hardware_downgrade_and_debug_sync_upgrade_match_zygote() {
        let mut platform = facts();
        platform.memory_tagging = false;
        assert_eq!(
            decide_memory_tag_level(request(2, true), &platform, &mut |_| false).unwrap(),
            MemoryTagLevel::Tbi
        );

        platform.memory_tagging = true;
        platform.debuggable = true;
        platform.platform_default = MemtagPropertyValue::Sync;
        assert_eq!(
            decide_memory_tag_level(request(1, true), &platform, &mut |_| false).unwrap(),
            MemoryTagLevel::Sync
        );

        assert_eq!(
            decide_memory_tag_level(request(-1, true), &platform, &mut |change_id| {
                change_id == NATIVE_HEAP_POINTER_TAGGING_CHANGE_ID
            })
            .unwrap(),
            MemoryTagLevel::None
        );
    }
}
